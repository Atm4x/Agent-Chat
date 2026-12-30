pub(crate) const MAX_OPERATION_OUTPUT_PAGE:usize=1024*1024;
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
pub(crate) const MANAGED_WORKER_INBOX_NOTE: &str = "A new Worker calls managed_connect(model, slot_id?, wait_ms?) without signed enrollment. Agent Chat binds this authenticated MCP session to its slot; never send run_id, runtime_token or assignment_id as route arguments. A trusted host retaining the previous private transport can resume the exact Worker assignment without owner confirmation. With proof lost, only an exact owner-requested Restore can authorize a replacement transport to recover an unfinished assignment, without a second confirmation; independently verify original messages again. Ordinary fresh connections use exact slot_id or agent_ref metadata; a reserved conversation binds a new assignment, with prior pending messages only as read-only historical context. No old execution authority is inherited. Labels are not authority. Connect can return the exact addressed first inbox without history. Read managed_read_inbox on the same connection for subsequent messages. Neither connection nor delivery grants coding permissions. For signed input report checking first, independently verify the scoped proof with the pinned verifier and exact returned route metadata, then report the actual verdict. A final does not acknowledge newer steering. Missing receipts are not permission to repeat effects.";

pub(crate) const MANAGED_WORKSPACE_NOTE: &str = "After receiving and verifying the current inbox task, use Agent Chat managed tools for repository work and commands. Before the first workspace action, check managed_get_project_context and the available tool schemas for the actual scope and command profile; project selection is optional. If a required shell capability is denied, report the actual result and point the owner to the composer access control > Access level. Do not add an agreement step when the environment permits the operation. Native host execution is not a managed operation and does not satisfy a managed task. Report actual executor blockers without prescribing a folder picker. Ask controlling Dot if the platform actually requires approval.";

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

// Read-only projection of the exact catalog published by list_tools, for the
// local settings page. No MCP transport, model or external server is started.
pub(crate) fn published_tool_descriptions()->std::collections::BTreeMap<String,String>{
    tools().into_iter().filter_map(|tool|Some((tool.name.to_string(),tool.description?.to_string()))).collect()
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
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_instructions("Use Agent Chat for tasks, steering and results. For managed handoffs, start with read_chat_skill(section=managed_pool); Leaders also read section=leader. That skill explains private connection, independent signature verification, exact inbox routing, and the managed workspace. Keep credentials and proofs private. Use managed_send_message.jsx for every reply, with Text or Markdown inside Document for simple replies; see read_chat_skill(section=rich_ui).")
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
        let observed=managed::registered_name(name).or((name=="read_chat_skill").then_some("read_chat_skill"));
        let recorded=observed.filter(|name|self.store.record_mcp_tool_started(name).is_ok());
        let response:std::result::Result<CallToolResponse,ErrorData>=async {
        let trace=status_trace::Trace::from_context(&ctx);
        if let Some(t)=&trace{
            t.recognize(managed::registered_name(name).or((name=="read_chat_skill").then_some("read_chat_skill")).unwrap_or("unknown_tool"),matches!(name,"managed_status"|"managed_exec_command"|"managed_get_operation")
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
                if fixture && name!="managed_connect" {return Ok(());}
                if name=="managed_connect" {
                    let session=key.ok_or("A confirmed MCP transport session is required")?;
                    let a=self.routes.begin(&self.store,session)?;
                    managed::validate_fields(name,&args)?;
                    if args.get("slot_id").is_some_and(|x|x.as_i64().is_none_or(|n|!(1..=crate::pool::SLOT_COUNT).contains(&n))){return Err("Invalid slot_id".into());}
                    if args.get("wait_ms").is_some_and(|x|x.as_u64().is_none_or(|n|n>60_000)){return Err("Invalid wait_ms".into());}
                    let optional=|field|args.get(field).map(|v|v.as_str().ok_or("Invalid metadata")).transpose();
                    let slot=args["slot_id"].as_i64();
                    let model=optional("model")?.unwrap_or("unknown");
                    let (id,auth)=self.store.connect_fresh_worker(model,slot,optional("agent_name")?,None)?;
                    let mut reply=serde_json::to_value(&auth).map_err(|e|e.to_string())?;
                    reply["assignment_id"]=reply["assignment"]["id"].clone();
                    reply["agent_ref"]=json!(id);
                    reply["state"]=json!("connected");
                    reply["device_id"]=json!(self.store.device_id());
                    reply["app_instance_id"]=json!(self.store.instance_id());
                    resumed=Some(reply);
                    attempt=Some(a);
                }
                if name=="managed_reconnect" {
                    let session=key.ok_or("A confirmed MCP transport session is required")?;
                    let a=self.routes.begin(&self.store,session)?;
                    managed::validate_fields(name,&args)?;
                    if args.get("slot_id").is_some_and(|x|x.as_i64().is_none_or(|n|!(1..=crate::pool::SLOT_COUNT).contains(&n))){return Err("Invalid slot_id".into());}
                    if args.get("wait_ms").is_some_and(|x|x.as_u64().is_none_or(|n|n>60_000)){return Err("Invalid wait_ms".into());}
                    let optional=|field|args.get(field).map(|v|v.as_str().ok_or("Invalid metadata")).transpose();
                    let value=self.store.reconnect_worker_slot(args["slot_id"].as_i64(),optional("model")?,optional("agent_name")?)?;
                    resumed=Some(value);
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
                        if name!="managed_disconnect"{b.confirm_contact(&self.store)?;}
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
            let compact_shell=matches!(name,"managed_exec_command"|"managed_write_stdin"|"managed_get_operation");
            let inbox_auth=(name=="managed_read_inbox").then(||inbox_attachments::Auth::from_args(&args)).flatten();
            // Preserve the actual admitted binding, including status (whose
            // public result is runtime-scoped rather than assignment-scoped).
            let steering_route=binding.as_ref().filter(|_|!matches!(name,
                "managed_read_inbox"|"managed_disconnect"
            )).and_then(|b|{
                let a=if name=="managed_status"{b.assignment()}else{Some(args.get("assignment_id")?.as_str()?)};
                Some((inbox_attachments::Auth::from_args(&args)?,a.map(str::to_owned)))
            });
            // A signature reply already identifies its own exact item. Other
            // unacknowledged messages remain eligible even after a lost reply.
            let checking_message=(name=="managed_report_signature_check")
                .then(||args.get("message_id").and_then(Value::as_i64)).flatten();
            let wait_ms=args.get("wait_ms").cloned();
            let outside_work_meta=if args.get("outside_work_aware").and_then(Value::as_bool).unwrap_or(false){None}else{
                match (args.get("run_id").and_then(Value::as_str),args.get("runtime_token").and_then(Value::as_str),args.get("assignment_id").and_then(Value::as_str)){
                    (Some(run),Some(token),Some(assignment))=>Some((run.to_owned(),token.to_owned(),assignment.to_owned())),_=>None
                }
            };
            let mut dispatched=if let Some(value)=resumed{
                Ok(value)
            }else{
                let future=managed::dispatch(&self.store,name,args,&ctx);
                if let Some(t)=trace.as_ref().filter(|_|name=="managed_exec_command"){
                    EXEC_REQUEST_TRACE.scope(t.clone(),future).await
                }else{future.await}
            };
            // Commit the server-owned binding before the first potentially long inbox wait.
            // Cancellation/lost HTTP result must not leave a phantom unbound Worker.
            if matches!(name,"managed_connect"|"managed_reconnect") && let Ok(v)=&dispatched && v["state"]=="connected" {
                let a=attempt.take().expect("validated transport connect attempt");
                if let Err(e)=a.commit(&self.store,v){return Ok(tool_refused(e).into());}
                let first_binding=self.routes.get(key.expect("validated session"));
                dispatched=managed::connect_inbox(&self.store,v.clone(),if v["recovery"].is_object(){None}else{wait_ms.as_ref()},&ctx).await;
                if let (Ok(b),Ok(v))=(first_binding,&dispatched){self.routes.update(key.unwrap(),&b,"managed_read_inbox",v);}
            }
            if let Ok(v)=&mut dispatched && let Some(obj)=v.as_object_mut(){
                let work_tool=matches!(name,"managed_exec_command"|"managed_apply_patch"|"managed_exec"|"managed_wait"|"managed_lsp"|"managed_dap"|"managed_call_mcp_tool"|"managed_write_stdin"|"managed_cancel_operation"|"managed_read_file"|"managed_list_dir"|"managed_search_files"|"managed_view_image"|"managed_publish_artifact"|"managed_read_artifact"|"managed_send_message");
                if work_tool&&let Some((run,token,assignment))=&outside_work_meta{
                    if !self.store.active_work_turn(run,token,assignment).unwrap_or(true){
                        obj.insert("outside_work_warning".into(),json!({"code":"outside_work_turn","message":"This call ran outside an active work turn, so the user may not see it as part of a live turn. The call is recorded. Start or resume a turn with managed_start_work(chat_id?) if this was unintentional; pass outside_work_aware=true to silence this notice.","recorded":true}));
                    }
                }
            }
            if let Some(t)=&trace{t.dispatch_end(dispatched.is_ok());}
            if let Some(t)=&trace {
                if let Some(id)=dispatched.as_ref().ok().and_then(|v|v.get("operation_id")).and_then(Value::as_i64){t.link_operation(id);}
            }
            let mut result=match dispatched {
                Ok(v) if name=="managed_connect" && matches!(v["state"].as_str(),Some("pending_owner"|"declined"))=>CallToolResult::structured(v),
                Ok(mut v) if matches!(name,"managed_read_inbox"|"managed_connect"|"managed_reconnect")=>{
                    let auth=if matches!(name,"managed_connect"|"managed_reconnect"){inbox_attachments::Auth::from_args(&v)}else{inbox_auth};
                    if matches!(name,"managed_connect"|"managed_reconnect"){v.as_object_mut().unwrap().remove("runtime_token");}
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
            if let Some((auth,admitted))=steering_route {
                let successful=result.is_error!=Some(true);
                // Only status may discover a new assignment, using its own
                // freshly validated runtime snapshot. No caller-supplied ID.
                let observed=if name=="managed_status"&&successful {
                    result.structured_content.as_ref().and_then(|v|v["assignment"]["id"].as_str()).map(str::to_owned)
                }else{None};
                let fresh=admitted.is_none()&&observed.is_some();
                let target=admitted.or(observed);
                if let Some(assignment)=target {
                    // Do not turn a rejected signature report into another
                    // route admission. Existing steering-required errors are retained.
                    if name!="managed_report_signature_check"||successful {
                        inbox_attachments::attach_steering(&self.store,auth,&assignment,checking_message,&mut result).await;
                    }
                    if fresh && let (Some(key),Some(b),Some(page))=(key,binding.as_ref(),result.structured_content.as_ref().and_then(|v|v.get("steering_inbox"))) {
                        // Same generation-fenced commit as explicit inbox. A
                        // lost reply is recoverable on this same transport.
                        self.routes.update(key,b,"managed_read_inbox",page);
                    }
                }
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
        }.await;
        if let Some(name)=recorded{
            match &response{
                Ok(CallToolResponse::Complete(result))=>{let _=self.store.record_mcp_tool_finished(name,result.is_error==Some(true));},
                Err(_)=>{let _=self.store.record_mcp_tool_finished(name,true);},
                _=>{}, // Future protocol continuations are not completed responses.
            }
        }
        response
    }
}
#[cfg(test)]
fn session_route_fixture(ctx:&RequestContext<RoleServer>)->bool{
    ctx.extensions.get::<http::request::Parts>()
        .and_then(|p|p.headers.get("x-agent-chat-test-explicit-route"))
        .is_some_and(|v|v=="1")
}
pub(crate) fn validate_managed_fields(name:&str,args:&Value)->crate::store::Result<()>{managed::validate_fields(name,args)}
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
#[cfg(all(test,feature="desktop"))]
#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn local_mcp_usage_counts_real_http_calls_without_payloads(){
    let path=std::env::current_dir().unwrap().join("target").join(format!("mcp-usage-{}.sqlite3",uuid::Uuid::new_v4()));
    let store=Store::open_with_desktop(&path,true).unwrap();
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url=format!("http://{}/mcp",listener.local_addr().unwrap());
    let server=tokio::spawn(serve(store.clone(),listener));
    let mut a=TestMcpClient::connect(url.clone()).await;
    let mut b=TestMcpClient::connect(url).await;
    assert!(store.local_mcp_tool_usage().unwrap().is_empty());
    let (a_result,b_result)=tokio::join!(a.call("read_chat_skill",json!({"section":"managed_pool"})),b.call("read_chat_skill",json!({"section":"core"})));
    assert!(a_result["skill"].is_string()&&b_result["skill"].is_string());
    assert_eq!(a.rpc("tools/call",json!({"name":"read_chat_skill","arguments":{"section":"synthetic-private-arg"}}),false).await["isError"],true);
    assert_eq!(a.rpc("tools/call",json!({"name":"synthetic-unknown-tool","arguments":{}}),false).await["isError"],true);
    assert_eq!(b.rpc("tools/call",json!({"name":"managed_status","arguments":{}}),false).await["isError"],true);
    let actual=store.local_mcp_tool_usage().unwrap();
    assert_eq!(actual.len(),2);
    let skill=&actual["read_chat_skill"];
    assert_eq!((skill.calls,skill.nested_calls,skill.completed,skill.errors),(3,0,2,1));
    assert!(skill.last_used_at>0);
    let status=&actual["managed_status"];
    assert_eq!((status.calls,status.nested_calls,status.completed,status.errors),(1,0,0,1));
    // Explicit MCP session deletion lets detached HTTP/session tasks release
    // their Store clones before the listener is stopped.
    a.close().await;b.close().await;
    server.abort();let _=server.await;drop(store);
    let reopened=Store::open_with_desktop(&path,true).unwrap();
    assert_eq!(reopened.local_mcp_tool_usage().unwrap(),actual);
    drop(reopened);
    // Windows may retain connection handles until detached HTTP tasks finish.
    // Retry only sharing violations, for this exact synthetic fixture, bounded.
    let cleanup_deadline=tokio::time::Instant::now()+Duration::from_secs(5);
    loop {
        match std::fs::remove_file(&path){
            Ok(())=>break,
            Err(e) if cfg!(windows)&&e.raw_os_error()==Some(32)&&tokio::time::Instant::now()<cleanup_deadline=>
                tokio::time::sleep(Duration::from_millis(50)).await,
            Err(e)=>panic!("Synthetic MCP statistics fixture cleanup failed: {e}"),
        }
    }
}
pub async fn serve(store: Store, listener: tokio::net::TcpListener) -> std::io::Result<()> {
    serve_with_status_trace(store,listener,status_trace::Switch::environment()).await
}
// RMCP defaults to five minutes of transport idleness, shorter than the
// application's ordinary Worker wait windows. Keep the opaque transport
// available for reconnection without extending any Worker or device lease.
const MCP_TRANSPORT_IDLE:std::time::Duration=std::time::Duration::from_secs(60*60);
async fn serve_with_status_trace(store:Store,listener:tokio::net::TcpListener,trace_switch:Option<status_trace::Switch>)->std::io::Result<()> {
    serve_with_transport_idle(store,listener,trace_switch,MCP_TRANSPORT_IDLE).await
}
async fn serve_with_transport_idle(store:Store,listener:tokio::net::TcpListener,trace_switch:Option<status_trace::Switch>,idle:std::time::Duration)->std::io::Result<()> {
    let mut manager=LocalSessionManager::default();manager.session_config.keep_alive=Some(idle);
    let routes=session_route::Routes::default();
    let transport_routes=routes.clone();let transport_store=store.clone();
    let service = StreamableHttpService::new(
        move || {
            Ok(ChatService {
                store: store.clone(),
                routes: routes.clone(),
            })
        },
        Arc::new(manager),
        StreamableHttpServerConfig::default().with_json_response(true),
    );
    loop {
        let (stream, _) = listener.accept().await?;
        let connection=trace_switch.as_ref().map(|_|status_trace::Connection::accepted());
        let service = service.clone();
        let trace_switch=trace_switch.clone();
        let transport_routes=transport_routes.clone();let transport_store=transport_store.clone();
        tokio::spawn(async move {
            let _ = http1::Builder::new()
                .serve_connection(
                    TokioIo::new(stream),
                    service_fn(move |req: Request<Incoming>| {
                        let observation=connection.as_ref().map(status_trace::Connection::request);
                        let mut service = service.clone();
                        let trace_switch=trace_switch.clone();
                        let transport_routes=transport_routes.clone();let transport_store=transport_store.clone();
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
                            let deleted_session=(req.method()==http::Method::DELETE).then(||session_route::header_key(req.headers())).flatten();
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
                            if let Some(key)=deleted_session && result.as_ref().is_ok_and(|r|r.status().is_success()) {transport_routes.retire(&transport_store,key);}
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
#[path="mcp_agent_recovery_tests.rs"]
mod agent_recovery_tests;
