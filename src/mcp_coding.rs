use super::*;
use crate::store::{ManagedProcessView, Result as StoreResult};
use crate::{
    coding::Tool as Coding,
    local_tool::{Call, Operation},
};
use tokio::time::{Instant, sleep_until};
pub(super) const DEFAULT_SHELL_OUTPUT_TOKENS: u64 = 10_000;
pub(super) const MAX_SHELL_OUTPUT_BYTES: u64 = crate::mcp::MAX_OPERATION_OUTPUT_PAGE as u64;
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
    async fn wait(&self, mid: i64, ms: u64, cursor:Option<[u64;2]>, limit:usize, until_exit:bool,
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
                self.run,self.token,self.assignment,mid,cursor,limit)?;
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

fn number(v: &Value, key: &str, default: u64, min: u64, max: u64) -> StoreResult<u64> {
    match v.get(key) {
        None => Ok(default),
        Some(x) => x
            .as_u64()
            .filter(|n| (min..=max).contains(n))
            .ok_or_else(|| format!("Invalid {key} ({min}..={max})")),
    }
}
// Validate the public wire shape before serde so models see a useful
// correction, not a generic decode failure or an echo of arbitrary input.
fn lsp_queries(v:&Value)->StoreResult<Vec<crate::coding::lsp::Query>>{
    let rows=v.as_array().filter(|a|(1..=8).contains(&a.len()))
        .ok_or("managed_lsp.queries must be an array of 1–8 query objects")?;
    for (i,row) in rows.iter().enumerate(){
        let fail=|detail:&str|format!("managed_lsp.queries[{i}]: {detail}");
        let obj=row.as_object().ok_or_else(||fail("expected query object"))?;
        if obj.contains_key("column"){
            return Err(fail("unexpected field 'column'; use 'column_utf16' (zero-based UTF-16 code units, not UTF-8 bytes)"));
        }
        let kind=obj.get("kind").and_then(Value::as_str).ok_or_else(||fail("missing or invalid 'kind'"))?;
        let (required,allowed):(&[&str],&[&str])=match kind{
            "definition"|"implementation"|"hover"|"incoming_calls"|"outgoing_calls"=>
                (&["path","line","column_utf16"],&["kind","path","line","column_utf16"]),
            "references"=>(&["path","line","column_utf16"],&["kind","path","line","column_utf16","path_prefix","limit","cursor"]),
            "workspace_symbols"=>(&["query"],&["kind","query"]),
            "diagnostics"=>(&["path"],&["kind","path"]),
            _=>return Err(fail("unsupported 'kind'; choose definition, references, implementation, hover, incoming_calls, outgoing_calls, workspace_symbols or diagnostics")),
        };
        for key in required{
            let Some(value)=obj.get(*key) else{
                return Err(fail(&format!("missing required field '{key}'{}",if matches!(*key,"line"|"column_utf16"){" (zero-based UTF-16 position)"}else{""})));
            };
            let valid=match *key{
                "line"|"column_utf16"=>value.as_u64().is_some_and(|n|n<=u32::MAX as u64),
                "query"=>value.as_str().is_some_and(|s|!s.trim().is_empty()&&s.len()<=128),
                "path"=>value.as_str().is_some_and(|s|!s.trim().is_empty()),
                _=>false,
            };
            if !valid{return Err(fail(&format!("invalid '{key}'{}",if matches!(*key,"line"|"column_utf16"){"; expected nonnegative integer (zero-based UTF-16 position)"}else{"; expected nonempty string"})))}
        }
        for key in ["path","line","column_utf16","query","path_prefix","limit","cursor"]{
            if obj.contains_key(key)&&!allowed.contains(&key){
                return Err(fail(&format!("unexpected field '{key}' for this query kind; use only {}",allowed.join(", "))));
            }
        }
        if kind=="references"{
            if obj.get("path_prefix").is_some_and(|v|!v.as_str().is_some_and(|s|!s.is_empty()&&s.len()<=512)){return Err(fail("invalid 'path_prefix'; use a project-relative file/directory prefix"))}
            if obj.get("limit").is_some_and(|v|!v.as_u64().is_some_and(|n|(1..=64).contains(&n))){return Err(fail("invalid 'limit'; expected integer 1..64"))}
            if obj.get("cursor").is_some_and(|v|!v.as_str().is_some_and(|s|!s.is_empty()&&s.len()<=256)){return Err(fail("invalid 'cursor'; use next_cursor from a previous references page"))}
        }
        if obj.keys().any(|key|!allowed.contains(&key.as_str())){
            return Err(fail(&format!("unexpected field; allowed fields: {}",allowed.join(", "))));
        }
    }
    serde_json::from_value(v.clone()).map_err(|_|"Invalid LSP query types; inspect the managed_lsp schema".into())
}

fn operation(name: &str, v: &Value, default_shell_timeout_seconds:u64) -> StoreResult<Coding> {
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
        "managed_dap" => {
            let action:crate::coding::dap::Action=serde_json::from_value(v["action"].clone()).map_err(|e|format!("Invalid managed_dap action: {e}; inspect the action schema"))?;
            crate::coding::dap::validate(&action)?;
            Coding::Dap{project:opt("project")?,action,timeout_seconds:number(v,"timeout_ms",30000,1000,120000)?.div_ceil(1000),wait_ms:number(v,"wait_ms",5000,0,30000)?,max_session_seconds:default_shell_timeout_seconds}
        },
        "managed_lsp" => {
            let server:crate::coding::lsp::Server=serde_json::from_value(v["server"].clone()).map_err(|_|"Invalid LSP server")?;
            let queries=lsp_queries(&v["queries"])?;
            crate::coding::lsp::validate(server,&queries)?;
            Coding::Lsp{server,project:opt("project")?,queries,timeout_seconds:number(v,"timeout_ms",60000,1000,120000)?.div_ceil(1000)}
        },
        "managed_search_files" => Coding::Search {
            path: opt("path")?.unwrap_or_else(|| ".".into()),
            query: text("query")?,
            scope: opt("scope")?.unwrap_or_else(|| "path".into()),
            limit: number(v,"limit",30,1,100)? as usize,
            options:crate::coding::SearchOptions{
                pattern_mode:opt("pattern_mode")?.unwrap_or_else(||"literal".into()),
                mode:opt("mode")?.unwrap_or_else(||"matches".into()),
                case_sensitive:flag("case_sensitive")?,
                include:v.get("include").map(|x|serde_json::from_value(x.clone()).map_err(|_|"Invalid include glob array".to_owned())).transpose()?.unwrap_or_default(),
                exclude:v.get("exclude").map(|x|serde_json::from_value(x.clone()).map_err(|_|"Invalid exclude glob array".to_owned())).transpose()?.unwrap_or_default(),
                before:number(v,"before",0,0,5)? as usize,
                after:number(v,"after",0,0,5)? as usize,
                include_ignored:flag("include_ignored")?,
                cursor:opt("cursor")?,
            },
            assignment_key:crate::approval::b64(&crate::approval::hash(text("assignment_id")?.as_bytes())),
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
            timeout_seconds: if v.get("timeout_ms").is_some(){number(v,"timeout_ms",1,1,u64::MAX)?.div_ceil(1000)}else{default_shell_timeout_seconds},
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
            if latest.is_some(){value["next_action"]=json!("steering");}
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
    if v.get("patch_from").is_some() && pending{return Err("STEERING_REQUIRED: acknowledge the current instruction before a new patched operation".into());}
    let rebuilt=crate::patchable::rebuild(route.store,route.run,route.token,route.assignment,name,v)?;
    let (v,link)=rebuilt.as_ref().map_or((v,None),|(args,link)|(args,Some(link)));
    let writing = name == "managed_write_stdin";
    if name=="managed_get_operation" && v.get("output_find").is_none() && (v.get("output_find_mode").is_some()||v.get("output_find_context").is_some()){return Err("output_find_mode/context require output_find".into());}
    if writing && string(v,"chars")?.is_empty(){return Err("No input supplied; observe with managed_get_operation(operation_id, output_cursor)".into());}
    let polling = writing || name == "managed_get_operation";
    let ms = number(
        v,
        "yield_time_ms",
        if polling { 250 } else { 10000 },
        0,
        60000,
    )?;
    let until_exit=match v.get("wait_until"){
        None=>v.get("output_cursor").is_none()
            && v["tty"]!=true && v["pipe_input"]!=true,
        Some(value) if matches!(name,"managed_exec_command"|"managed_get_operation") && value=="output"=>false,
        Some(value) if matches!(name,"managed_exec_command"|"managed_get_operation") && value=="exit"=>true,
        Some(_)=>return Err("wait_until must be output or exit and applies only to command or operation wait".into()),
    };
    let recorded=if polling{
        let id=if !writing&&v.get("request_id").is_some(){
            if v.get("operation_id").is_some(){return Err("Specify operation_id or request_id, not both".into());}
            route.store.managed_operation_by_request(route.run,route.token,route.assignment,string(v,"request_id")?)?
        }else{number(v,if writing{"session_id"}else{"operation_id"},0,1,i64::MAX as u64)? as i64};
        Some((id,route.get(id)?))
    }else{None};
    let shell_request=name=="managed_exec_command" || recorded.as_ref().is_some_and(|(_,call)|
        matches!(call.operation,Operation::Coding{tool:Coding::ExecCommand{..}}));
    if writing&&!shell_request{return Err("Not a process session".into());}
    let budget = number(v, "max_output_tokens", if shell_request { DEFAULT_SHELL_OUTPUT_TOKENS } else { 65536 }, 1, 1_000_000)? as usize;
    let cursor = if let Some(value) = v.get("output_cursor") {
        let fields=value.as_object().ok_or("Invalid output_cursor")?;
        if fields.len()!=2||!fields.contains_key("stdout")||!fields.contains_key("stderr"){
            return Err("output_cursor requires exactly stdout and stderr offsets".into());
        }
        let offset=|key|number(value,key,0,0,MAX_OUTPUT_CURSOR);
        Some([offset("stdout")?,offset("stderr")?])
    }else{shell_request.then_some([0,0])};
    if cursor.is_some()&&!shell_request{return Err("Byte cursor applies only to process output".into());}
    if !polling && cursor.is_some_and(|offsets|offsets!=[0,0]) {
        return Err("An initial output_cursor must start at zero. Observe the exact operation_id to continue.".into());
    }
    let max_bytes=(budget*4).min(MAX_SHELL_OUTPUT_BYTES as usize);
    let limit=(number(v,"output_window_bytes",max_bytes as u64,1,MAX_SHELL_OUTPUT_BYTES)? as usize).min(max_bytes);
    let mid = if let Some((id,_))=recorded {
        let chars = if writing{string(v,"chars")?}else{""};
        if !chars.is_empty() {
            if pending {
                return Err("STEERING_REQUIRED: input not sent".into());
            }
            if cursor.is_some(){
                // Refuse an invalid cursor before a non-idempotent input write.
                // The exact route and effect policy are checked again by coding_input.
                route.store.managed_coding_snapshot(route.run,route.token,route.assignment,id,cursor,0)?;
            }
            let (s, r, t, a, input) = (
                route.store.clone(),
                route.run.to_owned(),
                route.token.to_owned(),
                route.assignment.to_owned(),
                chars.to_owned(),
            );
            struct StopInput(std::sync::Arc<std::sync::atomic::AtomicBool>);
            impl Drop for StopInput{fn drop(&mut self){self.0.store(true,std::sync::atomic::Ordering::Release);}}
            let stop=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));let _guard=StopInput(stop.clone());let worker_stop=stop.clone();
            let write=tokio::task::spawn_blocking(move || s.coding_input(&r,&t,&a,id,&input,&worker_stop));
            // A timeout can leave the one in-flight OS write uncertain, but must
            // never continue dispatching subsequent chunks after the caller stops.
            let waited=tokio::time::timeout(Duration::from_secs(30),write).await;
            if waited.is_err(){stop.store(true,std::sync::atomic::Ordering::Release);}
            waited.map_err(|_|"Terminal input outcome is unknown; inspect the same operation and do not replay the input")?.map_err(|e|e.to_string())??;
        }
        id
    } else {
        let (op,owner_message)=if name=="managed_apply_patch" {
            let task=v["owner_message_id"].as_i64().filter(|n|*n>0).ok_or("A current signed owner_message_id is required")?;
            (Operation::ApplyPatch{patch:string(v,"patch")?.to_owned()},Some(task))
        }else{
            let default_timeout=if matches!(name,"managed_exec_command"|"managed_dap"){
                route.store.managed_shell_timeout_for_route(route.run,route.token,route.assignment)?
            }else{crate::terminal::DEFAULT_SHELL_TIMEOUT_SECONDS};
            let tool=operation(name,v,default_timeout)?;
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
            .request_pool_project_operation_patched(
                route.run,
                route.token,
                route.assignment,
                &key,
                op,
                owner_message,
                link,
            )?
            .0
    };
    crate::code_mode::record_operation(mid);
    let Snapshot{call,shell,notice,reason}=route.wait(mid,if pending{0}else{ms},cursor,limit,until_exit,ctx).await?;
    let in_flight=call.in_flight();
    let process=call.operation.captures_process_output();
    let pty=matches!(call.operation,Operation::Coding{tool:Coding::ExecCommand{terminal_size:Some(_),..}});
    let raw_output=call.output.as_ref().is_some_and(|o|o.stdout.observed_bytes>0||o.stderr.observed_bytes>0);
    let error=call.failure_code().map(|code|json!({
        "code":code,
        "message":if (shell_request&&raw_output) || call.stderr.is_empty() {
            "See the operation result."
        } else { bounded(&call.stderr, if shell_request { limit.min(4096) } else { 4096 }).0 }
    }));
    let mut result=json!({"operation_id":mid,"status":call.status,"exit_code":call.process_exit_code(),
        "finished":!in_flight,"error":error,"steering":notice,
        "wait_reason":reason,
        "operation_elapsed_seconds":call.elapsed_ms.map(|n|n as f64/1000.0),
            "output_mode":if pty{"terminal_combined"}else if process{"separate_pipes"}else{"result"},
        "diagnostics":if shell_request { compact_diagnostics(&call) } else { json!(call.diagnostics) }});
    #[cfg(windows)] if let Some(code)=call.process_exit_code().filter(|x|*x<0){result["windows_exit_code_u32"]=json!(code as u32);result["windows_exit_code_hex"]=json!(format!("0x{:08X}",code as u32));}
    if let Some(detail)=call.stderr.strip_prefix("LSP_INVALID_POSITIONS: "){if let Ok(v)=serde_json::from_str::<Value>(detail){result["lsp"]=v;result["error"]=json!({"code":"invalid_lsp_positions","message":"Every query has invalid UTF-16 coordinates; no analyzer was started. See lsp.results for exact bounds."});}}
    if let Some(source)=route.store.operation_patch_source(route.run,route.token,route.assignment,mid)?{result["patched_from_operation_id"]=json!(source);}
    if shell_request {
        result["diagnostics_total"]=json!(call.diagnostics.len());
        result["output_budget"]=json!({"max_output_tokens":budget,"max_raw_bytes":limit,
            "token_estimate":"up to four raw bytes per requested token, not a tokenizer",
            "scope":"total"});
    }
    if matches!(call.operation,Operation::Coding{tool:Coding::ListDir{..}})&&call.status=="succeeded" {
        result["directory_listing"]=json!(if call.stdout.is_empty(){"no_visible_entries"}else{"entries"});
    }
    if in_flight && matches!(call.operation,Operation::Coding{tool:Coding::ExecCommand{interactive:true,..}}) {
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
        && matches!(call.operation,Operation::Coding{tool:Coding::Dap{..}})
    {
        result["dap"]=serde_json::from_str::<Value>(&call.stdout).map_err(|_|"Invalid structured DAP result")?;
    } else if !in_flight && call.status=="succeeded"
        && matches!(call.operation,Operation::Coding{tool:Coding::Lsp{..}})
    {
        result["lsp"]=serde_json::from_str::<Value>(&call.stdout).map_err(|_|"Invalid structured LSP result")?;
    } else if !in_flight && call.status=="succeeded"
        && matches!(call.operation,Operation::Coding{tool:Coding::ReadFiles{..}|Coding::Search{..}})
    {
        let payload:Value=serde_json::from_str(&call.stdout).map_err(|_|"Invalid structured workspace result")?;
        if matches!(call.operation,Operation::Coding{tool:Coding::ReadFiles{..}}){
            result["files"]=payload;
        }else{
            result["search"]=payload;
        }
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
    result["poll_wall_time_seconds"]=json!(started.elapsed().as_secs_f64());
    if let Some(shell)=shell {
        shell.append(&mut result);
    }
    if name=="managed_get_operation" && let Some(query)=v.get("output_find"){
        let query=query.as_str().ok_or("Invalid output_find")?;
        let mode=v.get("output_find_mode").map(|x|x.as_str().ok_or("Invalid output_find_mode")).transpose()?.unwrap_or("literal");
        let context=number(v,"output_find_context",0,0,5)? as usize;
        result["output_search"]=route.store.managed_find_recorded_output(
            route.run,route.token,route.assignment,mid,query,mode,context)?;
    }
    if !in_flight && let Some(page)=result["output_delta"]["stderr"].as_object()
        && page.get("offset").and_then(Value::as_u64)==Some(0)
        && page.get("has_more")==Some(&Value::Bool(false))
        && page.get("encoding").and_then(Value::as_str)==Some("utf8")
        && let Some(raw)=page.get("data").and_then(Value::as_str)
        && let Some(preview)=crate::terminal::clixml_text(raw.as_bytes()){
        result["stderr_preview"]=json!(bounded(&preview,4096).0);
    }
    let more=result["has_more_output"]==true;
    let complete=!in_flight&&!more&&result["truncated"]!=true;
    result["output_complete"]=json!(complete);
    result["next_action"]=json!(if !result["steering"].is_null(){"steering"}
        else if more{"read_output"}else if in_flight{"wait"}
        else if result["truncated"]==true{"truncated"}else{"done"});
    Ok(result)
}

fn compact_diagnostics(call:&Call)->Value {
    json!(call.diagnostics.iter().take(6).map(|d|json!({"level":d.level,"code":d.code,
        "file":d.file.as_deref().map(|s|bounded(s,240).0),"line":d.line,"column":d.column,
        "message":bounded(&d.message,240).0})).collect::<Vec<_>>())
}

fn bounded(text:&str,limit:usize)->(&str,bool){
    let mut end=text.len().min(limit);
    while !text.is_char_boundary(end){end-=1;}
    (&text[..end],end<text.len())
}
