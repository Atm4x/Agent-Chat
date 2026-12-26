use super::{Rpc, installed_cli};
use crate::store::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Request {
    kind: String,
    server: Option<String>,
    environment: Option<String>,
    tool: Option<String>,
    arguments: Option<Value>,
    uri: Option<String>,
    query: Option<String>,
    offset: usize,
    limit: usize,
}
fn own(name: &str) -> bool {
    name.to_ascii_lowercase().replace(['-', '_', ' '], "") == "agentchat"
}
fn recursive(row: &Value) -> bool {
    let name = row["name"].as_str().unwrap_or_default();
    if own(name)
        || row["tools"].get("managed_call_mcp_tool").is_some()
        || row["tools"].get("managed_connect").is_some()
    {
        return true;
    }
    let port = std::env::var("AGENT_CHAT_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8765);
    ["httpUrl", "httpOrigin"].iter().any(|key| {
        row[*key]
            .as_str()
            .and_then(|raw| reqwest::Url::parse(raw).ok())
            .is_some_and(|url| {
                url.port_or_known_default() == Some(port)
                    && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
            })
    })
}
impl Request {
    pub fn parse(name: &str, v: &Value) -> Result<Self> {
        let field = |k: &str| {
            v.get(k)
                .map(|x| {
                    x.as_str()
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_owned)
                        .ok_or_else(|| format!("Invalid {k}"))
                })
                .transpose()
        };
        let server = field("server")?;
        if server.as_deref().is_some_and(own) {
            return Err("Recursive AgentChat target".into());
        }
        let kind = name
            .strip_prefix("managed_")
            .ok_or("Unknown bridge action")?
            .to_owned();
        if !matches!(kind.as_str(), "list_mcp_servers" | "tool_search") && server.is_none() {
            return Err("Missing server".into());
        }
        let num = |key: &str, default: usize, max: usize| {
            v.get(key).map_or(Ok(default), |x| {
                x.as_u64()
                    .filter(|n| *n > 0 && *n <= max as u64)
                    .map(|n| n as usize)
                    .ok_or_else(|| format!("Invalid {key}"))
            })
        };
        if v.get("arguments").is_some_and(|x| !x.is_object()) {
            return Err("arguments must be a JSON object".into());
        }
        Ok(Self {
            kind,
            server,
            environment: field("environment_id")?,
            tool: field("tool")?,
            arguments: v.get("arguments").cloned(),
            uri: field("uri")?,
            query: field("query")?,
            offset: num("offset", 1, 1000000)? - 1,
            limit: num(
                "limit",
                if name == "managed_tool_search" { 8 } else { 25 },
                100,
            )?,
        })
    }
    pub(crate) fn patchable_arguments(&self)->Result<Value>{
        if self.kind!="call_mcp_tool"{return Err("Source is not an external MCP tool call".into());}
        let mut args=json!({"server":self.server,"tool":self.tool,"arguments":self.arguments.clone().unwrap_or_else(||json!({}))});
        if let Some(id)=&self.environment{args["environment_id"]=json!(id);}
        Ok(args)
    }
    pub fn read_only(&self) -> bool {
        self.kind != "call_mcp_tool"
    }
    pub fn label(&self) -> String {
        [
            Some(self.kind.as_str()),
            self.server.as_deref(),
            self.tool.as_deref(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    }
    fn page(&self, items: Vec<Value>) -> Value {
        let total = items.len();
        let end = self.offset + self.limit;
        json!({"total":total,"next_offset":(end<total).then_some(end+1),"items":items.into_iter().skip(self.offset).take(self.limit).collect::<Vec<_>>()})
    }
    fn inventory(&self, rows: &[Value]) -> Result<Value> {
        let mut items = Vec::new();
        let mut ranked = Vec::new();
        let query = self.query.as_deref().unwrap_or("").to_lowercase();
        let terms = query.split_whitespace().collect::<Vec<_>>();
        for row in rows {
            let server = &row["name"];
            let env = &row["environmentId"];
            let tools = row["tools"].as_object();
            match self.kind.as_str(){
                "list_mcp_servers"=>items.push(json!({"server":server,"environment_id":env,"status":row["runtimeStatus"],"tools":tools.map_or(0,|t|t.len()),"capabilities":row["serverCapabilities"],"auth_status":row["authStatus"],"discovery_failed":!row["toolsError"].is_null()})),
                "list_mcp_resources"|"list_mcp_resource_templates"=>{
                    let key=if self.kind=="list_mcp_resources"{"resources"}else{"resourceTemplates"};
                    for entry in row[key].as_array().into_iter().flatten(){
                        items.push(json!({"server":server,"environment_id":env,"resource":entry}));
                    }
                }
                "tool_search"|"list_mcp_tools"=>{
                    if !row["toolsError"].is_null()&&self.server.is_some(){#[cfg(test)] if row["name"]=="fixture"{eprintln!("Synthetic fixture discovery error: {}",row["toolsError"]);}return Err("MCP tool discovery failed".into())}
                    for (name,t) in tools.into_iter().flatten(){
                        let title=format!("{server} {name}").to_lowercase();
                        let desc=t["description"].as_str().unwrap_or_default();
                        let body=desc.to_lowercase();
                        let score=terms.iter().map(|term|if title.contains(term){5}else if body.contains(term){1}else{0}).sum::<usize>();
                        if !terms.is_empty()&&score==0 {continue}
                        let item=json!({"server":server,"environment_id":env,"tool":name,"description":desc,"inputSchema":t["inputSchema"],"outputSchema":t["outputSchema"],"annotations":t["annotations"]});
                        ranked.push((score,item));
                    }
                }
                _=>return Err("Unknown inventory operation".into()),
            }
        }
        ranked.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        items.extend(ranked.into_iter().map(|(_, i)| i));
        Ok(self.page(items))
    }
}
// Local bridge deadlines are independently configurable, never a permission grant.
pub(super) fn startup_timeout_seconds()->u64{timeout_env("AGENT_CHAT_MCP_STARTUP_TIMEOUT_SECONDS",30)}
fn tool_timeout_seconds()->u64{timeout_env("AGENT_CHAT_MCP_TOOL_TIMEOUT_SECONDS",300)}
fn timeout_env(name:&str,default:u64)->u64{std::env::var(name).ok().and_then(|v|v.parse::<u64>().ok()).filter(|v|*v>0&&*v<=86400).unwrap_or(default)}
struct Session {
    rpc: Rpc,
    thread: String,
}
impl Session {
    fn connect(root: &Path, home: Option<&Path>,owner_deadline:Option<Instant>) -> Result<Self> {
        let cli = installed_cli().ok_or("Installed Codex App Server unavailable")?;
        let mut rpc = Rpc::open(&cli, home,owner_deadline).map_err(|e| format!("Codex initialization: {e:?}"))?;
        let start: Value = rpc
            .call("thread/start", json!({"ephemeral":true,"cwd":root}))
            .map_err(|e| format!("Codex temporary thread: {e:?}"))?;
        let thread = start["thread"]["id"]
            .as_str()
            .ok_or("Missing temporary thread id")?
            .to_owned();
        Ok(Self { rpc, thread })
    }
    fn invoke(&mut self, req: &Request, owner_deadline:Option<Instant>, mut admit: impl FnMut() -> Result<()>) -> Result<Value> {
        let bound=|seconds:u64|{let deadline=Instant::now()+Duration::from_secs(seconds);owner_deadline.map_or(deadline,|d|d.min(deadline))};
        self.rpc.deadline = bound(startup_timeout_seconds());
        let mut params = json!({"threadId":self.thread,"limit":32});
        if let Some(server) = &req.server {
            params["serverName"] = json!(server)
        }
        let mut rows = Vec::new();
        loop {
            admit()?;
            let page: Value = self
                .rpc
                .call_guarded("mcpServerStatus/list", params.clone(),&mut admit)
                .map_err(|e| format!("MCP discovery: {e:?}"))?;
            for row in page["data"].as_array().ok_or("Invalid MCP catalog")? {
                if recursive(row)
                    || req
                        .server
                        .as_ref()
                        .is_some_and(|s| row["name"] != s.as_str())
                    || req
                        .environment
                        .as_ref()
                        .is_some_and(|e| row["environmentId"] != e.as_str())
                {
                    continue;
                }
                rows.push(row.clone());
            }
            let Some(cursor) = page["nextCursor"].as_str() else {
                break;
            };
            if params["cursor"] == cursor {
                return Err("Repeated MCP cursor".into());
            }
            params["cursor"] = json!(cursor);
        }
        if req.server.is_some() && rows.is_empty() {
            return Err("MCP server unavailable or recursive".into());
        }
        let call = req.kind == "call_mcp_tool";
        if !call && req.kind != "read_mcp_resource" {
            return req.inventory(&rows);
        }
        self.rpc.deadline = bound(tool_timeout_seconds());
        let [row] = rows.as_slice() else {
            return Err("Select one MCP registration via environment_id".into());
        };
        let mut args = json!({"threadId":self.thread,"server":row["name"]});
        if !row["environmentId"].is_null() {
            args["environmentId"] = row["environmentId"].clone()
        }
        let method = if call {
            let tool = req.tool.as_deref().ok_or("Missing tool name")?;
            if row["tools"].get(tool).is_none() {
                return Err("Tool is absent from the configured MCP catalog".into());
            }
            args["tool"] = json!(tool);
            args["arguments"] = req.arguments.clone().unwrap_or_else(|| json!({}));
            "mcpServer/tool/call"
        } else {
            args["uri"] = json!(req.uri.as_deref().ok_or("Missing resource URI")?);
            "mcpServer/resource/read"
        };
        admit()?;
        let mut value: Value = self.rpc.call_guarded(method, args,&mut admit).map_err(|e| {
            if call {
                format!("MCP call: {e:?}; effects may be unknown. Do not retry automatically.")
            } else {
                format!("MCP read: {e:?}")
            }
        })?;
        if let Some(o) = value.as_object_mut() {
            o.remove("_meta");
        }
        Ok(value)
    }
}
type Slot = Arc<Mutex<Option<Session>>>;
#[derive(Default)]
pub(crate) struct Pool {
    sessions: Arc<Mutex<HashMap<(String, PathBuf), Slot>>>,
    #[cfg(test)]
    pub(crate) home: Mutex<Option<PathBuf>>,
}
impl Pool {
    pub(crate) fn shutdown(&self) {
        let sessions = std::mem::take(&mut *self.sessions.lock().unwrap());
        drop(sessions);
    }
    pub(crate) fn execute(
        &self,
        assignment: &str,
        root: &Path,
        req: &Request,
        owner_timeout:u64,
        mut admit: impl FnMut() -> Result<()>,
    ) -> Result<String> {
        let owner_deadline=(owner_timeout!=0).then(||Instant::now()+Duration::from_secs(owner_timeout));
        let key = (assignment.to_string(), root.to_owned());
        let slot = self
            .sessions
            .lock()
            .unwrap()
            .entry(key.clone())
            .or_default()
            .clone();
        let mut guard = slot.lock().unwrap();
        admit()?;
        if owner_deadline.is_some_and(|d|Instant::now()>=d){return Err("MCP owner timeout elapsed before dispatch; no remote tool called".into());}
        if guard
            .as_mut()
            .is_some_and(|s| s.rpc.child.try_wait().ok().flatten().is_some())
        {
            *guard = None
        }
        if guard.is_none() {
            #[cfg(test)]
            let home = self.home.lock().unwrap().clone();
            #[cfg(not(test))]
            let home: Option<PathBuf> = None;
            let weak = Arc::downgrade(&self.sessions);
            let watched = Arc::downgrade(&slot);
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_secs(60));
                    let (Some(pool), Some(slot)) = (weak.upgrade(), watched.upgrade()) else {
                        break;
                    };
                    let mut pool = pool.lock().unwrap();
                    if Arc::strong_count(&slot) == 2 {
                        pool.remove(&key);
                        break;
                    }
                }
            });
            *guard = Some(Session::connect(root, home.as_deref(),owner_deadline)?);
        }
        let result = guard.as_mut().unwrap().invoke(req, owner_deadline, &mut admit);
        if result.is_err()
            && guard
                .as_mut()
                .unwrap()
                .rpc
                .child
                .try_wait()
                .ok()
                .flatten()
                .is_some()
        {
            *guard = None
        }
        let out = result?.to_string();
        if out.len() > 4 * 1024 * 1024 {
            return Err("MCP result exceeds 4 MiB; narrow the query. A dispatched call may already have completed.".into());
        }
        Ok(out)
    }
}
