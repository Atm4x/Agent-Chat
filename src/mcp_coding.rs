use super::*;
use crate::store::{ManagedProcessView, Result as StoreResult};
use crate::{
    coding::Tool as Coding,
    local_tool::{Call, Operation},
};
use tokio::time::{Instant, sleep_until};
pub(super) const DEFAULT_SHELL_OUTPUT_TOKENS: u64 = 10_000;
pub(super) const MAX_SHELL_OUTPUT_BYTES: u64 = 32_768;
pub(super) const MAX_OUTPUT_CURSOR:u64=9_007_199_254_740_991;

struct Route<'a> {
    store: &'a Store,
    run: &'a str,
    token: &'a str,
    assignment: &'a str,
}
struct Snapshot {
    call: Call,
    shell: Option<ManagedProcessView>,
    notice: Option<Value>,
    reason: &'static str,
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
    async fn wait(&self, mid: i64, ms: u64, cursor:Option<[u64;2]>, limit:usize, legacy:bool, until_exit:bool,
        ctx: &RequestContext<RoleServer>) -> StoreResult<Snapshot> {
        let deadline = Instant::now() + Duration::from_millis(ms);
        let notifier = self.store.notifier();
        loop {
            let wake = notifier.notified();
            tokio::pin!(wake);
            wake.as_mut().enable();
            // Register both notifications before looking at state. The global
            // signal covers steering/reservation/settlement. Live raw bytes
            // wake only waiters for this process and are never consumed here.
            let process_signal=cursor.filter(|_|!until_exit).and_then(|_|self.store.process_changes(mid));
            let mut process_wake=process_signal.as_ref().map(|notify|Box::pin(notify.notified()));
            if let Some(wake)=&mut process_wake {wake.as_mut().enable();}
            let (call,shell)=self.store.managed_coding_snapshot(
                self.run,self.token,self.assignment,mid,cursor,limit,legacy)?;
            let notice=self.steering()?;
            let reason=if notice.is_some(){Some("steering")}
                else if !call.in_flight(){Some("finished")}
                else if !until_exit && shell.as_ref().is_some_and(ManagedProcessView::available){Some("output")}
                else if ms==0 {Some("snapshot")}
                else if Instant::now()>=deadline {Some("deadline")}
                else{None};
            if let Some(reason)=reason {return Ok(Snapshot{call,shell,notice,reason});}
            tokio::select! {
                _=ctx.ct.cancelled()=>return Err(format!("Wait cancelled; check operation {mid} before retrying")),
                _=sleep_until(deadline)=>{},
                _=&mut wake=>{},
                _=async {if let Some(wake)=process_wake {wake.await}else{std::future::pending().await}}=>{}
            }
        }
    }
}
pub(super) const SHELL_TIMEOUT_MAX_MS:u64=600_000;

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
        "managed_read_file" if v.get("files").is_some()=>{
            if ["path","offset","limit"].iter().any(|k|v.get(*k).is_some()){
                return Err("files cannot be combined with path, offset or limit".into());
            }
            let files:Vec<crate::file_read::ReadSpec>=serde_json::from_value(v["files"].clone())
                .map_err(|_|"files requires an array of {path, start_line?, end_line?, start_byte?}")?;
            crate::file_read::validate(&files)?;
            for item in &files{crate::managed_path::relative_source(&item.path)?;}
            Coding::ReadFiles{files}
        },
        "managed_read_file" => Coding::ReadFile {
            path: text("path")?,
            offset,
            limit,
        },
        "managed_search_files" => Coding::Search {
            path: opt("path")?.unwrap_or_else(|| ".".into()),
            query: text("query")?,
            scope: opt("scope")?.unwrap_or_else(|| "path".into()),
            limit: number(v,"limit",30,1,100)? as usize,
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
            timeout_seconds: number(v, "timeout_ms", SHELL_TIMEOUT_MAX_MS, 1, SHELL_TIMEOUT_MAX_MS)?.div_ceil(1000),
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
            if latest.is_some() && value.get("wait_reason").is_some(){value["wait_reason"]=json!("steering");}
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
    let started=Instant::now();
    let writing = name == "managed_write_stdin";
    let polling = writing || name == "managed_get_operation";
    let ms = number(
        v,
        "yield_time_ms",
        if polling { 250 } else { 10000 },
        0,
        60000,
    )?;
    let until_exit=match v.get("wait_until"){
        None=>false,
        Some(value) if name=="managed_exec_command" && value=="output"=>false,
        Some(value) if name=="managed_exec_command" && value=="exit"=>true,
        Some(_)=>return Err("wait_until must be output or exit and applies only to managed_exec_command".into()),
    };
    let shell_request = name == "managed_exec_command" || polling;
    let legacy = match v.get("output_format") {
        None => false,
        Some(value) if value == "compact" => false,
        Some(value) if value == "legacy" => true,
        Some(_) => return Err("Invalid output_format; use compact or legacy".into()),
    };
    let budget = number(v, "max_output_tokens", if shell_request { DEFAULT_SHELL_OUTPUT_TOKENS } else { 65536 }, 1, 1_000_000)? as usize;
    let cursor = if let Some(value) = v.get("output_cursor") {
        let fields=value.as_object().ok_or("Invalid output_cursor")?;
        if fields.len()!=2||!fields.contains_key("stdout")||!fields.contains_key("stderr"){
            return Err("output_cursor requires exactly stdout and stderr offsets".into());
        }
        let offset=|key|number(value,key,0,0,MAX_OUTPUT_CURSOR);
        Some([offset("stdout")?,offset("stderr")?])
    }else{until_exit.then_some([0,0])};
    if !polling && cursor.is_some_and(|offsets|offsets!=[0,0]) {
        return Err("An initial output_cursor must start at zero. Poll the exact session_id to continue.".into());
    }
    let max_bytes=(budget*4).min(MAX_SHELL_OUTPUT_BYTES as usize);
    let limit=(number(v,"output_window_bytes",max_bytes as u64,1,MAX_SHELL_OUTPUT_BYTES)? as usize).min(max_bytes);
    let mid = if polling {
        let id = number(v, if writing{"session_id"}else{"operation_id"}, 0, 1, i64::MAX as u64)? as i64;
        if !matches!(route.get(id)?.operation,Operation::Coding{tool:Coding::ExecCommand{..}}) {
            return Err("Not a process session".into());
        }
        let chars = if writing{string(v,"chars")?}else{""};
        if !chars.is_empty() {
            if pending {
                return Err("STEERING_REQUIRED: input not sent".into());
            }
            if cursor.is_some(){
                // Refuse an invalid cursor before a non-idempotent input write.
                // The exact route and effect policy are checked again by coding_input.
                route.store.managed_coding_snapshot(route.run,route.token,route.assignment,id,cursor,0,legacy)?;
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
    let Snapshot{call,shell,notice,reason}=route.wait(mid,if pending{0}else{ms},cursor,limit,legacy,until_exit,ctx).await?;
    let in_flight=call.in_flight();
    let process=call.operation.captures_process_output();
    let pty=matches!(call.operation,Operation::Coding{tool:Coding::ExecCommand{terminal_size:Some(_),..}});
    let raw_output=call.output.as_ref().is_some_and(|o|o.stdout.observed_bytes>0||o.stderr.observed_bytes>0);
    let error=call.failure_code().map(|code|json!({
        "code":code,
        "message":if (shell_request&&!legacy&&raw_output) || call.stderr.is_empty() {
            "See the operation result."
        } else { bounded(&call.stderr, if shell_request&&!legacy { limit.min(4096) } else { 4096 }).0 }
    }));
    let mut result=json!({"operation_id":mid,"status":call.status,"exit_code":call.process_exit_code(),
        "finished":!in_flight,"error":error,"steering":notice,
        "wait_reason":reason,
        "wall_time_seconds":call.elapsed_ms.map(|n|n as f64/1000.0),
            "output_mode":if pty{"terminal_combined"}else if process{"separate_pipes"}else{"result"},
        "diagnostics":if shell_request&&!legacy { compact_diagnostics(&call) } else { json!(call.diagnostics) }});
    if shell_request {
        result["diagnostics_total"]=json!(call.diagnostics.len());
        result["output_budget"]=json!({"max_output_tokens":budget,"max_raw_bytes":limit,
            "token_estimate":"up to four raw bytes per requested token, not a tokenizer",
            "scope":if legacy&&cursor.is_some(){"per_stream"}else{"total"}});
    }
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
    } else if let Operation::Coding{tool:Coding::ListDir{offset,limit:requested,..}}=&call.operation
        && call.status=="succeeded"
    {
        let bytes=(budget*4).max(1024);
        let mut rows=Vec::new();
        let mut remaining=bytes;
        for row in call.stdout.lines(){
            let need=row.len()+usize::from(!rows.is_empty());
            if need>remaining{break;}
            remaining-=need;
            rows.push(row);
        }
        let truncated=rows.len()<call.stdout.lines().count();
        let maybe_more=truncated||rows.len()==*requested;
        result["directory_entries"]=json!(rows);
        result["truncated"]=json!(truncated);
        result["next_offset"]=json!(if maybe_more&&!rows.is_empty(){Some(offset.saturating_add(rows.len()))}else{None});
    } else if !in_flight && call.status=="succeeded"
        && matches!(call.operation,Operation::Coding{tool:Coding::ReadFiles{..}|Coding::Search{..}})
    {
        let payload:Value=serde_json::from_str(&call.stdout).map_err(|_|"Invalid structured workspace result")?;
        if matches!(call.operation,Operation::Coding{tool:Coding::ReadFiles{..}}){
            result["files"]=payload;
        }else{
            result["search"]=payload;
        }
    } else if cursor.is_none() && shell_request && !legacy {
        // One combined compatibility preview without duplicating its streams.
        // Leave exact split output and binary data to the explicit byte cursor.
        let empty_error_stream=call.output.is_none() && call.stderr.len()<=limit.min(4096)
            && result["error"]["message"].as_str()==Some(call.stderr.as_str());
        let err=if empty_error_stream { "" } else { call.stderr.as_str() };
        let (text,cut)=shell_preview(&call.stdout,err,limit);
        result["output"]=json!(text);
        result["truncated"]=json!(cut||call.stdout.contains("[output truncated;")||call.stderr.contains("[output truncated;"));
        result["output_replay"]=json!("Use managed_get_operation with this operation_id and output_cursor={stdout:0,stderr:0} to page captured bytes.");
    } else if cursor.is_none() {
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
    if let Some(shell)=shell {
        result["poll_wall_time_seconds"]=json!(started.elapsed().as_secs_f64());
        result["wall_time_seconds"]=result["poll_wall_time_seconds"].clone();
        shell.append(&mut result,legacy);
    }
    Ok(result)
}

fn compact_diagnostics(call:&Call)->Value {
    json!(call.diagnostics.iter().take(6).map(|d|json!({"level":d.level,"code":d.code,
        "file":d.file.as_deref().map(|s|bounded(s,240).0),"line":d.line,"column":d.column,
        "message":bounded(&d.message,240).0})).collect::<Vec<_>>())
}

fn shell_preview(stdout:&str,stderr:&str,limit:usize)->(String,bool){
    if stdout.is_empty()||stderr.is_empty(){
        let (text,cut)=bounded(if stdout.is_empty(){stderr}else{stdout},limit);
        return (text.into(),cut);
    }
    let limit=limit.saturating_sub(1); // separator
    let tail=bounded(stderr,limit/2).0;
    let out=bounded(stdout,limit-tail.len()).0;
    let err=bounded(stderr,limit-out.len()).0;
    let cut=out.len()<stdout.len()||err.len()<stderr.len();
    let result=if out.is_empty(){err.into()}else if err.is_empty(){out.into()}else{format!("{out}\n{err}")};
    (result,cut)
}

fn bounded(text:&str,limit:usize)->(&str,bool){
    let mut end=text.len().min(limit);
    while !text.is_char_boundary(end){end-=1;}
    (&text[..end],end<text.len())
}
