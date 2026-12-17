//! Opt-in, single-key, local Codex registration. No agent session is launched here.
#[path="mcp_bridge.rs"]
pub(crate) mod bridge;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json, value::RawValue};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

pub(crate) const NAME: &str = "agent_chat";
pub(crate) const ENDPOINT: &str = "http://127.0.0.1:8765/mcp";
pub(crate) const DOCS: &str = "https://learn.chatgpt.com/docs/extend/mcp";
pub(crate) const TOOLS: [&str; 44] = [
    "read_chat_skill",
    "managed_connect",
    "managed_status",
    "managed_read_inbox",
    "managed_ack_message",
    "managed_read_conversation",
    "managed_get_project_context",
    "managed_report_activity",
    "managed_send_message",
    "managed_finish_task",
    "managed_disconnect",
    "managed_request_owner_authorization",
    "managed_verify_owner_message",
    "managed_read_project_file",
    "managed_project_read_result",
    "managed_request_patch",
    "managed_project_operation_result",
    "managed_read_markdown_attachment",
    "managed_read_image",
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
    "managed_dot_dispatch",
    "managed_pair_controller",
    "managed_dot_lifecycle",
];
const KEY: &str = "mcp_servers.agent_chat";

pub(crate) fn manual_toml() -> String {
    let entries = TOOLS.map(|t| format!("  \"{t}\",")).join("\n");
    format!("[mcp_servers.{NAME}]\nurl = \"{ENDPOINT}\"\nenabled = true\nenabled_tools = [\n{entries}\n]\n")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action { Inspect, Verify, Connect, Disconnect }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status { Unknown, NotConnected, UpgradeAvailable, Configured, Conflict, CliUnavailable, CheckFailed }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Detail { None, Connected, Disconnected, ToolsVerified, ToolsUnverified, WrongEndpoint, WriteRejected }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Report { pub status: Status, pub detail: Detail }
impl Report {
    pub(crate) const fn new(status: Status, detail: Detail) -> Self { Self { status, detail } }
}

// The Config API returns a view of the user's configuration, not a targeted get
// request. Only deserialize the one named server and layer/version metadata.
// Unknown options in that one server are deliberately retained and cause a conflict.
#[derive(Default, Deserialize)]
struct ServerMap { #[serde(default)] agent_chat: Option<Value> }
#[derive(Deserialize)]
struct Config { #[serde(default)] mcp_servers: Option<ServerMap> }
impl Config { fn entry(&self) -> Option<&Value> { self.mcp_servers.as_ref()?.agent_chat.as_ref() } }
#[derive(Deserialize)]
struct LayerName {
    #[serde(rename="type")] kind: String,
    file: Option<PathBuf>,
    profile: Option<String>,
}
#[derive(Deserialize)]
struct Layer { name: LayerName, version: String, config: Config }
#[derive(Deserialize)]
struct Snapshot { config: Config, layers: Vec<Layer> }
struct UserVersion<'a> { path: &'a Path, version: &'a str }

fn desired() -> Value { json!({"url": ENDPOINT, "enabled": true, "enabled_tools": &TOOLS[..]}) }
fn exact_tools(value: &Value, effective: bool, names:&[&str]) -> bool {
    let Some(obj) = value.as_object() else { return false };
    let is_default_extra = |k: &str, v: &Value|
        effective && ((k == "environment_id" && v.as_str() == Some("local"))
            || (k == "tool_timeout_sec" && v.is_null()));
    obj.get("url").and_then(Value::as_str) == Some(ENDPOINT)
        && obj.get("enabled").and_then(Value::as_bool) == Some(true)
        && obj.get("enabled_tools").and_then(Value::as_array).is_some_and(|tools|
            tools.len() == names.len() && names.iter().all(|name| tools.iter().any(|t| t.as_str() == Some(name))))
        && obj.iter().all(|(k,v)| matches!(k.as_str(), "url" | "enabled" | "enabled_tools") || is_default_extra(k,v))
}

impl Snapshot {
    fn owner_layer(&self) -> Option<&Layer> {
        let mut found = self.layers.iter().filter(|l| l.name.kind == "user" && l.name.profile.is_none());
        let first = found.next()?;
        found.next().is_none().then_some(first)
    }
    fn user_version(&self) -> Option<UserVersion<'_>> {
        let owner = self.owner_layer()?;
        let path = owner.name.file.as_deref().filter(|p| p.is_absolute())?;
        if owner.version.is_empty() || path.file_name()?.to_str()? != "config.toml" { return None }
        Some(UserVersion { path, version: &owner.version })
    }
    fn classify(&self) -> Status {
        let Some(local) = self.owner_layer() else { return Status::CheckFailed };
        if self.layers.iter().any(|other| !std::ptr::eq(other, local) && other.config.entry().is_some()) {
            return Status::Conflict;
        }
        match (local.config.entry(), self.config.entry()) {
            (None, None) => Status::NotConnected,
            (Some(l), Some(e)) if exact_tools(l, false,&TOOLS) && exact_tools(e, true,&TOOLS) => Status::Configured,
            (Some(l),Some(e)) if [19,25,34,38,41,42,43].into_iter().any(|n|exact_tools(l,false,&TOOLS[..n]) && exact_tools(e,true,&TOOLS[..n])) => Status::UpgradeAvailable,
            _ => Status::Conflict,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Failure { Unavailable, Incompatible, Protocol, Rejected, Timeout }
type Result<T> = std::result::Result<T, Failure>;

trait Settings {
    fn read(&mut self) -> Result<Snapshot>;
    fn write(&mut self, version: UserVersion<'_>, value: Value) -> Result<()>;
    fn verify_tools(&mut self) -> Result<bool>;
}

fn outcome(api: &mut impl Settings, action: Action, endpoint_is_ours: bool) -> Report {
    use {Detail as D, Status as S};
    let Ok(snapshot) = api.read() else { return Report::new(S::CheckFailed,D::None) };
    let status = snapshot.classify();
    match (action, status) {
        (Action::Verify, S::Configured) if endpoint_is_ours =>
            Report::new(status, if api.verify_tools().unwrap_or(false) {D::ToolsVerified} else {D::ToolsUnverified}),
        (Action::Verify, S::Configured) | (Action::Connect, S::NotConnected | S::UpgradeAvailable) if !endpoint_is_ours =>
            Report::new(status, D::WrongEndpoint),
        (Action::Connect,S::NotConnected | S::UpgradeAvailable) | (Action::Disconnect,S::Configured) => {
            let Some(version) = snapshot.user_version() else { return Report::new(status,D::WriteRejected) };
            let (value, expected, detail)= match action {
                Action::Connect => (desired(), S::Configured, D::Connected),
                _ => (Value::Null, S::NotConnected, D::Disconnected),
            };
            let accepted = api.write(version,value).is_ok();
            // Even a lost response can have committed. Re-check; never blindly
            // repeat a write, or claim success without matching reread.
            let latest = api.read().map(|s|s.classify()).unwrap_or(S::CheckFailed);
            Report::new(latest, if accepted && latest == expected { detail } else { D::WriteRejected })
        }
        _ => Report::new(status,D::None),
    }
}

#[derive(Deserialize)]
struct Envelope<'a> {
    id: Option<u64>,
    #[serde(borrow)] result: Option<&'a RawValue>,
    #[serde(borrow)] error: Option<&'a RawValue>,
}
#[derive(Deserialize)]
struct ConfigWrite { status: String }
#[derive(Deserialize)]
struct McpStatus { data: Vec<McpRow> }
#[derive(Deserialize)]
struct McpRow { name: String, tools: std::collections::BTreeMap<String, Box<RawValue>> }

impl McpStatus {
    fn verifies_agent_chat_catalog(&self)->bool {
        let [row]=self.data.as_slice()else{return false;};
        if row.name!=NAME||row.tools.len()!=TOOLS.len()||!TOOLS.iter().all(|t|row.tools.contains_key(*t)){
            return false;
        }
        // The lineup did not change for self-accept. A stale server/catalog
        // can expose all names but still have the old managed_connect schema.
        let Ok(connection)=serde_json::from_str::<Value>(row.tools["managed_connect"].get())else{return false;};
        let schema=&connection["inputSchema"];
        let consent=&schema["properties"]["accept_role"];
        let exact_fields=schema["required"].as_array().is_some_and(|required|
            required.len()==2&&["run_id","invitation"].iter().all(|key|required.iter().any(|v|v.as_str()==Some(*key))));
        let exact_roles=consent["enum"].as_array().is_some_and(|roles|
            roles.len()==2&&["worker","leader"].iter().all(|role|roles.iter().any(|v|v.as_str()==Some(*role))));
        exact_fields&&exact_roles&&consent["type"]=="string"
            && scoped_change_schema(row,"managed_session_change_status",&["request_id","change_invitation"],&[])
            && scoped_change_schema(row,"managed_session_change_feedback",
                &["request_id","change_invitation","revision","change_outcome"],&["change_reason"])
            && scoped_change_schema(row,"managed_complete_session_change",
                &["request_id","change_invitation","revision","old_run_id","previous"],&["old_assignment_id","old_chat_id"])
            && dot_dispatch_schema(row)
            && scope_schema(row,"managed_pair_controller",&["setup_invitation"],&[]).is_some_and(|schema|
                schema["properties"]["setup_invitation"]["type"]=="string")
            && scope_schema(row,"managed_dot_lifecycle",&["controller_token","action"],&["chat_id","run_id","request_id","host_ref","host_state","expected_run_id"])
                .is_some_and(|schema|{
                    let fields=&schema["properties"];
                    let actions=["list","status","launch_handoff","record_host_launch","request_stop","confirm_host_stop","request_restore","restore_handoff"];
                    ["controller_token","chat_id","run_id","action","request_id","host_ref","host_state","expected_run_id"].iter()
                        .all(|field|fields[*field]["type"]=="string")
                        && fields["action"]["enum"].as_array().is_some_and(|items|
                            items.len()==actions.len() && actions.iter().all(|action|items.iter().any(|item|item.as_str()==Some(*action))))
                })
    }
}

fn dot_dispatch_schema(row:&McpRow)->bool {
    scope_schema(row,"managed_dot_dispatch",&["controller_token","chat_id","run_id","action"],&["request_id","text"])
        .is_some_and(|schema|{
            let fields=&schema["properties"];
            ["controller_token","chat_id","run_id","action","request_id","text"].iter()
                .all(|field|fields[*field]["type"]=="string")
                && fields["action"]["enum"].as_array().is_some_and(|items|
                    items.len()==3 && ["status","send","request_restore"].iter()
                        .all(|action|items.iter().any(|item|item.as_str()==Some(*action))))
        })
}

fn scoped_change_schema(row:&McpRow,name:&str,required:&[&str],optional:&[&str])->bool {
    scope_schema(row,name,required,optional).is_some_and(|schema|
        schema["properties"]["request_id"]["type"]=="string"
        && schema["properties"]["change_invitation"]["type"]=="string")
}

fn scope_schema(row:&McpRow,name:&str,required:&[&str],optional:&[&str])->Option<Value> {
    let value=serde_json::from_str::<Value>(row.tools.get(name)?.get()).ok()?;
    let schema=value.get("inputSchema")?;
    let fields=schema["properties"].as_object()?;
    let actual=schema["required"].as_array()?;
    (schema["type"]=="object"
        && fields.len()==required.len()+optional.len()
        && required.iter().chain(optional).all(|key|fields.contains_key(*key))
        && actual.len()==required.len()
        && required.iter().all(|key|actual.iter().any(|entry|entry.as_str()==Some(*key))))
        .then(||schema.clone())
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
impl Settings for Rpc {
    fn read(&mut self) -> Result<Snapshot> {
        self.call("config/read", json!({"includeLayers":true}))
    }
    fn write(&mut self, current: UserVersion<'_>, value: Value) -> Result<()> {
        let result: ConfigWrite = self.call("config/value/write",json!({
            "keyPath":KEY, "value":value, "mergeStrategy":"replace",
            "filePath":current.path, "expectedVersion":current.version,
        }))?;
        if result.status == "ok" { Ok(()) } else { Err(Failure::Rejected) }
    }
    fn verify_tools(&mut self) -> Result<bool> {
        let result: McpStatus = self.call("mcpServerStatus/list",json!({
            "serverName":NAME, "detail":"toolsAndAuthOnly", "limit":1
        }))?;
        Ok(result.verifies_agent_chat_catalog())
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

pub(crate) fn run(action: Action, endpoint_is_ours: bool) -> Report {
    let Some(cli)=installed_cli() else {return Report::new(Status::CliUnavailable,Detail::None)};
    match Rpc::open(&cli,None) {
        Ok(mut api)=>outcome(&mut api, action, endpoint_is_ours),
        Err(Failure::Unavailable|Failure::Incompatible)=>Report::new(Status::CliUnavailable,Detail::None),
        Err(_)=>Report::new(Status::CheckFailed,Detail::None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn snapshot(local:Option<Value>, effective:Option<Value>, overlaid:bool)->Snapshot {
        let one=|entry|Config{mcp_servers:Some(ServerMap{agent_chat:entry})};
        let path=std::env::current_dir().unwrap().join("tests").join("config.toml");
        let mut layers=vec![Layer{config:one(local),name:LayerName{kind:"user".into(),profile:None,file:Some(path)},version:"1".into()}];
        if overlaid {layers.push(Layer{config:one(Some(desired())),name:LayerName{kind:"system".into(),profile:None,file:None},version:"system".into()});}
        Snapshot{config:one(effective),layers}
    }
    #[test]
    fn only_exact_local_config_can_be_disconnected() {
        let own=desired();
        let mut effective=own.clone();
        effective["environment_id"]=json!("local");
        effective["tool_timeout_sec"]=Value::Null;
        assert_eq!(snapshot(None,None,false).classify(),Status::NotConnected);
        assert_eq!(snapshot(Some(own.clone()),Some(effective),false).classify(),Status::Configured);
        for n in [19,25,34,38,41,42,43] {
            let mut previous=own.clone();
            previous["enabled_tools"]=json!(&TOOLS[..n]);
            assert_eq!(snapshot(Some(previous.clone()),Some(previous),false).classify(),Status::UpgradeAvailable);
        }
        assert_eq!(snapshot(Some(own.clone()),Some(own.clone()),true).classify(),Status::Conflict);
        assert_eq!(snapshot(None,Some(own.clone()),false).classify(),Status::Conflict);
        for (key,value) in [
            ("command",json!("dummy")),("bearer_token_env_var",json!("TOKEN")),
            ("enabled",json!(false)),("disabled_tools",json!(["managed_request_patch"])),
            ("url",json!("https://example.test/mcp")),("enabled_tools",json!([TOOLS[0]; TOOLS.len()].to_vec())),
            ("http_headers_helper",json!("dummy")),("tool_timeout_sec",json!(90)),
        ] {
            let mut changed=own.clone();changed[key]=value;
            assert_eq!(snapshot(Some(changed.clone()),Some(changed),false).classify(),Status::Conflict,"{key}");
        }
    }
    struct Fake { status:Status, writes:Vec<Value>, lists:u32, rejected:bool }
    impl Settings for Fake {
        fn read(&mut self)->Result<Snapshot> {
            Ok(match self.status {
                Status::Configured=>snapshot(Some(desired()),Some(desired()),false),
                Status::Conflict=>snapshot(None,Some(desired()),true),
                _=>snapshot(None,None,false),
            })
        }
        fn write(&mut self, v:UserVersion<'_>, value:Value)->Result<()> {
            assert_eq!(v.version, "1");
            self.status=if value.is_null(){Status::NotConnected}else{Status::Configured};
            self.writes.push(value);
            if self.rejected{Err(Failure::Rejected)}else{Ok(())}
        }
        fn verify_tools(&mut self)->Result<bool>{self.lists+=1; Ok(true)}
    }
    #[test]
    fn opt_in_flow_never_writes_when_checking_wrong_port_or_conflicting() {
        let mut f=Fake{status:Status::NotConnected,writes:vec![],lists:0,rejected:false};
        for action in [Action::Inspect,Action::Verify,Action::Disconnect,Action::Connect] {
            outcome(&mut f,action,false);
        }
        assert!(f.writes.is_empty());assert_eq!(f.lists,0);
        assert_eq!(outcome(&mut f,Action::Connect,true), Report::new(Status::Configured,Detail::Connected));
        assert_eq!(f.writes,vec![desired()]);
        assert_eq!(outcome(&mut f,Action::Inspect,true).detail,Detail::None);
        assert_eq!(outcome(&mut f,Action::Verify,true).detail,Detail::ToolsVerified);
        assert_eq!(outcome(&mut f,Action::Verify,false).detail,Detail::WrongEndpoint);
        assert_eq!(f.lists,1);
        assert_eq!(outcome(&mut f,Action::Disconnect,false), Report::new(Status::NotConnected,Detail::Disconnected));
        assert_eq!(f.writes,vec![desired(),Value::Null]);
        f.status=Status::Conflict;
        for action in [Action::Inspect,Action::Verify,Action::Disconnect,Action::Connect] {
            assert_eq!(outcome(&mut f,action,true).status,Status::Conflict);
        }
        assert_eq!(f.writes.len(),2);
    }
    #[test]
    fn uncertain_write_only_checks_never_retries() {
        let mut f=Fake{status:Status::NotConnected,writes:vec![],lists:0,rejected:true};
        assert_eq!(outcome(&mut f,Action::Connect,true), Report::new(Status::Configured,Detail::WriteRejected));
        assert_eq!(f.writes,vec![desired()]);
    }


    fn schema_fixture(required:&[&str],optional:&[&str])->Value{
        let properties=required.iter().chain(optional)
            .map(|&field|(field.to_owned(),json!({"type":"string"})))
            .collect::<serde_json::Map<String,Value>>();
        json!({"inputSchema":{"type":"object","required":required,"properties":properties}})
    }

    #[test]
    fn only_scoped_restore_delegation_and_setup_extend_the_worker_catalog(){
        assert_eq!(&TOOLS[38..41],&[
            "managed_session_change_status",
            "managed_session_change_feedback",
            "managed_complete_session_change",
        ]);
        assert_eq!(&TOOLS[41..],&["managed_dot_dispatch","managed_pair_controller","managed_dot_lifecycle"]);
        for admin in ["managed_control_events","managed_control_feedback",
            "managed_control_handoff","managed_choose_leader","managed_prepare_replacement","managed_ack_launch"]{
            assert!(!TOOLS.contains(&admin),"{admin} must not be exposed");
        }
        let mut before=desired();
        before["enabled_tools"]=json!(&TOOLS[..38]);
        assert_eq!(snapshot(Some(before.clone()),Some(before.clone()),false).classify(),Status::UpgradeAvailable);
        before["enabled_tools"][38-1]=json!("managed_control_handoff");
        assert_eq!(snapshot(Some(before.clone()),Some(before),false).classify(),Status::Conflict);
    }

    #[test]
    fn verify_requires_current_connect_schema_even_with_same_worker_names(){
        let catalog=TOOLS.into_iter().map(|name|(name.to_owned(),json!({}))).collect::<serde_json::Map<String,Value>>();
        let mut wire=json!({"data":[{"name":NAME,"tools":catalog}]});
        let verify=|wire:&Value| serde_json::from_str::<McpStatus>(&wire.to_string()).unwrap().verifies_agent_chat_catalog();
        assert!(!verify(&wire),"old catalog can have the same Worker names");
        wire["data"][0]["tools"]["managed_connect"]=json!({"inputSchema":{
            "required":["run_id","invitation"],
            "properties":{"accept_role":{"type":"string","enum":["worker","leader"]}}
        }});
        assert!(!verify(&wire),"advertised names alone do not prove exact bearer schemas");
        wire["data"][0]["tools"]["managed_session_change_status"]=
            schema_fixture(&["request_id","change_invitation"],&[]);
        wire["data"][0]["tools"]["managed_session_change_feedback"]=
            schema_fixture(&["request_id","change_invitation","revision","change_outcome"],&["change_reason"]);
        wire["data"][0]["tools"]["managed_complete_session_change"]=
            schema_fixture(&["request_id","change_invitation","revision","old_run_id","previous"],&["old_assignment_id","old_chat_id"]);
        assert!(!verify(&wire),"missing exact Dot delegation schema");
        wire["data"][0]["tools"]["managed_dot_dispatch"]=schema_fixture(
            &["controller_token","chat_id","run_id","action"],&["request_id","text"]);
        wire["data"][0]["tools"]["managed_dot_dispatch"]["inputSchema"]["properties"]["action"]["enum"]=
            json!(["status","send","request_restore"]);
        assert!(!verify(&wire),"missing exact one-time owner setup schema");
        wire["data"][0]["tools"]["managed_pair_controller"]=schema_fixture(&["setup_invitation"],&[]);
        assert!(!verify(&wire),"missing exact lifecycle action scope");
        wire["data"][0]["tools"]["managed_dot_lifecycle"]=schema_fixture(
            &["controller_token","action"],&["chat_id","run_id","request_id","host_ref","host_state","expected_run_id"]);
        wire["data"][0]["tools"]["managed_dot_lifecycle"]["inputSchema"]["properties"]["action"]["enum"]=
            json!(["list","status","launch_handoff","record_host_launch","request_stop","confirm_host_stop","request_restore","restore_handoff"]);
        assert!(verify(&wire));
        let mut wrong_lifecycle=wire.clone();
        wrong_lifecycle["data"][0]["tools"]["managed_dot_lifecycle"]["inputSchema"]["properties"]["action"]["enum"]
            .as_array_mut().unwrap().push(json!("choose_any_worker"));
        assert!(!verify(&wrong_lifecycle));
        let mut wrong_setup=wire.clone();
        wrong_setup["data"][0]["tools"]["managed_pair_controller"]["inputSchema"]["properties"]["controller_token"]=
            json!({"type":"string"});
        assert!(!verify(&wrong_setup));
        let mut wrong_dot_scope=wire.clone();
        wrong_dot_scope["data"][0]["tools"]["managed_dot_dispatch"]["inputSchema"]["required"]=json!(["controller_token","chat_id","action"]);
        assert!(!verify(&wrong_dot_scope));
        let mut shared=wire.clone();
        shared["data"][0]["tools"]["managed_session_change_status"]=
            schema_fixture(&["request_id","controller_token"],&[]);
        assert!(!verify(&shared),"a shared controller schema is not the owner-exported scope");
        let mut missing=wire.clone();
        missing["data"][0]["tools"].as_object_mut().unwrap().remove("managed_session_change_feedback");
        assert!(!verify(&missing));
        wire["data"][0]["tools"]["managed_connect"]["inputSchema"]["required"]=json!(["run_id","invitation","accept_role"]);
        assert!(!verify(&wire),"legacy preaccepted clients must remain supported");
    }

    #[cfg(windows)]
    #[test]
    #[ignore="opt-in Windows integration: installed Windows Codex required, uses an ephemeral loopback port"]
    fn installed_codex_keeps_unrelated_config_and_discovers_only_worker_tools() {
        use std::net::{Ipv4Addr,TcpListener};
        let cli=installed_cli().expect("registered OpenAI Codex package");
        let rt=tokio::runtime::Builder::new_multi_thread().enable_all().worker_threads(2).build().unwrap();
        let listener=rt.block_on(tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST,0))).unwrap();
        let for_fixture=format!("http://{}/mcp",listener.local_addr().unwrap());
        let store=crate::store::Store::open_with_desktop(Path::new(":memory:"),false).unwrap();
        let task=rt.spawn(crate::mcp::serve(store,listener));
        let other=TcpListener::bind((Ipv4Addr::LOCALHOST,0)).unwrap();other.set_nonblocking(true).unwrap();
        let home=PathBuf::from("target").canonicalize().unwrap().join("codex-mcp-isolated").join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&home).unwrap();
        let config=home.join("config.toml");
        let retained=format!("# unrelated local fixture must remain untouched\n[mcp_servers.keep_fixture]\nurl = \"http://{}/mcp\"\nenabled = true\n",other.local_addr().unwrap());
        std::fs::write(&config,&retained).unwrap();
        let mut api=Rpc::open(&cli,Some(&home)).unwrap();
        let initial=api.read().unwrap();
        let version=initial.user_version().unwrap();
        assert_eq!(std::fs::canonicalize(version.path).unwrap(),std::fs::canonicalize(&config).unwrap());
        assert_eq!(outcome(&mut api, Action::Inspect,true),Report::new(Status::NotConnected,Detail::None));
        assert_eq!(std::fs::read_to_string(&config).unwrap(),retained);
        let mut previous=desired();
        previous["enabled_tools"]=json!(&TOOLS[..43]);
        api.write(initial.user_version().unwrap(),previous).unwrap();
        assert_eq!(outcome(&mut api,Action::Inspect,true),Report::new(Status::UpgradeAvailable,Detail::None));
        assert_eq!(outcome(&mut api,Action::Connect,true),Report::new(Status::Configured,Detail::Connected));
        let written=std::fs::read_to_string(&config).unwrap();
        assert!(written.contains(&retained));
        assert_eq!(outcome(&mut api,Action::Verify,false),Report::new(Status::Configured,Detail::WrongEndpoint));
        assert_eq!(std::fs::read_to_string(&config).unwrap(),written);
        assert_eq!(other.accept().unwrap_err().kind(),io::ErrorKind::WouldBlock,"discovery must not touch other MCP servers");
        assert!(api.write(version,Value::Null).is_err(),"a concurrent settings edit must refuse the stale compare-and-set");
        assert_eq!(std::fs::read_to_string(&config).unwrap(),written);
        assert_eq!(outcome(&mut api,Action::Disconnect,true),Report::new(Status::NotConnected,Detail::Disconnected));
        assert!(std::fs::read_to_string(&config).unwrap().contains(&retained));
        // Keep the production URL fixed and uncontacted. Independently prove
        // discovery against the handler actually bound by this fixture only.
        let snapshot=api.read().unwrap();
        let mut isolated=desired();
        isolated["url"]=json!(for_fixture);
        api.write(snapshot.user_version().unwrap(),isolated).unwrap();
        let before_verify=std::fs::read_to_string(&config).unwrap();
        assert!(api.verify_tools().unwrap());
        assert_eq!(std::fs::read_to_string(&config).unwrap(),before_verify);
        assert_eq!(other.accept().unwrap_err().kind(),io::ErrorKind::WouldBlock,"discovery must not touch other MCP servers");
        let conflict=format!("{retained}\n[mcp_servers.agent_chat]\nurl = \"http://{}/mcp\"\n",other.local_addr().unwrap());
        std::fs::write(&config,&conflict).unwrap();
        for action in [Action::Connect,Action::Disconnect,Action::Verify] {
            assert_eq!(outcome(&mut api,action,true).status,Status::Conflict);
            assert_eq!(std::fs::read_to_string(&config).unwrap(),conflict);
        }
        assert_eq!(other.accept().unwrap_err().kind(),io::ErrorKind::WouldBlock,"conflicting endpoint must not be contacted");
        task.abort();
        println!("isolated signed-package Codex: verified exact {} tools and role consent schema; CAS rejected stale writer; other server unchanged and never contacted",TOOLS.len());
    }
    #[cfg(windows)]
    #[test]
    #[ignore="opt-in Windows integration: uses installed Codex app-server, an isolated profile, and no model turn"]
    fn installed_codex_reloads_exact_scoped_restore_tools_into_same_thread() {
        use std::net::Ipv4Addr;
        let cli=installed_cli().expect("registered OpenAI Codex package");
        let rt=tokio::runtime::Builder::new_multi_thread().enable_all().worker_threads(2).build().unwrap();
        let listener=rt.block_on(tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST,0))).unwrap();
        let endpoint=format!("http://{}/mcp",listener.local_addr().unwrap());
        let store=crate::store::Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let old=uuid::Uuid::new_v4().to_string();
        store.queue_pool_launch(&old,None,None,"gpt-6.2-sol","worker",20).unwrap();
        let launch=store.pool_handoff(&old).unwrap();
        store.connect_pool_runtime_with_consent(&old,launch["invitation"].as_str().unwrap(),Some("worker")).unwrap();
        let id=store.queue_pool_replacement(&old,"reset").unwrap();
        let exported=store.export_pool_session_change(&id).unwrap();
        let unrelated=store.queue_pool_launch(&uuid::Uuid::new_v4().to_string(),None,None,"gpt-6.2-sol","worker",20).unwrap();
        let dot_chat=store.create_pool_chat("Dot integration fixture",false).unwrap();
        let dot_target=uuid::Uuid::new_v4().to_string();
        let setup=store.dot_controller_invitation().unwrap();
        store.queue_pool_launch(&dot_target,Some(&dot_chat),None,"gpt-6.2-sol","worker",20).unwrap();
        let offer=store.pool_handoff(&dot_target).unwrap();
        let runtime=store.connect_pool_runtime_with_consent(&dot_target,offer["invitation"].as_str().unwrap(),Some("worker")).unwrap();
        let assignment=store.assign_pool_runtime(&dot_target,&dot_chat).unwrap();
        let task=rt.spawn(crate::mcp::serve(store.clone(),listener));
        let home=PathBuf::from("target").canonicalize().unwrap().join("codex-mcp-isolated").join(uuid::Uuid::new_v4().to_string());
        let workspace=home.join("test-workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let scoped_file=workspace.join("delegated-read-fixture.txt");
        std::fs::write(&scoped_file,"A fixture for the configured connector.").unwrap();
        store.set_project_root(&dot_chat,Some(&workspace)).unwrap();
        std::fs::write(home.join("config.toml"),"# isolated test; do not use a normal Codex profile\n").unwrap();
        let mut api=Rpc::open(&cli,Some(&home)).unwrap();
        api.deadline=Instant::now()+Duration::from_secs(50);
        let mut previous=desired();
        previous["url"]=json!(endpoint);
        previous["enabled_tools"]=json!(&TOOLS[..41]);
        let current=api.read().unwrap();
        assert_eq!(
            std::fs::canonicalize(current.user_version().unwrap().path).unwrap(),
            std::fs::canonicalize(home.join("config.toml")).unwrap(),
            "must use only the isolated profile"
        );
        api.write(current.user_version().unwrap(),previous).unwrap();
        let start:Value=api.call("thread/start",json!({"ephemeral":true,"cwd":workspace})).unwrap();
        let thread=start["thread"]["id"].as_str().expect("same ephemeral thread");
        let discovery=json!({"threadId":thread,"serverName":NAME,"detail":"toolsAndAuthOnly","limit":1});
        let before:McpStatus=api.call("mcpServerStatus/list",discovery.clone()).unwrap();
        assert_eq!(before.data[0].tools.len(),41);
        assert!(TOOLS[41..].iter().all(|tool|!before.data[0].tools.contains_key(*tool)));
        let mut updated=desired();
        updated["url"]=json!(endpoint);
        let latest=api.read().unwrap();
        api.write(latest.user_version().unwrap(),updated).unwrap();
        let _:Value=api.call("config/mcpServer/reload",Value::Null).unwrap();
        let after:McpStatus=api.call("mcpServerStatus/list",discovery).unwrap();
        assert!(after.verifies_agent_chat_catalog(),"same thread must expose exactly the 44-tool catalog and scoped inputs");
        let mut call=|name:&str,arguments:Value|->Result<Value>{
            api.call("mcpServer/tool/call",json!({"threadId":thread,"server":NAME,"tool":name,"arguments":arguments}))
        };
        let success=|result:Result<Value>|->Value{
            let wire=result.expect("tool RPC returns");
            assert_ne!(wire["isError"],true,"the scoped tool must succeed through Codex");
            wire["structuredContent"].clone()
        };
        let rejected=|result:Result<Value>|{
            assert!(result.is_err()||result.is_ok_and(|wire|wire["isError"]==true));
        };
        rejected(call("managed_pair_controller",json!({})));
        rejected(call("managed_pair_controller",json!({"setup_invitation":"incorrect-one-time-setup"})));
        let exact=json!({"setup_invitation":setup["setup_invitation"]});
        let paired=success(call("managed_pair_controller",exact.clone()));
        assert!(paired["controller_token"].as_str().is_some_and(|token|!token.is_empty()));
        rejected(call("managed_pair_controller",exact));
        let dot_args=json!({"controller_token":paired["controller_token"],"chat_id":dot_chat,"run_id":dot_target,"action":"status"});
        rejected(call("managed_dot_dispatch",dot_args.clone()));
        store.desktop_grant_dot(&dot_chat,&dot_target).unwrap();
        assert_eq!(success(call("managed_dot_dispatch",dot_args.clone()))["readiness"],"connected");
        let mut outgoing=dot_args.clone();
        outgoing["action"]=json!("send");
        outgoing["request_id"]=json!("codex-fixture-dot-task");
        outgoing["text"]=json!("Summarize this test fixture.");
        let sent=success(call("managed_dot_dispatch",outgoing));
        assert_eq!(sent["state"],"queued");
        assert_eq!(sent["owner_signed"],false);
        let messages=success(call("managed_read_inbox",json!({"run_id":dot_target,"runtime_token":runtime.runtime_token,"assignment_id":assignment.id})));
        assert_eq!(messages["messages"][0]["id"],sent["message_id"]);
        assert_eq!(messages["messages"][0]["sender"],"dot");
        assert_eq!(messages["messages"][0]["owner_receipt_available"],false);
        success(call("managed_ack_message",json!({"run_id":dot_target,"runtime_token":runtime.runtime_token,
            "assignment_id":assignment.id,"message_id":sent["message_id"]})));
        let read=success(call("managed_read_file",json!({"run_id":dot_target,"runtime_token":runtime.runtime_token,
            "assignment_id":assignment.id,"path":"delegated-read-fixture.txt"})));
        assert_eq!(read["status"],"succeeded");
        assert!(read.to_string().contains("A fixture for the configured connector."));
        let mut bad_scope=dot_args.clone();
        bad_scope["run_id"]=json!(old);
        rejected(call("managed_dot_dispatch",bad_scope));
        let mut wrong_role=dot_args;
        wrong_role["controller_token"]=json!(runtime.runtime_token);
        rejected(call("managed_dot_dispatch",wrong_role));
        let auth=json!({"request_id":id,"change_invitation":exported["change_invitation"]});
        rejected(call("managed_session_change_status",json!({"request_id":id})));
        rejected(call("managed_session_change_status",json!({"request_id":unrelated,"change_invitation":exported["change_invitation"]})));
        rejected(call("managed_session_change_status",json!({"request_id":id,"change_invitation":"not-the-code"})));
        assert_eq!(success(call("managed_session_change_status",auth.clone()))["old_run_id"],old);
        let mut decision=auth.clone();
        decision["revision"]=json!(1);
        decision["change_outcome"]=json!("accepted");
        let accepted=success(call("managed_session_change_feedback",decision.clone()));
        assert_eq!(accepted["state"],"accepted");
        rejected(call("managed_session_change_feedback",decision));
        let mut complete=auth;
        complete["revision"]=accepted["revision"].clone();
        complete["old_run_id"]=json!("wrong-local-run");
        complete["previous"]=json!("completed");
        rejected(call("managed_complete_session_change",complete.clone()));
        complete["old_run_id"]=json!(old);
        complete["previous"]=json!("unknown");
        rejected(call("managed_complete_session_change",complete.clone()));
        complete["previous"]=json!("completed");
        let fresh=success(call("managed_complete_session_change",complete.clone()));
        assert_eq!(fresh["host_started"],false);
        assert_eq!(fresh["host_report_independently_verified"],false);
        assert_ne!(fresh["replacement_run_id"],old);
        rejected(call("managed_complete_session_change",complete));
        assert_eq!(store.pool_snapshot().unwrap().slots.len(),3,"one synthetic replacement, the unrelated reserved run, and the delegated Worker");
        task.abort();
        println!("Same installed Codex app-server thread: 41 -> reload -> 44; exact owner pairing, scoped Dot delivery and Restore checked; no inference or host launch.");
    }

    #[cfg(windows)]
    #[test]
    #[ignore="opt-in Windows integration: uses installed Codex app-server, an isolated profile, no real host actions or model turn"]
    fn installed_codex_dot_lifecycle_pair_launch_stop_restore_exact_anchor() {
        use std::net::Ipv4Addr;
        let cli=installed_cli().expect("registered Codex app-server");
        let rt=tokio::runtime::Builder::new_multi_thread().enable_all().worker_threads(2).build().unwrap();
        let listener=rt.block_on(tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST,0))).unwrap();
        let endpoint=format!("http://{}/mcp",listener.local_addr().unwrap());
        let store=crate::store::Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=store.create_pool_chat("Dot lifecycle integration fixture",false).unwrap();
        let other=store.create_pool_chat("Outside authorized scope",false).unwrap();
        let offer=store.dot_controller_invitation().unwrap();
        let task=rt.spawn(crate::mcp::serve(store.clone(),listener));
        let home=PathBuf::from("target").canonicalize().unwrap().join("codex-mcp-isolated").join(uuid::Uuid::new_v4().to_string());
        let workspace=home.join("test-workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        std::fs::write(home.join("config.toml"),"# isolated lifecycle test; not a normal Codex profile\n").unwrap();
        let mut api=Rpc::open(&cli,Some(&home)).unwrap();
        api.deadline=Instant::now()+Duration::from_secs(50);
        let mut previous=desired();
        previous["url"]=json!(endpoint);
        previous["enabled_tools"]=json!(&TOOLS[..43]);
        let initial=api.read().unwrap();
        api.write(initial.user_version().unwrap(),previous).unwrap();
        let start:Value=api.call("thread/start",json!({"ephemeral":true,"cwd":workspace})).unwrap();
        let thread=start["thread"]["id"].as_str().expect("isolated thread");
        let discovery=json!({"threadId":thread,"serverName":NAME,"detail":"toolsAndAuthOnly","limit":1});
        let before:McpStatus=api.call("mcpServerStatus/list",discovery.clone()).unwrap();
        assert_eq!(before.data[0].tools.len(),43);
        assert!(!before.data[0].tools.contains_key("managed_dot_lifecycle"));
        let mut next=desired();
        next["url"]=json!(endpoint);
        let current=api.read().unwrap();
        api.write(current.user_version().unwrap(),next).unwrap();
        let _:Value=api.call("config/mcpServer/reload",Value::Null).unwrap();
        let after:McpStatus=api.call("mcpServerStatus/list",discovery).unwrap();
        assert!(after.verifies_agent_chat_catalog());
        let mut call=|name:&str,arguments:Value|->Result<Value>{
            api.call("mcpServer/tool/call",json!({"threadId":thread,"server":NAME,"tool":name,"arguments":arguments}))
        };
        let success=|result:Result<Value>|->Value{
            let wire=result.expect("isolated MCP tool RPC returns");
            assert_ne!(wire["isError"],true,"the scoped tool must succeed through Codex");
            wire["structuredContent"].clone()
        };
        let rejected=|result:Result<Value>|{
            assert!(result.is_err()||result.is_ok_and(|wire|wire["isError"]==true));
        };
        let credential=success(call("managed_pair_controller",json!({"setup_invitation":offer["setup_invitation"]})));
        let list=json!({"controller_token":credential["controller_token"],"action":"list"});
        assert_eq!(success(call("managed_dot_lifecycle",list.clone()))["routes"],json!([]));
        let anchor=store.desktop_reserve_dot_lifecycle(&chat,"gpt-6.2-sol").unwrap();
        let scoped=success(call("managed_dot_lifecycle",list));
        assert_eq!(scoped["routes"].as_array().unwrap().len(),1);
        assert_eq!(scoped["routes"][0]["run_id"],anchor);
        assert_eq!(scoped["routes"][0]["chat_id"],chat);
        let args=|action:&str,expected:Option<&str>,request:Option<&str>,reference:Option<&str>,state:Option<&str>|{
            let mut b=json!({"controller_token":credential["controller_token"],"chat_id":chat,"run_id":anchor,"action":action});
            for (k,v) in [("expected_run_id",expected),("request_id",request),("host_ref",reference),("host_state",state)]{
                if let Some(value)=v {b[k]=json!(value);}
            }
            b
        };
        let status=success(call("managed_dot_lifecycle",args("status",None,None,None,None)));
        assert_eq!(status["local_mcp_connected"],false);
        assert_eq!(status["host_report_independently_verified"],false);
        let mut cross=args("status",None,None,None,None);
        cross["chat_id"]=json!(other);
        rejected(call("managed_dot_lifecycle",cross));
        rejected(call("managed_dot_lifecycle",args("launch_handoff",Some("wrong-generation"),Some("wrong-generation"),None,None)));
        let handed=success(call("managed_dot_lifecycle",args("launch_handoff",Some(&anchor),Some("fixture-launch"),None,None)));
        assert_eq!(handed["host_started"],false);
        assert_eq!(handed["launch"]["run_id"],anchor);
        let replay=success(call("managed_dot_lifecycle",args("launch_handoff",Some(&anchor),Some("fixture-launch"),None,None)));
        assert_eq!(replay["may_launch_again"],false);
        assert!(replay["launch"]["invitation"].is_null());
        rejected(call("managed_dot_lifecycle",args("launch_handoff",Some(&anchor),Some("second-attempt"),None,None)));
        let launch_id=handed["launch"]["invitation_id"].as_str().unwrap();
        let worker=success(call("managed_connect",json!({
            "run_id":anchor,"invitation":handed["launch"]["invitation"],"accept_role":"worker"
        })));
        assert_eq!(worker["run_id"],anchor);
        assert!(worker["assignment"].is_null());
        // The integration deliberately simulates only the external host
        // observations, never launches a model or invokes native host controls.
        let host="fixture-host/exact-old-instance";
        success(call("managed_dot_lifecycle",args("record_host_launch",Some(&anchor),Some(launch_id),Some(host),None)));
        let running=success(call("managed_dot_lifecycle",args("status",None,None,None,None)));
        assert_eq!(running["local_mcp_connected"],true);
        assert_eq!(running["host_report_independently_verified"],false);
        let dispatch=|id:&str, text:&str|json!({"controller_token":credential["controller_token"],"chat_id":chat,
            "run_id":anchor,"action":"send","request_id":id,"text":text});
        let first=success(call("managed_dot_dispatch",dispatch("text-before-stop","Inspect the synthetic task.")));
        assert_eq!(first["state"],"queued");
        let auth=json!({"run_id":anchor,"runtime_token":worker["runtime_token"]});
        let binding=success(call("managed_read_inbox",auth.clone()));
        let mut assigned=auth.clone();
        assigned["assignment_id"]=binding["assignment"]["id"].clone();
        let reply=success(call("managed_read_inbox",assigned.clone()));
        assert_eq!(reply["messages"][0]["id"],first["message_id"]);
        let mut ack=assigned.clone();ack["message_id"]=first["message_id"].clone();
        success(call("managed_ack_message",ack));
        let mut finish=assigned;finish["message_id"]=first["message_id"].clone();
        success(call("managed_finish_task",finish));
        rejected(call("managed_dot_lifecycle",args("request_stop",Some(&anchor),Some("wrong-stop"),Some("fixture-host/other"),None)));
        success(call("managed_dot_lifecycle",args("request_stop",Some(&anchor),Some("fixture-stop"),Some(host),None)));
        rejected(call("managed_dot_lifecycle",args("confirm_host_stop",Some(&anchor),Some("fixture-unknown"),Some(host),Some("unknown"))));
        rejected(call("managed_dot_lifecycle",args("confirm_host_stop",Some(&anchor),Some("fixture-premature"),Some(host),Some("completed"))));
        let event=success(call("managed_read_inbox",auth.clone()));
        assert_eq!(event["server_event"]["kind"],"delegated_graceful_stop_requested");
        assert_eq!(event["server_event"]["host_stopped"],false);
        let disconnected=success(call("managed_disconnect",json!({
            "run_id":anchor,"runtime_token":worker["runtime_token"],"disconnect_reason":"host_ending"
        })));
        assert_eq!(disconnected["host_stopped"],false);
        let confirmed=success(call("managed_dot_lifecycle",args("confirm_host_stop",Some(&anchor),Some("fixture-report-complete"),Some(host),Some("completed"))));
        assert_eq!(confirmed["host_state"],"completed");
        let stopped=success(call("managed_dot_lifecycle",args("status",None,None,None,None)));
        assert_eq!(stopped["local_mcp_connected"],false);
        assert_eq!(stopped["host_report_independently_verified"],false);
        let queued=success(call("managed_dot_dispatch",dispatch("deferred-for-restore","Read the next synthetic task.")));
        assert_eq!(queued["state"],"queued");
        assert!(queued["message_id"].is_null());
        success(call("managed_dot_lifecycle",args("request_restore",Some(&anchor),Some("fixture-restore-request"),Some(host),None)));
        let next=success(call("managed_dot_lifecycle",args("restore_handoff",Some(&anchor),Some("fixture-restore-handoff"),Some(host),None)));
        assert_eq!(next["host_started"],false);
        let replacement=next["launch"]["run_id"].as_str().unwrap();
        assert_ne!(replacement,anchor);
        let live=success(call("managed_connect",json!({
            "run_id":replacement,"invitation":next["launch"]["invitation"],"accept_role":"worker"
        })));
        assert_eq!(live["run_id"],replacement);
        let same_host=success(call("managed_dot_lifecycle",args("record_host_launch",Some(replacement),
            next["launch"]["invitation_id"].as_str(),Some(host),None)));
        assert_eq!(same_host["run_id"],replacement);
        assert_eq!(same_host["host_report_independently_verified"],false);
        let replacement_assigned=json!({"run_id":replacement,"runtime_token":live["runtime_token"],"assignment_id":live["assignment"]["id"]});
        let delivered=success(call("managed_read_inbox",replacement_assigned));
        assert_eq!(delivered["messages"][0]["text"],"Read the next synthetic task.");
        rejected(call("managed_dot_lifecycle",args("request_stop",Some(&anchor),Some("stale-stop"),Some(host),None)));
        task.abort();
        println!("Isolated installed Codex 43 -> 44: paired, exact local launch and replacement connected, scoped host reports and stale-route denials; no real inference or host actions.");
    }

}
