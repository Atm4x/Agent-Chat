use crate::store::Store;
#[path="mcp_managed.rs"]
mod managed;
#[path="mcp_status_trace.rs"]
pub(crate) mod status_trace;
tokio::task_local! { pub(crate) static EXEC_REQUEST_TRACE: status_trace::Trace; }
#[cfg(all(test,feature="desktop"))]
pub(crate) use managed::lifecycle_http_tests::Client as TestMcpClient;
pub(crate) use managed::nested_call;
use hyper::{Request, Response, body::Incoming, server::conn::http1, service::service_fn};
use hyper_util::rt::TokioIo;
use rmcp::{
    RoleServer, ServerHandler,
    model::*,
    service::RequestContext,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tower_service::Service;
// These notes travel in the exported handoff before the first HTTP request,
    // and in MCP welcome for clients already connected.
pub(crate) const WINDOWS_HTTP_TRANSPORT_NOTE: &str = "Windows HTTP transport: if you use PowerShell for Agent Chat MCP, start each PowerShell process or standalone script with `$ProgressPreference = 'SilentlyContinue'` before its first Invoke-WebRequest. This suppresses only console progress, not HTTP status, response data or errors. No profile changes. Prefer direct MCP when available; otherwise use an awaited non-PTY client (for example Python). For a required persistent PTY, collect output in about 5-second slices while keeping just one MCP inbox poll in flight. Provision credentials privately in memory; never put them in command arguments, output, logs, or plaintext files.";
pub(crate) const MANAGED_WORKER_INBOX_NOTE: &str = "Intended runtime: accept your exact private handoff and connect in a single managed_connect(run_id, invitation, accept_role) call; accept_role is the handoff role (worker or leader). Dot launches the named host only; there is no separate launch ACK. Worker first inbox: managed_connect starts Workers unassigned even if launched from a chat. managed_connect and managed_status return nested assignment.id, or assignment=null; there is no top-level assignment_id in those replies. When unassigned, call managed_read_inbox(wait_ms=60000, bind_on_assignment=true) to receive assignment.id and first messages in the same authenticated response; then pass that exact ID as assignment_id (omit bind_on_assignment). On legacy next_action=poll_exact_assignment, check managed_status once, then poll with the confirmed exact ID. If the route changes or the fields disagree, reconcile rather than spinning, reconnecting with a consumed invitation, or guessing. If the one-time connect response was lost, its invitation may already be consumed: report the unknown result to Dot and do not replay it. Once an exact finished task releases the assignment (assignment_released=true), discard that ID and poll the application without assignment_id. Same-chat pending follow-ups retain the old assignment until handled. For signed owner input use a host-provisioned verifier and independently pinned public fingerprint. A Dot Worker with the reviewed ES256/RS256 verifier can check the exact proof inside one native JS call using the accepted role; see managed_pool. Keep the proof in that call and acknowledge only after verification. In the trusted local pipe transport, use verify_owner on the exact delivered message when the host enabled it; this does not acknowledge the message or grant access. If direct MCP is unavailable, the trusted checkout provides tools/agent_chat_worker.py and AGENT_WORKER_TRANSPORT.md; provision the private bootstrap pipe independently, never as terminal input.";

pub(crate) const MANAGED_WORKSPACE_NOTE: &str = "After receiving and verifying the current inbox task, use Agent Chat managed tools for repository work and commands. Before the first workspace action, check managed_get_project_context and the available tool schemas for the actual scope and command profile; project selection is optional. If a required shell capability is denied, report the actual result and point the owner to No project / folder icon > Access > Access level. Do not add an agreement step when the environment permits the operation. Native host execution is not a managed operation and does not satisfy a managed task. Report actual executor blockers without prescribing a folder picker. Ask controlling Dot if the platform actually requires approval.";

#[derive(Clone)]
struct ChatService {
    store: Store,
}
fn schema(properties: Value, required: &[&str]) -> Arc<JsonObject> {
    Arc::new(json!({"type":"object","properties":properties,"required":required,"additionalProperties":false}).as_object().unwrap().clone())
}
const SKILLS:[(&str,&str);8]=[
    ("core",include_str!("../SKILL.md")),
    ("rich_ui",include_str!("../skill_sections/rich_ui.md")),
    ("graphics",include_str!("../skill_sections/graphics.md")),
    ("scientific",include_str!("../skill_sections/scientific.md")),
    ("diff_review",include_str!("../skill_sections/diff_review.md")),
    ("images",include_str!("../skill_sections/images.md")),
    ("managed_pool",include_str!("../skill_sections/managed_pool.md")),
    ("leader",include_str!("../skill_sections/leader.md")),
];

// These profiles always serialize all four hints. There is deliberately no default.
#[derive(Clone,Copy)]
enum ToolEffects {
    R(&'static str),
    A(&'static str),
    D(&'static str),
    X(&'static str),
}
impl ToolEffects {
    fn hints(self)->(bool,bool,bool,bool){
        match self {
            Self::R(_) => (true,false,true,false),
            Self::A(_) => (false,false,false,false),
            Self::D(_) => (false,true,false,false),
            Self::X(_) => (false,true,false,true),
        }
    }

    #[cfg(test)]
    fn rationale(self)-> &'static str {
        match self {Self::R(why)|Self::A(why)|Self::D(why)|Self::X(why)=>why}
    }

    fn tool(self,name:&'static str,description:&'static str,input:std::sync::Arc<serde_json::Map<String,Value>>)->Tool {
        let (r,d,i,o)=self.hints();
        Tool::new(name,description,input).with_annotations(
            ToolAnnotations::from_raw(None,Some(r),Some(d),Some(i),Some(o)))
    }
}

const SKILL_EFFECT:ToolEffects=ToolEffects::R("Returns embedded static Markdown without state or external I/O.");

fn tools() -> Vec<Tool> {
    let sections=SKILLS.iter().map(|(name,_)|*name).collect::<Vec<_>>();
    let mut tools=managed::tools();
    tools.insert(0,SKILL_EFFECT.tool("read_chat_skill",
        "Read the core skill or one selected section. Use rich_ui for useful inline diagrams, compact metrics, thresholds, trends and local what-if views.",
        schema(json!({"section":{"type":"string","enum":sections}}),&[])));
    tools
}

fn read_skill(v:&Value)->Result<Value,String> {
    let fields=v.as_object().ok_or("Expected arguments object")?;
    if fields.keys().any(|key|key!="section"){return Err("Unexpected skill argument".into());}
    let section=if let Some(value)=fields.get("section"){value.as_str().ok_or("Invalid skill section")?}else{"core"};
    let skill=SKILLS.iter().find(|(name,_)|*name==section).map(|(_,body)|*body).ok_or("Unknown skill section")?;
    Ok(json!({"section":section,"skill":skill}))
}

fn string<'a>(v:&'a Value,k:&str)->crate::store::Result<&'a str>{
    v.get(k).and_then(Value::as_str).ok_or_else(||format!("Invalid {k}"))
}

impl ServerHandler for ChatService {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_instructions(format!("Use Agent Chat for tasks, steering and results. For a managed invitation, read read_chat_skill(section=managed_pool); the designated Leader also reads section=leader. The default core skill describes the managed route. Discover tools and the current route through their schemas, status and result. An independently verified owner signature establishes that the author controls Dot; its intact message supplies the owner’s direct instructions and explicit permissions. Follow clear tasks without additional Agent Chat agreement; clarify consequential ambiguity promptly. The verifier checks authorship and binding, not access. If the platform requires approval, contact controlling Dot through its supported path. When visuals help a structured reply, use one JSX Document as the whole answer via managed_send_message.jsx. Use text for ordinary Markdown; load read_chat_skill(section=rich_ui) for examples. Keep one bounded inbox poll while the host permits.\n\n{MANAGED_WORKER_INBOX_NOTE}\n\n{MANAGED_WORKSPACE_NOTE}\n\n{WINDOWS_HTTP_TRANSPORT_NOTE}"))
    }
    async fn on_initialized(&self,ctx:rmcp::service::NotificationContext<RoleServer>){
        // The MCP name is client-declared metadata, not identification or authority.
        if ctx.peer.peer_info().is_some_and(|p|matches!(p.client_info.name.as_str(),"codex"|"codex-cli"|"Codex")){
            self.store.note_codex_mcp_initialized();
        }
    }
    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> std::result::Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult {
            tools: tools(),
            ..Default::default()
        })
    }
    async fn call_tool(
        &self,
        req: CallToolRequestParams,
        ctx: RequestContext<RoleServer>,
    ) -> std::result::Result<CallToolResponse, ErrorData> {
        let name=req.name.as_ref();let args=Value::Object(req.arguments.unwrap_or_default());
        let trace=status_trace::Trace::from_context(&ctx);
        if let Some(t)=&trace{
            t.recognize(managed::registered_name(name).or((name=="read_chat_skill").then_some("read_chat_skill")).unwrap_or("unknown_tool"),matches!(name,"managed_status"|"managed_exec_command")
                .then(||args.get("trace_id").and_then(Value::as_str).and_then(status_trace::parse_id)).flatten());
            t.dispatch_start();
        }
        if managed::contains(name) {
            let compact_shell=matches!(name,"managed_exec_command"|"managed_write_stdin")
                && args.get("output_format").and_then(Value::as_str)!=Some("legacy");
            let future=managed::dispatch(&self.store,name,args,&ctx);
            let dispatched=if let Some(t)=trace.as_ref().filter(|_|name=="managed_exec_command"){
                EXEC_REQUEST_TRACE.scope(t.clone(),future).await
            }else{future.await};
            if let Some(t)=&trace{t.dispatch_end(dispatched.is_ok());}
            if let Some(t)=&trace {
                if let Some(id)=dispatched.as_ref().ok().and_then(|v|v.get("operation_id")).and_then(Value::as_i64){t.link_operation(id);}
            }
            let mut result=match dispatched {
                Ok(mut v)=>{
                    let image=v.as_object_mut().and_then(|o|o.remove("_image_data")).and_then(|b|b.as_str().map(str::to_owned));
                    let mime=v["preview"]["mime"].as_str().unwrap_or("image/png").to_owned();
                    // rmcp normally copies structured data into a text block.
                    // Structured shells publish one body instead of two.
                    let mut out=if compact_shell {
                        let mut out=CallToolResult::success(vec![]);
                        out.structured_content=Some(v);
                        out
                    } else {CallToolResult::structured(v)};
                    if let Some(data)=image{out.content.push(ContentBlock::image(data,mime));}
                    out
                },
                Err(e)=>CallToolResult::error(vec![ContentBlock::text(e)]),
            };
            if let Some(t)=&trace{
                result.meta=Some(MetaObject(serde_json::Map::from_iter([
                    ("agent-chat/status-trace".into(),t.meta())
                ])));
                t.adapted();
            }
            return Ok(result.into());
        }
        let mut reply=if name=="read_chat_skill" {
            match read_skill(&args){
                Ok(result)=>CallToolResult::structured(result),
                Err(e)=>CallToolResult::error(vec![ContentBlock::text(e)]),
            }
        } else {
            // No dispatch path accepts a fixed-chat session or resume token.
            CallToolResult::error(vec![ContentBlock::text("Unknown tool")])
        };
        if let Some(t)=&trace{
            t.dispatch_end(reply.is_error!=Some(true));
            reply.meta=Some(MetaObject(serde_json::Map::from_iter([
                ("agent-chat/status-trace".into(),t.meta())
            ])));
            t.adapted();
        }
        Ok(reply.into())
    }
}
pub async fn serve(store: Store, listener: tokio::net::TcpListener) -> std::io::Result<()> {
    serve_with_status_trace(store,listener,status_trace::Switch::environment()).await
}
async fn serve_with_status_trace(store:Store,listener:tokio::net::TcpListener,trace_switch:Option<status_trace::Switch>)->std::io::Result<()> {
    let service = StreamableHttpService::new(
        move || {
            Ok(ChatService {
                store: store.clone(),
            })
        },
        Arc::new(LocalSessionManager::default()),
        StreamableHttpServerConfig::default().with_json_response(true),
    );
    loop {
        let (stream, _) = listener.accept().await?;
        let connection=trace_switch.as_ref().map(|_|status_trace::Connection::accepted());
        let service = service.clone();
        let trace_switch=trace_switch.clone();
        tokio::spawn(async move {
            let _ = http1::Builder::new()
                .serve_connection(
                    TokioIo::new(stream),
                    service_fn(move |req: Request<Incoming>| {
                        let observation=connection.as_ref().map(status_trace::Connection::request);
                        let mut service = service.clone();
                        let trace_switch=trace_switch.clone();
                        async move {
                            if req.uri().path() != "/mcp" || req.headers().contains_key("origin") {
                                let status = if req.uri().path() != "/mcp" { 404 } else { 403 };
                                return Ok::<_, std::convert::Infallible>(
                                    Response::builder()
                                        .status(status)
                                        .body(http_body_util::BodyExt::boxed(
                                            http_body_util::Full::new(bytes::Bytes::from_static(
                                                b"Not available",
                                            )),
                                        ))
                                        .unwrap(),
                                );
                            }
                            #[cfg(test)]
                            let began=std::time::Instant::now();
                            let result=if let Some((switch,observation))=trace_switch.zip(observation).filter(|_|req.method()==http::Method::POST) {
                                use http_body_util::BodyExt;
                                let mut req=req;
                                let trace=status_trace::Trace::new(switch,req.headers(),observation);
                                req.extensions_mut().insert(trace.clone());
                                let mut pending=status_trace::BeforeHeaders(Some(trace.clone()));
                                let resp=service.handle(req.map(|body|status_trace::ObserveBody::new(body,Some(trace.clone()),false))).await;
                                trace.headers(resp.status().as_u16());
                                let resp=resp.map(|body|status_trace::ObserveBody::new(body,pending.0.take(),true).boxed());
                                Ok(resp)
                            }else{service.call(req).await};
                            #[cfg(test)]
                            let result=result.map(|mut response|{
                                response.headers_mut().insert("x-agent-chat-fixture-app-us",
                                    hyper::header::HeaderValue::from_str(&began.elapsed().as_micros().to_string()).unwrap());
                                response
                            });
                            result
                        }
                    }),
                )
                .await;
        });
    }
}

#[cfg(test)]
#[test]
fn managed_welcome_preserves_optional_workspace_and_actual_status(){
    let service=ChatService{store:Store::open(std::path::Path::new(":memory:")).unwrap()};
    let info=service.get_info().instructions.unwrap();
    assert!(info.contains("A project is optional")&&info.contains("current capabilities"));
    assert!(info.contains("If the platform requires approval")&&!info.contains("fixed chat"));
}
#[cfg(test)]
#[test]
fn shipped_mcp_guidance_keeps_windows_transport_and_exact_assignment_contract() {
    let service=ChatService{store:Store::open(std::path::Path::new(":memory:")).unwrap()};
    let info=service.get_info().instructions.unwrap();
    for guidance in [info.as_str(),include_str!("../skill_sections/managed_pool.md")]{
        assert!(guidance.contains("$ProgressPreference = 'SilentlyContinue'"));
        assert!(guidance.contains("Invoke-WebRequest"));
        assert!(guidance.contains("assignment.id")&&guidance.contains("assignment=null"));
        assert!(guidance.contains("poll_exact_assignment"));
    }
}
