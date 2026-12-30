//! Opt-in, single-key, local Codex registration. No agent session is launched here.
#[path="mcp_bridge.rs"]
pub(crate) mod bridge;
#[path="codex_config_file.rs"]
mod config_file;

pub(crate) const ENDPOINT: &str = "http://127.0.0.1:8765/mcp";
pub(crate) const DOCS: &str = "https://learn.chatgpt.com/docs/extend/mcp";
pub(crate) const TOOLS: [&str; 53] = [
    "read_chat_skill",
    "managed_connect",
    "managed_status",
    "managed_read_inbox",
    "managed_report_signature_check",
    "managed_read_history",
    "managed_get_project_context",
    "managed_report_activity",
    "managed_send_message",
    "managed_set_chat_title",
    "managed_disconnect",
    "managed_request_owner_authorization",
    "managed_get_operation",
    "managed_list_operations",
    "managed_list_artifacts",
    "managed_read_artifact",
    "managed_publish_artifact",
    "managed_exec_command",
    "managed_write_stdin",
    "managed_apply_patch",
    "managed_read_file",
    "managed_list_dir",
    "managed_view_image",
    "managed_list_mcp_servers",
    "managed_list_mcp_tools",
    "managed_list_mcp_resources",
    "managed_list_mcp_resource_templates",
    "managed_read_mcp_resource",
    "managed_call_mcp_tool",
    "managed_tool_search",
    "managed_exec",
    "managed_wait",
    "managed_cancel_operation",
    "managed_resize_terminal",
    "managed_get_plan",
    "managed_update_plan",
    "managed_start_work",
    "managed_goal_create",
    "managed_goal_edit",
    "managed_goal_status",
    "managed_goal_current_task",
    "managed_goal_control",
    // The same server can take a private code for one exact Restore/Reset.
    // These are not pairing, shared controller or Leader privileges.
    "managed_session_change_status",
    "managed_session_change_feedback",
    "managed_complete_session_change",
    "managed_host_launch_handoff",
    "managed_host_read",
    "managed_admin_action",
    "managed_find_repository",
    "managed_preview_ui",
    "managed_search_files",
    "managed_lsp",
    "managed_dap",
];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action { Inspect, Verify, Connect, Disconnect }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status { Unknown, NotConnected, UpgradeAvailable, Configured, Conflict, CheckFailed }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Detail { None, Connected, Disconnected, ToolsUnverified, WrongEndpoint, ReadUnconfirmed, WriteRejected }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Report { pub status: Status, pub detail: Detail }
impl Report {
    pub(crate) const fn new(status: Status, detail: Detail) -> Self { Self { status, detail } }
}

#[derive(Clone,Debug,Default,PartialEq,Eq)]
pub(crate) struct ConfiguredTools{
    pub names:Vec<String>,
    pub invalid_or_omitted:usize,
}
#[derive(Clone,Debug)]
pub(crate) struct Inspection{
    pub report:Report,
    pub tools:Option<ConfiguredTools>,
}
impl From<Report> for Inspection{
    fn from(report:Report)->Self{Self{report,tools:None}}
}
pub(crate) fn run(action: Action, endpoint_is_ours: bool) -> Inspection {
    config_file::run(action,endpoint_is_ours)
}
#[cfg(test)]
pub(crate) fn inspect_fixture_toml(toml:&str)->Inspection{
    config_file::inspect_fixture_toml(toml)
}
pub(crate) fn configured_tool_description(name:&str)->Option<&'static str>{
    static CATALOG:std::sync::LazyLock<std::collections::BTreeMap<String,String>>=
        std::sync::LazyLock::new(crate::mcp::published_tool_descriptions);
    // Recognize only actual names in the currently published catalog.
    // The local config list determines which rows are rendered.
    CATALOG.get(name).map(String::as_str)
}


// Existing approved external MCP forwarding only. Configure/Verify never
// call this transport or start the native Codex process.
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value,json,value::RawValue};
use std::{io::{self,BufRead,BufReader,Read,Write},path::{Path,PathBuf},
    process::{Child,ChildStdin,Command,Stdio},sync::mpsc,time::{Duration,Instant}};
#[derive(Clone,Copy,Debug)]
enum Failure{Unavailable,Incompatible,Protocol,Rejected,Timeout,Interrupted}
type Result<T>=std::result::Result<T,Failure>;
#[derive(Deserialize)]
struct Envelope<'a> {
    id: Option<u64>,
    #[serde(borrow)] result: Option<&'a RawValue>,
    #[serde(borrow)] error: Option<&'a RawValue>,
}
struct Rpc {
    child: Child,
    input: ChildStdin,
    output: mpsc::Receiver<Vec<u8>>,
    deadline: Instant,
    sequence: u64,
    #[cfg(test)] diagnostic_notifications:Vec<Value>,
}
impl Drop for Rpc {
    fn drop(&mut self) {
        // Only our short-lived stdio app-server, never the Codex UI/app or a model.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Rpc {
    fn open(exe: &Path, isolated_test_home: Option<&Path>, owner_deadline:Option<Instant>) -> Result<Self> { Self::open_client_bounded(exe,isolated_test_home,false,owner_deadline) }
    fn open_client(exe: &Path, isolated_test_home: Option<&Path>,experimental:bool) -> Result<Self> {Self::open_client_bounded(exe,isolated_test_home,experimental,None)}
    fn open_client_bounded(exe:&Path,isolated_test_home:Option<&Path>,experimental:bool,owner_deadline:Option<Instant>)->Result<Self>{
        if !exe.is_absolute() || !exe.is_file() { return Err(Failure::Unavailable); }
        let mut cmd = Command::new(exe);
        // The installed package's own directory, never a selected project/CWD.
        cmd.current_dir(exe.parent().ok_or(Failure::Unavailable)?)
            .arg("app-server").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        if let Some(home) = isolated_test_home { cmd.env("CODEX_HOME", home); }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW, no PowerShell or command line shell.
        }
        let mut child = cmd.spawn().map_err(|_| Failure::Unavailable)?;
        let (Some(input),Some(out))=(child.stdin.take(),child.stdout.take()) else {
            let _ = child.kill(); let _ = child.wait(); return Err(Failure::Protocol);
        };
        let (send, output)=mpsc::sync_channel(2);
        if std::thread::Builder::new().name("codex-local-stdio".into()).spawn(move || {
            const MAX: u64 = 16 * 1024 * 1024;
            let mut out = BufReader::new(out);
            loop {
                let mut bytes = Vec::new();
                if (&mut out).take(MAX).read_until(b'\n', &mut bytes).unwrap_or(0) == 0 || !bytes.ends_with(b"\n") { break }
                if send.send(bytes).is_err() { break }
            }
        }).is_err() {
            let _ = child.kill(); let _ = child.wait(); return Err(Failure::Protocol);
        }
        let startup=Instant::now()+Duration::from_secs(bridge::startup_timeout_seconds());
        let mut this = Self { child, input, output, deadline:owner_deadline.map_or(startup,|d|d.min(startup)), sequence:0, #[cfg(test)] diagnostic_notifications:vec![] };
        #[derive(Deserialize)] struct Initialized { #[serde(rename="serverInfo")] _server_info: Option<serde::de::IgnoredAny> }
        let _: Initialized = this.call("initialize", json!({
            "clientInfo":{"name":"agent-chat-local-settings","version":env!("CARGO_PKG_VERSION")},
            "capabilities":{"experimentalApi":experimental}
        }))?;
        this.send(json!({"method":"initialized","params":{}}))?;
        Ok(this)
    }
    fn send(&mut self, payload: Value) -> Result<()> {
        (|| -> io::Result<()> {
            serde_json::to_writer(&mut self.input,&payload)?;
            self.input.write_all(b"\n")?;
            self.input.flush()
        })().map_err(|_|Failure::Protocol)
    }
    fn call<T: DeserializeOwned>(&mut self, method: &str, params: Value) -> Result<T> {self.call_guarded(method,params,||Ok(()))}
    fn call_guarded<T: DeserializeOwned>(&mut self, method: &str, params: Value, mut admit:impl FnMut()->crate::store::Result<()>) -> Result<T> {
        admit().map_err(|_|Failure::Interrupted)?;
        if Instant::now()>=self.deadline{return Err(Failure::Timeout);}
        self.sequence += 1;
        let id=self.sequence;
        self.send(json!({"id":id,"method":method,"params":params}))?;
        loop {
            let time_left = self.deadline.checked_duration_since(Instant::now()).ok_or(Failure::Timeout)?;
            admit().map_err(|_|Failure::Interrupted)?;
            let bytes=match self.output.recv_timeout(time_left.min(Duration::from_millis(250))){
                Ok(v)=>v,
                Err(mpsc::RecvTimeoutError::Timeout)=>continue,
                Err(mpsc::RecvTimeoutError::Disconnected)=>return Err(Failure::Protocol),
            };
            if let Ok(request)=serde_json::from_slice::<Value>(&bytes)
                && request.get("method").is_some(){
                #[cfg(test)] if matches!(request["method"].as_str(),Some("thread/settings/updated"|"turn/completed")){ self.diagnostic_notifications.push(request.clone()); }
                if let Some(id)=request.get("id"){
                    self.send(json!({"id":id,"error":{"code":-32601,"message":"Interactive requests are unavailable on this connection"}}))?;
                }
                continue;
            }
            let reply: Envelope = serde_json::from_slice(&bytes).map_err(|_|Failure::Protocol)?;
            if reply.id != Some(id) { continue; }
            if let Some(raw_error) = reply.error {
                #[cfg(test)] if matches!(method,"thread/settings/update"|"thread/resume"){eprintln!("Synthetic {method} error {}",raw_error.get());}
                #[derive(Deserialize)] struct ErrorCode { code: i64 }
                let unsupported=serde_json::from_str::<ErrorCode>(raw_error.get()).is_ok_and(|e| e.code == -32601);
                return Err(if unsupported {Failure::Incompatible} else {Failure::Rejected});
            }
            let raw=reply.result.ok_or(Failure::Protocol)?;
            return serde_json::from_str(raw.get()).map_err(|_|Failure::Incompatible);
        }
    }
}
#[cfg(windows)]
fn installed_cli() -> Option<PathBuf> {
    use windows::{
        Win32::{Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS}, Storage::Packaging::Appx::{
            GetPackagesByPackageFamily,GetPackagePathByFullName,
        }},
        core::{PCWSTR,PWSTR,w},
    };
    use std::os::windows::ffi::OsStringExt;
    // Ask the OS for the registered OpenAI desktop package, not PATH, the
    // current workspace, config values, environment-set commands or a shell.
    let family = w!("OpenAI.Codex_2p2nqsd0c76g0");
    let (mut count,mut len)=(0,0);
    if unsafe { GetPackagesByPackageFamily(family,&mut count,None,&mut len,None) } != ERROR_INSUFFICIENT_BUFFER
        || count == 0 || count > 64 || len == 0 || len > 65536 { return None; }
    let mut names=vec![PWSTR::null();count as usize];
    let mut buffer=vec![0u16;len as usize];
    if unsafe { GetPackagesByPackageFamily(family,&mut count,Some(names.as_mut_ptr()),&mut len,Some(PWSTR(buffer.as_mut_ptr()))) } != ERROR_SUCCESS { return None; }
    names.into_iter().take(count as usize).filter_map(|n| {
        if n.is_null() {return None}
        // AppModel initialized n to a NUL-terminated full name in buffer.
        let s=unsafe {PCWSTR(n.0).to_string()}.ok()?;
        let mut parts=s.split('_');
        if parts.next()!=Some("OpenAI.Codex") {return None;}
        let version=parts.next()?.split('.').map(str::parse::<u32>).collect::<std::result::Result<Vec<_>,_>>().ok()?;
        let arch=parts.next()?;
        let native = matches!((arch,std::env::consts::ARCH),("x64","x86_64")|("x86","x86")|("arm64","aarch64"));
        let mut size=0;
        if unsafe {GetPackagePathByFullName(PCWSTR(n.0),&mut size,None)} != ERROR_INSUFFICIENT_BUFFER
            || size == 0 || size > 32768 {return None;}
        let mut path=vec![0u16;size as usize];
        if unsafe {GetPackagePathByFullName(PCWSTR(n.0),&mut size,Some(PWSTR(path.as_mut_ptr())))} != ERROR_SUCCESS {return None;}
        let last=path.iter().position(|&ch|ch==0)?;
        let exe=PathBuf::from(std::ffi::OsString::from_wide(&path[..last])).join("app").join("resources").join("codex.exe");
        exe.is_file().then_some((native,version,exe))
    }).max_by(|a,b| (a.0,&a.1).cmp(&(b.0,&b.1))).map(|(_,_,p)|p)
}
#[cfg(not(windows))]
fn installed_cli() -> Option<PathBuf> { None }
#[cfg(all(test,windows,feature="desktop"))]
mod approval_reload_experiment {
    use super::*;
    #[tokio::test(flavor="multi_thread",worker_threads=3)]
    #[ignore="explicit installed local Codex app-server with isolated CODEX_HOME, no model turn"]
    async fn local_codex_goal_catalog_upgrade_without_model_turn() {
        let target=crate::project_context::canonical_existing(Path::new("target")).unwrap();
        let root=target.join(format!("codex-goal-catalog-{}",uuid::Uuid::new_v4()));
        let home=root.join("codex");let cwd=root.join("workspace");
        std::fs::create_dir_all(&home).unwrap();std::fs::create_dir_all(&cwd).unwrap();
        let store=crate::store::Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let url=format!("http://{}/mcp",listener.local_addr().unwrap());let server=tokio::spawn(crate::mcp::serve(store.clone(),listener));
        let new=["managed_start_work","managed_goal_create","managed_goal_edit","managed_goal_status","managed_goal_current_task","managed_goal_control"];
        let previous=TOOLS.iter().copied().filter(|n|!new.contains(n)).collect::<Vec<_>>();assert_eq!(previous.len(),47);
        let write=|names:&[&str]|std::fs::write(home.join("config.toml"),format!("[mcp_servers.agent_chat]\nurl={}\nenabled=true\nenabled_tools={}\n",json!(url),json!(names))).unwrap();
        write(&previous);let exe=installed_cli().expect("installed Codex");let mut rpc=Rpc::open_client(&exe,Some(&home),true).expect("isolated app-server");
        let started:Value=rpc.call("thread/start",json!({"ephemeral":true,"cwd":cwd,"approvalPolicy":"on-request","approvalsReviewer":"user"})).unwrap();let thread=started["thread"]["id"].as_str().unwrap();
        let list=|rpc:&mut Rpc|->std::collections::BTreeSet<String>{let v:Value=rpc.call("mcpServerStatus/list",json!({"threadId":thread,"serverName":"agent_chat"})).unwrap();v["data"][0]["tools"].as_object().unwrap().keys().cloned().collect()};
        let before=list(&mut rpc);assert_eq!(before,previous.iter().map(|n|n.to_string()).collect());assert!(new.iter().all(|n|!before.contains(*n)));
        write(&TOOLS);let _:Value=rpc.call("config/mcpServer/reload",json!({})).unwrap();let after=list(&mut rpc);
        assert_eq!(after,TOOLS.iter().map(|n|n.to_string()).collect());assert!(new.iter().all(|n|after.contains(*n)));eprintln!("ISOLATED CODEX HOST CATALOG {} -> {}, same thread, no model turn",before.len(),after.len());
        // Read a non-effect tool through the genuine App Server after reload.
        let result:Value=rpc.call("mcpServer/tool/call",json!({"threadId":thread,"server":"agent_chat","tool":"read_chat_skill","arguments":{"section":"managed_pool"}})).unwrap();assert_ne!(result["isError"],true);
        // Actual native tool entry point on this synthetic isolated pool:
        // no owner message, no model turn, no shell or file authority.
        let call=|rpc:&mut Rpc,tool:&str,arguments:Value|->Value{
            let response:Value=rpc.call("mcpServer/tool/call",json!({"threadId":thread,"server":"agent_chat","tool":tool,"arguments":arguments})).unwrap();
            assert_ne!(response["isError"],true,"{tool} refused in isolated fixture");
            response.get("structuredContent").filter(|v|!v.is_null()).cloned().or_else(||response["content"].as_array()?.iter().find_map(|v|serde_json::from_str(v["text"].as_str()?).ok())).expect("structured fixture receipt")
        };
        let chat=store.create_pool_chat("Native catalog fixture",true).unwrap();
        let connection=call(&mut rpc,"managed_connect",json!({"slot_id":1,"model":"fixture"}));
        let run=connection["run_id"].as_str().expect("fixture run ID");let binding=store.assign_pool_runtime(run,&chat).unwrap();
        let delivered=call(&mut rpc,"managed_read_inbox",json!({"wait_ms":0}));assert_eq!(delivered["assignment_id"],binding.id);
        assert_eq!(delivered["messages"].as_array().unwrap().len(),0);
        let turn=call(&mut rpc,"managed_start_work",json!({}));assert!(turn["logical_turn_id"].is_number());assert_eq!(turn["execution_authority"],false);
        let replay=call(&mut rpc,"managed_start_work",json!({}));assert_eq!(turn["logical_turn_id"],replay["logical_turn_id"]);
        let goal=call(&mut rpc,"managed_goal_create",json!({"goal_parameters":{"objective":"Fixture goal","request_id":"native-catalog-goal"}}));assert_eq!(goal["logical_turn_id"],turn["logical_turn_id"]);assert_eq!(goal["execution_authority"],false);
        eprintln!("ISOLATED NATIVE WORK TURN and GOAL created without owner message or model turn");
        drop(rpc);store.begin_app_shutdown();server.abort();let _=server.await;
    }

    #[tokio::test(flavor="multi_thread",worker_threads=3)]
    #[ignore="explicit installed local Codex app-server with isolated CODEX_HOME, no model turn"]
    async fn local_codex_approval_mode_and_reload() {
        let target=crate::project_context::canonical_existing(Path::new("target")).unwrap();
        let root=target.join(format!("codex-approval-reload-{}",uuid::Uuid::new_v4()));
        let home=root.join("codex");let cwd=root.join("workspace");
        std::fs::create_dir_all(&home).unwrap();std::fs::create_dir_all(&cwd).unwrap();
        let store=crate::store::Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url=format!("http://{}/mcp",listener.local_addr().unwrap());
        let server=tokio::spawn(crate::mcp::serve(store.clone(),listener));
        let write=|mode:&str,names:&[&str]|{
            std::fs::write(home.join("config.toml"),format!("[mcp_servers.agent_chat]\nurl={}\nenabled=true\nenabled_tools={}\ndefault_tools_approval_mode={}\n",json!(url),json!(names),json!(mode))).unwrap();
        };
        write("auto",&["read_chat_skill"]);
        let exe=installed_cli().expect("installed Codex");
        let mut rpc=Rpc::open_client(&exe,Some(&home),true).expect("isolated app-server");
        let config:Value=rpc.call("config/read",json!({"includeLayers":false,"cwd":cwd})).unwrap();
        assert_eq!(config["config"]["mcp_servers"]["agent_chat"]["default_tools_approval_mode"],"auto");
        let started:Value=rpc.call("thread/start",json!({"ephemeral":true,"cwd":cwd,"approvalPolicy":"on-request","approvalsReviewer":"user"})).unwrap();
        let other:Value=rpc.call("thread/start",json!({"ephemeral":true,"cwd":cwd,"approvalPolicy":"on-request","approvalsReviewer":"user"})).unwrap();
        let thread=started["thread"]["id"].as_str().unwrap();
        let second=other["thread"]["id"].as_str().unwrap();
        assert_ne!(thread,second);
        eprintln!("ISOLATED_BASELINE_REVIEWERS {:?} {:?}",started["approvalsReviewer"],other["approvalsReviewer"]);
        let before:Value=rpc.call("mcpServerStatus/list",json!({"threadId":thread,"serverName":"agent_chat"})).unwrap();
        let tools=|v:&Value| v["data"][0]["tools"].as_object().map(|o|o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
        let b=tools(&before);assert!(b.contains(&"read_chat_skill".to_owned()),"{before}");
        eprintln!("ISOLATED_CATALOG_BEFORE {:?}",b);
        write("approve",&["read_chat_skill","managed_status"]);
        let reload:Value=rpc.call("config/mcpServer/reload",json!({})).unwrap();
        eprintln!("ISOLATED_RELOAD_ACK {reload}");
        let config:Value=rpc.call("config/read",json!({"includeLayers":false,"cwd":cwd})).unwrap();
        assert_eq!(config["config"]["mcp_servers"]["agent_chat"]["default_tools_approval_mode"],"approve");
        let after:Value=rpc.call("mcpServerStatus/list",json!({"threadId":thread,"serverName":"agent_chat"})).unwrap();
        eprintln!("ISOLATED_CATALOG_AFTER {:?}",tools(&after));assert!(tools(&after).contains(&"managed_status".to_owned()));
        // A live ephemeral thread has no stored rollout.
        let actual:Value=rpc.call("mcpServer/tool/call",json!({"threadId":thread,"server":"agent_chat","tool":"read_chat_skill","arguments":{"section":"managed_pool"}})).unwrap();
        assert_ne!(actual["isError"],true);
        eprintln!("ISOLATED_THREAD_TOOL_CALL success");
        let settings:std::result::Result<Value,Failure>=rpc.call("thread/settings/update",json!({"threadId":thread,"approvalPolicy":"on-request","approvalsReviewer":"auto_review"}));
        eprintln!("ISOLATED_THREAD_SETTINGS_UPDATE {:?}",settings.as_ref().map(|_|"ok"));
        let a_call:Value=rpc.call("mcpServer/tool/call",json!({"threadId":thread,"server":"agent_chat","tool":"read_chat_skill","arguments":{"section":"managed_pool"}})).unwrap();
        let b_call:Value=rpc.call("mcpServer/tool/call",json!({"threadId":second,"server":"agent_chat","tool":"read_chat_skill","arguments":{"section":"managed_pool"}})).unwrap();
        assert_ne!(a_call["isError"],true);assert_ne!(b_call["isError"],true);
        for event in &rpc.diagnostic_notifications {
            eprintln!("ISOLATED_SETTINGS_EVENT thread={} reviewer={} policy={}",event["params"]["threadId"],event["params"]["threadSettings"]["approvalsReviewer"],event["params"]["threadSettings"]["approvalPolicy"]);
        }
        let a_resume:std::result::Result<Value,Failure>=rpc.call("thread/resume",json!({"threadId":thread,"excludeTurns":true}));
        let b_resume:std::result::Result<Value,Failure>=rpc.call("thread/resume",json!({"threadId":second,"excludeTurns":true}));
        for (label,resume) in [("A",a_resume),("B",b_resume)]{
            eprintln!("ISOLATED_RESUME_{label} {:?}",resume.as_ref().map(|v|json!({"id":v["thread"]["id"],"reviewer":v["approvalsReviewer"],"policy":v["approvalPolicy"]})));
        }
        let after_override:std::result::Result<Value,Failure>=rpc.call("thread/resume",json!({"threadId":thread,"excludeTurns":true,"config":{"mcp_servers.agent_chat.enabled_tools":["read_chat_skill"],"mcp_servers.agent_chat.default_tools_approval_mode":"auto"}}));
        eprintln!("ISOLATED_RESUME_CONFIG_OVERRIDE {:?}",after_override.as_ref().map(|_|"ok"));
        let a_catalog:Value=rpc.call("mcpServerStatus/list",json!({"threadId":thread,"serverName":"agent_chat"})).unwrap();
        let b_catalog:Value=rpc.call("mcpServerStatus/list",json!({"threadId":second,"serverName":"agent_chat"})).unwrap();
        eprintln!("ISOLATED_THREAD_CATALOGS A={:?} B={:?}",tools(&a_catalog),tools(&b_catalog));
        write("auto",&["read_chat_skill"]);
        let _:Value=rpc.call("config/mcpServer/reload",json!({})).unwrap();
        let config:Value=rpc.call("config/read",json!({"includeLayers":false,"cwd":cwd})).unwrap();
        assert_eq!(config["config"]["mcp_servers"]["agent_chat"]["default_tools_approval_mode"],"auto");
        // Per-thread startup overrides are an independent supported candidate;
        // the isolated user's config file remains untouched for both calls.
        let disk_before=std::fs::read(home.join("config.toml")).unwrap();
        let scoped:std::result::Result<Value,Failure>=rpc.call("thread/start",json!({"ephemeral":false,"cwd":cwd,"approvalPolicy":"on-request","approvalsReviewer":"user","config":{"mcp_servers.agent_chat.enabled_tools":["read_chat_skill","managed_status"],"mcp_servers.agent_chat.default_tools_approval_mode":"approve"}}));
        let ordinary:Value=rpc.call("thread/start",json!({"ephemeral":false,"cwd":cwd,"approvalPolicy":"on-request","approvalsReviewer":"user"})).unwrap();
        eprintln!("ISOLATED_START_OVERRIDE {:?}",scoped.as_ref().map(|_|"ok"));
        if let Ok(scoped)=scoped{
            let c=scoped["thread"]["id"].as_str().unwrap();let d=ordinary["thread"]["id"].as_str().unwrap();
            let cc:Value=rpc.call("mcpServerStatus/list",json!({"threadId":c,"serverName":"agent_chat"})).unwrap();
            let dc:Value=rpc.call("mcpServerStatus/list",json!({"threadId":d,"serverName":"agent_chat"})).unwrap();
            eprintln!("ISOLATED_START_CATALOGS override={:?} default={:?}",tools(&cc),tools(&dc));
            let resumed:std::result::Result<Value,Failure>=rpc.call("thread/resume",json!({"threadId":c,"excludeTurns":true,"config":{"mcp_servers.agent_chat.enabled_tools":["read_chat_skill"],"mcp_servers.agent_chat.default_tools_approval_mode":"auto"}}));
            eprintln!("ISOLATED_PERSISTENT_RESUME {:?}",resumed.as_ref().map(|v|json!({"same":v["thread"]["id"]==c,"turns":v["thread"]["turns"].as_array().map_or(0,Vec::len)})));
            let cc:Value=rpc.call("mcpServerStatus/list",json!({"threadId":c,"serverName":"agent_chat"})).unwrap();
            let dc:Value=rpc.call("mcpServerStatus/list",json!({"threadId":d,"serverName":"agent_chat"})).unwrap();
            eprintln!("ISOLATED_AFTER_PERSISTENT_RESUME override={:?} default={:?}",tools(&cc),tools(&dc));
        }
        assert_eq!(std::fs::read(home.join("config.toml")).unwrap(),disk_before);
        drop(rpc);store.begin_app_shutdown();server.abort();let _=server.await;drop(store);
        // Only this synthetic scratch directory; an external process can keep
        // the isolated Windows home open until it closes.
        if let Err(e)=std::fs::remove_dir_all(&root){eprintln!("Synthetic fixture cleanup deferred: {e}");}
    }
    /// Real local App Server turn orchestration with a deterministic loopback
    /// Responses fixture. The app-server never uses a real model provider.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    #[ignore="explicit local Codex app-server persistence with a mocked local Responses provider"]
    async fn local_codex_interturn_persistent_mcp_refresh(){
        use http_body_util::BodyExt;
        use std::sync::{Arc,Mutex};
        let target=crate::project_context::canonical_existing(Path::new("target")).unwrap();
        let root=target.join(format!("codex-interturn-{}",uuid::Uuid::new_v4()));
        let home=root.join("codex");let cwd=root.join("workspace");
        std::fs::create_dir_all(&home).unwrap();std::fs::create_dir_all(&cwd).unwrap();
        let seen=Arc::new(Mutex::new(Vec::<Value>::new()));
        let mock_listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let model_url=format!("http://{}/v1",mock_listener.local_addr().unwrap());
        let captured=seen.clone();
        let mock=tokio::spawn(async move{
            while let Ok((stream,_))=mock_listener.accept().await{
                let captured=captured.clone();
                tokio::spawn(async move{
                    let _=hyper::server::conn::http1::Builder::new().serve_connection(hyper_util::rt::TokioIo::new(stream),hyper::service::service_fn(move |req:hyper::Request<hyper::body::Incoming>|{
                        let captured=captured.clone();
                        async move{
                            let path=req.uri().path().to_owned();
                            let bytes=req.into_body().collect().await.unwrap().to_bytes();
                            let mut response=hyper::Response::builder();
                            let body=if path.ends_with("/responses"){
                                let input:Value=serde_json::from_slice(&bytes).unwrap();
                                let raw=input["input"].to_string();
                                let call_id=if raw.contains("A_FIFTH_APPROVAL"){Some("call_A_fixture")}else if raw.contains("B_FIFTH_APPROVAL"){Some("call_B_fixture")}else{None};
                                let call_id=call_id.filter(|id|!input["input"].as_array().is_some_and(|items|items.iter().any(|i|i["type"]=="function_call_output"&&i["call_id"]==*id)));
                                let n={let mut log=captured.lock().unwrap();log.push(input);log.len()};
                                let rid=format!("resp_fixture_{n}");let mid=format!("msg_fixture_{n}");let txt=format!("FIXTURE_ASSISTANT_{n}");
                                let item=if let Some(call_id)=call_id {json!({"id":mid,"type":"function_call","namespace":"mcp__agent_chat","name":"managed_connect","call_id":call_id,"arguments":"{\"model\":\"fixture-only\",\"wait_ms\":0}","status":"completed"})}
                                else{json!({"id":mid,"type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":txt,"annotations":[]}]})};
                                let started=json!({"id":rid,"object":"response","created_at":1,"status":"in_progress","model":"gpt-5.2","output":[]});
                                let done=json!({"id":rid,"object":"response","created_at":1,"status":"completed","model":"gpt-5.2","output":[item],"usage":{"input_tokens":20,"output_tokens":5,"total_tokens":25,"input_tokens_details":{"cached_tokens":0},"output_tokens_details":{"reasoning_tokens":0}}});
                                let mut events=vec![json!({"type":"response.created","response":started})];
                                if call_id.is_some(){events.push(json!({"type":"response.output_item.added","output_index":0,"item":item}));}
                                else{
                                    events.push(json!({"type":"response.output_item.added","output_index":0,"item":{"id":mid,"type":"message","role":"assistant","status":"in_progress","content":[]}}));
                                    events.push(json!({"type":"response.output_text.delta","item_id":mid,"output_index":0,"content_index":0,"delta":txt}));
                                }
                                events.push(json!({"type":"response.output_item.done","output_index":0,"item":item}));
                                events.push(json!({"type":"response.completed","response":done}));
                                response=response.header("content-type","text/event-stream");
                                events.iter().map(|e|format!("data: {}\n\n",e)).collect::<String>().replace("\n","
")
                            }else{
                                response=response.status(404).header("content-type","application/json");
                                json!({"error":{"message":"fixture supports only responses","type":"invalid_request_error"}}).to_string()
                            };
                            Ok::<_,std::convert::Infallible>(response.body(http_body_util::Full::new(bytes::Bytes::from(body))).unwrap())
                        }
                    })).await;
                });
            }
        });
        let store=crate::store::Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url=format!("http://{}/mcp",listener.local_addr().unwrap());
        let server=tokio::spawn(crate::mcp::serve(store.clone(),listener));
        let write=|mode:&str,names:&[&str]|{
            std::fs::write(home.join("config.toml"),format!("model_provider='fixture'\nmodel='gpt-5.2'\nthread_unload_delay_secs=1\n[model_providers.fixture]\nname='fixture'\nbase_url={}\nwire_api='responses'\nrequires_openai_auth=false\nsupports_websockets=false\nrequest_max_retries=0\nstream_max_retries=0\n[mcp_servers.agent_chat]\nurl={}\nenabled=true\nenabled_tools={}\ndefault_tools_approval_mode={}\n",json!(model_url),json!(url),json!(names),json!(mode)).replace("\n","
")).unwrap();
        };
        write("auto",&["read_chat_skill"]);
        let exe=installed_cli().unwrap();let mut rpc=Rpc::open_client(&exe,Some(&home),true).unwrap();
        let cfg:Value=rpc.call("config/read",json!({"includeLayers":false,"cwd":cwd})).unwrap();
        assert_eq!(cfg["config"]["model_provider"],"fixture");assert_eq!(cfg["config"]["model_providers"]["fixture"]["base_url"],model_url);
        let a:Value=rpc.call("thread/start",json!({"ephemeral":false,"cwd":cwd,"approvalPolicy":"on-request","approvalsReviewer":"user"})).unwrap();
        let b:Value=rpc.call("thread/start",json!({"ephemeral":false,"cwd":cwd,"approvalPolicy":"on-request","approvalsReviewer":"user","config":{"mcp_servers.agent_chat.enabled_tools":["managed_status","managed_connect"],"mcp_servers.agent_chat.default_tools_approval_mode":"prompt"}})).unwrap();
        let aid=a["thread"]["id"].as_str().unwrap();let bid=b["thread"]["id"].as_str().unwrap();assert_ne!(aid,bid);
        assert_eq!(a["modelProvider"],"fixture");assert_eq!(b["modelProvider"],"fixture");
        fn turn(rpc:&mut Rpc,id:&str,text:&str){
            rpc.deadline=Instant::now()+Duration::from_secs(30);
            let start:Value=rpc.call("turn/start",json!({"threadId":id,"input":[{"type":"text","text":text}]})).unwrap();
            let tid=start["turn"]["id"].as_str().unwrap();
            loop{
                let event=if let Some(index)=rpc.diagnostic_notifications.iter().position(|v|v["method"]=="turn/completed"&&v["params"]["threadId"]==id&&v["params"]["turn"]["id"]==tid){
                    rpc.diagnostic_notifications.remove(index)
                }else{
                    let bytes=rpc.output.recv_timeout(rpc.deadline.saturating_duration_since(Instant::now())).expect("mock turn completion");
                    serde_json::from_slice::<Value>(&bytes).unwrap()
                };
                if event["method"]=="turn/completed"&&event["params"]["threadId"]==id&&event["params"]["turn"]["id"]==tid{
                    assert_eq!(event["params"]["turn"]["status"],"completed","{event}");break;
                }
                if let Some(request)=event.get("id").filter(|_|event.get("method").is_some()){
                    eprintln!("INTERTURN_INTERACTIVE {} thread={id}",event["method"]);
                    if event["method"]=="mcpServer/elicitation/request"{
                        rpc.send(json!({"id":request,"result":{"action":"decline"}})).unwrap();
                    }else if event["method"]=="tool/requestUserInput"{
                        let question=&event["params"]["questions"][0];
                        let key=question["id"].as_str().unwrap();
                        let decline=question["options"].as_array().and_then(|v|v.iter().find(|o|o["label"].as_str().is_some_and(|l|l.to_lowercase().contains("decline")))).and_then(|o|o["label"].as_str()).unwrap_or("Decline");
                        rpc.send(json!({"id":request,"result":{"answers":{key:{"answers":[decline]}}}})).unwrap();
                    }else{rpc.send(json!({"id":request,"error":{"code":-32601,"message":"Fixture refuses interactive requests"}})).unwrap();}
                }
            }
        }
        turn(&mut rpc,aid,"A_FIRST_SYNTHETIC");turn(&mut rpc,bid,"B_FIRST_SYNTHETIC");
        let before=std::fs::read(home.join("config.toml")).unwrap();
        // Existing persisted A changes only its own config on a supported resume.
        let resume:std::result::Result<Value,Failure>=rpc.call("thread/resume",json!({"threadId":aid,"excludeTurns":false,"config":{"mcp_servers.agent_chat.enabled_tools":["read_chat_skill","managed_status"],"mcp_servers.agent_chat.default_tools_approval_mode":"approve"}}));
        eprintln!("INTERTURN_RESUME {:?}",resume.as_ref().map(|v|json!({"same":v["thread"]["id"]==aid,"turns":v["thread"]["turns"].as_array().map_or(0,Vec::len)})));
        assert_eq!(std::fs::read(home.join("config.toml")).unwrap(),before);
        write("auto",&["read_chat_skill","managed_get_project_context"]);
        let global:Value=rpc.call("config/mcpServer/reload",json!({})).unwrap();eprintln!("INTERTURN_DEFAULT_RELOAD_ACK {global}");
        let before=std::fs::read(home.join("config.toml")).unwrap();
        turn(&mut rpc,aid,"A_SECOND_SYNTHETIC");turn(&mut rpc,bid,"B_SECOND_SYNTHETIC");
        let unsub:Value=rpc.call("thread/unsubscribe",json!({"threadId":aid})).unwrap();
        eprintln!("INTERTURN_UNSUBSCRIBE {unsub}");
        let unload_deadline=Instant::now()+Duration::from_secs(8);
        let mut unloaded=false;
        while Instant::now()<unload_deadline{
            let loaded:Value=rpc.call("thread/loaded/list",json!({})).unwrap();
            let ids=loaded["data"].as_array().unwrap();
            if !ids.iter().any(|id|id==aid){
                assert!(ids.iter().any(|id|id==bid),"neighbor thread unexpectedly unloaded");unloaded=true;break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        eprintln!("INTERTURN_UNLOADED_A {unloaded}");
        if unloaded{
            let resumed:Value=rpc.call("thread/resume",json!({"threadId":aid,"excludeTurns":false,"config":{"mcp_servers.agent_chat.enabled_tools":["managed_read_history","managed_connect"],"mcp_servers.agent_chat.default_tools_approval_mode":"approve"}})).unwrap();
            assert_eq!(resumed["thread"]["id"],aid);
            eprintln!("INTERTURN_REBOUND_A turns={}",resumed["thread"]["turns"].as_array().map_or(0,Vec::len));
        }
        assert_eq!(std::fs::read(home.join("config.toml")).unwrap(),before);
        turn(&mut rpc,aid,"A_THIRD_SYNTHETIC");turn(&mut rpc,bid,"B_THIRD_SYNTHETIC");
        let read:Value=rpc.call("thread/read",json!({"threadId":aid,"includeTurns":true})).unwrap();
        assert_eq!(read["thread"]["id"],aid);eprintln!("INTERTURN_HISTORY_A turns={}",read["thread"]["turns"].as_array().map_or(0,Vec::len));
        let read_b:Value=rpc.call("thread/read",json!({"threadId":bid,"includeTurns":true})).unwrap();
        assert_eq!(read_b["thread"]["id"],bid);eprintln!("INTERTURN_HISTORY_B turns={}",read_b["thread"]["turns"].as_array().map_or(0,Vec::len));
        write("auto",&["read_chat_skill","managed_list_dir"]);
        let ack:Value=rpc.call("config/mcpServer/reload",json!({})).unwrap();eprintln!("INTERTURN_GLOBAL_RELOAD_ACK {ack}");
        turn(&mut rpc,aid,"A_FOURTH_SYNTHETIC");turn(&mut rpc,bid,"B_FOURTH_SYNTHETIC");
        let original_calls=store.local_mcp_tool_usage().unwrap().get("managed_connect").map_or(0,|v|v.calls);
        turn(&mut rpc,aid,"A_FIFTH_APPROVAL");
        let a_calls=store.local_mcp_tool_usage().unwrap().get("managed_connect").map_or(0,|v|v.calls);
        turn(&mut rpc,bid,"B_FIFTH_APPROVAL");
        let b_calls=store.local_mcp_tool_usage().unwrap().get("managed_connect").map_or(0,|v|v.calls);
        eprintln!("INTERTURN_ACTUAL_MCP_CALLS before={original_calls} after_approve_A={a_calls} after_prompt_B={b_calls}");
        let captured=seen.lock().unwrap();
        for (i,payload) in captured.iter().enumerate(){
            fn collect(v:&Value,out:&mut Vec<String>){
                match v{
                    Value::Object(o)=>{if let Some(name)=o.get("name").and_then(Value::as_str){out.push(name.to_owned());}for v in o.values(){collect(v,out)}},
                    Value::Array(a)=>for v in a{collect(v,out)},_=>{}
                }
            }
            let mut tools=vec![];
            for ns in payload["tools"].as_array().unwrap_or(&vec![]){
                if ns["name"].as_str().is_some_and(|n|n.contains("agent_chat")){collect(ns,&mut tools);}
            }
            let raw=payload["input"].to_string();
            eprintln!("INTERTURN_REQUEST {} tools={:?} first_A={} second_A={} third_A={} fourth_A={} first_B={} second_B={} third_B={} fourth_B={}",i+1,tools,raw.contains("A_FIRST_SYNTHETIC"),raw.contains("A_SECOND_SYNTHETIC"),raw.contains("A_THIRD_SYNTHETIC"),raw.contains("A_FOURTH_SYNTHETIC"),raw.contains("B_FIRST_SYNTHETIC"),raw.contains("B_SECOND_SYNTHETIC"),raw.contains("B_THIRD_SYNTHETIC"),raw.contains("B_FOURTH_SYNTHETIC"));
        }
        assert_eq!(a_calls,original_calls+1,"explicit approve must invoke this synthetic harmless MCP tool");assert_eq!(b_calls,a_calls,"the separately prompted and declined tool must not invoke");
        drop(captured);drop(rpc);store.begin_app_shutdown();server.abort();mock.abort();let _=server.await;let _=mock.await;drop(store);
        if let Err(e)=std::fs::remove_dir_all(&root){eprintln!("Synthetic fixture cleanup deferred: {e}");}
    }

}
