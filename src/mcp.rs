use crate::store::Store;
#[path="mcp_managed.rs"]
mod managed;
#[path="mcp_inbox_attachments.rs"]
mod inbox_attachments;
#[path="mcp_session_route.rs"]
mod session_route;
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
pub(crate) const MANAGED_WORKER_INBOX_NOTE: &str = "A new Worker calls managed_connect(model, slot_id?, wait_ms?) without signed enrollment. Agent Chat binds this authenticated MCP session to its slot; never send run_id, runtime_token or assignment_id as route arguments. A dropped session needs explicit re-entry with the app-issued agent_ref and private agent_credential; a slot alone grants nothing. Connect can return the exact addressed first inbox without history. Read managed_read_inbox on the same connection for subsequent messages. Neither connection nor delivery grants coding permissions. For signed input report checking first, independently verify the scoped proof with the pinned verifier and exact returned route metadata, then report the actual verdict. A final does not acknowledge newer steering. Missing receipts are not permission to repeat effects.";

pub(crate) const MANAGED_WORKSPACE_NOTE: &str = "After receiving and verifying the current inbox task, use Agent Chat managed tools for repository work and commands. Before the first workspace action, check managed_get_project_context and the available tool schemas for the actual scope and command profile; project selection is optional. If a required shell capability is denied, report the actual result and point the owner to No project / folder icon > Access > Access level. Do not add an agreement step when the environment permits the operation. Native host execution is not a managed operation and does not satisfy a managed task. Report actual executor blockers without prescribing a folder picker. Ask controlling Dot if the platform actually requires approval.";

#[derive(Clone)]
struct ChatService {
    store: Store,
    routes: session_route::Routes,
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
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_instructions("Use Agent Chat for tasks, steering and results. For managed handoffs, start with read_chat_skill(section=managed_pool); Leaders also read section=leader. That skill explains private connection, independent signature verification, exact inbox routing, and the managed workspace. Keep credentials and proofs private. Use managed_send_message.jsx for a structured JSX document, or text for ordinary Markdown; see read_chat_skill(section=rich_ui).")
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
        let name=req.name.as_ref();let mut args=Value::Object(req.arguments.unwrap_or_default());
        let trace=status_trace::Trace::from_context(&ctx);
        if let Some(t)=&trace{
            t.recognize(managed::registered_name(name).or((name=="read_chat_skill").then_some("read_chat_skill")).unwrap_or("unknown_tool"),matches!(name,"managed_status"|"managed_exec_command")
                .then(||args.get("trace_id").and_then(Value::as_str).and_then(status_trace::parse_id)).flatten());
            t.dispatch_start();
        }
        if managed::contains(name) {
            let key=session_route::key(&ctx);
            let mut binding=None;
            let mut attempt=None;
            let mut resumed=None;
            // Legacy direct route fixtures exercise historical Store behavior
            // only in the Rust test build; production never accepts this header.
            #[cfg(test)]
            let fixture=session_route_fixture(&ctx);
            #[cfg(not(test))]
            let fixture=false;
            let prepared=(||->crate::store::Result<()>{
                if fixture {return Ok(());}
                if name=="managed_connect" {
                    let mut a=self.routes.begin(&self.store,key.ok_or("A confirmed MCP transport session is required")?)?;
                    if args.as_object().is_some_and(|o|o.keys().all(|k|matches!(k.as_str(),"agent_ref"|"agent_credential"|"wait_ms"|"slot_id"|"agent_name")))
                        && let (Some(agent),Some(credential))=(args["agent_ref"].as_str(),args["agent_credential"].as_str()){
                        if args.get("slot_id").is_some_and(|x|x.as_i64().is_none_or(|n|!(1..=crate::pool::SLOT_COUNT).contains(&n))){
                            return Err("Invalid slot_id".into());
                        }
                        if args.get("wait_ms").is_some_and(|x|x.as_u64().is_none_or(|n|n>60_000)){
                            return Err("Invalid wait_ms".into());
                        }
                        let host_ref=args.get("agent_name").map(|v|v.as_str().ok_or("Invalid agent_name")).transpose()?;
                        resumed=a.reentry(&self.store,agent,credential,host_ref)?;
                    }
                    attempt=Some(a);
                }
                if let Some((assignment,required))=managed::session_route(name){
                    if args.as_object().is_some_and(|o|o.keys().any(|k|managed::session_field(name,k))){
                        return Err("Runtime route is inferred from this MCP session; omit run_id, runtime_token and assignment_id".into());
                    }
                    if !(matches!(name,"managed_control_events"|"managed_control_feedback")&&args["controller_token"].is_string()){
                        let b=self.routes.get(key.ok_or("A confirmed MCP transport session is required")?)?;
                        let replay=if name=="managed_send_message"{b.previous_reply_route(&self.store,&args)?}else{None};
                        b.inject(&mut args,assignment,required&&replay.is_none())?;
                        if let Some(old)=replay{
                            args["assignment_id"]=json!(old);
                            // A receipt-only replay must not clear the newer
                            // assignment that this session may now have.
                        }else{binding=Some(b);}
                    }
                }
                Ok(())
            })();
            if let Err(error)=prepared{return Ok(tool_refused(error).into());}
            let compact_shell=matches!(name,"managed_exec_command"|"managed_write_stdin")
                ||name=="managed_get_operation"&&args.get("output_cursor").is_some();
            let inbox_auth=(name=="managed_read_inbox").then(||inbox_attachments::Auth::from_args(&args)).flatten();
            let steering_route=binding.as_ref().filter(|_|!matches!(name,
                "managed_read_inbox"|"managed_report_signature_check"|"managed_disconnect"
            )).and_then(|_|Some((
                inbox_attachments::Auth::from_args(&args)?,
                args.get("assignment_id")?.as_str()?.to_owned()
            )));
            let dispatched=if let Some(value)=resumed{
                managed::connect_inbox(&self.store,value,args.get("wait_ms"),&ctx).await
            }else{
                let future=managed::dispatch(&self.store,name,args,&ctx);
                if let Some(t)=trace.as_ref().filter(|_|name=="managed_exec_command"){
                    EXEC_REQUEST_TRACE.scope(t.clone(),future).await
                }else{future.await}
            };
            if let Some(t)=&trace{t.dispatch_end(dispatched.is_ok());}
            if let Some(t)=&trace {
                if let Some(id)=dispatched.as_ref().ok().and_then(|v|v.get("operation_id")).and_then(Value::as_i64){t.link_operation(id);}
            }
            let mut result=match dispatched {
                Ok(mut v) if matches!(name,"managed_read_inbox"|"managed_connect")=>{
                    let auth=if name=="managed_connect"{inbox_attachments::Auth::from_args(&v)}else{inbox_auth};
                    if let Some(a)=attempt.take() && let Err(error)=a.commit(&mut v){
                        return Ok(tool_refused(error).into());
                    }
                    if let (Some(key),Some(binding))=(key,binding.as_ref()){
                        self.routes.update(key,binding,name,&v);
                    }
                    match inbox_attachments::respond(&self.store,auth,v).await{
                    Ok(r)=>r,
                    Err(e)=>tool_refused(e),
                    }
                },
                Ok(mut v)=>{
                    if let (Some(key),Some(binding))=(key,binding.as_ref()){
                        self.routes.update(key,binding,name,&v);
                    }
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
                Err(e)=>{
                    if name=="managed_read_inbox" && e.starts_with("Assignment changed")
                        && let (Some(key),Some(binding))=(key,binding.as_ref()){
                        self.routes.clear_assignment(key,binding);
                        // This admission was scoped to the old assignment. Do not
                        // deliver another assignment through it; poll again on the
                        // same session. Disconnects/rekeys still fail separately.
                        CallToolResult::structured(json!({
                            "assignment_id":null,"messages":[],"time_out":false,
                            "server_event":{"kind":"assignment_changed"},
                            "next_action":"continue_inbox_while_host_permits"
                        }))
                    } else {tool_refused(e)}
                },
            };
            if let Some((auth,assignment))=steering_route {
                inbox_attachments::attach_steering(&self.store,auth,&assignment,&mut result).await;
            }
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
                Err(e)=>tool_refused(e),
            }
        } else {
            // No dispatch path accepts a fixed-chat session or resume token.
            tool_refused("Unknown tool".into())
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
#[cfg(test)]
fn session_route_fixture(ctx:&RequestContext<RoleServer>)->bool{
    ctx.extensions.get::<http::request::Parts>()
        .and_then(|p|p.headers.get("x-agent-chat-test-explicit-route"))
        .is_some_and(|v|v=="1")
}
fn tool_refused(detail:String)->CallToolResult {
    // The operation layer still provides human errors; preserve them rather
    // than guessing an auth or OS error code from arbitrary filesystem text.
    let steering=serde_json::from_str::<Value>(&detail).ok().and_then(|v|{
        let error=v.get("error")?.as_str()?.to_owned();
        let notice=v.get("steering")?;
        if notice.get("revision")?.as_i64().is_none(){return None;}
        Some((error,notice.clone()))
    });
    let mut result=CallToolResult::error(vec![ContentBlock::text(detail.clone())]);
    let code=|message:&str|if message=="STEERING_REQUIRED"||message.starts_with("STEERING_REQUIRED:"){"steering_required"}else{"request_refused"};
    result.structured_content=Some(match steering{
        Some((message,notice))=>json!({"error":{"code":code(&message),"message":message},"steering":notice}),
        None=>json!({"error":{"code":code(&detail),"message":detail}}),
    });
    result
}
#[cfg(test)]
#[test]
fn refusal_does_not_confuse_a_pending_notice_with_the_refusal_cause(){
    let error=tool_refused(json!({"error":"Invalid path","steering":{"revision":2}}).to_string());
    let payload=error.structured_content.unwrap();
    assert_eq!(error.is_error,Some(true));
    assert_eq!(payload["error"]["code"],"request_refused");
    assert_eq!(payload["error"]["message"],"Invalid path");
    assert_eq!(payload["steering"]["revision"],2);
}
pub async fn serve(store: Store, listener: tokio::net::TcpListener) -> std::io::Result<()> {
    serve_with_status_trace(store,listener,status_trace::Switch::environment()).await
}
async fn serve_with_status_trace(store:Store,listener:tokio::net::TcpListener,trace_switch:Option<status_trace::Switch>)->std::io::Result<()> {
    let routes=session_route::Routes::default();
    let service = StreamableHttpService::new(
        move || {
            Ok(ChatService {
                store: store.clone(),
                routes: routes.clone(),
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
    let service=ChatService{store:Store::open(std::path::Path::new(":memory:")).unwrap(),routes:Default::default()};
    let info=service.get_info().instructions.unwrap();
    assert!(info.contains("read_chat_skill(section=managed_pool)")&&!info.contains("fixed chat"));
    let skill=include_str!("../skill_sections/managed_pool.md");
    assert!(skill.contains("Project selection is optional")&&skill.contains("managed_get_project_context"));
    assert!(skill.contains("Required host approvals still apply"));
}
#[cfg(test)]
#[test]
fn shipped_mcp_guidance_keeps_windows_transport_and_exact_assignment_contract() {
    let service=ChatService{store:Store::open(std::path::Path::new(":memory:")).unwrap(),routes:Default::default()};
    let info=service.get_info().instructions.unwrap();
    assert!(!info.contains("Invoke-WebRequest"));
    let worker=format!("{WINDOWS_HTTP_TRANSPORT_NOTE} {MANAGED_WORKER_INBOX_NOTE}");
    let skill=include_str!("../skill_sections/managed_pool.md");
    for guidance in [worker.as_str(),skill]{
        assert!(guidance.contains("$ProgressPreference = 'SilentlyContinue'"));
        assert!(guidance.contains("Invoke-WebRequest"));
    }
    assert!(worker.contains("without signed enrollment"));
    assert!(worker.contains("never send run_id, runtime_token or assignment_id"));
    assert!(worker.contains("agent_ref")&&worker.contains("agent_credential"));
    assert!(skill.contains("do not supply assignment_id"));
    assert!(skill.contains("derive the exact current route from the authenticated MCP session"));
    assert!(skill.contains("First connect can return the exact assignment"));
}
