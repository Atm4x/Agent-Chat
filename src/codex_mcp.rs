//! Opt-in, single-key, local Codex registration. No agent session is launched here.
#[path="mcp_bridge.rs"]
pub(crate) mod bridge;
#[path="codex_config_file.rs"]
mod config_file;

pub(crate) const ENDPOINT: &str = "http://127.0.0.1:8765/mcp";
pub(crate) const DOCS: &str = "https://learn.chatgpt.com/docs/extend/mcp";
pub(crate) const TOOLS: [&str; 45] = [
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
enum Failure{Unavailable,Incompatible,Protocol,Rejected,Timeout}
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
}
impl Drop for Rpc {
    fn drop(&mut self) {
        // Only our short-lived stdio app-server, never the Codex UI/app or a model.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Rpc {
    fn open(exe: &Path, isolated_test_home: Option<&Path>) -> Result<Self> {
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
        let mut this = Self { child, input, output, deadline:Instant::now()+Duration::from_secs(14), sequence:0 };
        #[derive(Deserialize)] struct Initialized { #[serde(rename="serverInfo")] _server_info: Option<serde::de::IgnoredAny> }
        let _: Initialized = this.call("initialize", json!({
            "clientInfo":{"name":"agent-chat-local-settings","version":env!("CARGO_PKG_VERSION")},
            "capabilities":{"experimentalApi":false}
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
    fn call<T: DeserializeOwned>(&mut self, method: &str, params: Value) -> Result<T> {
        self.sequence += 1;
        let id=self.sequence;
        self.send(json!({"id":id,"method":method,"params":params}))?;
        loop {
            let time_left = self.deadline.checked_duration_since(Instant::now()).ok_or(Failure::Timeout)?;
            let bytes = self.output.recv_timeout(time_left).map_err(|e| match e {
                mpsc::RecvTimeoutError::Timeout=>Failure::Timeout,
                mpsc::RecvTimeoutError::Disconnected=>Failure::Protocol,
            })?;
            if let Ok(request)=serde_json::from_slice::<Value>(&bytes)
                && request.get("method").is_some(){
                if let Some(id)=request.get("id"){
                    self.send(json!({"id":id,"error":{"code":-32601,"message":"Interactive requests are unavailable on this connection"}}))?;
                }
                continue;
            }
            let reply: Envelope = serde_json::from_slice(&bytes).map_err(|_|Failure::Protocol)?;
            if reply.id != Some(id) { continue; }
            if let Some(raw_error) = reply.error {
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
