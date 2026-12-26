use crate::store::{Result, Store};
use rmcp::{RoleServer, service::RequestContext};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    sync::Notify,
    task::JoinSet,
};

pub(crate) const NESTED: &[&str] = &[
    "managed_exec_command",
    "managed_get_operation",
    "managed_list_operations",
    "managed_write_stdin",
    "managed_read_file",
    "managed_search_files",
    "managed_lsp",
    "managed_dap",
    "managed_list_dir",
    "managed_view_image",
    "managed_apply_patch",
    "managed_list_mcp_servers",
    "managed_list_mcp_tools",
    "managed_list_mcp_resources",
    "managed_list_mcp_resource_templates",
    "managed_read_mcp_resource",
    "managed_call_mcp_tool",
    "managed_tool_search",
    "managed_set_chat_title",
];
const MAX_FRAME: usize = 64 * 1024 * 1024;
pub(crate) const MAX_SOURCE:usize=4*1024*1024; // HTTP request budget
const MAX_ITEMS:usize=32*1024;
const MAX_PENDING:usize=64;
const MAX_CALLS:usize=4096;
const MAX_MEMORY:usize=4*1024*1024;
const HEAP_MIB:usize=512;
type Scope = (i64, i64, String);
type Context = RequestContext<RoleServer>;
struct Link {
    cell: Arc<Cell>,
    scope: Scope,
    invocation: u64,
}
pub(crate) fn invocation_trace() -> Option<crate::local_tool::ToolTrace> {
    PARENT.try_with(|link|crate::local_tool::ToolTrace {
        parent_message_id:link.cell.message_id,invocation:link.invocation
    }).ok()
}
tokio::task_local! {static PARENT:Link;}
pub(crate) fn check_parent(scope: impl FnOnce() -> Result<Scope>) -> Result<()> {
    PARENT
        .try_with(|link| {
            if link.cell.stop.load(Ordering::Acquire) || link.scope != scope()? {
                return Err("STEERING_REQUIRED: stale Code Mode invocation".into());
            }
            Ok(())
        })
        .unwrap_or(Ok(()))
}
pub(crate) fn record_operation(mid: i64) {
    let _ = PARENT.try_with(|link| {
        let mut state = link.cell.state.lock().unwrap();
        if !state.operations.contains(&mid) {
            state.operations.push(mid);
        }
    });
}
#[derive(Default)]
pub(crate) struct Cells {
    entries: Mutex<HashMap<String, Arc<Cell>>>,
    memory: Mutex<HashMap<String, (Instant, HashMap<String, Value>)>>,
    #[cfg(test)] fixture_expiry_ms:std::sync::atomic::AtomicU64,
}
impl Cells {
    #[cfg(test)]
    pub(crate) fn fixture_expiry(&self,ms:u64){self.fixture_expiry_ms.store(ms,Ordering::Release);}
    #[cfg(test)]
    pub(crate) fn fixture_evict_settled(&self,id:&str){
        let mut entries=self.entries.lock().unwrap();
        assert!(entries.get(id).unwrap().state.lock().unwrap().end.is_some());
        entries.remove(id);
    }
    fn lifetime(&self,owner_seconds:u64)->Option<Duration>{
        #[cfg(test)] {let ms=self.fixture_expiry_ms.load(Ordering::Acquire);if ms>0{return Some(Duration::from_millis(ms));}}
        (owner_seconds!=0).then(||Duration::from_secs(owner_seconds))
    }
    #[cfg(feature="desktop")]
    pub(crate) fn started(&self, id: &str, message: i64) -> Option<Instant> {
        self.entries.lock().unwrap().get(id)
            .filter(|cell|cell.message_id==message).map(|cell|cell.started)
    }
    /// Called only after the durable operation receipt was authorized.
    pub(crate) fn cancel(&self,cell_id:&str,message_id:i64) {
        let cell=self.entries.lock().unwrap().get(cell_id).filter(|c|c.message_id==message_id).cloned();
        if let Some(cell)=cell{cell.stop.store(true,Ordering::Release);cell.cancel.notify_one();}
    }
}
struct Cell {
    assignment: String,
    message_id: i64,
    started: Instant,
    key: Option<String>,
    hash: [u8; 32],
    patch_link: Option<crate::patchable::Link>,
    state: Mutex<State>,
    stop: AtomicBool,
    changed: Notify,
    cancel: Notify,
}
#[derive(Default)]
struct State {
    replay_terminal:bool,
    replay_uncertain:bool,
    lines: Vec<String>,
    bytes: usize,
    omitted_bytes:usize,
    omitted_items:usize,
    cursor: usize,
    yielded: bool,
    end: Option<(Instant, &'static str, Option<String>)>,
    operations: Vec<i64>,
    preview: String,
    last_progress: Option<Instant>,
    published_bytes: usize,
}
impl Cell {
    fn emit(&self, v: &Value) -> Result<()> {
        let text = v
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| v.to_string());
        let mut state = self.state.lock().unwrap();
        if state.bytes + text.len() + 1 > 1024 * 1024 || state.lines.len() >= MAX_ITEMS {
            state.omitted_bytes=state.omitted_bytes.saturating_add(text.len());state.omitted_items=state.omitted_items.saturating_add(1);return Ok(());
        }
        const PREVIEW:usize=16*1024;
        if state.preview.len()<PREVIEW {
            let room=PREVIEW-1-state.preview.len();
            let mut end=room.min(text.len());
            while !text.is_char_boundary(end) {end-=1;}
            state.preview.push_str(&text[..end]);
            state.preview.push('\n');
        }
        state.bytes += text.len() + 1;
        state.lines.push(text);
        drop(state);
        self.changed.notify_waiters();
        Ok(())
    }
    fn preview(&self,force:bool)->Option<String>{
        let mut state=self.state.lock().unwrap();
        if !force && (state.bytes==state.published_bytes || state.last_progress.is_some_and(|t|t.elapsed()<Duration::from_millis(100))) {
            return None;
        }
        state.last_progress=Some(Instant::now());
        state.published_bytes=state.bytes;
        let mut text=state.preview.clone();
        if text.len()<state.bytes {text.push_str("\n[preview truncated]");}
        if state.omitted_items>0{text.push_str(&format!("\n[output omitted: {} items, {} UTF-8 bytes]",state.omitted_items,state.omitted_bytes));}
        Some(text)
    }
    fn finish(&self, status: &'static str, reason: Option<String>) {
        self.state.lock().unwrap().end = Some((Instant::now(), status, reason));
        self.changed.notify_waiters();
    }
    fn page(
        &self,
        id: &str,
        cursor: Option<usize>,
        budget: usize,
        force: bool,
        stream: bool,
    ) -> Result<Option<Value>> {
        let mut s = self.state.lock().unwrap();
        let start = cursor.unwrap_or(s.cursor);
        if start > s.lines.len() {
            return Err("Invalid output cursor".into());
        }
        if s.end.is_none() && !force && !s.yielded && !(stream && start<s.lines.len()) {
            return Ok(None);
        }
        let voluntarily_yielded=s.yielded;
        s.yielded = false;
        let mut size = 0;
        let mut end = start;
        for line in &s.lines[start..] {
            if end > start && size + line.len() > budget {
                break;
            }
            size += line.len();
            end += 1;
        }
        let elapsed=s.end.as_ref().map_or_else(||self.started.elapsed(),|e|e.0.saturating_duration_since(self.started));
        let mut result = json!({"cell_id":id,"status":s.end.as_ref().map_or("running",|e|e.1),"operation_id":self.message_id,"cursor":start,"next_cursor":end,
            "has_more":end<s.lines.len(),"output":s.lines[start..end],"operation_ids":s.operations,"omitted_output_items":s.omitted_items,"omitted_output_bytes":s.omitted_bytes,
            "cell_elapsed_seconds":elapsed.as_secs_f64(),
            "wait_reason":if s.end.is_some(){"finished"}else if voluntarily_yielded{"yield"}else if end>start{"output"}else{"deadline"}});
        if let Some(link)=&self.patch_link{result["patched_from_operation_id"]=json!(link.source);}
        if let Some((_, _, Some(e))) = &s.end {
            result["error"] = json!(e)
        }
        s.cursor = s.cursor.max(end);
        Ok(Some(result))
    }
}
#[derive(Clone)]
struct Worker {
    store: Store,
    run: String,
    token: String,
    assignment: String,
    scope: Scope,
}
impl Worker {
    fn check(&self) -> Result<()> {
        if self
            .store
            .code_scope(&self.run, &self.token, &self.assignment)?
            != self.scope
        {
            return Err("STEERING_REQUIRED: assignment revision or cwd changed".into());
        }
        Ok(())
    }
    async fn nested(
        &self,
        ctx: &Context,
        cell: &Arc<Cell>,
        name: &str,
        mut args: Value,
        seq: u64,
        id: &str,
    ) -> Result<Value> {
        self.check()?;
        if cell.stop.load(Ordering::Acquire) {
            return Err("Cell stopped".into());
        }
        if !NESTED.contains(&name) {
            return Err("Unknown nested tool".into());
        }
        let obj = args
            .as_object_mut()
            .ok_or("Tool arguments must be an object")?;
        for (k, v) in [
            ("run_id", &self.run),
            ("runtime_token", &self.token),
            ("assignment_id", &self.assignment),
        ] {
            if obj.contains_key(k) {
                return Err("Never supply credentials in JavaScript".into());
            }
            obj.insert(k.to_owned(), json!(v));
        }
        if obj.contains_key("patch_from") && !obj.get("request_id").and_then(Value::as_str).is_some_and(|id|!id.trim().is_empty()){
            return Err("Nested patch_from requires an explicit fresh request_id".into());
        }
        if matches!(name,"managed_write_stdin"|"managed_dap") {cell.state.lock().unwrap().replay_uncertain=true;}
        if !matches!(name,"managed_write_stdin"|"managed_get_operation"|"managed_list_operations") {
            obj.entry("request_id")
                .or_insert_with(|| json!(format!("cell-{id}-{seq}")));
        }
        let link = Link {
            cell: cell.clone(),
            scope: self.scope.clone(),
            invocation: seq,
        };
        let result = PARENT.scope(link, crate::mcp::nested_call(&self.store, name, &args, ctx)).await;
        let mut result=match result{Ok(v)=>v,Err(e)=>{cell.state.lock().unwrap().replay_uncertain=true;return Err(e);}};
        self.check()?;
        if let Some(data) = result.as_object_mut().and_then(|o| o.remove("_image_data")) {
            result["image_base64"] = data;
        }
        Ok(result)
    }
}
fn number(v: &Value, key: &str, default: usize, max: usize) -> Result<usize> {
    v.get(key).map_or(Ok(default), |x| {
        x.as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| *n <= max)
            .ok_or_else(|| format!("Invalid {key}"))
    })
}
pub(crate) async fn dispatch(s: &Store, name: &str, v: &Value, ctx: &Context) -> Result<Value> {
    let started=tokio::time::Instant::now();
    let field = |key: &str| {
        v[key]
            .as_str()
            .filter(|x| !x.is_empty())
            .ok_or_else(|| format!("Missing {key}"))
    };
    let (run, token, a) = (
        field("run_id")?,
        field("runtime_token")?,
        field("assignment_id")?,
    );
    let steering = || s.coding_steering(run, token, a);
    let pending = steering()?;
    let wait = name == "managed_wait";
    let ms = number(v, "yield_time_ms", 10000, 60000)?;
    let budget = number(
        v,
        if wait {
            "max_tokens"
        } else {
            "max_output_tokens"
        },
        10000,
        262144,
    )?
    .clamp(1, 262144)
        * 4;
    let cursor = if v.get("cursor").is_some() {
        Some(number(v, "cursor", 0, MAX_ITEMS+1)?)
    } else {
        None
    };
    let terminate = v
        .get("terminate")
        .map_or(Ok(false), |x| x.as_bool().ok_or("Invalid terminate"))?;
    let cells = s.code_cells();
    let (id, cell) = if wait {
        let id = field("cell_id")?;
        let cell = cells
            .entries
            .lock()
            .unwrap()
            .get(id)
            .filter(|c| c.assignment == a)
            .cloned()
            .ok_or("Unknown or expired cell for this assignment")?;
        if terminate {
            s.cancel_managed_operation(run,token,a,cell.message_id)?;
        }
        (id.to_owned(), cell)
    } else {
        if let Some(notice) = pending {
            return Err(json!({"error":"STEERING_REQUIRED","steering":notice}).to_string());
        }
        let scope = s.code_scope(run, token, a)?;
        let rebuilt=crate::patchable::rebuild(s,run,token,a,name,v)?;
        let (input,patch_link)=rebuilt.as_ref().map_or((v,None),|(args,link)|(args,Some(link)));
        let code=input["code"].as_str().ok_or("Missing code")?;
        if code.len() > MAX_SOURCE {
            return Err("JavaScript exceeds 4 MiB request budget".into());
        }
        let key = v
            .get("request_id")
            .map(|_| field("request_id").map(str::to_owned))
            .transpose()?;
        if key.as_ref().is_some_and(|k| k.is_empty()||k.len() > 128) {
            return Err("Invalid request_id".into());
        }
        let hash = crate::approval::hash(code.as_bytes());
        let mut entries = cells.entries.lock().unwrap();
        entries.retain(|_, c| {
            c.state
                .lock()
                .unwrap()
                .end
                .as_ref()
                .is_none_or(|e| e.0.elapsed() < Duration::from_secs(600))
        });
        if let Some((id, c)) = entries
            .iter()
            .find(|(_, c)| key.is_some() && c.key == key && c.assignment == a)
        {
            if c.hash != hash || c.patch_link.as_ref()!=patch_link {
                return Err("Cell request_id collision".into());
            }
            (id.clone(), c.clone())
        } else {
            // Durable fence beyond the live-cell cache: never launch a second
            // cell merely because the previous transient cursor has expired.
            if let Some(key)=key.as_deref() && let Some((mid,call))=s.code_receipt_by_request(run,token,a,key,code,patch_link)? {
                let crate::local_tool::Operation::CodeMode{cell_id,..}=call.operation else{return Err("Recorded cell identity changed".into());};
                let status=match call.status.as_str(){"succeeded"=>"completed","failed"=>"failed","cancelled"=>"terminated","interrupted"=>"interrupted",_=>"unknown"};
                let mut page=json!({"cell_id":cell_id,"operation_id":mid,"status":status,"cursor":0,"next_cursor":0,"has_more":false,
                    "output":[],"retained_preview":call.stdout,"live_cursor_expired":true,"wait_reason":"retained_receipt","next_action":"inspect_retained_receipt_do_not_reexecute"});
                if !call.stderr.is_empty(){page["error"]=json!(call.stderr);}
                if let Some(link)=patch_link{page["patched_from_operation_id"]=json!(link.source);}
                return Ok(page);
            }
            if entries.len() >= 256
                || entries
                    .values()
                    .filter(|c| c.assignment == a && c.state.lock().unwrap().end.is_none())
                    .count()
                    >= 4
            {
                return Err("Code Mode capacity reached".into());
            }
            let id = uuid::Uuid::new_v4().to_string();
            let message_id=s.begin_code_observation_patched(run,token,a,&id,code,&scope,key.as_deref(),patch_link)?;
            let cell = Arc::new(Cell {
                assignment: a.into(),
                message_id,
                started: Instant::now(),
                key,
                hash,
                patch_link:patch_link.cloned(),
                state: Mutex::default(),
                stop: false.into(),
                changed: Notify::new(),
                cancel: Notify::new(),
            });
            entries.insert(id.clone(), cell.clone());
            let worker = Worker {
                store: s.clone(),
                run: run.into(),
                token: token.into(),
                assignment: a.into(),
                scope,
            };
            let mut context = ctx.clone();
            context.ct = Default::default();
            tokio::spawn(supervise(
                worker,
                cell.clone(),
                context,
                code.into(),
                id.clone(),
            ));
            (id, cell)
        }
    };
    let deadline = tokio::time::Instant::now() + Duration::from_millis(ms as u64);
    let notifier=s.notifier();
    loop {
        let wake=notifier.notified();
        tokio::pin!(wake);wake.as_mut().enable();
        let ready = cell.changed.notified();
        tokio::pin!(ready);
        ready.as_mut().enable();
        let notice = steering()?;
        if let Some(mut page) = cell.page(
            &id,
            cursor,
            budget,
            notice.is_some() || tokio::time::Instant::now() >= deadline,
            wait,
        )? {
            if notice.is_some(){page["wait_reason"]=json!("steering");}
            else if ms==0&&page["wait_reason"]=="deadline"{page["wait_reason"]=json!("snapshot");}
            page["steering"] = notice.unwrap_or(Value::Null);
            page["poll_wall_time_seconds"]=json!(started.elapsed().as_secs_f64());
            return Ok(page);
        }
        tokio::select! {
            _=ctx.ct.cancelled()=>return Err(format!("Wait cancelled. Check cell {id} before retrying.")),
            _=tokio::time::sleep_until(deadline)=>{},
            _=&mut ready=>{},
            _=&mut wake=>{}
        }
    }
}
async fn supervise(worker: Worker, cell: Arc<Cell>, ctx: Context, code: String, id: String) {
    let notifier=worker.store.notifier();
    let run=drive(&worker,&cell,&ctx,code,&id);
    tokio::pin!(run);
    let limit=worker.store.managed_shell_timeout_for_route(&worker.run,&worker.token,&worker.assignment).unwrap_or(1);
    let expires=worker.store.code_cells().lifetime(limit);
    let expiry=async move{if let Some(duration)=expires{tokio::time::sleep(duration).await}else{std::future::pending::<()>().await}};
    tokio::pin!(expiry);
    let mut progress=tokio::time::interval(Duration::from_millis(100));
    progress.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let (status,error)=loop {
        let changed=notifier.notified();
        tokio::pin!(changed);changed.as_mut().enable();
        if let Err(e)=worker.check(){break ("interrupted",Some(e));}
        tokio::select! {
            biased;
            _=cell.cancel.notified()=>break ("terminated",None),
            _=&mut expiry=>break ("failed",Some("Cell exceeded the owner command-timeout budget".into())),
            result=&mut run=>break match (worker.check(),result) {
                (Err(e),_)=>("interrupted",Some(e)),
                (_,Err(e))=>("failed",Some(e)),
                (_,Ok(()))=>("completed",None),
            },
            _=&mut changed=>{},
            _=progress.tick()=>{
                if let Some(preview)=cell.preview(false){
                    if worker.store.publish_code_observation(cell.message_id,&id,preview,cell.started.elapsed().as_millis() as u64,None).is_err(){
                        break ("failed",Some("Could not save Code Mode output".into()));
                    }
                }
            }
        }
    };
    cell.stop.store(true,Ordering::Release);
    ctx.ct.cancel();
    let preview=cell.preview(true).unwrap_or_default();
    let elapsed=cell.started.elapsed().as_millis() as u64;
    let eligible={let state=cell.state.lock().unwrap();
        (state.replay_terminal&&!state.replay_uncertain&&matches!(status,"completed"|"failed")).then(||state.operations.clone())};
    let (status,error)=match worker.store.publish_code_observation_with_eligibility(
        cell.message_id,&id,preview,elapsed,Some((status,error.clone())),eligible.as_deref(),
    ){
        Ok(())=>(status,error),
        Err(_)=>("failed",Some("Could not save Code Mode outcome. Already dispatched operations may still settle.".into())),
    };
    cell.finish(status,error);
}

fn node() -> Result<std::path::PathBuf> {
    let mut candidates = Vec::new();
    #[cfg(windows)]
    for key in ["ProgramW6432", "ProgramFiles"] {
        if let Some(dir) = std::env::var_os(key) {
            candidates.push(std::path::PathBuf::from(dir).join("nodejs/node.exe"))
        }
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths).filter(|p| p.is_absolute()) {
            candidates.push(dir.join(if cfg!(windows) { "node.exe" } else { "node" }));
        }
    }
    select_node(candidates)
        .ok_or_else(|| "Code Mode unavailable: Node.js 22.15+ not found in configured local installation paths. Standalone managed tools remain available.".into())
}
fn select_node(candidates:Vec<std::path::PathBuf>)->Option<std::path::PathBuf>{
    candidates.into_iter().find(|p|p.is_file())
}

/// Read-only discovery for project context; does not execute a PATH entry.
/// A candidate's version/permission support is verified at actual launch.
pub(crate) fn runtime_availability()->Value {
    let found=node().is_ok();
    json!({"available":if found{Value::Null}else{json!(false)},
        "state":if found{"candidate_found_version_unverified"}else{"node_not_found"},
        "minimum_node":"22.15.0","bundled":false,
        "limits":{"cell_timeout_ms":null,"cell_timeout":"owner_global_command_timeout","nested_concurrent":MAX_PENDING,"nested_total":MAX_CALLS,
            "assignment_memory_bytes":MAX_MEMORY,"code_bytes":MAX_SOURCE,"frame_bytes":MAX_FRAME,"heap_mib":HEAP_MIB,"output_items":MAX_ITEMS},
        "supported_nested_tools":NESTED,
        "standalone_tools_depend_on_profile":true})
}

pub(crate) fn runtime_availability_for_timeout(seconds:u64)->Value{
    let mut value=runtime_availability();value["limits"]["cell_timeout_ms"]=json!((seconds!=0).then(||seconds.saturating_mul(1000)));value
}

fn supported_node_version(version:&str)->bool{
    let mut parts=version.split('.');
    let Some(major)=parts.next().and_then(|v|v.parse::<u32>().ok())else{return false;};
    let Some(minor)=parts.next().and_then(|v|v.parse::<u32>().ok())else{return false;};
    let Some(_patch)=parts.next().and_then(|v|v.parse::<u32>().ok())else{return false;};
    parts.next().is_none()&&(major>22||major==22&&minor>=15)
}
#[cfg(test)]
#[test]
fn code_mode_runtime_missing_and_version_contract(){
    assert!(select_node(Vec::new()).is_none());
    for version in ["22.15.0","22.16.0","24.0.0"]{assert!(supported_node_version(version));}
    for version in ["22.14.9","20.19.0","22.15","22.15.0-beta","foo"]{assert!(!supported_node_version(version));}
}

async fn drive(w: &Worker, cell: &Arc<Cell>, ctx: &Context, code: String, id: &str) -> Result<()> {
    let exe = node()?;
    let mut cmd = tokio::process::Command::new(&exe);
    cmd.current_dir(exe.parent().ok_or("Invalid Node installation")?)
        .env_clear();
    #[cfg(windows)]
    {
        cmd.creation_flags(0x08000000);
        for var in ["SystemRoot", "WINDIR", "TEMP", "TMP"] {
            if let Some(value) = std::env::var_os(var) {
                cmd.env(var, value);
            }
        }
    }
    let mut child = cmd
        .args([
            "--experimental-permission",
            "--no-warnings",
            "--no-addons",
            &format!("--max-old-space-size={HEAP_MIB}"),
            "-e",
            include_str!("code_mode_host.js"),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("Node startup: {e}"))?;
    let mut sink = child.stdin.take().ok_or("Node stdin")?;
    let mut source = BufReader::new(child.stdout.take().ok_or("Node stdout")?);
    // Validate the actual process before giving it the cell or its memory.
    // Node versions unable to start with the existing security flags fail
    // closed; do not retry without permission enforcement.
    let mut hello=Vec::new();
    let size=tokio::time::timeout(Duration::from_secs(5),(&mut source).take(1024).read_until(b'\n',&mut hello))
        .await.map_err(|_|"Code Mode runtime startup timed out; requires Node.js 22.15+ with permission support")?
        .map_err(|e|e.to_string())?;
    if size==0||size>=1024{return Err("Code Mode runtime failed its startup handshake; requires Node.js 22.15+ with permission support. Standalone managed tools remain available.".into());}
    let handshake:Value=serde_json::from_slice(&hello).map_err(|_|"Invalid Code Mode runtime startup handshake")?;
    if handshake["type"]!="runtime_ready"||handshake["permission"]!=true||
        !handshake["node"].as_str().is_some_and(supported_node_version){
        return Err("Code Mode unavailable: Node.js 22.15+ with permission enforcement is required. Standalone managed tools remain available.".into());
    }
    let memory = {
        let mut all = w.store.code_cells().memory.lock().unwrap();
        all.retain(|_, (when, _)| when.elapsed() < Duration::from_secs(3600));
        all.get_mut(&w.assignment)
            .map(|(when, data)| {
                *when = Instant::now();
                data.clone()
            })
            .unwrap_or_default()
    };
    let init = json!({"code":code,"tools":NESTED,"memory":memory});
    send(&mut sink, init).await?;
    let mut jobs = JoinSet::<(u64, Result<Value>)>::new();
    let mut seen = HashSet::new();
    let mut frame = Vec::new();
    loop {
        let mut reader = (&mut source).take((MAX_FRAME - frame.len()) as u64);
        tokio::select! {
            joined=jobs.join_next(),if !jobs.is_empty()=>{
                let (serial,result)=joined.ok_or("Missing nested result")?.map_err(|e|e.to_string())?;
                w.check()?;
                let packet=match result{
                    Ok(value)=>json!({"id":serial,"value":value}),
                    Err(e)=>json!({"id":serial,"error":e}),
                };
                send(&mut sink,packet).await?;
            }
            read=reader.read_until(b'\n',&mut frame)=>{
                if read.map_err(|e|e.to_string())?==0{return Err("Code Mode host stopped without a result. Check Node.js compatibility and memory.".into())}
                if frame.len()>=MAX_FRAME{return Err("Oversized JavaScript frame".into())}
                let msg:Value=serde_json::from_slice(&frame).map_err(|_|"Invalid JavaScript frame")?;
                frame.clear();
                match msg["type"].as_str(){
                    Some("output")=>{
                        cell.emit(&msg["value"])?;
                        if let Some(preview)=cell.preview(false){
                            w.store.publish_code_observation(cell.message_id,id,preview,cell.started.elapsed().as_millis() as u64,None)?;
                        }
                    }
                    Some("store")=>{
                        let key=msg["key"].as_str().filter(|k|k.len()<=128).ok_or("Invalid memory key")?;
                        let mut all=w.store.code_cells().memory.lock().unwrap();
                        if all.len()>=128&&!all.contains_key(&w.assignment){return Err("Code Mode memory capacity exceeded".into())}
                        let (when,data)=all.entry(w.assignment.clone()).or_insert_with(||(Instant::now(),HashMap::new()));
                        *when=Instant::now();
                        let mut next=data.clone();
                        next.insert(key.into(),msg["value"].clone());
                        if serde_json::to_vec(&next).map_err(|e|e.to_string())?.len()>MAX_MEMORY{return Err("Assignment memory exceeds 4 MiB".into())}
                        *data=next;
                    }
                    Some("call")=>{
                        let serial=msg["id"].as_u64().ok_or("Invalid nested id")?;
                        if !seen.insert(serial)||seen.len()>MAX_CALLS||jobs.len()>=MAX_PENDING{return Err("Use at most 64 concurrent and 4096 total nested calls".into())}
                        let name=msg["name"].as_str().ok_or("Invalid tool name")?.to_owned();
                        let args=msg["args"].clone();
                        if serde_json::to_vec(&args).map_err(|e|e.to_string())?.len()>MAX_SOURCE{return Err("Nested arguments exceed 4 MiB request budget".into());}
                        if name=="$yield"{
                            cell.state.lock().unwrap().yielded=true;
                            cell.changed.notify_waiters();
                            send(&mut sink,json!({"id":serial,"value":null})).await?;
                            continue
                        }
                        let (worker,c,context,parent)=(w.clone(),cell.clone(),ctx.clone(),id.to_owned());
                        jobs.spawn(async move{
                            let result=if name=="$sleep"{
                                tokio::time::sleep(Duration::from_millis(args["ms"].as_u64().unwrap_or(0).min(86_400_000))).await;
                                Ok(Value::Null)
                            }else{worker.nested(&context,&c,&name,args,serial,&parent).await};
                            (serial,result)
                        });
                    }
                    Some("done")=>{
                        if !jobs.is_empty(){return Err("Await all tool promises. Already dispatched operations may continue.".into())}
                        cell.state.lock().unwrap().replay_terminal=true;
                        return Ok(())
                    }
                    Some("error")=>{
                        if jobs.is_empty(){cell.state.lock().unwrap().replay_terminal=true;}
                        return Err(msg["message"].as_str().unwrap_or("JavaScript error").into());
                    },
                    _=>return Err("Invalid cell event".into())
                }
            }
        }
    }
}
async fn send(sink: &mut tokio::process::ChildStdin, value: Value) -> Result<()> {
    let mut bytes = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_FRAME {
        return Err("Result too large for JavaScript, narrow the request".into());
    }
    bytes.push(b'\n');
    sink.write_all(&bytes).await.map_err(|e| e.to_string())
}
