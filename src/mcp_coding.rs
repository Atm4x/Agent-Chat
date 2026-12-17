use super::*;
use crate::store::Result as StoreResult;
use crate::{
    coding::Tool as Coding,
    local_tool::{Call, Operation},
};
use tokio::time::{Instant, sleep_until};

struct Route<'a> {
    store: &'a Store,
    run: &'a str,
    token: &'a str,
    assignment: &'a str,
}
impl Route<'_> {
    fn steering(&self) -> StoreResult<Option<Value>> {
        self.store
            .coding_steering(self.run, self.token, self.assignment)
    }
    fn get(&self, mid: i64) -> StoreResult<Call> {
        let call = self
            .store
            .pool_read_result(self.run, self.token, self.assignment, mid)?;
        if !matches!(call.operation, Operation::Coding { .. } | Operation::ApplyPatch { .. }) {
            return Err("Unknown coding session".into());
        }
        Ok(call)
    }
    async fn wait(&self, mid: i64, ms: u64, ctx: &RequestContext<RoleServer>) -> StoreResult<(Call,Option<Value>)> {
        let deadline = Instant::now() + Duration::from_millis(ms);
        let notifier = self.store.notifier();
        loop {
            let wake = notifier.notified();
            tokio::pin!(wake);
            wake.as_mut().enable();
            let call = self.get(mid)?;
            let notice=self.steering()?;
            if !call.in_flight() || Instant::now() >= deadline || notice.is_some() {
                return Ok((call,notice));
            }
            tokio::select! {
                _=ctx.ct.cancelled()=>return Err(format!("Wait cancelled; check operation {mid} before retrying")),
                _=sleep_until(deadline)=>{},
                _=&mut wake=>{}
            }
        }
    }
}
fn number(v: &Value, key: &str, default: u64, min: u64, max: u64) -> StoreResult<u64> {
    match v.get(key) {
        None => Ok(default),
        Some(x) => x
            .as_u64()
            .filter(|n| (min..=max).contains(n))
            .ok_or_else(|| format!("Invalid {key} ({min}..={max})")),
    }
}
fn operation(name: &str, v: &Value) -> StoreResult<Coding> {
    let text = |key: &str| string(v, key).map(str::to_owned);
    let opt = |k: &str| v.get(k).map(|_| text(k)).transpose();
    let flag = |k: &str| {
        v.get(k).map_or(Ok(false), |x| {
            x.as_bool().ok_or_else(|| format!("Invalid {k}"))
        })
    };
    let offset = number(v, "offset", 1, 1, i64::MAX as u64)?;
    let limit = number(v, "limit", 2000, 1, 10000)? as usize;
    let pty=flag("tty")?;
    let pipe_input=flag("pipe_input")?;
    if pty&&pipe_input{return Err("Choose ConPTY or piped input, not both".into());}
    if !pty&&(v.get("cols").is_some()||v.get("rows").is_some()){return Err("Only a terminal has dimensions".into());}
    let terminal_size=if pty {Some(crate::local_tool::PtySize::new(
        number(v,"cols",80,10,400)? as u16,number(v,"rows",24,3,160)? as u16,
    )?)}else{None};
    Ok(match name {
        "managed_read_file" => Coding::ReadFile {
            path: text("path")?,
            offset,
            limit,
        },
        "managed_list_dir" => Coding::ListDir {
            path: opt("path")?.unwrap_or_else(|| ".".into()),
            offset: offset as usize,
            limit,
        },
        "managed_view_image" => Coding::ViewImage {
            path: text("path")?,
        },
        "managed_exec_command" => Coding::ExecCommand {
            cmd: text("cmd")?,
            workdir: opt("workdir")?,
            shell: opt("shell")?,
            login: flag("login")?,
            interactive: pty||pipe_input,
            terminal_size,
            timeout_seconds: number(v, "timeout_ms", 600000, 1, 600000)?.div_ceil(1000),
        },
        n if n.contains("_mcp_") || n == "managed_tool_search" => Coding::Mcp {
            request: crate::codex_mcp::bridge::Request::parse(n, v)?,
        },
        _ => return Err("Unknown coding tool".into()),
    })
}

pub(super) async fn dispatch(
    s: &Store,
    name: &str,
    v: &Value,
    ctx: &RequestContext<RoleServer>,
) -> StoreResult<Value> {
    let route = Route {
        store: s,
        run: string(v, "run_id")?,
        token: string(v, "runtime_token")?,
        assignment: string(v, "assignment_id")?,
    };
    let before=route.steering()?;
    let result=execute(&route,name,v,ctx,before.is_some()).await;
    let after=route.steering();
    match result {
        Ok(mut value)=>{
            // Another request may concurrently ACK an already-observed event.
            // Retain the newest signal we saw, even if it is now acknowledged.
            let latest=after?.or_else(||value.as_object_mut().and_then(|v|v.remove("steering")).filter(|v|!v.is_null())).or(before);
            value["steering"]=latest.unwrap_or(Value::Null);
            Ok(value)
        }
        Err(error)=>{
            if let Some(notice)=after.ok().flatten().or(before){
                Err(json!({"error":error,"steering":notice}).to_string())
            }else{Err(error)}
        }
    }
}
async fn execute(
    route: &Route<'_>,
    name: &str,
    v: &Value,
    ctx: &RequestContext<RoleServer>,
    pending: bool,
) -> StoreResult<Value> {
    let polling = name == "managed_write_stdin";
    let ms = number(
        v,
        "yield_time_ms",
        if polling { 250 } else { 10000 },
        0,
        60000,
    )?;
    let budget = number(v, "max_output_tokens", 65536, 1, 1_000_000)? as usize;
    let mid = if polling {
        let id = number(v, "session_id", 0, 1, i64::MAX as u64)? as i64;
        if !matches!(route.get(id)?.operation,Operation::Coding{tool:Coding::ExecCommand{..}}) {
            return Err("Not a process session".into());
        }
        let chars = string(v, "chars")?;
        if !chars.is_empty() {
            if pending {
                return Err("STEERING_REQUIRED: input not sent".into());
            }
            let (s, r, t, a, input) = (
                route.store.clone(),
                route.run.to_owned(),
                route.token.to_owned(),
                route.assignment.to_owned(),
                chars.to_owned(),
            );
            let write=tokio::task::spawn_blocking(move || s.coding_input(&r,&t,&a,id,&input));
            tokio::time::timeout(Duration::from_secs(2),write).await
                .map_err(|_|"Terminal input outcome is unknown; inspect the same operation and do not replay the input")?
                .map_err(|e|e.to_string())??;
        }
        id
    } else {
        let (op,owner_message)=if name=="managed_apply_patch" {
            let task=v["owner_message_id"].as_i64().filter(|n|*n>0).ok_or("A current signed owner_message_id is required")?;
            (Operation::ApplyPatch{patch:string(v,"patch")?.to_owned()},Some(task))
        }else{
            let tool=operation(name,v)?;
            let owner=if tool.requires_signed_owner_task(){
                Some(v["owner_message_id"].as_i64().filter(|n|*n>0).ok_or("A current signed owner_message_id is required for this host operation")?)
            }else{None};
            (Operation::Coding{tool},owner)
        };
        let key = match v.get("request_id") {
            Some(_) => string(v, "request_id")?.to_owned(),
            None => uuid::Uuid::new_v4().to_string(),
        };
        route
            .store
            .request_pool_project_operation(
                route.run,
                route.token,
                route.assignment,
                &key,
                op,
                owner_message,
            )?
            .0
    };
    crate::code_mode::record_operation(mid);
    let (call,notice)=route.wait(mid,ms,ctx).await?;
    let in_flight=call.in_flight();
    let process=call.operation.captures_process_output();
    let pty=matches!(call.operation,Operation::Coding{tool:Coding::ExecCommand{terminal_size:Some(_),..}});
    let error=call.failure_code().map(|code|json!({
        "code":code,
        "message":if call.stderr.is_empty() { "See the operation result." } else { bounded(&call.stderr,4096).0 }
    }));
    let mut result=json!({"operation_id":mid,"status":call.status,"exit_code":call.process_exit_code(),
        "finished":!in_flight,"error":error,"steering":notice,
        "wait_reason":if notice.is_some(){"steering"}else if !in_flight{"finished"}else if ms==0{"snapshot"}else{"deadline"},
        "wall_time_seconds":call.elapsed_ms.map(|n|n as f64/1000.0),
            "output_mode":if pty{"terminal_combined"}else if process{"separate_pipes"}else{"result"},
        "diagnostics":call.diagnostics});
    if matches!(call.operation,Operation::Coding{tool:Coding::ListDir{..}})&&call.status=="succeeded" {
        result["directory_listing"]=json!(if call.stdout.is_empty(){"no_visible_entries"}else{"entries"});
    }
    if process && in_flight {
        result["session_id"]=json!(mid);
    }
    if matches!(
        call.operation,
        Operation::Coding {
            tool: Coding::Mcp { .. }
        }
    ) && !call.stdout.is_empty()
        && !in_flight
    {
        let remote: Value =
            serde_json::from_str(&call.stdout).map_err(|_| "Invalid MCP response")?;
        if remote["isError"] == true {
            result["status"] = json!("failed");
            result["exit_code"] = Value::Null;
        }
        result["mcp"] = remote;
    } else if let Operation::Coding {
        tool: Coding::ViewImage { path },
    } = &call.operation
        && call.status == "succeeded"
    {
        let (root, path, digest) = (call.root, path.clone(), call.stdout);
        let (s,r,t,a)=(route.store.clone(),route.run.to_owned(),route.token.to_owned(),route.assignment.to_owned());
        let (preview, data) = tokio::task::spawn_blocking(move || {
            use base64::Engine;
            let file = crate::coding::image(std::path::Path::new(&root), &path)?;
            if file.info.sha256 != digest {
                return Err("Image changed before delivery".to_owned());
            }
            s.pool_read_result(&r,&t,&a,mid)?;
            let (bytes, mime, width, height, converted) = crate::attachments::model_preview(&file)?;
            Ok::<_, String>((
                json!({"mime":mime,"width":width,"height":height,"original":!converted}),
                base64::engine::general_purpose::STANDARD.encode(bytes),
            ))
        })
        .await
        .map_err(|e| e.to_string())??;
        result["preview"] = preview;
        result["_image_data"] = Value::String(data);
    } else {
        let (stdout,cut_out)=bounded(&call.stdout,budget*4);
        let (stderr,cut_err)=bounded(&call.stderr,budget*4);
        let output=if stderr.is_empty(){stdout.to_owned()}
            else if stdout.is_empty(){stderr.to_owned()}
            else{format!("{stdout}\n{stderr}")};
        let (combined,cut_combined)=bounded(&output,budget*4);
        result["output"]=json!(combined);
        result["stdout"]=json!(stdout);
        result["stderr"]=json!(stderr);
        result["truncated"]=json!(cut_out||cut_err||cut_combined||output.contains("[output truncated;"));
    }
    Ok(result)
}

fn bounded(text:&str,limit:usize)->(&str,bool){
    let mut end=text.len().min(limit);
    while !text.is_char_boundary(end){end-=1;}
    (&text[..end],end<text.len())
}
