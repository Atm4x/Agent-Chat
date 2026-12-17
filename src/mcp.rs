use crate::store::Store;
#[path="mcp_managed.rs"]
mod managed;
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
pub(crate) const MANAGED_WORKER_INBOX_NOTE: &str = "Intended runtime: accept your exact private handoff and connect in a single managed_connect(run_id, invitation, accept_role) call; accept_role is the handoff role (worker or leader). Dot launches the named host only; there is no separate launch ACK. Worker first inbox: managed_connect starts Workers unassigned even if launched from a chat. managed_connect and managed_status return nested assignment.id, or assignment=null; there is no top-level assignment_id in those replies. Pass the exact nested ID as the assignment_id input to managed_read_inbox(wait_ms=60000); omit the field only while unassigned. On next_action=poll_exact_assignment, check managed_status once, then poll with the newly confirmed exact ID. If the route changes or the fields disagree, reconcile rather than spinning, reconnecting with a consumed invitation, or guessing. If the one-time connect response was lost, its invitation may already be consumed: report the unknown result to Dot and do not replay it. Once an exact finished task releases the assignment (assignment_released=true), discard that ID and poll the application without assignment_id. Same-chat pending follow-ups retain the old assignment until handled. If direct MCP is unavailable, the trusted checkout provides tools/agent_chat_worker.py and AGENT_WORKER_TRANSPORT.md; provision the private bootstrap pipe independently, never as terminal input.";

pub(crate) const MANAGED_WORKSPACE_NOTE: &str = "After the first real inbox message, inspect managed_get_project_context once. A project is optional. No selected project means the dedicated ~/.chatagent/workspace when available, never app cwd. Typed files and list_dir('.') see that working folder, not every repository on the PC. An empty listing or directory_not_found is not evidence that the named repo does not exist elsewhere. For a task naming a repo, use a separately authorized native workspace to find its exact location only if the task allows that route. Otherwise ask once for the exact path or a workspace binding; do not loop or bypass a protected-path or MCP-only denial. For MCP commands, use managed_exec_command only if managed_shell is true and the current owner instruction is independently verified. If off, ask once: this chat's folder menu > Access > Enable local commands. This is a persistent chat profile, not a per-task action. It covers the approved starting folder and is distinct from Windows Hello; do not ask for a new Hello unless identity is missing or expired. Ordinary shell is not sandboxed and there is no read-only shell; typed file reads remain limited to the workspace. A PTY changes I/O, not permissions. No native calls outside Agent Chat are recorded in its tool timeline.";

#[derive(Clone)]
struct ChatService {
    store: Store,
}
fn schema(properties: Value, required: &[&str]) -> Arc<JsonObject> {
    Arc::new(json!({"type":"object","properties":properties,"required":required,"additionalProperties":false}).as_object().unwrap().clone())
}
fn auth(mut p: Value) -> Value {
    p["agent_id"] = json!({"type":"string"});
    p["session_token"] = json!({"type":"string"});
    p
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum ToolClass { ReadOnly, Mutation, Control, Managed, Unclassified }
fn tool_class(name:&str)->ToolClass {match name {
    "restore_file_checkpoint"|"apply_patch"|"request_terminal"|"request_local_tool"|"execute_approved_close"|"execute_signed_agent_chat_close"=>ToolClass::Mutation,
    "read_message_image"|"list_operation_permissions"|"get_file_checkpoint"|"read_local_tool_output"|"read_file"|"prepare_diff_review"|"get_project_context"|"get_terminal_environment"|"get_local_tool_result"|"wait_local_tool_result"|"validate_message"|"agent_status"|"message_status"|"owner_capabilities"|"get_owner_message_signing_grant"|"get_owner_message_receipt"|"get_owner_identity_status"|"wait_owner_identity"|"wait_approval"|"get_approval_status"=>ToolClass::ReadOnly,
    "cancel_local_tool"|"ask_question"|"request_operation_permission"|"connect_agent"|"disconnect_agent"|"read_chat_skill"|"read_inbox"|"ack_inbox"|"inbox_status"|"pull_messages"|"wait_message"|"ack_message"|"send_message"|"send_image"|"set_agent_activity"|"request_owner_registration"|"request_owner_message_confirmation"|"request_owner_action_confirmation"|"request_owner_proposal_confirmation"|"request_owner_message_signing"|"request_approval"=>ToolClass::Control,
    n if managed::contains(n)=>ToolClass::Managed,
    _=>ToolClass::Unclassified,
}}
fn read_file_schema() -> Arc<JsonObject> {
    let line = json!({"type":"integer","minimum":1,"maximum":4294967295u64});
    let path = json!({"type":"string","maxLength":1024});
    let mut doc = (*schema(auth(json!({
        "wait_ms":{"type":"integer","minimum":0,"maximum":60000},"request_id":{"type":"string"},
        "path":path,"start_line":line,"end_line":line,
        "files":{"type":"array","minItems":1,"maxItems":16,"items":{"type":"object","properties":{"path":path,"start_line":line,"end_line":line},"required":["path"],"additionalProperties":false}}
    })), &["agent_id","session_token","request_id"])).clone();
    doc.insert("oneOf".into(),json!([{"required":["path"],"not":{"required":["files"]}},{"required":["files"],"not":{"anyOf":[{"required":["path"]},{"required":["start_line"]},{"required":["end_line"]}]}}]));
    Arc::new(doc)
}
fn parse_read_file(v:&Value)->Result<crate::local_tool::Operation,String>{
    use crate::{file_read::ReadSpec,local_tool::Operation};
    if v.as_object().is_none_or(|o|o.keys().any(|k|!["agent_id","session_token","request_id","wait_ms","path","start_line","end_line","files"].contains(&k.as_str()))){return Err("Unexpected read_file argument".into());}
    let files=if let Some(files)=v.get("files"){
        if ["path","start_line","end_line"].iter().any(|k|v.get(*k).is_some()){return Err("Specify path or files, not both".into());}
        let items=files.as_array().filter(|a|!a.is_empty()&&a.len()<=16).ok_or("Read requires 1–16 files")?;
        if items.iter().any(|item|["start_line","end_line"].iter().any(|key|item.get(*key).is_some_and(Value::is_null))){return Err("Invalid line range: null is not a line number".into());}
        serde_json::from_value::<Vec<ReadSpec>>(files.clone()).map_err(|e|format!("Invalid files: {e}"))?
    }else{
        let path=string(v,"path")?.to_owned();
        let read_line=|key:&str|->Result<Option<u32>,String>{v.get(key).map(|n|n.as_u64().and_then(|n|u32::try_from(n).ok()).filter(|n|*n>0).ok_or_else(||format!("Invalid {key}"))).transpose()};
        let start_line=read_line("start_line")?;let end_line=read_line("end_line")?;
        if start_line.is_none()&&end_line.is_none(){return Ok(Operation::ReadFile{path});}
        vec![ReadSpec{path,start_line,end_line}]
    };
    crate::file_read::validate(&files)?;
    Ok(Operation::ReadFiles{files})
}
fn tools() -> Vec<Tool> {
    let mut catalog=vec![
        Tool::new("ask_question","Ask an advisory question with 2–8 distinct answer choices. The owner may choose one or enter a custom answer in the composer. The correlated answer arrives in messages[].question_answer and content in read_inbox or inline steering; it is not operation authorization. Use only when a substantive user decision is useful.",schema(auth(json!({"request_id":{"type":"string"},"question":{"type":"string","maxLength":2048},"options":{"type":"array","minItems":2,"maxItems":8,"items":{"type":"string","maxLength":512}}})), &["agent_id","session_token","request_id","question","options"])),
        Tool::new("request_operation_permission","Only when a genuinely sensitive action needs an explicit user decision not already provided: e.g. stopping a critical service, updating a critical component, or consequential external changes. Give the exact action and why it is necessary. Never use for ordinary reading, editing, creating files, commands or tests within the task. This decision does not execute anything, grant OS access, or satisfy a platform-required authorization. Decisions arrive via inbox.",schema(auth(json!({"request_id":{"type":"string"},"title":{"type":"string","maxLength":160},"reason":{"type":"string","maxLength":1200}})), &["agent_id","session_token","request_id","title","reason"])),
        Tool::new("list_operation_permissions", "Inspect current connection execution policy and explicit sensitive-action decisions for this chat. Does not grant access.",schema(auth(json!({})), &["agent_id","session_token"])),
        Tool::new("read_file", "Read regular UTF-8 project-relative files, no symlinks. path alone preserves raw text (64 KiB); path with inclusive 1-based start_line/end_line, or files=[{path,start_line?,end_line?}] returns a JSON array in call.stdout, with actual ranges, total_lines, per-file errors and next_start_line for truncated ranges. Up to 16 files, 4 MiB scan per file, 64 KiB total JSON. Read-only; permitted with pending inbox. Use a fresh request_id for each new page.",read_file_schema()),
        Tool::new("get_file_checkpoint", "Inspect recorded managed file effects by operation ID; hashes, sizes, paths and certainty, not arbitrary file access.",schema(auth(json!({"checkpoint_id":{"type":"integer","minimum":1}})), &["agent_id","session_token","checkpoint_id"])),
        Tool::new("restore_file_checkpoint", "Restore confirmed managed file changes, with conflict checks and current project write access. Requires clear inbox. Does not rewind shell or model state.",schema(auth(json!({"wait_ms":{"type":"integer","minimum":0,"maximum":60000},"request_id":{"type":"string"},"checkpoint_id":{"type":"integer","minimum":1}})), &["agent_id","session_token","request_id","checkpoint_id"])),
        Tool::new("apply_patch", "Execute a strict bounded Codex-style Add/Update/Delete/Move patch in the trusted local execution connection with clear steering. Same request_id returns the recorded attempt; never replays it.",schema(auth(json!({"wait_ms":{"type":"integer","minimum":0,"maximum":60000},"request_id":{"type":"string"},"patch":{"type":"string","maxLength":24576}})), &["agent_id","session_token","request_id","patch"])),
        Tool::new("inbox_status", "Read compact authenticated queue revision and mutation gate status without delivering messages or acknowledging them.",schema(auth(json!({})), &["agent_id","session_token"])),
        Tool::new("read_inbox", "Read ordered user messages, not just the latest. Check at task start and meaningful checkpoints. When idle or waiting for the user, use wait_ms=60000 (event-driven, wakes immediately on message); repeat only while the host permits. Process and explicitly ACK delivered revisions. Never interpret silence as approval.",schema(auth(json!({"after_revision":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1,"maximum":32,"default":32},"wait_ms":{"type":"integer","minimum":0,"maximum":60000,"default":0},"ack_through_revision":{"type":"integer","minimum":0}})), &["agent_id","session_token"])),
        Tool::new("ack_inbox", "Confirm a continuously delivered and processed inbox prefix. ACK is not permission to execute a command. Newer messages remain pending.",schema(auth(json!({"through_revision":{"type":"integer","minimum":0}})), &["agent_id","session_token","through_revision"])),
        Tool::new("prepare_diff_review", "Import an ordinary unified Git diff with text hunks and supported file metadata from raw patch text, a project-relative patch file, your completed local terminal tool result, or an explicit public GitHub PR URL (exactly one source). GitHub URLs are checked and fetched anonymously; returns a validated agent-ui block without sending a message. Large diffs use immutable chat-scoped snapshots; use storage=snapshot to request one explicitly. Supply notes with path, side, line and text at import.",schema(auth(json!({"title":{"type":"string"},"patch":{"type":"string","maxLength":2097152},"patch_path":{"type":"string","description":"Existing project-relative UTF-8 Git patch file, maximum 2 MiB"},"storage":{"type":"string","enum":["auto","inline","snapshot"]},"notes":{"type":"array","maxItems":256,"items":{"type":"object","properties":{"path":{"type":"string"},"side":{"enum":["old","new"]},"line":{"type":"integer","minimum":1},"text":{"type":"string"}},"required":["path","side","line","text"],"additionalProperties":false}},"tool_message_id":{"type":"integer","minimum":1},"github_url":{"type":"string"},"root":{"type":"string"}})), &["agent_id","session_token","title"])),
        Tool::new("get_project_context", "Read optional project task context and independent local execution availability. No project is required to use Agent Chat tools. Project available refers only to the project; execution reports actual owner trust and working directory. No grants.",schema(auth(json!({})), &["agent_id","session_token"])),
        Tool::new("get_terminal_environment", "Discover local execution availability, native shell, working directory and typed read/write permissions independently of optional project selection. Route local task tools through Agent Chat. This is not a permission grant.", schema(auth(json!({})), &["agent_id","session_token"])),
        Tool::new("request_terminal", "Execute an ordinary task shell command in a trusted local execution connection. No per-call approval. Starting directory is not a sandbox. Long calls return an existing operation ID; timeout waiting does not stop execution.", schema(auth(json!({"wait_ms":{"type":"integer","minimum":0,"maximum":60000},"request_id":{"type":"string"},"command":{"type":"string","maxLength":8192},"timeout_seconds":{"type":"integer","minimum":1,"maximum":600,"default":120}})), &["agent_id","session_token","request_id","command"])),
        Tool::new("request_local_tool", "Execute a typed local operation in a trusted local execution connection. No routine per-call confirmation. Existing owner restrictions and steering still apply.", schema(auth(json!({"wait_ms":{"type":"integer","minimum":0,"maximum":60000},"request_id":{"type":"string"},"operation":{"oneOf":[{"type":"object","properties":{"kind":{"const":"git_status"}},"required":["kind"],"additionalProperties":false},{"type":"object","properties":{"kind":{"const":"git_fetch_origin"}},"required":["kind"],"additionalProperties":false},{"type":"object","properties":{"kind":{"const":"delete_file"},"path":{"type":"string"}},"required":["kind","path"],"additionalProperties":false}]}})), &["agent_id","session_token","request_id","operation"])),
        Tool::new("read_local_tool_output", "Read live or settled stdout/stderr by byte cursor in this authenticated conversation. Optional wait_ms waits for new bytes, settlement or steering; it never stops the command. Follow next_offset; has_more describes currently available bytes, finished describes settlement. wait_reason distinguishes available, finished, capture_limit, capture_error, steering, deadline or snapshot. Live capture is provisional; settled output reports completeness and SHA-256.",schema(auth(json!({"message_id":{"type":"integer","minimum":1},"stream":{"type":"string","enum":["stdout","stderr"]},"offset":{"type":"integer","minimum":0,"default":0},"limit":{"type":"integer","minimum":1,"maximum":32768,"default":16384},"wait_ms":{"type":"integer","minimum":0,"maximum":60000,"default":0}})), &["agent_id","session_token","message_id","stream"])),
        Tool::new("cancel_local_tool", "Request cancellation of an existing operation in this live session. Queued work is cancelled before execution. Running cancellation uses managed Unix process groups or opt-in native Windows Job Objects (preview). WSL running cancellation is unsupported. This does not undo effects or prove detached descendants stopped. A running call with cancel_requested=true is not settled; inspect its final outcome. Cancelling an RPC wait is separate.",schema(auth(json!({"message_id":{"type":"integer","minimum":1}})), &["agent_id","session_token","message_id"])),
        Tool::new("get_local_tool_result", "Read recorded local tool status and bounded previews, including while running. A resumed conversation can inspect previous outcomes but not re-execute them. Use read_local_tool_output for live or settled raw streams; prefer wait_local_tool_result when waiting.",schema(auth(json!({"message_id":{"type":"integer","minimum":1}})), &["agent_id","session_token","message_id"])),
        Tool::new("wait_local_tool_result", "Wait for the recorded local command to finish (up to 120 seconds), or return early on pending steering. wait_reason is finished, steering, deadline or snapshot. Cancelling the wait does not stop the command.",schema(auth(json!({"message_id":{"type":"integer","minimum":1},"timeout_ms":{"type":"integer","minimum":0,"maximum":120000,"default":120000}})), &["agent_id","session_token","message_id"])),
        Tool::new(
            "connect_agent",
            "Connect stable identity; keep resume_token privately for reconnect.",
            schema(
                json!({"agent_id":{"type":"string"},"name":{"type":"string"},"resume_token":{"type":"string"}}),
                &["agent_id", "name"],
            ),
        ),
        Tool::new(
            "pull_messages",
            "Read only latest user message after cursor; acknowledge its exact ID with ack_message. No history.",
            schema(
                auth(json!({"after_id":{"type":"integer","minimum":0}})),
                &["agent_id", "session_token", "after_id"],
            ),
        ),
        Tool::new(
            "send_message",
            "Send a message independently of pull/wait. Validates agent-ui blocks before writing; force=true explicitly permits invalid visual blocks as visible errors. Unique request_id. kind=intermediate or final.",
            schema(
                auth(json!({"text":{"type":"string"},"request_id":{"type":"string"},"kind":{"type":"string","enum":["intermediate","final"]},"force":{"type":"boolean","default":false}})),
                &["agent_id", "session_token", "text", "request_id"],
            ),
        ),
        Tool::new("validate_message", "Dry-run compile all agent-ui blocks in Markdown; returns line diagnostics without saving or sending anything.",schema(auth(json!({"text":{"type":"string"}})), &["agent_id","session_token","text"])),
        Tool::new("read_message_image", "View an immutable user image already attached in this authenticated chat, including clipboard screenshots without a local path. Returns a bounded MCP image preview (up to 1536 px / 2 MiB) and original metadata; no filesystem access or new permission.",schema(auth(json!({"message_id":{"type":"integer","minimum":1}})), &["agent_id","session_token","message_id"])),
        Tool::new("send_image", "Send a local PNG/JPEG/WebP image to the user as an immutable attachment, with optional Markdown caption. Absolute local path; requires trusted local execution (inside project unless host execution enabled); max 16 MiB, 16 megapixels. Unique request_id; never returns image bytes to MCP.", schema(auth(json!({"path":{"type":"string"},"caption":{"type":"string"},"request_id":{"type":"string"},"kind":{"type":"string","enum":["intermediate","final"]}})), &["agent_id","session_token","path","request_id"])),
        Tool::new("set_agent_activity", "Report public activity (not private reasoning). Thinking/working/polling/typing expires after TTL unless refreshed. Idle clears it. Does not imply authorization or a blocked wait.",schema(auth(json!({"state":{"type":"string","enum":["idle","thinking","working","polling","typing"]},"detail":{"type":"string","maxLength":160},"ttl_ms":{"type":"integer","minimum":1000,"maximum":120000}})), &["agent_id","session_token","state"])),
        Tool::new(
            "wait_message",
            "Optional bounded wait, max 120 seconds; only when controller permits.",
            schema(
                auth(
                    json!({"after_id":{"type":"integer","minimum":0},"timeout_ms":{"type":"integer","minimum":0,"maximum":120000}}),
                ),
                &["agent_id", "session_token", "after_id"],
            ),
        ),
        Tool::new(
            "agent_status",
            "Report local observable facts: registered session, blocked inbox wait, active RPCs (including this call), local operations and approvals, last authenticated contact, and explicitly sourced activity. Hidden inference state is unknown.",
            schema(auth(json!({})), &["agent_id", "session_token"]),
        ),
        Tool::new(
            "ack_message",
            "Confirm that you received and read the exact user message returned by pull_messages or wait_message. Idempotent.",
            schema(auth(json!({"message_id":{"type":"integer","minimum":1}})), &["agent_id","session_token","message_id"]),
        ),
        Tool::new(
            "message_status",
            "Check whether your own outgoing message has been opened in the user's conversation.",
            schema(auth(json!({"message_id":{"type":"integer","minimum":1}})), &["agent_id","session_token","message_id"]),
        ),
        Tool::new(
            "disconnect_agent",
            "Disconnect; history persists.",
            schema(auth(json!({})), &["agent_id", "session_token"]),
        ),
        Tool::new("owner_capabilities", "Discover Agent Chat local owner-verification capabilities. Not a Dot or platform authorization.", schema(auth(json!({})), &["agent_id","session_token"])),
        Tool::new("request_owner_registration", "Request Windows Hello proof of possession for an external verifier's fresh challenge. No platform permission; forward evidence to verifier for separate trusted user confirmation.", schema(auth(json!({"audience":{"type":"string"},"verifier_challenge":{"type":"string","description":"32 random bytes, unpadded base64url, generated by the verifier"}})), &["agent_id","session_token","audience","verifier_challenge"])),
        Tool::new("request_owner_message_confirmation", "Request explicit Windows Hello confirmation of the exact user message. External verifier must already pin the key. Not action authorization.", schema(auth(json!({"audience":{"type":"string"},"verifier_challenge":{"type":"string"},"message_id":{"type":"integer","minimum":1}})), &["agent_id","session_token","audience","verifier_challenge","message_id"])),
        Tool::new("request_owner_action_confirmation", "Request a signed receipt for this exact user message and one typed Agent Chat action. Never executes it.", schema(auth(json!({"audience":{"type":"string"},"verifier_challenge":{"type":"string"},"message_id":{"type":"integer","minimum":1},"action":{"type":"object","oneOf":[{"properties":{"kind":{"const":"agent_chat.read_connection_status"},"scope":{"const":"this_agent_session"}},"required":["kind","scope"],"additionalProperties":false},{"properties":{"kind":{"const":"agent_chat.close_gracefully"},"app_instance_id":{"type":"string","format":"uuid"}},"required":["kind","app_instance_id"],"additionalProperties":false}]}})), &["agent_id","session_token","audience","verifier_challenge","message_id","action"])),
        Tool::new("execute_signed_agent_chat_close", "Reserve one independently verified signed close receipt for this app. Respect controller approval; no other action accepted.", schema(auth(json!({"request_id":{"type":"string"},"receipt":{"type":"object"}})), &["agent_id","session_token","request_id","receipt"])),
        Tool::new("request_owner_proposal_confirmation", "Request Windows Hello evidence for the exact proposed tool, target, effects and scalar args. No local or external execution, and no controller permission.", schema(auth(json!({"audience":{"type":"string"},"verifier_challenge":{"type":"string"},"message_id":{"type":"integer","minimum":1},"proposal":{"type":"object","properties":{"tool":{"type":"string"},"target":{"type":"string"},"effect":{"type":"string"},"args":{"type":"object","maxProperties":6,"additionalProperties":{"type":["string","integer","boolean"]}}},"required":["tool","target","effect","args"],"additionalProperties":false}})), &["agent_id","session_token","audience","verifier_challenge","message_id","proposal"])),
        Tool::new("request_owner_message_signing", "Ask the local owner to activate temporary message origin signing for this chat and verifier for at most 3600 seconds from issuance. No operation permissions.", schema(auth(json!({"audience":{"type":"string"},"verifier_challenge":{"type":"string"}})), &["agent_id","session_token","audience","verifier_challenge"])),
        Tool::new("get_owner_message_signing_grant", "Read the live public delegation for your authenticated session. Independently validate a fresh Hello assertion and trusted fingerprint.", schema(auth(json!({})), &["agent_id","session_token"])),
        Tool::new("get_owner_message_receipt", "Read a detached v2 origin receipt for one native user message in this active signing session. Binds exact text, path references, structured answer and image metadata, not operation authorization or arbitrary attached-file contents.", schema(auth(json!({"message_id":{"type":"integer","minimum":1}})), &["agent_id","session_token","message_id"])),
        Tool::new("get_owner_identity_status", "Retrieve session-bound public key and signed identity evidence after local confirmation. proof_ready does NOT mean externally registered.", schema(auth(json!({"request_id":{"type":"string"}})), &["agent_id","session_token","request_id"])),
        Tool::new("wait_owner_identity", "Wait for identity evidence up to 120 seconds. External trust and platform permissions remain separate.", schema(auth(json!({"request_id":{"type":"string"},"timeout_ms":{"type":"integer","minimum":0,"maximum":120000}})), &["agent_id","session_token","request_id"])),
        Tool::new("request_approval", "Request explicit local owner approval for one typed action on this Agent Chat instance. Cannot approve or select a key.", schema(auth(json!({"action":{"type":"object","properties":{"kind":{"const":"agent_chat.close_gracefully"},"app_instance_id":{"type":"string"}},"required":["kind","app_instance_id"],"additionalProperties":false}})), &["agent_id","session_token","action"])),
        Tool::new("wait_approval", "Wait for an owner decision (up to 120 seconds); separate from chat listening. Not a platform authorization.", schema(auth(json!({"request_id":{"type":"string"},"timeout_ms":{"type":"integer","minimum":0,"maximum":120000}})), &["agent_id","session_token","request_id"])),
        Tool::new("get_approval_status", "Read local approval state for your current session. Does not confer platform authorization.", schema(auth(json!({"request_id":{"type":"string"}})), &["agent_id","session_token","request_id"])),
        Tool::new("execute_approved_close", "Reserve a previously locally approved graceful close of this Agent Chat instance once. Never use as a substitute for controller permission.", schema(auth(json!({"request_id":{"type":"string"}})), &["agent_id","session_token","request_id"])),
        Tool::new(
            "read_chat_skill",
            "Read core rules by default. Choose a section when useful: rich_ui has native charts, compact metrics, diagrams and local interactive replies.",
            schema(json!({"section":{"enum":["core","rich_ui","graphics","scientific","diff_review","images","terminal","owner_identity","managed_pool","leader"]}}), &[]),
        ),
    ];
    catalog.extend(managed::tools());
    catalog
}
fn string<'a>(v: &'a Value, k: &str) -> crate::store::Result<&'a str> {
    v.get(k)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("Invalid {k}"))
}
fn operation_wait(v:&Value,default:u64)->crate::store::Result<u64>{match v.get("wait_ms"){Some(n)=>n.as_u64().filter(|n|*n<=60000).ok_or_else(||"Invalid wait_ms".into()),None=>Ok(default)}}
impl ChatService {
    async fn await_local_tool(&self,id:&str,t:&str,mid:i64,ms:u64,ctx:&RequestContext<RoleServer>)->crate::store::Result<Value>{
        let deadline=tokio::time::Instant::now()+Duration::from_millis(ms);let notify=self.store.notifier();
        loop {
            let wake=notify.notified();tokio::pin!(wake);wake.as_mut().enable();
            let call=self.store.local_tool_result(id,t,mid)?;
            let finished=!matches!(call.status.as_str(),"pending"|"queued"|"running");
            let reason=if finished{Some("finished")}else if self.store.authenticated_inbox(id,t)?.pending(){Some("steering")}else if tokio::time::Instant::now()>=deadline{Some(if ms==0{"snapshot"}else{"deadline"})}else{None};
            if let Some(reason)=reason{return Ok(json!({"message_id":mid,"call":call,"finished":finished,"wait_reason":reason}));}
            tokio::select!{_=ctx.ct.cancelled()=>return Err("Wait cancelled; local operation was not stopped".into()),_=tokio::time::sleep_until(deadline)=>{},_=&mut wake=>{}}
        }
    }
    async fn dispatch(&self, name: &str, v: Value, ctx: &RequestContext<RoleServer>) -> crate::store::Result<Value> {
        if name == "read_chat_skill" {
            if v.as_object().is_none_or(|o|o.keys().any(|k|k!="section")){return Err("Unexpected skill argument".into());}
            let section=match v.get("section"){None=>"core",Some(v)=>v.as_str().ok_or("Invalid section")?};
            let skill=match section{"core"=>include_str!("../SKILL.md"),"rich_ui"=>include_str!("../skill_sections/rich_ui.md"),"graphics"=>include_str!("../skill_sections/graphics.md"),"scientific"=>include_str!("../skill_sections/scientific.md"),"diff_review"=>include_str!("../skill_sections/diff_review.md"),"images"=>include_str!("../skill_sections/images.md"),"terminal"=>include_str!("../skill_sections/terminal.md"),"owner_identity"=>include_str!("../skill_sections/owner_identity.md"),"managed_pool"=>include_str!("../skill_sections/managed_pool.md"),"leader"=>include_str!("../skill_sections/leader.md"),_=>return Err("Unknown skill section".into())};
            return Ok(json!({"section":section,"skill":skill}));
        }
        let id = string(&v, "agent_id")?;
        if name == "connect_agent" {
            self.store.require_app_running()?;
            let credentials=self.store.connect(id,string(&v,"name")?,v.get("resume_token").and_then(Value::as_str))?;
            let mut result=serde_json::to_value(&credentials).map_err(|e|e.to_string())?;
            result["workspace"]=self.store.terminal_environment(id,&credentials.session_token).unwrap_or_else(|reason|json!({"enabled":false,"project_required":false,"reason":reason}));
            return Ok(result);
        }
        let t = string(&v, "session_token")?;
        if let Some(signal)=self.store.app_shutdown_signal(){
            self.store.check_session(id,t)?;return Ok(signal);
        }
        match name {
            "inbox_status"=>{if v.as_object().is_none_or(|o|o.keys().any(|k|!["agent_id","session_token"].contains(&k.as_str()))){return Err("Unexpected inbox status argument".into());}self.store.inbox_status(id,t)},
            "read_inbox"=>{
                if v.as_object().is_none_or(|o|o.keys().any(|k|!["agent_id","session_token","after_revision","limit","wait_ms","ack_through_revision"].contains(&k.as_str()))){return Err("Unexpected inbox argument".into());}
                let nonnegative=|k:&str|->crate::store::Result<Option<i64>>{v.get(k).filter(|n|!n.is_null()).map(|n|n.as_i64().filter(|n|*n>=0).ok_or_else(||format!("Invalid {k}"))).transpose()};
                let cursor=nonnegative("after_revision")?;let limit=nonnegative("limit")?.unwrap_or(32);let wait=nonnegative("wait_ms")?.unwrap_or(0);let mut ack=nonnegative("ack_through_revision")?;
                if !(1..=32).contains(&limit)||wait>60000{return Err("Invalid inbox limit or wait_ms".into());}
                let deadline=tokio::time::Instant::now()+Duration::from_millis(wait as u64);let notify=self.store.notifier();let mut guard=None;
                loop{
                    let wake=notify.notified();tokio::pin!(wake);wake.as_mut().enable();
                    if let Some(signal)=self.store.app_shutdown_signal(){self.store.check_session(id,t)?;return Ok(signal);}
                    let mut page=self.store.inbox_page(id,t,cursor,limit as usize,ack.take(),true)?;
                    if page["pending"]==true||tokio::time::Instant::now()>=deadline{page["timed_out"]=json!(wait>0&&page["pending"]==false);if page["timed_out"]==true{self.store.audit_inbox(id,t,"inbox.wait_timeout","")?;}return Ok(page);}
                    if guard.is_none(){guard=Some(self.store.begin_wait_until(id,t,deadline.into_std())?);}
                    tokio::select!{_=ctx.ct.cancelled()=>return Err("Wait cancelled; inbox retained".into()),_=tokio::time::sleep_until(deadline)=>{},_=&mut wake=>{}}
                }
            },
            "ack_inbox"=>{if v.as_object().is_none_or(|o|o.keys().any(|k|!["agent_id","session_token","through_revision"].contains(&k.as_str()))){return Err("Unexpected ACK argument".into());}self.store.ack_inbox(id,t,v.get("through_revision").and_then(Value::as_i64).ok_or("Invalid through_revision")?)},
            "get_project_context"=>{if v.as_object().is_none_or(|o|o.keys().any(|k|!["agent_id","session_token"].contains(&k.as_str()))){return Err("Unexpected project context argument".into());}let execution=self.store.terminal_environment(id,t)?;let mut project=execution["project"].clone();project["project_required"]=json!(false);project["execution"]=execution;Ok(project)},
            "ask_question"=>{if v.as_object().is_none_or(|o|o.keys().any(|k|!["agent_id","session_token","request_id","question","options"].contains(&k.as_str()))){return Err("Unexpected question argument".into());}let options:Vec<String>=serde_json::from_value(v.get("options").cloned().ok_or("Missing options")?).map_err(|e|e.to_string())?;serde_json::to_value(self.store.ask_question(id,t,string(&v,"request_id")?,string(&v,"question")?,options)?).map_err(|e|e.to_string())},
            "request_operation_permission"=>{if v.as_object().is_none_or(|o|o.keys().any(|k|!["agent_id","session_token","request_id","title","reason"].contains(&k.as_str()))){return Err("Unexpected permission argument".into());}serde_json::to_value(self.store.request_operation_permission(id,t,string(&v,"request_id")?,string(&v,"title")?,string(&v,"reason")?)?).map_err(|e|e.to_string())},
            "list_operation_permissions"=>{if v.as_object().is_none_or(|o|o.keys().any(|k|! ["agent_id","session_token"].contains(&k.as_str()))){return Err("Unexpected permission argument".into());}serde_json::to_value(self.store.operation_access(id,t)?).map_err(|e|e.to_string())},
            "get_terminal_environment"=>self.store.terminal_environment(id,t),
            "read_file"=>{let op=parse_read_file(&v)?;let wait=operation_wait(&v,3000)?;let (mid,_)=self.store.request_local_tool(id,t,string(&v,"request_id")?,op)?;self.await_local_tool(id,t,mid,wait,ctx).await},
            "get_file_checkpoint"=>{let mid=v.get("checkpoint_id").and_then(Value::as_i64).filter(|x|*x>0).ok_or("Invalid checkpoint_id")?;self.store.get_file_checkpoint(id,t,mid)},
            "restore_file_checkpoint"=>{if v.as_object().is_none_or(|o|o.keys().any(|k|!["agent_id","session_token","request_id","wait_ms","checkpoint_id"].contains(&k.as_str()))){return Err("Unexpected restore argument".into());}let checkpoint_id=v.get("checkpoint_id").and_then(Value::as_i64).filter(|x|*x>0).ok_or("Invalid checkpoint_id")?;let wait=operation_wait(&v,3000)?;let (mid,_)=self.store.request_local_tool(id,t,string(&v,"request_id")?,crate::local_tool::Operation::RestoreCheckpoint{checkpoint_id})?;self.await_local_tool(id,t,mid,wait,ctx).await},
            "apply_patch"=>{if v.as_object().is_none_or(|o|o.keys().any(|k|!["agent_id","session_token","request_id","wait_ms","patch"].contains(&k.as_str()))){return Err("Unexpected patch argument".into());}let op=crate::local_tool::Operation::ApplyPatch{patch:string(&v,"patch")?.into()};let wait=operation_wait(&v,3000)?;let (mid,_)=self.store.request_local_tool(id,t,string(&v,"request_id")?,op)?;self.await_local_tool(id,t,mid,wait,ctx).await},
            "request_terminal"=>{
                if v.as_object().is_none_or(|o|o.keys().any(|k|!["agent_id","session_token","request_id","wait_ms","command","timeout_seconds"].contains(&k.as_str()))){return Err("Unexpected terminal argument".into());}
                let command=string(&v,"command")?.to_owned();
                let timeout_seconds=match v.get("timeout_seconds"){Some(n)=>n.as_u64().ok_or("Invalid timeout_seconds")?,None=>120};
                crate::terminal::validate(&command,timeout_seconds)?;
                let op=self.store.terminal_operation(id,t,string(&v,"request_id")?,command,timeout_seconds)?;
                let wait=operation_wait(&v,1000)?;let (mid,_)=self.store.request_local_tool(id,t,string(&v,"request_id")?,op)?;
                self.await_local_tool(id,t,mid,wait,ctx).await
            },
            "request_local_tool"=>{if v.as_object().is_none_or(|o|o.keys().any(|k|!["agent_id","session_token","request_id","wait_ms","operation"].contains(&k.as_str()))){return Err("Unexpected local tool argument".into());}let op=serde_json::from_value(v.get("operation").cloned().ok_or("Missing operation")?).map_err(|e|e.to_string())?;if matches!(op,crate::local_tool::Operation::Terminal{..}|crate::local_tool::Operation::ApplyPatch{..}|crate::local_tool::Operation::RestoreCheckpoint{..}|crate::local_tool::Operation::ReadFile{..}|crate::local_tool::Operation::ReadFiles{..}){return Err("Use request_terminal, read_file or apply_patch".into());}let wait=operation_wait(&v,3000)?;let (mid,_)=self.store.request_local_tool(id,t,string(&v,"request_id")?,op)?;self.await_local_tool(id,t,mid,wait,ctx).await},
            "read_local_tool_output"=>{
                if v.as_object().is_none_or(|o|o.keys().any(|k|!["agent_id","session_token","message_id","stream","offset","limit","wait_ms"].contains(&k.as_str()))){return Err("Unexpected output argument".into());}
                let number=|key:&str,default:u64|->crate::store::Result<usize>{let n=match v.get(key){None=>default,Some(n)=>n.as_u64().ok_or_else(||format!("Invalid {key}"))?};usize::try_from(n).map_err(|_|format!("Invalid {key}"))};
                let mid=v.get("message_id").and_then(Value::as_i64).filter(|x|*x>0).ok_or("Invalid message_id")?;
                let stream=string(&v,"stream")?;let offset=number("offset",0)?;let limit=number("limit",16384)?;
                let ms=operation_wait(&v,0)?;let deadline=tokio::time::Instant::now()+Duration::from_millis(ms);let notify=self.store.notifier();
                loop {
                    let wake=notify.notified();tokio::pin!(wake);wake.as_mut().enable();
                    let mut page=self.store.read_local_tool_output(id,t,mid,stream,offset,limit)?;
                    let reason=if page["finished"]==true{Some("finished")}
                    else if page["next_offset"].as_u64().unwrap_or(0)>offset as u64{Some("available")}
                    else if page["available_bytes"].as_u64()==Some(crate::local_tool::MAX_STREAM_BYTES as u64){Some("capture_limit")}
                    else if page["capture"]["limitation"]=="pipe_read_error"{Some("capture_error")}
                    else if self.store.authenticated_inbox(id,t)?.pending(){Some("steering")}
                    else if tokio::time::Instant::now()>=deadline{Some(if ms==0{"snapshot"}else{"deadline"})}else{None};
                    if let Some(reason)=reason{page["timed_out"]=json!(reason=="deadline");page["wait_reason"]=json!(reason);return Ok(page);}
                    tokio::select!{_=ctx.ct.cancelled()=>return Err("Output wait cancelled; local operation was not stopped".into()),_=tokio::time::sleep_until(deadline)=>{},_=&mut wake=>{}}
                }
            },
            "prepare_diff_review"=>{
                if v.as_object().is_none_or(|o|o.keys().any(|k|!["agent_id","session_token","title","patch","patch_path","tool_message_id","github_url","root","storage","notes"].contains(&k.as_str()))){return Err("Unexpected diff review argument".into());}
                self.store.check_session(id,t)?;
                let title=string(&v,"title")?;
                let (raw,root,source_url)=match (v.get("patch"),v.get("tool_message_id"),v.get("github_url"),v.get("patch_path")){
                    (Some(p),None,None,None)=>(p.as_str().ok_or("Invalid patch")?.to_owned(),v.get("root").map(|r|r.as_str().ok_or("Invalid root").map(str::to_owned)).transpose()?,None),
                    (None,Some(m),None,None)=>{if v.get("root").is_some(){return Err("Tool result determines root".into());}let mid=m.as_i64().filter(|x|*x>0).ok_or("Invalid tool_message_id")?;let (stdout,root)=self.store.terminal_review_source(id,t,mid)?;(stdout,Some(root),None)},
                    (None,None,Some(url),None)=>{if v.get("root").is_some(){return Err("GitHub source has no local root".into());}let (raw,web)=crate::github_diff::fetch(url.as_str().ok_or("Invalid github_url")?).await?;(raw,None,Some(web))},
                    (None,None,None,Some(path))=>{
                        if v.get("root").is_some(){return Err("Patch file uses the locally selected project root".into());}
                        let context=self.store.execution_context(id,t)?;if !context.available{return Err(context.detail.unwrap_or_else(||"Execution directory unavailable".into()));}
                        let root=context.root.ok_or("Missing execution root")?;let epoch=self.store.authorize_patch_read(id,t,&root)?;let file=path.as_str().ok_or("Invalid patch_path")?.to_owned();let base=std::path::PathBuf::from(&root);
                        let raw=tokio::task::spawn_blocking(move||crate::project_context::read_review_patch(&base,&file)).await.map_err(|_|"Patch import worker failed")??;
                        let current=self.store.execution_context(id,t)?;if !current.available||current.root.as_deref()!=Some(&root)||self.store.authorize_patch_read(id,t,&root)?!=epoch{return Err("Project changed during patch import".into());}
                        (raw,Some(root),None)
                    },
                    _=>return Err("Exactly one patch, patch_path, tool_message_id or github_url required".into()),
                };
                let storage=match v.get("storage"){None=>"auto",Some(s)=>s.as_str().filter(|s|matches!(*s,"auto"|"inline"|"snapshot")).ok_or("Invalid storage mode")?};
                let notes:Vec<crate::workspace_model::ImportNote>=match v.get("notes"){None=>vec![],Some(n)=>serde_json::from_value(n.clone()).map_err(|e|e.to_string())?};
                let mut spec=crate::workspace_model::import_snapshot_patch(title,root,&raw)?;spec.source_url=source_url;spec.attach_notes(notes)?;self.store.check_session(id,t)?;
                if storage!="snapshot"&&spec.validate().is_ok(){
                    let node=json!({"type":"diff","spec":spec});let text=format!("```agent-ui\n{}\n```",node);
                    let report=crate::message_format::validate(&text);if report.valid{return Ok(json!({"node":node,"text":text,"validation":report,"storage":"inline"}));}
                }
                if storage=="inline"{return Err("Diff exceeds inline message budget; use auto or snapshot".into());}
                let snapshot_id=self.store.save_diff_snapshot(id,t,&spec)?;let summaries=spec.manifest()?.files;
                let node=json!({"type":"diff_ref","snapshot_id":snapshot_id});let text=format!("```agent-ui\n{}\n```",node);
                let report=self.store.validate_message(id,t,&text)?;if !report.valid{return Err(serde_json::to_string(&report).map_err(|e|e.to_string())?);}
                Ok(json!({"node":node,"text":text,"validation":report,"storage":"snapshot","snapshot_id":snapshot_id,"files":summaries}))
            },
            "cancel_local_tool"=>{if v.as_object().is_none_or(|o|o.keys().any(|k|!["agent_id","session_token","message_id"].contains(&k.as_str()))){return Err("Unexpected cancellation argument".into());}let mid=v.get("message_id").and_then(Value::as_i64).filter(|x|*x>0).ok_or("Invalid message_id")?;Ok(json!({"message_id":mid,"call":self.store.cancel_local_tool(id,t,mid)?}))},
            "get_local_tool_result"=>{let mid=v.get("message_id").and_then(Value::as_i64).filter(|x|*x>0).ok_or("Invalid message_id")?;Ok(json!({"message_id":mid,"call":self.store.local_tool_result(id,t,mid)?}))},
            "wait_local_tool_result"=>{
                if v.as_object().is_none_or(|o|o.keys().any(|k|! ["agent_id","session_token","message_id","timeout_ms"].contains(&k.as_str()))){return Err("Unexpected wait argument".into());}
                let mid=v.get("message_id").and_then(Value::as_i64).filter(|x|*x>0).ok_or("Invalid message_id")?;
                let ms=match v.get("timeout_ms"){Some(n)=>n.as_u64().filter(|n|*n<=120000).ok_or("Invalid timeout_ms")?,None=>120000};
                self.await_local_tool(id,t,mid,ms,ctx).await
            },
            "request_owner_message_signing" | "get_owner_message_signing_grant" | "get_owner_message_receipt" => {
                let extras:&[&str]=match name{
                    "request_owner_message_signing"=>&["audience","verifier_challenge"],
                    "get_owner_message_receipt"=>&["message_id"],
                    _=>&[],
                };
                if v.as_object().is_none_or(|o|o.keys().any(|k|k!="agent_id"&&k!="session_token"&&!extras.contains(&k.as_str()))){return Err("Unexpected signing argument".into())}
                match name {
                    "request_owner_message_signing"=>serde_json::to_value(self.store.request_message_signing(id,t,string(&v,"audience")?,string(&v,"verifier_challenge")?)?).map_err(|e|e.to_string()),
                    "get_owner_message_signing_grant"=>{let grant=self.store.message_signing_grant(id,t)?;let expires_at=grant.as_ref().map(|g|g.request.issued_at.saturating_add(crate::message_signing::GRANT_SECONDS));Ok(json!({"delegation":grant,"expires_at":expires_at}))},
                    _=>{
                        let mid=v.get("message_id").and_then(Value::as_i64).filter(|x|*x>0).ok_or("Invalid message_id")?;
                        Ok(json!({"receipt":self.store.owner_message_receipt(id,t,mid)?}))
                    }
                }
            }
            "execute_signed_agent_chat_close" => {
                if v.as_object().is_none_or(|o|o.keys().any(|k| !["agent_id","session_token","request_id","receipt"].contains(&k.as_str()))) {return Err("Unexpected signed close argument".into())}
                let receipt=serde_json::from_value(v.get("receipt").cloned().ok_or("Missing signed receipt")?).map_err(|e|e.to_string())?;
                let row=self.store.reserve_message_close(id,t,string(&v,"request_id")?,&receipt)?;
                serde_json::to_value(row).map_err(|e|e.to_string())
            }
            "request_owner_proposal_confirmation" => {
                if v.as_object().is_none_or(|o|o.keys().any(|k| !["agent_id","session_token","audience","verifier_challenge","message_id","proposal"].contains(&k.as_str()))) {return Err("Unexpected proposal argument".into())}
                let mid=v.get("message_id").and_then(Value::as_i64).filter(|x|*x>0).ok_or("Invalid message_id")?;
                let proposal=serde_json::from_value(v.get("proposal").cloned().ok_or("Missing proposal")?).map_err(|e|e.to_string())?;
                let r=self.store.request_proposal_identity(id,t,string(&v,"audience")?,string(&v,"verifier_challenge")?,mid,proposal)?;
                serde_json::to_value(r).map_err(|e|e.to_string())
            }
            "request_owner_action_confirmation" => {
                if v.as_object().is_none_or(|o|o.keys().any(|k| !["agent_id","session_token","audience","verifier_challenge","message_id","action"].contains(&k.as_str()))) {return Err("Unexpected action argument".into())}
                let mid=v.get("message_id").and_then(Value::as_i64).filter(|x|*x>0).ok_or("Invalid message_id")?;
                let action=serde_json::from_value(v.get("action").cloned().ok_or("Missing action")?).map_err(|e|e.to_string())?;
                let r=self.store.request_action_identity(id,t,string(&v,"audience")?,string(&v,"verifier_challenge")?,mid,action)?;
                serde_json::to_value(r).map_err(|e|e.to_string())
            }
            "request_owner_registration" | "request_owner_message_confirmation" => {
                let confirm=name=="request_owner_message_confirmation";
                if v.as_object().is_none_or(|o|o.keys().any(|k| !["agent_id","session_token","audience","verifier_challenge"].contains(&k.as_str()) && !(confirm && k=="message_id"))) {return Err("Unexpected identity argument".into())}
                let message=if confirm{Some(v.get("message_id").and_then(Value::as_i64).filter(|x|*x>0).ok_or("Invalid message_id")?)}else{None};
                let r=self.store.request_identity(id,t,string(&v,"audience")?,string(&v,"verifier_challenge")?,message)?;
                serde_json::to_value(r).map_err(|e|e.to_string())
            }
            "get_owner_identity_status" | "wait_owner_identity" => {
                let wait=name=="wait_owner_identity";
                if v.as_object().is_none_or(|o|o.keys().any(|k| !["agent_id","session_token","request_id"].contains(&k.as_str()) && !(wait && k=="timeout_ms"))) {return Err("Unexpected identity argument".into())}
                let rid=string(&v,"request_id")?;let ms=if wait{v.get("timeout_ms").and_then(Value::as_u64).unwrap_or(120000).min(120000)}else{0};
                let deadline=tokio::time::Instant::now()+Duration::from_millis(ms);let notify=self.store.notifier();
                loop {let wake=notify.notified();tokio::pin!(wake);wake.as_mut().enable();let r=self.store.identity_status(id,t,rid)?;
                    if r.status!="pending"||self.store.authenticated_inbox(id,t)?.pending()||tokio::time::Instant::now()>=deadline{return serde_json::to_value(r).map_err(|e|e.to_string())}
                    let expiry=Duration::from_secs(r.request.expires_at.saturating_sub(crate::approval::now()).max(1));
                    tokio::select!{_=ctx.ct.cancelled()=>return Err("Wait cancelled".into()),_=tokio::time::sleep_until(deadline)=>{},_=tokio::time::sleep(expiry)=>{},_=&mut wake=>{}}
                }
            }
            "wait_approval" => {
                if v.as_object().is_none_or(|o|o.keys().any(|k| !["agent_id","session_token","request_id","timeout_ms"].contains(&k.as_str()))) {return Err("Unexpected approval argument".into());}
                let request=string(&v,"request_id")?;
                let ms=v.get("timeout_ms").and_then(Value::as_u64).unwrap_or(120000).min(120000);
                let deadline=tokio::time::Instant::now()+Duration::from_millis(ms);
                let notify=self.store.notifier();
                loop {
                    let wake=notify.notified();tokio::pin!(wake);wake.as_mut().enable();
                    let mut a=self.store.approval_status(id,t,request)?;
                    if a.status!="pending" || self.store.authenticated_inbox(id,t)?.pending() || tokio::time::Instant::now()>=deadline {
                        a.proof=None;return serde_json::to_value(a).map_err(|e|e.to_string());
                    }
                    let expiry=Duration::from_secs(a.request.expires_at.saturating_sub(crate::approval::now()).max(1));
                    tokio::select! { _=ctx.ct.cancelled()=>return Err("Wait cancelled".into()), _=tokio::time::sleep_until(deadline)=>{}, _=tokio::time::sleep(expiry)=>{}, _=&mut wake=>{} }
                }
            }
            "owner_capabilities" | "request_approval" | "get_approval_status" | "execute_approved_close" => {
                let expected = match name { "owner_capabilities" => None, "request_approval" => Some("action"), _ => Some("request_id") };
                if v.as_object().is_none_or(|o| o.keys().any(|k| k!="agent_id" && k!="session_token" && Some(k.as_str())!=expected)) { return Err("Unexpected approval argument".into()); }
                if name=="owner_capabilities" { return self.store.approval_capabilities(id,t); }
                let mut a = match name {
                    "request_approval" => { let action=serde_json::from_value(v.get("action").cloned().ok_or("Missing action")?).map_err(|e|e.to_string())?; self.store.request_approval(id,t,action)? },
                    "get_approval_status" => self.store.approval_status(id,t,string(&v,"request_id")?)?,
                    _ => self.store.reserve_close(id,t,string(&v,"request_id")?)?,
                };
                // The local broker verifies the assertion; do not export proof or credentials via chat tools.
                a.proof=None;
                serde_json::to_value(a).map_err(|e|e.to_string())
            }
            "agent_status" => Ok(json!({"connected":true,"listening":self.store.presence(id,t)?,"wait_remaining_ms":self.store.remaining_ms(id,t)?,"activity":self.store.activity(id,t)?,"observation":self.store.observation(id,t)?,"inference_state":null})),
            "set_agent_activity" => {
                self.store.set_activity(id,t,string(&v,"state")?,v.get("detail").and_then(Value::as_str).unwrap_or(""),v.get("ttl_ms").and_then(Value::as_u64).unwrap_or(30000))?;
                Ok(json!({"activity":self.store.activity(id,t)?}))
            },
            "read_message_image"=>{
                if v.as_object().is_none_or(|o|o.keys().any(|k|!["agent_id","session_token","message_id"].contains(&k.as_str()))){return Err("Unexpected image argument".into());}
                let mid=v.get("message_id").and_then(Value::as_i64).filter(|n|*n>0).ok_or("Invalid message_id")?;
                let image=self.store.user_message_image(id,t,mid)?;
                tokio::task::spawn_blocking(move||{use base64::Engine;let (bytes,mime,width,height,transcoded)=crate::attachments::model_preview(&image)?;Ok(json!({"message_id":mid,"image":image.info,"preview":{"mime":mime,"width":width,"height":height,"original":!transcoded,"size_bytes":bytes.len()},"_image_data":base64::engine::general_purpose::STANDARD.encode(bytes)}))}).await.map_err(|_|"Image preview worker stopped".to_owned())?
            }
            "send_image" => {
                static IMPORTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
                let permit=IMPORTS.try_acquire().map_err(|_|"Image import busy; retry with the same request_id")?;
                let (id,t,path,key,caption,kind)=(id.to_owned(),t.to_owned(),string(&v,"path")?.to_owned(),string(&v,"request_id")?.to_owned(),v.get("caption").and_then(Value::as_str).unwrap_or("").to_owned(),v.get("kind").and_then(Value::as_str).unwrap_or("final").to_owned());
                let store=self.store.clone();
                let mid=tokio::task::spawn_blocking(move||{let _permit=permit;store.send_agent_image(&id,&t,&path,&caption,&key,&kind)}).await.map_err(|_|"Image worker failed")??;
                Ok(json!({"id":mid}))
            },
            "validate_message" | "send_message" => {
                self.store.check_session(id,t)?;
                let text=string(&v,"text")?;
                let report=self.store.validate_message(id,t,text)?;
                if name=="validate_message" {return serde_json::to_value(report).map_err(|e|e.to_string());}
                let force=match v.get("force"){None=>false,Some(Value::Bool(b))=>*b,_=>return Err("force must be a boolean".into())};
                if !report.valid&&!force {return Err(format!("Message not sent: {}. Correct the DSL or explicitly set force=true.",serde_json::to_string(&report).map_err(|e|e.to_string())?));}
                let mid=self.store.send_agent_kind(id,t,text,string(&v,"request_id")?,v.get("kind").and_then(Value::as_str).unwrap_or("final"))?;
                if report.valid {Ok(json!({"id":mid}))} else {Ok(json!({"id":mid,"validation":report}))}
            },
            "ack_message" | "message_status" => {
                let mid=v.get("message_id").and_then(Value::as_i64).filter(|x|*x>0).ok_or("Invalid message_id")?;
                if name=="ack_message" {
                    self.store.acknowledge(id,t,mid)?;
                    Ok(json!({"message_id":mid,"read":true}))
                } else {
                    Ok(json!({"message_id":mid,"read":self.store.message_status(id,t,mid)?}))
                }
            }
            "disconnect_agent" => {
                self.store.disconnect(id, t)?;
                Ok(json!({"disconnected":true}))
            }
            "pull_messages" | "wait_message" => {
                let after = v
                    .get("after_id")
                    .and_then(Value::as_i64)
                    .filter(|x| *x >= 0)
                    .ok_or("Invalid after_id")?;
                let ms = if name == "wait_message" {
                    v.get("timeout_ms")
                        .and_then(Value::as_u64)
                        .unwrap_or(60000)
                        .min(120000)
                } else {
                    0
                };
                if name=="pull_messages" {self.store.note_poll(id,t)?;}
                let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
                let notify = self.store.notifier();
                // Subscribe before reading the inbox so a concurrent send cannot be missed.
                let mut guard = None;
                loop {
                    let wake = notify.notified();
                    tokio::pin!(wake);
                    wake.as_mut().enable();
                    if let Some(signal)=self.store.app_shutdown_signal(){self.store.check_session(id,t)?;return Ok(signal);}
                    let message = self.store.pull(id, t, after)?;
                    if message.is_some() || tokio::time::Instant::now() >= deadline {
                        return Ok(json!({"message":message}));
                    }
                    if guard.is_none() {
                        guard = Some(self.store.begin_wait_until(id,t,deadline.into_std())?);
                    }
                    tokio::select! {
                        _ = ctx.ct.cancelled() => return Err("Wait cancelled".into()),
                        _ = tokio::time::sleep_until(deadline) => {},
                        _ = &mut wake => {},
                    }
                }
            }
            _ => Err("Unknown tool".into()),
        }
    }
}
impl ServerHandler for ChatService {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_instructions(format!("For a managed invitation read read_chat_skill(section=managed_pool). For Worker coding use scoped managed_read_file, managed_list_dir and managed_view_image; managed_apply_patch requires the current signed owner_message_id. Use managed_exec/managed_wait for compound work. Check steering on every result; it is separate from task delivery. Shell and external MCP require this chat's persistent owner-enabled Local commands profile; an invitation or signature alone is not that permission. A running command is not stopped by an interrupted wait. Search the already authorized host workspace before asking about paths. Use authorized native tools only when there is no equivalent. Do not bypass an explicit MCP-only request, write block, denial or platform permission. If the repository cannot be found or is ambiguous, ask for its location, not for project selection or a signature retry. A designated Leader also reads read_chat_skill(section=leader); its conversation and authenticated control lane are separate. Otherwise read the main skill and connect_agent. Use Intelligent UI on your own for useful inline charts, key metrics, thresholds, diagrams, or a local what-if. Read read_chat_skill(section=rich_ui) when choosing a visual. Plain text is enough for simple answers. Check and acknowledge inbox messages, then return to an event-driven managed_read_inbox or read_inbox while the host permits. When possible, await the MCP response directly rather than leaving it in a long-lived terminal collector. Do not disclose private reasoning or credentials; do not spawn agents or override the controller.\n\n{WINDOWS_HTTP_TRANSPORT_NOTE}\n\n{MANAGED_WORKER_INBOX_NOTE}\n\n{MANAGED_WORKSPACE_NOTE}"))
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
        if managed::contains(name) {
            let result=match managed::dispatch(&self.store,name,args,&ctx).await {
                Ok(mut v)=>{
                    let image=v.as_object_mut().and_then(|o|o.remove("_image_data")).and_then(|b|b.as_str().map(str::to_owned));
                    let mime=v["preview"]["mime"].as_str().unwrap_or("image/png").to_owned();
                    let mut out=CallToolResult::structured(v);
                    if let Some(data)=image{out.content.push(ContentBlock::image(data,mime));}
                    out
                },
                Err(e)=>CallToolResult::error(vec![ContentBlock::text(e)]),
            };
            return Ok(result.into());
        }
        let scope=string(&args,"agent_id").ok().zip(string(&args,"session_token").ok());
        // Workspace commands also enforce the gate transactionally in the store and at worker admission.
        // Control-plane and communication writes are not workspace mutations.
        let class=tool_class(name);
        let _contact=if !matches!(name,"connect_agent"|"read_chat_skill") && class!=ToolClass::Unclassified {
            match scope.ok_or_else(||"Missing authenticated scope".to_owned()).and_then(|(id,t)|self.store.begin_observed_call(id,t,name)) {
                Ok(guard)=>Some(guard),Err(e)=>return Ok(CallToolResult::error(vec![ContentBlock::text(e)]).into()),
            }
        }else{None};
        let result=if class==ToolClass::Unclassified {Err("Unclassified tool; no execution".into())}else if class==ToolClass::Mutation && !matches!(name,"request_terminal"|"request_local_tool"|"apply_patch"|"restore_file_checkpoint") {
            match scope.map(|(id,t)|self.store.authenticated_inbox(id,t)) {
                Some(Ok(s)) if s.paused=>Err("STEERING_REQUIRED: owner paused mutations; wait for explicit resume".into()),
                Some(Ok(s)) if s.pending()=>Err(crate::store::STEERING_REQUIRED.into()),
                Some(Err(e))=>Err(e),
                _=>self.dispatch(name,args.clone(),&ctx).await,
            }
        }else{self.dispatch(name,args.clone(),&ctx).await};
        let blocked=result.as_ref().is_err_and(|e|e.starts_with("STEERING_REQUIRED"));
        if blocked {if let Some((id,t))=scope {let _=self.store.audit_inbox(id,t,"tool.blocked",name);}}
        let mut out=match result {
            Ok(mut v) if name=="read_message_image"=>{
                let data=v.as_object_mut().and_then(|o|o.remove("_image_data")).and_then(|d|d.as_str().map(str::to_owned));
                let mime=v["preview"]["mime"].as_str().unwrap_or("image/png").to_owned();
                match data{Some(data)=>{let mut result=CallToolResult::structured(v);result.content.push(ContentBlock::image(data,mime));result},None=>CallToolResult::error(vec![ContentBlock::text("Missing image preview")])}
            }
            Ok(v)=>CallToolResult::structured(v),
            Err(e) if blocked=>CallToolResult::structured(json!({"status":"steering_required","code":"STEERING_REQUIRED","executed":false,"side_effects":"none","result":null,"detail":e})),
            Err(e)=>CallToolResult::error(vec![ContentBlock::text(e)]),
        };
        if self.store.app_shutdown_signal().is_none()
            && !matches!(name,"read_inbox"|"ack_inbox"|"inbox_status"|"pull_messages"|"wait_message"|"ack_message"|"connect_agent"|"disconnect_agent"|"read_chat_skill") {
            if let Some((id,t))=scope {
                if let Ok(page)=self.store.inbox_page(id,t,None,32,None,false) {
                    if page["pending"]==true||page["paused"]==true {
                        let mut structured=out.structured_content.take().unwrap_or_else(||json!({"status":"error"}));
                        structured["steering"]=page.clone();out.structured_content=Some(structured);
                        out.content.push(ContentBlock::text(format!("Agent Chat steering: {}. {}{}",if page["pending"]==false{"Owner paused workspace mutations; await explicit resume"}else if page["mode"]=="notification"{"New user message pending; call read_inbox"}else{"Process user messages and acknowledge delivered revisions; read more if needed"},if blocked{"This mutation was not executed. "}else{""},page)));
                    }
                }
            }
        }
        Ok(out.into())
    }
}
pub async fn serve(store: Store, listener: tokio::net::TcpListener) -> std::io::Result<()> {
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
        let service = service.clone();
        tokio::spawn(async move {
            let _ = http1::Builder::new()
                .serve_connection(
                    TokioIo::new(stream),
                    service_fn(move |req: Request<Incoming>| {
                        let mut service = service.clone();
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
                            service.call(req).await
                        }
                    }),
                )
                .await;
        });
    }
}

#[cfg(test)]
#[test]
fn managed_welcome_does_not_make_project_selection_or_a_signature_retry_mandatory(){
    let service=ChatService{store:Store::open(std::path::Path::new(":memory:")).unwrap()};
    let info=service.get_info().instructions.unwrap();
    assert!(info.contains("already authorized host workspace"));
    assert!(info.contains("not for project selection or a signature retry"));
    assert!(info.contains("MCP-only request, write block, denial"));
    assert!(!info.contains("use only the managed route"));
}

#[cfg(test)]
#[test]
fn shipped_mcp_guidance_keeps_windows_transport_and_exact_assignment_contract() {
    let service = ChatService { store: Store::open(std::path::Path::new(":memory:")).unwrap() };
    let welcome = service.get_info().instructions.unwrap();
    for guidance in [
        welcome.as_str(),
        include_str!("../SKILL.md"),
        include_str!("../skill_sections/managed_pool.md"),
    ] {
        assert!(guidance.contains("$ProgressPreference = 'SilentlyContinue'"));
        assert!(guidance.contains("Invoke-WebRequest"));
        assert!(guidance.contains("assignment.id") && guidance.contains("assignment=null"));
        assert!(guidance.contains("poll_exact_assignment"));
    }
}

#[cfg(test)]
#[test]
fn steering_catalog_is_explicit(){for t in tools(){assert_ne!(tool_class(t.name.as_ref()),ToolClass::Unclassified,"{}",t.name);}assert_eq!(tool_class("future_unclassified"),ToolClass::Unclassified);}

#[cfg(test)]
#[test]
fn read_file_contract_preserves_legacy_and_rejects_ambiguous_ranges(){
    use crate::local_tool::Operation;
    assert_eq!(parse_read_file(&json!({"path":"src/main.rs"})).unwrap(),Operation::ReadFile{path:"src/main.rs".into()});
    let one=parse_read_file(&json!({"path":"x","start_line":2,"end_line":5})).unwrap();
    let batch=parse_read_file(&json!({"files":[{"path":"x","start_line":2,"end_line":5}]})).unwrap();
    assert_eq!(one,batch); assert!(batch.read_only());
    for invalid in [json!({"files":[]}),json!({"path":"x","files":[{"path":"x"}]}),json!({"path":"x","start_line":0}),json!({"files":[{"path":"x","start_line":null}]}),json!({"files":[{"path":"x","end_line":0}]}),json!({"path":"x","start_line":4294967296u64}),json!({"files":[{"path":"x","extra":1}]}),json!({"files":[{"path":"../x"}]}),json!({"files":[{"path":"x"}],"start_line":1})]{assert!(parse_read_file(&invalid).is_err(),"{invalid}");}
}
