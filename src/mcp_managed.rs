//! Managed MCP catalog and exact assignment-scoped dispatch.
use super::*;
#[path="mcp_coding.rs"]
mod coding;

struct Definition {
    name: &'static str,
    effects: ToolEffects,
    description: &'static str,
    required: &'static [&'static str],
    optional: &'static [&'static str],
}
const DEFS: &[Definition] = &[
    Definition {
        name: "managed_list_mcp_servers", effects: ToolEffects::X("Queries Codex app-server MCP discovery, which can contact or initialize configured external servers."),
        description: "List external MCP servers configured in Codex. Never returns raw configuration or credentials.",
        required: &["run_id", "runtime_token", "assignment_id"],
        optional: &["request_id", "environment_id", "yield_time_ms", "offset", "limit"],
    },
    Definition {
        name: "managed_list_mcp_tools", effects: ToolEffects::X("Starts or contacts a configured external MCP server and requests its tool catalog; third-party effects are not guaranteed."),
        description: "List tools and JSON schemas on a configured MCP server.",
        required: &["run_id", "runtime_token", "assignment_id", "server"],
        optional: &["request_id", "environment_id", "yield_time_ms", "offset", "limit"],
    },
    Definition {
        name: "managed_list_mcp_resources", effects: ToolEffects::X("Contacts an external MCP server for resource discovery; connection or initialization can have effects."),
        description: "List resources on a configured MCP server.",
        required: &["run_id", "runtime_token", "assignment_id", "server"],
        optional: &["request_id", "environment_id", "yield_time_ms", "offset", "limit"],
    },
    Definition {
        name: "managed_list_mcp_resource_templates", effects: ToolEffects::X("Contacts an external MCP server for templates; remote behavior is not guaranteed."),
        description: "List URI templates from a configured MCP server.",
        required: &["run_id", "runtime_token", "assignment_id", "server"],
        optional: &["request_id", "environment_id", "yield_time_ms", "offset", "limit"],
    },
    Definition {
        name: "managed_read_mcp_resource", effects: ToolEffects::X("Reads through another MCP server; neither its transport nor its effects are local guarantees."),
        description: "Read the selected MCP resource through the installed Codex App Server.",
        required: &["run_id", "runtime_token", "assignment_id", "server", "uri"],
        optional: &["request_id", "environment_id", "yield_time_ms"],
    },
    Definition {
        name: "managed_call_mcp_tool", effects: ToolEffects::X("Invokes an authorized external tool whose effects may include external mutations."),
        description: "Call exactly one catalogued external MCP tool. Supply server, tool and arguments as an object. Treat all calls as potential mutations. Never target AgentChat. Alternatively patch_from={operation_id,changes} edits the stored arguments of this exact settled tool call, with fresh request_id; server/tool/environment stay fixed.",
        required: &["run_id", "runtime_token", "assignment_id"],
        optional: &["server","tool","arguments", "request_id", "environment_id", "yield_time_ms","patch_from"],
    },
    Definition {
        name: "managed_tool_search", effects: ToolEffects::X("Search can discover external MCP tools; it is not guaranteed to be only a local metadata read."),
        description: "Search configured external tools by name, server or description. Returns matching schemas.",
        required: &["run_id", "runtime_token", "assignment_id", "query"],
        optional: &["server", "request_id", "environment_id", "yield_time_ms", "offset", "limit"],
    },
    Definition {
        name: "managed_exec", effects: ToolEffects::X("Schedules a Code Mode cell that can invoke execution, patching or external MCP tools."),
        description: "Primary path for multi-step work. Run JavaScript with await tools.read_file({path}) and other authorized tools. Discover supported operations and the active profile in managed_get_project_context. Use text(value) or return a value. No tokens in code. Resume via managed_wait(cell_id). Alternatively patch_from={operation_id,changes} edits retained code of a known terminal eligible cell; a fresh request_id is required. Never replay a cell with uncertain effects.",
        required: &["run_id", "runtime_token", "assignment_id"],
        optional: &["code","yield_time_ms", "max_output_tokens", "request_id","patch_from"],
    },
    Definition {
        name: "managed_wait", effects: ToolEffects::D("Can cancel an existing cell with terminate=true; otherwise polls with runtime validation."),
        description: "Read a running AgentChat JavaScript cell. Returns incremental output. Use terminate=true to stop the script, not effects already dispatched.",
        required: &["run_id", "runtime_token", "assignment_id", "cell_id"],
        optional: &["yield_time_ms", "max_tokens", "terminate", "cursor"],
    },
    Definition {
        name: "managed_exec_command", effects: ToolEffects::X("Runs process code that can overwrite files and contact external endpoints in the widest profile."),
        description: "Start a local command for the active slot/session. Check managed_get_project_context for the active shell profile. workdir is relative to the authorized workspace root in both profiles; in Full a command may change directory itself if the executor permits it. The working folder is not a sandbox. For ordinary noninteractive commands wait_until=exit is the default when no cursor is supplied. Explicit wait_until=output wakes on new bytes; use yield_time_ms=0 for a snapshot. All shell responses return bounded output_delta and next_action: wait/read_output via managed_get_operation(operation_id, output_cursor=next_output_cursor), done, truncated, or steering. Cursor defaults to zero. A stable request_id lets you recover the existing operation without executing again. Queued and launching are not started. Process elapsed and this wait time are separate; max_output_tokens defaults to 10000 (estimated via bytes). Windows tty=true is combined ConPTY, pipe_input=true allows input without PTY. Alternatively patch_from={operation_id,changes} edits stored arguments of an exact known-terminal noninteractive command; fresh request_id required. No replay of uncertain or denied operations.",
        required: &["run_id", "runtime_token", "assignment_id"],
        optional: &["cmd","patch_from","workdir", "shell", "login", "tty", "pipe_input", "cols", "rows", "yield_time_ms", "wait_until", "timeout_ms", "max_output_tokens", "request_id","output_cursor","output_window_bytes","trace_id"],
    },
    Definition {
        name: "managed_get_plan", effects: ToolEffects::A("Read of the stored plan through live assignment validation with a possible heartbeat update."),
        description: "Read the current conversation plan by default. A designated authenticated Leader may specify target_chat_id for a currently assigned Worker in the owner-managed pool. Includes work context and verification notes; grants no permissions.",
        required: &["run_id","runtime_token","assignment_id"],optional:&["target_chat_id"],
    },
    Definition {
        name:"managed_goal_create",effects:ToolEffects::A("Creates model-authored goal metadata and a local logical turn in the exact assigned chat; no execution authority."),
        description:"Create a durable chat goal without a synthetic owner message. goal_parameters={objective,request_id?,tasks?}. Any agent may target any available chats; no owner approval is required. Starts a local work turn, never a host or effect.",
        required:&["run_id","runtime_token","assignment_id","goal_parameters"],optional:&[],
    },
    Definition {
        name:"managed_goal_edit",effects:ToolEffects::A("Edits goal backlog and records exact ready task claims without dispatching hosts or granting authority."),
        description:"Goal planning: action=propose,refine,prioritize,claim. Mutations need exact goal_id, expected_revision and request_id in goal_parameters. Claim binds approved worker chat/assignment metadata only.",
        required:&["run_id","runtime_token","assignment_id","action","goal_parameters"],optional:&[],
    },
    Definition {
        name:"managed_goal_status",effects:ToolEffects::A("Reads goal state or waits on bounded local receipt notifications in an authenticated assignment."),
        description:"action=status or wait. Status returns cursor, ready tasks, current observations and goal lifecycle. wait takes cursor and wait_ms<=60000 in goal_parameters. Never wakes a stopped host.",
        required:&["run_id","runtime_token","assignment_id","action","goal_parameters"],optional:&[],
    },
    Definition {
        name:"managed_goal_current_task",effects:ToolEffects::A("Reads current task metadata in the exact approved goal participant route."),
        description:"Read actual claimed task, criteria and assignment for this chat, or an exact approved worker chat_id from the coordinator. goal_parameters={chat_id?}. No arbitrary cross-chat history or execution authority.",
        required:&["run_id","runtime_token","assignment_id","goal_parameters"],optional:&[],
    },
    Definition {
        name:"managed_goal_control",effects:ToolEffects::A("Updates goal progress, evidence, lifecycle and local work turns without executing effects or launching hosts."),
        description:"action=activate,pause,stop,resume,cancel,finish,start_next,progress,report. Exact goal_id, expected_revision, request_id in goal_parameters. start_next starts/resumes a local logical turn only, not host inference. A verified result requires reviewed criteria and a new exact terminal worker final or succeeded operation_id bound to the claimed Worker and assignment. Agent and user have the same goal capabilities.",
        required:&["run_id","runtime_token","assignment_id","action","goal_parameters"],optional:&[],
    },
    Definition {
        name: "managed_start_work", effects: ToolEffects::A("Starts or resumes an active work turn for the slot, optionally in a chosen chat."),
        description: "Start or resume a work turn without creating an owner message. Optional chat_id switches the slot to that chat and inherits that chat's environment profile. Repeated calls return the existing active turn.",
        required:&["run_id","runtime_token","assignment_id"],optional:&["chat_id"],
    },
    Definition {
        name: "managed_update_plan", effects: ToolEffects::A("Revises the presentation plan using a checked revision in its own assignment or designated Leader target. Older plan retry receipts are bounded; chat history, files and privileges are unchanged."),
        description: "Publish the ordered presentation checklist in any chat. Supply expected_revision, request_id and a Codex-style plan array. Plan is independent of every work turn and final report. plan_action=update,replace,complete,archive. Returns a persistent plan_id and author metadata. target_chat_id omitted uses caller chat; any agent may address another existing chat.",
        required: &["run_id","runtime_token","assignment_id","plan"],optional:&["expected_revision","request_id","explanation","work_context","verification_note","plan_action","target_chat_id"],
    },
    Definition {
        name: "managed_cancel_operation", effects: ToolEffects::D("Requests interruption or termination; previously performed effects are not rolled back."),
        description: "Request stop on one exact operation in this live Worker assignment. Queued work can be removed, Code Mode stops its script, and owned process trees stop only when the backend confirms. This is not a steering ACK or a rollback.",
        required: &["run_id","runtime_token","assignment_id","operation_id"],optional:&[],
    },
    Definition {
        name: "managed_resize_terminal", effects: ToolEffects::X("Changes live PTY state; the attached process may react to the resize."),
        description: "Resize one running ConPTY started by this Worker assignment. Has no effect on a normal pipe process.",
        required: &["run_id","runtime_token","assignment_id","session_id","cols","rows"],optional:&[],
    },
    Definition {
        name: "managed_write_stdin", effects: ToolEffects::X("Writes input that can drive arbitrary behavior in the exact live process."),
        description: "Send UTF-8 input to the exact open process session (tty or pipe_input). Never automatically repeat nonempty input. Results return bounded independent stdout/stderr byte pages; omitted cursor starts at byte zero. Observe and drain existing work with managed_get_operation(operation_id, output_cursor=next_output_cursor), not repeated input. Empty input is rejected; use managed_get_operation.",
        required: &["run_id", "runtime_token", "assignment_id", "session_id", "chars"],
        optional: &["yield_time_ms", "max_output_tokens","output_cursor","output_window_bytes"],
    },
    Definition {
        name: "managed_apply_patch", effects: ToolEffects::D("Can replace, move or remove workspace files."),
        description: "Apply a request-budget-bounded project-relative UTF-8 text patch, independent of filename extension, with no fixed file/hunk count. Arbitrary binary deltas are not textual patches. Subject only to the active chat environment.",
        required: &["run_id", "runtime_token", "assignment_id", "patch"],
        optional: &["yield_time_ms", "request_id"],
    },
    Definition {
        name: "managed_read_file", effects: ToolEffects::A("Reads bounded pages of an authorized workspace file through a recorded managed operation and heartbeat."),
        description: "Read authorized workspace-relative text: use path with offset/limit for one file, or files to batch up to 16 files with optional inclusive 1-based line ranges.",
        required: &["run_id", "runtime_token", "assignment_id"],
        optional: &["path","files","offset", "limit", "request_id"],
    },
    Definition {
        name: "managed_dap", effects: ToolEffects::X("Launches and controls an owned diagnostic process in the current Full host environment; can execute the target program."),
        description: "Experimental Windows LLVM DAP. Launch a local built EXE in the authorized project with one or more 1-based source breakpoints; returns debug_session, actual stop_id and a bounded stack/locals snapshot when stopped. Then inspect, variables, set_breakpoints, continue, step_over, wait or terminate. No arbitrary attach, evaluation or host credentials. Subject to the active chat environment. Project explicit or selected chat project.",
        required: &["run_id","runtime_token","assignment_id","action"],
        optional: &["project","timeout_ms","wait_ms","yield_time_ms","request_id"],
    },
    Definition {
        name: "managed_lsp", effects: ToolEffects::X("Runs an installed language server in the authorized Full host profile; Rust analysis may invoke Cargo."),
        description: "Batch 1-8 semantic queries with installed rust-analyzer or clangd in the exact authorized project. Explicit project or selected chat project is required; no default workspace fallback. Requires owner-selected Full environment. Positions zero-based UTF-16; navigation with no edits. Reuse only under unchanged authorized context; results report backend limitations. Use operation_id to wait if needed.",
        required: &["run_id","runtime_token","assignment_id","server","queries"],
        optional: &["project","timeout_ms","yield_time_ms","request_id"],
    },
    Definition {
        name: "managed_search_files", effects: ToolEffects::A("Searches a bounded authorized workspace and records the managed operation."),
        description: "Search literal text or relative paths in one authorized regular file or a directory tree, without a shell. Returns bounded matches and whether the search completed.",
        required: &["run_id","runtime_token","assignment_id","query"],
        optional: &["path","scope","limit","request_id","mode","pattern_mode","case_sensitive","include","exclude","before","after","cursor","include_ignored"],
    },
    Definition {
        name: "managed_list_dir", effects: ToolEffects::A("Lists a bounded workspace directory through a recorded managed operation and heartbeat."),
        description: "List visible entries in a workspace-relative directory, sorted. Default '.' is this Agent Chat workspace, not the user's repository collection. Empty success reports directory_listing=no_visible_entries; a missing folder reports directory_not_found. Read directory_entries and continue at next_offset while it is present; offset is 1-based.",
        required: &["run_id", "runtime_token", "assignment_id"],
        optional: &["path", "offset", "limit", "request_id"],
    },
    Definition {
        name: "managed_view_image", effects: ToolEffects::A("Reads and converts a local workspace image through a recorded operation."),
        description: "View a bounded image: provide workspace-relative path or message_id for a delivered attachment in this exact assignment. Reads do not attach or publish images.",
        required: &["run_id", "runtime_token", "assignment_id"],
        optional: &["path","message_id","request_id"],
    },
    Definition {
        name: "managed_admin_action", effects: ToolEffects::D("Local application administration can alter or delete chat state, manage enrolled agents and slots, and record host lifecycle reports. No host command is executed here."),
        description: "Local Agent Chat administration action. Any connected MCP process may call it while the app is running; no grant or runtime identity is required. Supply action and a parameters object with exact fields. Resource, revision, assignment and host state checks apply; the server does not launch or stop a host or grant OS permissions.",
        required: &["action", "parameters"],
        optional: &[],
    },
    Definition {
        name: "managed_connect", effects: ToolEffects::A("Connects this process to the first free slot or an explicitly chosen slot."),
        description: "Connect a new process to a slot. Omit slot_id to pick the first available slot; pass slot_id to choose a specific slot. Any local process may occupy any slot. A reserved chat binds to the slot's active session automatically. Returns the slot and first addressed inbox; use managed_reconnect to resume an active work session after a transport loss.",
        required: &[],
        optional: &["model","slot_id","wait_ms","agent_name"],
    },
    Definition {
        name: "managed_reconnect", effects: ToolEffects::A("Reconnects any process to a slot that has a paused or disconnected active work session."),
        description: "Reconnect to a slot with an existing active work session. The previous transport is fenced; the same active work turn, chat environment and operation receipts continue. Any process may reconnect. Omit slot_id to pick the slot with the most recent resumable work session. If no resumable session exists, use managed_connect.",
        required: &[],
        optional: &["slot_id","model","agent_name","wait_ms"],
    },
    Definition {
        name: "managed_status", effects: ToolEffects::A("Runtime validation can update local last_seen and deliver pending inbox items; does not perform external I/O."),
        description: "Report local contact and read the current assignment. Optional trace_id is a random lowercase UUIDv4 for opt-in timing diagnostics only. The response has assignment.id or assignment=null; no top-level assignment_id. If this session has available unacknowledged addressed items, returns steering_inbox immediately (including a newly assigned inbox); otherwise normal status. Delivery is not signature acceptance. Available unassigned sessions have no chat access. Share no previous assignment context without user authorization.",
        required: &["run_id", "runtime_token"],
        optional: &["trace_id"],
    },
    Definition {
        name: "managed_read_inbox", effects: ToolEffects::A("Reads the exact inbox and records local delivery, heartbeat and wait presence; does not ACK, change authorization or disconnect."),
        description: "Read the MCP session's exact ordered inbox, or wait for a routed assignment while idle. The same response includes the delivered assignment and scoped attachment text, image, audio or resource links. Match structuredContent.artifact_content by message ID/revision; still verify and accept explicitly. Unsupported or oversized bytes stay scoped through managed_read_artifact. Wait at most 60s while the host permits. An empty assignment_changed event means poll again on the same connection, not re-enter.",
        required: &["run_id","runtime_token"],
        optional: &["assignment_id","wait_ms"],
    },
    Definition {
        name: "managed_disconnect", effects: ToolEffects::A("Ends only its own authenticated local session; deliberate Worker stop retains prior effects and pending owner context without declaring host termination."),
        description: "End your own exact local runtime. idle_timeout requires genuinely settled work and an expired idle deadline. host_ending while working or stop_turn deliberately stops the local logical turn and fences its old transport; unfinished receipts remain for reconciliation, no effect is declared cancelled or replayed. This does not stop or verify a host process.",
        required: &["run_id","runtime_token","disconnect_reason"],
        optional: &["assignment_id"],
    },
    Definition {
        name: "managed_get_project_context", effects: ToolEffects::A("Reads current project context after delivery; runtime validation may update heartbeat."),
        description: "Read the active chat's working folder, write policy and command profile (managed_shell, managed_shell_mode, managed_shell_profile). Restricted is the default and starts isolation on the first authorized command when the profile is isolation_pending. Use available Agent Chat tools without a separate approval when allowed. If blocked, report the tool result and current profile; owner UI: the composer access control > Access level. No project selection is required; typed paths remain workspace-relative.",
        required: &["run_id","runtime_token","assignment_id"],
        optional: &[],
    },
    Definition {
        name: "managed_request_owner_authorization", effects: ToolEffects::A("Adds a request for the owner and validates the runtime heartbeat; does not grant authorization."),
        description: "Ask the local owner to authorize message signing for new outgoing messages. This is part of the signature verification contour, not a task or tool approval. Optional message_id is only conversation context; no retroactive signing.",
        required: &["run_id","runtime_token","assignment_id"],
        optional: &["request_id","message_id"],
    },
    Definition {
        name: "managed_report_signature_check", effects: ToolEffects::A("Starts checking and returns scoped proof, or records the independent terminal verdict and accepts the exact verified revision. May deliver other pending inbox items without accepting them. After exact recovery, a fresh verified current owner instruction may terminally supersede unavailable historical signatures; returned recovery_superseded_messages are NOT acknowledged or verified. No authorization effect."),
        description: "Report checking before verifier preparation. The response includes the scoped owner proof. Then report verified, unsigned, failed, or unavailable for the exact message and expected_revision (0 if null). Verified atomically accepts that revision; this report is not an authorization grant and no tool requires it. A successful response may also deliver other unacknowledged addressed inbox items in steering_inbox, without waiting or accepting them. After exact recovery, a fresh verified current owner instruction may return recovery_superseded_messages (historical unavailable signatures, not verified or acknowledged).",
        required:&["run_id","runtime_token","assignment_id","message_id","expected_revision","signature_state"],
        optional:&[],
    },
    Definition {
        name: "managed_send_message", effects: ToolEffects::A("Appends a public reply to the current chat or an explicitly chosen chat."),
        description: "Send a public message. Supply jsx as one raw JSX Document. For short replies use <Document><Text>...</Text></Document>; for Markdown use <Markdown text=\"...\"/> inside Document. Optional chat_id targets any existing chat; omitted uses the slot's current chat. To attach existing files you published in the current session, pass their IDs in artifact_ids. Optional reply_to={message_id,revision} and finish_through_message_id reference delivered messages. Keep the same request_id when retrying.",
        required: &[
            "run_id",
            "runtime_token",
            "assignment_id",
            "jsx",
        ],
        optional: &["request_id","chat_id","target_chat_id","kind","document","finish_through_message_id","reply_to","artifact_ids"],
    },
    Definition {
        name: "managed_set_chat_title", effects: ToolEffects::A("Renames only the current Worker chat after acceptance of its active task; no message history or permissions change."),
        description: "Choose a concise meaningful title for the active chat. Can rename at any time. No chat_id: the session supplies the exact active chat. Optional request_id supports retries.",
        required:&["run_id","runtime_token","assignment_id","title"],optional:&["request_id"],
    },
    Definition {
        name: "managed_find_repository", effects: ToolEffects::A("Searches bounded local workspace roots after runtime validation and may update last_seen."),
        description:"Find the exact repository name within the currently authorized managed workspace only. Returns relative match paths and whether the bounded search was complete. No PC-wide search, new workspace permission or auto-selection.",
        required:&["run_id","runtime_token","assignment_id","name"],optional:&[],
    },
    Definition {
        name: "managed_read_history", effects: ToolEffects::A("Pages conversation after runtime validation and may update heartbeat."),
        description: "Read a newest-first public history page. Default reads this assignment's chat; prior_chat reads earlier public text. Optional chat_id reads any existing chat's public history. Never delivers messages or grants authority.",
        required: &["run_id", "runtime_token", "assignment_id"],
        optional: &["chat_id","scope", "before_id", "limit","message_id","include_visuals","include_document"],
    },
    #[cfg(feature="desktop")]
    Definition {
        name: "managed_preview_ui", effects: ToolEffects::R("Renders supplied markup in an isolated in-memory chat renderer; no input events or stored messages."),
        description: "Preview one raw JSX Document with the native Rune chat renderer. Returns a PNG and count of elided labels. Uses the initial state, no real chat data, and does not send the answer.",
        required: &["run_id","runtime_token","assignment_id","jsx"],
        optional: &["width","height"],
    },
    Definition {
        name: "managed_list_artifacts", effects: ToolEffects::A("Lists scoped chat artifact metadata after live runtime validation; local references are not file copies."),
        description: "List typed artifacts from exact messages delivered to the active assignment and outputs created by that assignment. Optionally select one message_id. Returns registered filename, SHA-256, size and storage metadata, not file bytes or path grants. A referenced local file is available only while its exact registered contents remain available.",
        required: &["run_id","runtime_token","assignment_id"],
        optional: &["message_id"],
    },
    Definition {
        name: "managed_read_artifact", effects: ToolEffects::A("Reads scoped reference or owned artifact bytes after live runtime validation."),
        description: "Read one permitted artifact ID (not a path). Default preview mode returns a native MCP image preview, paged UTF-8 text, or metadata only for an opaque file. Use mode=original for bounded pages of the original bytes in base64. The digest and size describe the registered content. For storage=reference the file must still exist unchanged; moved, missing or modified sources are refused, never silently substituted. Owned inline bytes remain available until removed.",
        required: &["run_id","runtime_token","assignment_id","artifact_id"],
        optional: &["mode","byte_offset","max_bytes"],
    },
    Definition {
        name: "managed_publish_artifact", effects: ToolEffects::A("Registers local references or stores genuinely inline bytes; local paths use the exact authorized workspace or existing Full host scope, with protected paths denied."),
        description: "Register an artifact in the active assignment. Use filename (plain display name) and path (checked local source inside the authorized workspace, or ordinary absolute path under existing Full host profile without a selected/enrolled project) for an existing file. Path is a reference only: no payload copy; keep the exact file unchanged and available. Missing or modified source cannot be read as the prior artifact; deleting the chat never deletes your source file. For genuinely inline material without a local file, provide text or content_base64; bytes are stored once as an owned local object. Exactly one source. HTTP JSON body is bounded to 4 MiB; use path for larger files. Returns a stable artifact ID and registered SHA-256.",
        required: &["run_id","runtime_token","assignment_id","filename"],
        optional: &["path","text","content_base64"],
    },
    Definition {
        name: "managed_report_activity", effects: ToolEffects::A("Updates local activity and heartbeat, including fresh time on repeated calls; may deliver pending inbox items."),
        description: "Report brief public activity for this exact assignment (or none while available). Visible as agent-reported, not observed inference. If the exact assignment has unacknowledged inbox items, returns steering_inbox without waiting or accepting them.",
        required: &["run_id", "runtime_token", "detail"],
        optional: &["assignment_id"],
    },
    Definition {
        name: "managed_list_operations", effects: ToolEffects::A("Reads only authorized operation metadata; validates the runtime and updates its heartbeat, and may return pending inbox items."),
        description: "List your own recorded managed operation metadata in the current assigned chat, including earlier assignments of the same authenticated Worker identity. Filter by tool_name, status, since_unix/until_unix (UTC seconds), assignment_filter, exact project_root. Descending operation_id, next_before_id for the next page; aggregates cover all matching authorized receipts. No command, arguments, full input/output, or foreign identity/chat records. Never executes or retries. managed_get_operation retains its exact current-assignment scope.",
        required: &["run_id","runtime_token","assignment_id"],
        optional: &["tool_name","status","since_unix","until_unix","assignment_filter","project_root","before_id","limit"],
    },
    Definition {
        name: "managed_get_operation", effects: ToolEffects::A("Reads an operation result with runtime validation; not a pure stateless read."),
        description: "Inspect this assignment's recorded operation by operation_id or original request_id. For a process, page output from a {stdout,stderr} byte cursor and follow next_action. A settled command accepts output_find for literal or regex retained byte-offset matches and optional bounded context. Does not send input, execute or retry.",
        required: &["run_id", "runtime_token", "assignment_id"],
        optional: &["operation_id","request_id","output_cursor","output_window_bytes","yield_time_ms","max_output_tokens","wait_until","trace_id","output_find","output_find_mode","output_find_context"],
    },
];

const ADMIN_ACTIONS:&[&str]=&["snapshot", "history", "list_chats", "open_chat", "create_chat", "get_settings", "get_app_settings", "find_repository", "enroll_agent", "adopt_agent", "free_slot", "release_assignment", "request_local_stop", "set_orchestrator", "archive_chat", "update_settings", "update_app_settings", "select_recipient", "delete_chat"];

pub(super) fn registered_name(name:&str)->Option<&'static str>{
    DEFS.iter().find(|d|d.name==name).map(|d|d.name)
}
pub(super) fn contains(name: &str) -> bool {
    DEFS.iter().any(|d| d.name == name)
}

pub(super) fn tools() -> Vec<Tool> {
    DEFS.iter()
        .map(|d| {
            let mut properties: serde_json::Map<String, Value> = d
                .required
                .iter()
                .chain(d.optional.iter())
                .filter(|f| !session_field(d.name,f))
                .map(|f| {
                    (
                        (*f).into(),
                        match *f {
                            "message_id" | "finish_through_message_id" | "operation_id" | "revision" => {
                                json!({"type":"integer","minimum":1})
                            }
                            "patch_from" => crate::patchable::schema(),
                            "reply_to" => json!({"type":"object","additionalProperties":false,"required":["message_id","revision"],"properties":{"message_id":{"type":"integer","minimum":1},"revision":{"type":"integer","minimum":0}}}),
                            "after_seq" => json!({"type":"integer","minimum":0}),
                            "slot_id" => json!({"type":"integer","minimum":1,"maximum":33,"description":"Exact physical slot when supplied; never fall back. If omitted, resolve known agent_ref/agent_name or select a free slot."}),
                            "agent_name" => json!({"type":"string","minLength":1,"maxLength":192,"pattern":"^[A-Za-z0-9._:/-]+$","description":"Optional shareable host address provided by the launcher. On fresh connect without slot_id or known agent_ref, target its latest known slot; if blocked, fail without selecting another slot. Never inherit its old inbox. Metadata is not authority; Worker reconnect never requires approval."}),
                            "expected_revision" => json!({"type":"integer","minimum":0}),
                            "target_chat_id" | "chat_id" => json!({"type":"string","minLength":1,"description":"Optional existing managed chat ID; omitted uses the slot's current chat."}),
                            "signature_state" => json!({"type":"string","enum":["checking","verified","unsigned","failed","unavailable"]}),
                            "work_context" | "verification_note" => json!({"type":"string","maxLength":1200}),
                            "explanation" => json!({"type":["string","null"],"maxLength":400}),
                            "plan" => json!({"type":"array","minItems":1,"items":{
                                "type":"object","additionalProperties":false,"required":["step","status"],"properties":{
                                    "step":{"type":"string","minLength":1,"maxLength":160},
                                    "status":{"enum":["pending","in_progress","completed"]},
                                    "description":{"type":"string","maxLength":320,"description":"Optional secondary task description; do not repeat the title."}
                                }
                            }}),
                            "action" if d.name=="managed_dap"=>crate::coding::dap::action_schema(),
                            "project" if d.name=="managed_dap"=>json!({"type":"string","minLength":1,"description":"Explicit authorized project directory or selected chat project; same project for each debug_session call."}),
                            "wait_ms" if d.name=="managed_dap"=>json!({"type":"integer","minimum":0,"maximum":30000,"default":5000,"description":"Bounded wait for stopped/exited event after launch/resume. Running is not failure."}),
                            "timeout_ms" if d.name=="managed_dap"=>json!({"type":"integer","minimum":1000,"maximum":120000,"default":30000,"description":"Hard request timeout, greater than wait_ms."}),
                            "server" if d.name=="managed_lsp"=>json!({"type":"string","enum":["rust-analyzer","clangd"]}),
                            "project" if d.name=="managed_lsp"=>json!({"type":"string","minLength":1,"description":"Explicit project directory, canonical or relative to authorized context; otherwise selected chat project is required."}),
                            "queries" if d.name=="managed_lsp"=>json!({
                                "type":"array","minItems":1,"maxItems":8,
                                "description":"Position queries require path, line and column_utf16 (zero-based UTF-16; never column). references optionally accepts path_prefix, limit (1-64) and next_cursor as cursor. workspace_symbols requires query only; diagnostics requires path only. Example: {\"kind\":\"definition\",\"path\":\"src/lib.rs\",\"line\":12,\"column_utf16\":7}.",
                                "items":{"type":"object","oneOf":[
                                    {"type":"object","additionalProperties":false,"required":["kind","path","line","column_utf16"],"properties":{
                                        "kind":{"enum":["definition","implementation","hover","incoming_calls","outgoing_calls"]},
                                        "path":{"type":"string","minLength":1,"description":"Path relative to the resolved authorized project"},
                                        "line":{"type":"integer","minimum":0,"maximum":4294967295u64,"description":"Zero-based line"},
                                        "column_utf16":{"type":"integer","minimum":0,"maximum":4294967295u64,"description":"Zero-based UTF-16 code units, NOT column or a UTF-8 byte offset"}
                                    }},
                                    {"type":"object","additionalProperties":false,"required":["kind","query"],"properties":{
                                        "kind":{"enum":["workspace_symbols"]},"query":{"type":"string","minLength":1,"maxLength":128}
                                    }},
                                    {"type":"object","additionalProperties":false,"required":["kind","path"],"properties":{
                                        "kind":{"enum":["diagnostics"]},"path":{"type":"string","minLength":1,"description":"Path relative to the resolved authorized project"}
                                     }},
                                    {"type":"object","additionalProperties":false,"required":["kind","path","line","column_utf16"],"properties":{
                                        "kind":{"enum":["references"]},
                                        "path":{"type":"string","minLength":1,"description":"Symbol use/declaration path relative to project"},
                                        "line":{"type":"integer","minimum":0,"maximum":4294967295u64},
                                        "column_utf16":{"type":"integer","minimum":0,"maximum":4294967295u64,"description":"Zero-based UTF-16 code units, never column"},
                                        "path_prefix":{"type":"string","minLength":1,"maxLength":512,"description":"Optional exact project-relative file/directory prefix; / separators, case-sensitive, no glob"},
                                        "limit":{"type":"integer","minimum":1,"maximum":64,"default":64},
                                        "cursor":{"type":"string","minLength":1,"maxLength":256,"description":"Opaque next_cursor; same query, filter and limit, fresh request_id. Reruns and checks result; stale_cursor requires restart."}
                                    }}
                                ]}
                            }),
                            "timeout_ms" if d.name=="managed_lsp"=>json!({"type":"integer","minimum":1000,"maximum":120000,"default":60000}),
                            "scope" if d.name=="managed_search_files" => json!({"type":"string","enum":["path","text"],"default":"path"}),
                            "mode" if d.name=="managed_search_files" => json!({"type":"string","enum":["matches","files","count","statistics"],"default":"matches"}),
                            "pattern_mode" if d.name=="managed_search_files" => json!({"type":"string","enum":["literal","regex"],"default":"literal"}),
                            "case_sensitive"|"include_ignored" if d.name=="managed_search_files" => json!({"type":"boolean","default":false}),
                            "include"|"exclude" if d.name=="managed_search_files" => json!({"type":"array","maxItems":16,"items":{"type":"string","maxLength":256}}),
                            "before"|"after" if d.name=="managed_search_files" => json!({"type":"integer","minimum":0,"maximum":5}),
                            "cursor" if d.name=="managed_search_files" => json!({"type":"string","maxLength":1024}),
                            "chars" if d.name=="managed_write_stdin" => json!({"type":"string","minLength":1}),
                            "output_find_mode" => json!({"type":"string","enum":["literal","regex"],"default":"literal"}),
                            "output_find_context" => json!({"type":"integer","minimum":0,"maximum":5,"default":0,"description":"Adjacent context lines, bounded separately from raw byte matching."}),
                            "output_find" => json!({"type":"string","minLength":1,"maxLength":256,"description":"Literal UTF-8 search over retained settled command output; returns byte offsets with explicit gaps and match limits."}),
                            "scope" if d.name=="managed_read_history" => json!({"type":"string","enum":["assignment","prior_chat"],"default":"assignment","description":"Current assignment, or previous public context of this same chat after ACKing its active task."}),
                            "before_id" => json!({"type":"integer","minimum":1}),
                            "files" => json!({"type":"array","minItems":1,"maxItems":16,"items":{
                                "type":"object","required":["path"],"additionalProperties":false,"properties":{
                                    "path":{"type":"string"},"start_line":{"type":"integer","minimum":1},
                                    "end_line":{"type":"integer","minimum":1},
                                    "start_byte":{"type":"integer","minimum":0,"description":"UTF-8 byte offset within start_line; use the previous page's next_start_byte."}
                                }}}),
                            "arguments" => json!({"type":"object","additionalProperties":true}),
                            "cursor" => json!({"type":"integer","minimum":0}),
                            "mode" if d.name=="managed_read_artifact" => json!({"type":"string","enum":["preview","original"],"default":"preview"}),
                            "byte_offset" => json!({"type":"integer","minimum":0,"maximum":9007199254740991u64,"description":"Start at zero or the prior next_byte_offset. Text preview offsets must be UTF-8 character boundaries. Other previews do not paginate."}),
                            "max_bytes" => json!({"type":"integer","minimum":1,"maximum":32768,"description":"Maximum bytes per original page or UTF-8 preview page (minimum 4 for UTF-8); default 8192."}),
                            "artifact_id" => json!({"type":"string","minLength":1,"maxLength":64,"description":"Stable ID returned by the scoped artifact catalog; not a path."}),
                            "filename" => json!({"type":"string","minLength":1,"maxLength":200,"description":"A plain filename, not a local path; up to 200 UTF-8 bytes."}),
                            "content_base64" => json!({"type":"string","maxLength":4194304,"description":"Standard RFC 4648 base64. Entire HTTP JSON request is at most 4 MiB, including envelope; usable decoded payload is below 3 MiB. Prefer path for a local file."}),
                            "artifact_ids" => json!({"type":"array","uniqueItems":true,
                                "items":{"type":"string","format":"uuid"},"description":"IDs returned by managed_publish_artifact for this exact run and assignment. Associates existing artifact IDs with the reply, without copying or republishing their bytes."}),
                            "path" if d.name=="managed_publish_artifact" => json!({"type":"string","minLength":1,"maxLength":1024,"description":"Existing regular local file, registered by reference without a payload copy. Use workspace-relative path (/) or canonical absolute path inside the authorized workspace. Outside paths require already-authorized Windows Full with no selected/enrolled project. Keep the file unchanged and available; no traversal, links, system or protected files."}),
                            "text" if d.name=="managed_publish_artifact" => json!({"type":"string","maxLength":4194304,"description":"Literal inline UTF-8 bytes, at most 4 MiB; entire serialized HTTP JSON request including escaping and envelope must also fit 4 MiB. Prefer path for a local file."}),
                            "output_cursor" => json!({"type":"object","additionalProperties":false,
                                "required":["stdout","stderr"],"properties":{
                                    "stdout":{"type":"integer","minimum":0,"maximum":coding::MAX_OUTPUT_CURSOR},
                                    "stderr":{"type":"integer","minimum":0,"maximum":coding::MAX_OUTPUT_CURSOR}
                                }}),
                            "max_output_tokens" if matches!(d.name,"managed_exec_command"|"managed_write_stdin") =>
                                json!({"type":"integer","minimum":1,"maximum":1000000,"default":coding::DEFAULT_SHELL_OUTPUT_TOKENS,"description":"Approximate byte budget (4 raw bytes per requested token, at most 1048576 bytes per observation)."}),
                            "output_window_bytes" => json!({"type":"integer","minimum":1,"maximum":1048576}),
                            "include_document" => json!({"type":"boolean","description":"With prior_chat and message_id, include an eligible public Markdown attachment from the earlier final reply."}),
                            "include_visuals" => json!({"type":"boolean","description":"With prior_chat and message_id, include eligible static visual source published by an earlier agent."}),
                            "restore" => json!({"type":"boolean","description":"Consumes an existing owner-requested exact Worker Restore after transport proof loss without a second confirmation, or requests separately enrolled Leader recovery. Not required for ordinary Worker connect or authenticated continuity."}),
                            "terminate" => json!({"type":"boolean"}),
                            "max_tokens" => json!({"type":"integer","minimum":1}),
                            "limit" if d.name=="managed_list_operations" => json!({"type":"integer","minimum":1,"maximum":100,"default":50}),
                            "status" if d.name=="managed_list_operations" => json!({"type":"string","enum":["queued","pending","running","succeeded","failed","cancelled","expired","denied","unknown","interrupted"]}),
                            "since_unix"|"until_unix" if d.name=="managed_list_operations" => json!({"type":"integer","minimum":0}),
                            "assignment_filter" if d.name=="managed_list_operations" => json!({"type":"string","format":"uuid","description":"Optional historical assignment filter within your authorized identity and current chat; never a routing field."}),
                            "before_id" if d.name=="managed_list_operations" => json!({"type":"integer","minimum":1}),
                            "tool_name" if d.name=="managed_list_operations" => json!({"type":"string","minLength":1,"maxLength":100}),
                            "project_root" if d.name=="managed_list_operations" => json!({"type":"string","minLength":1,"maxLength":32767,"description":"Exact recorded root string filter, not an access grant."}),
                            "limit" if d.name.starts_with("managed_list_mcp_") || d.name=="managed_tool_search" => json!({"type":"integer","minimum":1,"maximum":100}),
                            "limit" if d.name=="managed_search_files" => json!({"type":"integer","minimum":1,"maximum":100}),
                            "limit" if matches!(d.name,"managed_read_file"|"managed_list_dir") => json!({"type":"integer","minimum":1,"maximum":10000}),
                            "limit" => json!({"type":"integer","minimum":1,"maximum":16,"description":"Page size: an integer from 1 through 16."}),
                            "proposal_kind" => json!({"enum":["budget","task_distribution"]}),
                            "width" | "height" if d.name=="managed_preview_ui" => json!({"type":"integer","minimum":240,"maximum":if *f=="width"{1024}else{768}}),
                            "jsx" => json!({"type":"string","minLength":1,"maxLength":32768,"description":"Raw Agent Chat JSX rooted at Document. No Markdown fence. Use Text or Markdown nodes for simple prose. Markdown attachments still use document."}),
                            "document" => json!({"type":"object","additionalProperties":false,
                                "required":["name","markdown"],"properties":{
                                    "name":{"type":"string","maxLength":128},
                                    "markdown":{"type":"string","maxLength":65536}
                                }
                            }),
                            "parameters" if d.name=="managed_admin_action" => json!({"type":"object","description":"Exact action parameters; allowed fields depend on the selected action."}),
                            "goal_parameters" if d.name.starts_with("managed_goal_") => json!({"type":"object"}),
                            "action" if d.name=="managed_goal_edit" => json!({"enum":["propose","refine","prioritize","claim"]}),
                            "action" if d.name=="managed_goal_status" => json!({"enum":["status","wait"]}),
                            "action" if d.name=="managed_goal_control" => json!({"enum":["activate","pause","stop","resume","cancel","finish","start_next","progress","report"]}),
                            "action" if d.name=="managed_admin_action" => json!({"type":"string","enum":ADMIN_ACTIONS}),
                            "outcome" => json!({"enum":["accepted","refused","error","confirmed"]}),
                            "previous" => json!({"enum":["completed","stopped","absent"]}),
                            "change_outcome" => json!({"enum":["accepted","refused","error"]}),
                            "change_reason" => json!({"enum":["not_authorized","old_host_unknown","host_route_unavailable","fresh_launch_failed"]}),
                            "wait_ms" => json!({"type":"integer","minimum":0,"maximum":60000}),
                            "timeout_ms" if d.name=="managed_exec_command" => json!({"type":"integer","minimum":1,"description":"Optional finite command timeout in milliseconds. Omit to use the application-wide owner setting (30 min by default; Unlimited means no local command timer). An explicit duration cannot exceed a finite owner limit."}),
                            "workdir" if d.name=="managed_exec_command" => json!({"type":"string","description":"Existing directory relative to the managed workspace root, even in Full. Omit or pass . for the root. Absolute, parent-traversing, or escaping paths are not accepted."}),
                            "session_id" | "offset" | "timeout_ms" | "max_output_tokens" => json!({"type":"integer","minimum":1}),
                            "trace_id" if matches!(d.name,"managed_status"|"managed_exec_command"|"managed_get_operation") => json!({"type":"string","format":"uuid","maxLength":36,"description":"Random canonical lowercase UUIDv4. Never pass a run ID, token, or task identifier."}),
                            "wait_until" => json!({"type":"string","enum":["output","exit"],"description":"exit waits for terminal outcome, steering or the yield deadline; output returns early on bytes. Default exit for a cursorless noninteractive call, output otherwise."}),
                            "yield_time_ms" => json!({"type":"integer","minimum":0,"maximum":60000}),
                            "cols" => json!({"type":"integer","minimum":10,"maximum":400}),
                            "rows" => json!({"type":"integer","minimum":3,"maximum":160}),
                            "tty" | "login" | "pipe_input" => json!({"type":"boolean"}),
                            "accept_role" => json!({"type":"string","enum":["worker","leader"]}),
                            "disconnect_reason" => json!({"enum":["idle_timeout","host_ending","stop_turn"]}),
                            "kind" => json!({"enum":["final","intermediate"]}),
                            "plan_action" => json!({"enum":["update","replace","complete","archive"]}),
                            "disposition" => {
                                json!({"enum":["accepted","declined","reported_stopped"]})
                            }
                            _ => json!({"type":"string"}),
                        },
                    )
                })
                .collect();
            properties.insert("outside_work_aware".into(),json!({"type":"boolean","description":"Optional: acknowledge that this call runs outside an active work turn. Calls outside a turn are always allowed and recorded; the result includes an outside_work warning unless this flag is true."}));
            let public_required=d.required.iter().copied().filter(|f|!session_field(d.name,f)).collect::<Vec<_>>();
            let mut input=schema(Value::Object(properties), &public_required);
            let alternatives=match d.name{
                "managed_read_file"=>Some(("path","files")),
                "managed_view_image"=>Some(("path","message_id")),
                "managed_get_operation"=>Some(("operation_id","request_id")),
                _=>None,
            };
            if let Some((a,b))=alternatives {
                // Keep the signature a flat object for clients that translate
                // a top-level union without inheriting its sibling properties.
                // Full JSON Schema and dispatch still reject both and neither.
                Arc::make_mut(&mut input).insert("not".into(),json!({"anyOf":[
                    {"required":[a,b]}, {"not":{"anyOf":[{"required":[a]},{"required":[b]}]}}
                ]}));
            }
            if crate::patchable::SUPPORTED.contains(&d.name){
                // Flat conditional schema; the server validates the identical form.
                let original=crate::patchable::original_required(d.name);
                let mut disallowed=vec![json!({"not":{"anyOf":[{"required":["patch_from"]},{"required":original}]}}),
                    json!({"required":["patch_from"],"not":{"required":["request_id"]}})];
                disallowed.extend(crate::patchable::source_fields(d.name).iter().map(|field|json!({"required":["patch_from",field]})));
                Arc::make_mut(&mut input).insert("not".into(),json!({"anyOf":disallowed}));
            }
            if d.name=="managed_publish_artifact"{
                // Flat object, exactly one of three source forms.
                Arc::make_mut(&mut input).insert("not".into(),json!({"anyOf":[
                    {"required":["path","text"]},{"required":["path","content_base64"]},{"required":["text","content_base64"]},
                    {"not":{"anyOf":[{"required":["path"]},{"required":["text"]},{"required":["content_base64"]}]}}
                ]}));
            }
            d.effects.tool(d.name,d.description,input)
        })
        .collect()
}

pub(super) fn session_route(name:&str)->Option<(bool,bool)>{
    let d=DEFS.iter().find(|d|d.name==name)?;
    if matches!(name,"managed_start_work"|"managed_send_message") {return (d.required.contains(&"runtime_token")||d.optional.contains(&"runtime_token")).then_some((true,false));}
    (d.required.contains(&"runtime_token")||d.optional.contains(&"runtime_token")).then(||
        (d.required.contains(&"assignment_id")||d.optional.contains(&"assignment_id"),
         d.required.contains(&"assignment_id")))
}

pub(super) fn session_field(name:&str,key:&str)->bool{
    session_route(name).is_some()&&matches!(key,"run_id"|"runtime_token"|"assignment_id")
}

pub(super) fn validate_fields(name:&str,v:&Value)->crate::store::Result<()>{
    let d = DEFS
        .iter()
        .find(|d| d.name == name)
        .ok_or("Unknown managed tool")?;
    let fields = v.as_object().ok_or("Expected arguments object")?;
    if fields
        .keys()
        .any(|k| k!="outside_work_aware" && !d.required.contains(&k.as_str()) && !d.optional.contains(&k.as_str()))
        || d.required.iter().any(|k| !fields.contains_key(*k) && !(matches!(name,"managed_start_work"|"managed_send_message") && *k=="assignment_id"))
    {
        return Err("Unexpected or missing managed arguments".into());
    }
    crate::patchable::validate_form(name,v)
}

fn artifact_text_page(bytes:&[u8],start:usize,size:usize)->crate::store::Result<(&str,Option<usize>)>{
    if start>size{return Err("byte_offset is beyond the original artifact".into());}
    let text=match std::str::from_utf8(bytes){
        Ok(text)=>text,
        Err(e) if e.error_len().is_none()&&start.saturating_add(bytes.len())<size=>{
            // A bounded page may end midway through a UTF-8 scalar. Return
            // only its complete prefix and resume exactly at that boundary.
            std::str::from_utf8(&bytes[..e.valid_up_to()]).map_err(|_|"Stored artifact text is not UTF-8")?
        }
        Err(e) if e.valid_up_to()==0=>return Err("byte_offset must point to a UTF-8 character boundary in the artifact".into()),
        Err(_)=>return Err("Stored artifact text is not UTF-8".into()),
    };
    let end=start.saturating_add(text.len());
    if end==start&&start<size{return Err("No complete UTF-8 scalar in bounded artifact page".into());}
    Ok((text,(end<size).then_some(end)))
}

pub(crate) async fn nested_call(s:&Store,name:&str,v:&Value,ctx:&RequestContext<RoleServer>)->crate::store::Result<Value>{
    if !crate::code_mode::NESTED.contains(&name){return Err("Tool unavailable in Code Mode".into())}
    let observed=registered_name(name).filter(|name|s.record_mcp_tool_invocation(name,true).is_ok());
    let result=async {validate_fields(name,v)?;
        if name=="managed_list_operations"{return s.managed_list_operations(string(v,"run_id")?,string(v,"runtime_token")?,string(v,"assignment_id")?,v);}
        if name=="managed_set_chat_title"{return s.managed_set_chat_title(string(v,"run_id")?,string(v,"runtime_token")?,string(v,"assignment_id")?,string(v,"request_id")?,string(v,"title")?);}
        coding::dispatch(s,name,v,ctx).await
    }.await;
    if let Some(name)=observed{let _=s.record_mcp_tool_finished(name,result.is_err());}
    result
}

pub(super) async fn dispatch(
    s: &Store,
    name: &str,
    v: Value,
    ctx: &RequestContext<RoleServer>,
) -> crate::store::Result<Value> {
    validate_fields(name,&v)?;
    let fields = v.as_object().ok_or("Expected arguments object")?;
    let optional_string = |k: &str| {
        if fields.contains_key(k) {
            string(&v, k).map(Some)
        } else {
            Ok(None)
        }
    };
    if name=="managed_admin_action"{
        let action=string(&v,"action")?;
        if !ADMIN_ACTIONS.contains(&action){return Err("Action is not supported by managed_admin_action".into());}
        return s.apply_controller_action(action,&v["parameters"]);
    }
    let run = string(&v, "run_id")?;
    if s.app_shutdown_signal().is_some(){
        if let Some(token)=optional_string("runtime_token")? {
            if let Some(signal)=s.runtime_shutdown_signal(run,token,optional_string("assignment_id")?)? {
                return Ok(signal);
            }
        }
        s.require_app_running()?;
    }
    let token = string(&v, "runtime_token")?;
    if name == "managed_status" {
        let trace=super::status_trace::Trace::from_context(ctx);
        if let Some(t)=&trace{t.store_start();}
        let result=s.pool_runtime_state(run,token);
        if let Some(t)=&trace{t.store_end();}
        return result;
    }
    if name=="managed_disconnect" {
        let assignment=fields.get("assignment_id").map(|_|string(&v,"assignment_id")).transpose()?;
        return s.disconnect_managed_runtime(run,token,assignment,string(&v,"disconnect_reason")?);
    }
    if name=="managed_read_inbox" {
        let assignment=fields.get("assignment_id").map(|_|string(&v,"assignment_id")).transpose()?;
        return managed_inbox_poll(s,run,token,assignment,fields.get("wait_ms"),ctx).await;
    }
    if name == "managed_report_activity" {
        let assignment = if fields.contains_key("assignment_id") {
            Some(string(&v, "assignment_id")?)
        } else {
            None
        };
        s.pool_report_activity(run, token, assignment, string(&v, "detail")?)?;
        return Ok(json!({"recorded":true}));
    }
    if name=="managed_start_work"{
        let assignment=fields.get("assignment_id").and_then(Value::as_str);
        return s.start_managed_work_optional(run,token,assignment,optional_string("chat_id")?.or(optional_string("target_chat_id")?));
    }
    if name=="managed_send_message" && !fields.contains_key("assignment_id"){
        if fields.contains_key("reply_to")||fields.contains_key("finish_through_message_id")||fields.contains_key("artifact_ids"){
            return Err("reply_to, finish_through_message_id and artifact_ids require an active work session".into());
        }
        let framed=crate::message_format::frame_jsx_flow(string(&v,"jsx")?)?;
        let kind=if fields.contains_key("kind"){string(&v,"kind")?}else{"final"};
        let doc:Option<crate::store::DocumentPayload>=fields.get("document").cloned().map(serde_json::from_value).transpose().map_err(|_|"Invalid Markdown attachment payload".to_owned())?;
        let key=optional_string("request_id")?.map(str::to_owned).unwrap_or_else(||uuid::Uuid::new_v4().to_string());
        let target=optional_string("chat_id")?.or(optional_string("target_chat_id")?);
        return s.send_slot_message(run,token,target,&framed,&key,kind,doc.as_ref());
    }
    let assignment = string(&v, "assignment_id")?;
    if name=="managed_list_operations"{return s.managed_list_operations(run,token,assignment,&v);}
    if matches!(name,"managed_exec"|"managed_wait"){
        return crate::code_mode::dispatch(s,name,&v,ctx).await;
    }
    let inbox_image=name=="managed_view_image"&&fields.contains_key("message_id");
    if crate::code_mode::NESTED.contains(&name)&&!inbox_image&&name!="managed_set_chat_title"{
        return coding::dispatch(s,name,&v,ctx).await;
    }
    let positive = |k: &str| {
        v[k].as_i64()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("Invalid {k}"))
    };
    match name {
        "managed_set_chat_title"=>{
            let key=optional_string("request_id")?.map(str::to_owned).unwrap_or_else(||uuid::Uuid::new_v4().to_string());
            s.managed_set_chat_title(run,token,assignment,&key,string(&v,"title")?)
        },
        "managed_get_plan"=>serde_json::to_value(s.managed_plan_target(run,token,assignment,optional_string("target_chat_id")?)?).map_err(|e|e.to_string()),
        "managed_goal_create"=>s.managed_goal_create(run,token,assignment,&v["goal_parameters"]),
        "managed_goal_current_task"=>s.managed_goal(run,token,assignment,"current_task",&v["goal_parameters"]),
        "managed_goal_status"=>{let action=string(&v,"action")?;match action{"wait"=>s.wait_managed_goal(run,token,assignment,&v["goal_parameters"]).await,"status"=>s.managed_goal(run,token,assignment,action,&v["goal_parameters"]),_=>Err("Unsupported goal status action".into())}},
        "managed_goal_edit"|"managed_goal_control"=>{let action=string(&v,"action")?;let allowed=if name=="managed_goal_edit"{matches!(action,"propose"|"refine"|"prioritize"|"claim")}else{matches!(action,"activate"|"pause"|"stop"|"resume"|"cancel"|"finish"|"start_next"|"progress"|"report")};if !allowed{return Err("Unsupported action for this goal tool".into());}s.managed_goal(run,token,assignment,action,&v["goal_parameters"])},
        "managed_update_plan"=>{
            let target=optional_string("target_chat_id")?.map(str::to_owned);
            let expected=match v.get("expected_revision"){
                Some(value)=>value.as_i64().filter(|x|*x>=0).ok_or("Invalid expected_revision")?,
                None=>s.managed_plan_target(run,token,assignment,target.as_deref())?.revision,
            };
            let steps=&v["plan"];
            if !steps.as_array().is_some_and(|steps|!steps.is_empty()){return Err("Expected nonempty structured plan steps".into());}
            let steps=serde_json::from_value::<Vec<crate::task_plan::Step>>(steps.clone()).map_err(|e|e.to_string())?;
            let explanation=if v["explanation"].is_null(){None}else{optional_string("explanation")?.map(str::to_owned)};
            let key=optional_string("request_id")?.map(str::to_owned).unwrap_or_else(||uuid::Uuid::new_v4().to_string());
            let proof=s.update_managed_plan_target(run,token,assignment,&key,expected,explanation,steps,None,optional_string("work_context")?.map(str::to_owned),optional_string("verification_note")?.map(str::to_owned),optional_string("plan_action")?,target.as_deref())?;
            serde_json::to_value(proof).map_err(|e|e.to_string())
        }
        "managed_cancel_operation"=>{
            let mid=positive("operation_id")?;
            let call=s.cancel_managed_operation(run,token,assignment,mid)?;
            Ok(json!({"operation_id":mid,"status":call.status,"cancel_requested":call.cancel_requested,
                "settled":!call.in_flight(),"effects_rolled_back":false,"exit_code":call.process_exit_code()}))
        }
        "managed_resize_terminal"=>{
            let mid=positive("session_id")?;
            let dimension=|k:&str|positive(k).and_then(|n|u16::try_from(n).map_err(|_|format!("Invalid {k}")));
            let size=crate::local_tool::PtySize::new(dimension("cols")?,dimension("rows")?)?;
            let (store,r,t,a)=(s.clone(),run.to_owned(),token.to_owned(),assignment.to_owned());
            tokio::task::spawn_blocking(move||store.coding_resize(&r,&t,&a,mid,size)).await.map_err(|e|e.to_string())??;
            Ok(json!({"session_id":mid,"cols":size.cols,"rows":size.rows,"resized":true}))
        }
        "managed_request_owner_authorization" => {
            let mid=fields.get("message_id").map(|_|positive("message_id")).transpose()?;
            let key=optional_string("request_id")?.map(str::to_owned).unwrap_or_else(||uuid::Uuid::new_v4().to_string());
            s.request_managed_owner_authorization(run,token,assignment,&key,mid)
        }
        "managed_find_repository" => s.pool_find_managed_repository(run,token,assignment,string(&v,"name")?),
        "managed_read_history" => {
            let before=fields.get("before_id").map(|_|positive("before_id")).transpose()?;
            let limit=fields.get("limit").map(|v|v.as_u64().filter(|x|(1..=16).contains(x))
                .map(|x|x as usize).ok_or("limit must be an integer from 1 to 16")).transpose()?;
            if let Some(chat)=optional_string("chat_id")?.or(optional_string("target_chat_id")?) {
                return s.managed_chat_history(run,token,assignment,chat,before,limit.unwrap_or(8),optional_string("scope")?.unwrap_or("all"));
            }
            let scope=optional_string("scope")?.unwrap_or("assignment");
            let visuals=fields.get("include_visuals").map(|v|v.as_bool().ok_or("include_visuals must be boolean")).transpose()?.unwrap_or(false);
            let document=fields.get("include_document").map(|v|v.as_bool().ok_or("include_document must be boolean")).transpose()?.unwrap_or(false);
            if (visuals||document)&&(scope!="prior_chat"||!fields.contains_key("message_id")){
                return Err("include_visuals and include_document require scope=prior_chat and message_id".into());
            }
            match scope {
                "assignment" if !fields.contains_key("message_id")=>s.managed_conversation(run,token,assignment,before,limit.unwrap_or(8)),
                "assignment"=>Err("message_id requires scope=prior_chat".into()),
                "prior_chat"=>{
                    let exact=fields.get("message_id").map(|_|positive("message_id")).transpose()?;
                    if exact.is_some()&&(before.is_some()||limit.is_some()){
                        return Err("message_id cannot be combined with before_id or limit".into());
                    }
                    s.managed_prior_chat_history(run,token,assignment,before,limit,exact,visuals,document)
                },
                _=>Err("scope must be assignment or prior_chat".into()),
            }
        }
        #[cfg(feature="desktop")]
        "managed_preview_ui" => {
            static PREVIEWS:tokio::sync::Semaphore=tokio::sync::Semaphore::const_new(2);
            let dimension=|key,default,max|->crate::store::Result<u32>{
                match fields.get(key){
                    None=>Ok(default),
                    Some(n)=>n.as_u64().filter(|n|(240..=max).contains(n))
                        .map(|n|n as u32).ok_or_else(||format!("{key} must be an integer from 240 to {max}")),
                }
            };
            let width=dimension("width",760,1024)?;
            let height=dimension("height",600,768)?;
            let jsx=string(&v,"jsx")?;
            if jsx.len()>32768{return Err("jsx exceeds 32768 bytes".into());}
            s.verify_managed_assignment(run,token,assignment)?;
            let permit=PREVIEWS.try_acquire().map_err(|_|"Both Rune preview workers are busy")?;
            let jsx=jsx.to_owned();
            let (png,cut_labels,budget)=tokio::task::spawn_blocking(move||{
                let _permit=permit;
                crate::presentation::render_mcp_preview(&jsx,width,height)
            }).await.map_err(|_|"Rune preview worker stopped")??;
            s.verify_managed_assignment(run,token,assignment)?;
            use base64::Engine;
            Ok(json!({"preview":{"mime":"image/png","width":width,"height":height,
                "elided_labels":cut_labels,"size_bytes":png.len(),"renderer":"rune_chat_static",
                "budget":{"used":budget,"limits":{"source_bytes":32768,"lowered_bytes":32768,
                    "expanded_bytes":65536,"layout_nodes":128,"evaluation_cost":250000}}},
                "_image_data":base64::engine::general_purpose::STANDARD.encode(png)}))
        }
        "managed_list_artifacts" => {
            let mid=fields.get("message_id").map(|_|positive("message_id")).transpose()?;
            Ok(json!({"artifacts":s.managed_artifacts(run,token,assignment,mid)?}))
        }
        "managed_read_artifact" => {
            use base64::Engine;
            let id=string(&v,"artifact_id")?;
            let artifact=s.managed_artifact_metadata(run,token,assignment,id)?;
            let bounded=|key,default,min,max| match fields.get(key) {
                None=>Ok(default),
                Some(n)=>n.as_u64().filter(|n|(min..=max).contains(n))
                    .and_then(|n|usize::try_from(n).ok()).ok_or_else(||format!("Invalid {key}")),
            };
            let mode=fields.get("mode").map(|v|v.as_str().ok_or("Invalid artifact read mode")).transpose()?.unwrap_or("preview");
            let max_offset=9007199254740991u64;
            if mode=="original" {
                let start=bounded("byte_offset",0,0,max_offset)?;
                let max=bounded("max_bytes",8192,1,32768)?;
                if start>artifact.size{return Err("byte_offset is beyond the original artifact".into());}
                let (artifact,bytes)=s.managed_artifact_page(run,token,assignment,id,start,max)?;
                let end=start.saturating_add(bytes.len());
                return Ok(json!({"artifact":artifact,"content_base64":base64::engine::general_purpose::STANDARD.encode(bytes),
                    "byte_offset":start,"next_byte_offset":(end<artifact.size).then_some(end)}));
            }
            if mode!="preview"{return Err("Invalid artifact read mode".into());}
            use crate::store::ArtifactKind;
            if matches!(artifact.kind,ArtifactKind::Image) {
                if fields.contains_key("byte_offset") || fields.contains_key("max_bytes") {
                    return Err("An image preview is not paginated; request mode=original to page the original".into());
                }
                const MAX_PREVIEW_SOURCE:usize=4*1024*1024;
                if artifact.size>MAX_PREVIEW_SOURCE{s.managed_artifact_page(run,token,assignment,id,0,0)?;return Ok(json!({"artifact":artifact,"preview":null,"preview_unavailable":"image preview exceeds bounded source budget; use mode=original"}));}
                static PREVIEWS:tokio::sync::Semaphore=tokio::sync::Semaphore::const_new(2);
                let permit=PREVIEWS.try_acquire().map_err(|_|"Both artifact preview workers are busy")?;
                let (artifact,bytes)=s.managed_artifact_page(run,token,assignment,id,0,MAX_PREVIEW_SOURCE)?;
                if bytes.len()!=artifact.size{return Err("Artifact image preview could not read complete bounded source".into());}
                let filename=artifact.name.clone();
                let (preview,mime,width,height,transcoded)=tokio::task::spawn_blocking(move||{
                    let _permit=permit;
                    let image=crate::attachments::decode(&filename,bytes)?;
                    crate::attachments::model_preview(&image)
                }).await.map_err(|_|"Artifact preview worker stopped")??;
                s.verify_managed_assignment(run,token,assignment)?;
                Ok(json!({"artifact":artifact,"preview":{"mime":mime,"width":width,
                    "height":height,"original":!transcoded,"size_bytes":preview.len()},
                    "_image_data":base64::engine::general_purpose::STANDARD.encode(preview)}))
            } else if matches!(artifact.kind,ArtifactKind::Markdown|ArtifactKind::Text) {
                let start=bounded("byte_offset",0,0,max_offset)?;
                let max=bounded("max_bytes",8192,4,32768)?;
                if start>artifact.size{return Err("byte_offset is beyond the original artifact".into());}
                let (artifact,bytes)=s.managed_artifact_page(run,token,assignment,id,start,max)?;
                let (text,next)=artifact_text_page(&bytes,start,artifact.size)?;
                Ok(json!({"artifact":artifact,"text":text,"byte_offset":start,"next_byte_offset":next}))
            } else {
                if fields.contains_key("byte_offset") || fields.contains_key("max_bytes"){
                    return Err("An opaque file has no preview; request mode=original to page the original".into());
                }
                s.managed_artifact_page(run,token,assignment,id,0,0)?;
                Ok(json!({"artifact":artifact,"preview":null}))
            }
        }
        "managed_publish_artifact" => {
            use base64::Engine;
            let filename=string(&v,"filename")?.to_owned();
            // The input forms are disjoint, and the large-file route sends
            // only the checked local path through MCP, not serialized file bytes.
            enum Source{Inline(Vec<u8>),Path(std::path::PathBuf)}
            let source=match (fields.contains_key("path"),fields.contains_key("text"),fields.contains_key("content_base64")) {
                (true,false,false)=>{
                    let path=string(&v,"path")?;
                    if !std::path::Path::new(path).is_absolute(){crate::managed_path::relative_source(path)?;}
                    Source::Path(std::path::PathBuf::from(path))
                }
                (false,true,false)=>{
                    let text=string(&v,"text")?;
                    if text.len()>4*1024*1024 {return Err("Inline artifact exceeds the HTTP byte budget; use path for a local file".into());}
                    Source::Inline(text.as_bytes().to_vec())
                }
                (false,false,true)=>{
                    let encoded=string(&v,"content_base64")?;
                    if encoded.len()>4*1024*1024 {return Err("Inline base64 exceeds HTTP byte budget; use path for a local file".into());}
                    let bytes=base64::engine::general_purpose::STANDARD.decode(encoded)
                        .map_err(|_|"Invalid standard base64 artifact payload")?;
                    Source::Inline(bytes)
                }
                _=>return Err("Supply exactly one of path, text or content_base64".into()),
            };
            // Validation occurs again on the checked source and storage commit.
            static PUBLISHERS:tokio::sync::Semaphore=tokio::sync::Semaphore::const_new(2);
            let permit=PUBLISHERS.try_acquire().map_err(|_|"Both artifact publishers are busy")?;
            let (s,run,token,assignment)=(s.clone(),run.to_owned(),token.to_owned(),assignment.to_owned());
            let artifact=tokio::task::spawn_blocking(move||{
                let _permit=permit;
                match source{
                    Source::Inline(bytes)=>s.publish_managed_artifact(&run,&token,&assignment,&filename,bytes),
                    Source::Path(path)=>s.publish_managed_artifact_path(&run,&token,&assignment,&filename,&path),
                }
            }).await.map_err(|_|"Artifact publisher stopped")??;
            Ok(json!({"artifact":artifact}))
        }
        "managed_propose_allocation" => s.propose_pool_allocation(
            run,
            token,
            assignment,
            string(&v, "request_id")?,
            string(&v, "proposal_kind")?,
            string(&v, "detail")?,
        ),
        "managed_wait_leader" => {
            // Validate the Leader credential before acquiring any conversation receipts.
            s.verify_pool_leader_assignment(run, token, assignment)?;
            let cursor = match fields.get("after_seq") {
                Some(x) => x.as_i64().filter(|n| *n >= 0).ok_or("Invalid after_seq")?,
                None => 0,
            };
            let ms = match fields.get("wait_ms") {
                Some(x) => x
                    .as_u64()
                    .filter(|n| *n <= 60000)
                    .ok_or("Invalid wait_ms")?,
                None => 0,
            };
            let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
            let notifier = s.notifier();
            let mut guard = None;
            loop {
                let wake = notifier.notified();
                tokio::pin!(wake);
                wake.as_mut().enable();
                if let Some(signal)=s.runtime_shutdown_signal(run,token,Some(assignment))? {return Ok(signal);}
                let events = s.pool_control_page(None, Some((run, token)), cursor)?;
                let messages = s.managed_inbox(run, token, assignment)?;
                if !events.is_empty()
                    || !messages.is_empty()
                    || tokio::time::Instant::now() >= deadline
                {
                    let timed = events.is_empty() && messages.is_empty() && ms > 0;
                    let next = events.last().map_or(cursor, |e| e.seq);
                    return Ok(json!({"assignment_id":assignment,"messages":messages,
                               "control_events":events,"next_after_seq":next,"timed_out":timed}));
                }
                if guard.is_none() {
                    guard = Some(s.begin_control_wait(run, token, deadline.into_std())?);
                }
                tokio::select! {_=ctx.ct.cancelled()=>return Err("Leader poll cancelled; lanes retained".into()),
                _=tokio::time::sleep_until(deadline)=>{},_=&mut wake=>{}}
            }
        }
        "managed_get_project_context" => s.pool_project_context_after_delivery(run,token,assignment),
        "managed_report_signature_check" => {
            let revision=v["expected_revision"].as_i64().filter(|n|*n>=0).ok_or("Invalid expected_revision")?;
            let next=string(&v,"signature_state")?;
            let mid=positive("message_id")?;
            let superseded=s.report_signature_check(run,token,assignment,mid,revision,next)?;
            if next=="checking" {
                let proof=if let Ok(owner)=s.managed_owner_message_authentication(run,token,assignment,mid) {
                    json!({"kind":"owner","proof":owner})
                } else {Value::Null};
                return Ok(json!({"reported":true,"proof":proof}));
            }
            Ok(json!({"reported":true,"acknowledged":matches!(next,"verified"|"unsigned"),"recovery_superseded_messages":superseded}))
        }
        "managed_send_message" => {
            let framed=crate::message_format::frame_jsx_flow(string(&v,"jsx")?)?;
            let msg=&framed;
            let kind = if fields.contains_key("kind") {
                string(&v, "kind")?
            } else {
                "final"
            };
            let doc: Option<crate::store::DocumentPayload> = fields
                .get("document")
                .cloned()
                .map(serde_json::from_value)
                .transpose()
                .map_err(|_| "Invalid Markdown attachment payload".to_owned())?;
            let reply_to=fields.get("finish_through_message_id").map(|_|positive("finish_through_message_id")).transpose()?;
            let reference=fields.get("reply_to").map(|value| {
                let obj=value.as_object().filter(|o|o.len()==2).ok_or("Invalid reply_to")?;
                let mid=obj.get("message_id").and_then(Value::as_i64).filter(|n|*n>0).ok_or("Invalid reply_to.message_id")?;
                let revision=obj.get("revision").and_then(Value::as_i64).filter(|n|*n>=0).ok_or("Invalid reply_to.revision")?;
                Ok::<_,&str>((mid,revision))
            }).transpose()?;
            let artifact_ids=if let Some(ids)=fields.get("artifact_ids") {
                let ids=ids.as_array().ok_or("artifact_ids must be an array of published IDs")?;
                let mut parsed=Vec::<String>::with_capacity(ids.len());
                let mut unique=std::collections::BTreeSet::new();
                for id in ids {
                    let id=id.as_str().ok_or("Invalid published artifact ID")?;
                    let uid=uuid::Uuid::parse_str(id).map_err(|_|"Invalid published artifact ID")?;
                    let canonical=uid.to_string();
                    if id!=canonical {return Err("Use the exact published artifact ID".into());}
                    if !unique.insert(canonical.clone()) {return Err("Duplicate published artifact ID".into());}
                    parsed.push(canonical);
                }
                parsed
            } else {Vec::new()};
            let target=optional_string("chat_id")?.or(optional_string("target_chat_id")?);
            let key=optional_string("request_id")?.map(str::to_owned).unwrap_or_else(||uuid::Uuid::new_v4().to_string());
            let (mid,finished,target_chat)=s.send_pool_message_to_chat(run,token,assignment,target,msg,
                &key,kind,doc.as_ref(),reply_to,reference,&artifact_ids)?;
            let released=if target.is_none() || target==Some(target_chat.as_str()) {
                match finished {Some(through)=>s.task_lease_released(run,token,assignment,through)?,None=>false}
            } else {false};
            Ok(json!({"message_id":mid,"chat_id":target_chat,"finished_through_message_id":finished,
                "assignment_released":released,
                "next_action":if released{"poll_application"}else if kind=="final"{"return_to_inbox_while_host_permits"}else{"continue_current_task"}}))
        }
        "managed_view_image" if inbox_image => {
            if fields.contains_key("path")||fields.contains_key("request_id"){
                return Err("message_id cannot be combined with path or request_id".into());
            }
            let mid = positive("message_id")?;
            let image = s.managed_image(run, token, assignment, mid)?;
            let result=tokio::task::spawn_blocking(move||{
                use base64::Engine;
                let (bytes,mime,width,height,transcoded)=crate::attachments::model_preview(&image)?;
                Ok::<_,String>(json!({"message_id":mid,"image":image.info,"preview":{"mime":mime,"width":width,
                    "height":height,"original":!transcoded,"size_bytes":bytes.len()},"_image_data":base64::engine::general_purpose::STANDARD.encode(bytes)}))
            }).await.map_err(|_|"Image preview worker stopped".to_owned())??;
            // Do not return an image if ownership changed while the worker was active.
            s.verify_managed_assignment(run, token, assignment)?;
            Ok(result)
        }
        _ => Err("Unknown managed tool".into()),
    }
}


pub(super) async fn connect_inbox(
    s:&Store,mut reply:Value,wait_ms:Option<&Value>,ctx:&RequestContext<RoleServer>,
)->crate::store::Result<Value>{
    let run=reply["run_id"].as_str().ok_or("Missing runtime binding")?.to_owned();
    let token=reply["runtime_token"].as_str().ok_or("Missing private runtime credential")?.to_owned();
    let immediate=json!(0);
    let context_before=reply["assignment_id"].as_str().map(|a|s.reserved_historical_context(&run,&token,a)).transpose()?.unwrap_or(json!([]));
    let wait_ms=if context_before.as_array().is_some_and(|x|!x.is_empty()){Some(&immediate)}else{wait_ms};
    let page=match managed_inbox_poll(s,&run,&token,reply["assignment_id"].as_str(),wait_ms,ctx).await {
        Ok(page)=>page,
        Err(_)=>json!({"inbox_outcome":"unknown","messages":[],"assignment_id":reply["assignment_id"],"next_action":"managed_read_inbox"}),
    };
    if let Some(fields)=page.as_object(){for (k,v) in fields{reply[k]=v.clone();}}
    if let Some(a)=reply["assignment_id"].as_str(){let context=s.reserved_historical_context(&run,&token,a)?;if context.as_array().is_some_and(|x|!x.is_empty()){reply["historical_pending_context"]=context;reply["historical_context_authority"]=json!("read-only; fresh independently verified owner instruction required before effects");}}
    if let Some(host_ref)=reply["agent_ref"].as_str().map(|id|s.host_session_ref(id)).transpose()?.flatten(){
        reply["agent_name"]=json!(host_ref);
    }
    Ok(reply)
}

async fn managed_inbox_poll(
    s:&Store,run:&str,token:&str,assignment:Option<&str>,wait_ms:Option<&Value>,ctx:&RequestContext<RoleServer>,
)->crate::store::Result<Value>{
    let ms=wait_ms.map(|x|x.as_u64().filter(|n|*n<=60_000).ok_or("Invalid wait_ms"))
        .transpose()?.unwrap_or(0);
    let deadline=tokio::time::Instant::now()+Duration::from_millis(ms);
    let notifier=s.notifier();
    let mut guard=None;
    loop {
        // Register before checking assignment or inbox; neither owner input
        // nor acknowledgement may be lost between the DB read and the wait.
        let wake=notifier.notified();
        tokio::pin!(wake);wake.as_mut().enable();
        if let Some(signal)=s.runtime_shutdown_signal(run,token,assignment)? {return Ok(signal);}
        let mut messages=Vec::new();
        if let Some(assignment)=assignment {
            messages=s.managed_inbox(run,token,assignment)?;
        } else {
            let status=s.pool_runtime_state(run,token)?;
            if !status["assignment"].is_null() {
                let exact=status["assignment"]["id"].as_str().ok_or("Assigned route has no exact ID")?;
                // managed_inbox independently rechecks token and the same assignment
                // in the delivery transaction; a raced release cannot route old content.
                let messages=s.managed_inbox(run,token,exact)?;
                let context=s.reserved_historical_context(run,token,exact)?;
                return Ok(json!({"assignment":status["assignment"],"assignment_id":exact,"messages":messages,"historical_pending_context":context,"historical_context_authority":"read-only; fresh independently verified owner instruction required before effects",
                    "time_out":false,"next_action":"continue_inbox_while_host_permits"}));
            }
        }
        let idle=s.managed_idle_view(run,token)?;
        let expired=messages.is_empty()&&idle.as_ref().is_some_and(|v|v.expired);
        if !messages.is_empty() || expired || tokio::time::Instant::now()>=deadline {
            return Ok(json!({"assignment_id":assignment,"time_out":messages.is_empty()&&!expired&&ms>0,
                "messages":messages,"idle":idle,"idle_expired":expired,
                "next_action":if expired{"managed_disconnect"}else{"continue_inbox_while_host_permits"}}));
        }
        if guard.is_none() {
            match s.begin_pool_wait_exact(run,token,assignment,deadline.into_std()){
                Ok(g)=>guard=Some(g),
                Err(e) if assignment.is_none()&&e.starts_with("Assignment changed")=>continue,
                Err(e)=>return Err(e),
            }
        }
        let idle_deadline=idle.as_ref().filter(|v|!v.unfinished).and_then(|v|v.deadline_unix)
            .map(|t|tokio::time::Instant::now()+Duration::from_secs((t-crate::approval::now() as i64).max(0) as u64))
            .map_or(deadline,|t|t.min(deadline));
        tokio::select!{
            _=ctx.ct.cancelled()=>return Err("Wait cancelled; inbox retained".into()),
            _=tokio::time::sleep_until(idle_deadline)=>{},
            _=&mut wake=>{},
        }
    }
}


#[cfg(test)]
pub(super) mod lifecycle_http_tests {
    mod coding_tests { include!("mcp_coding_tests.rs"); }
    use super::*;
    use std::{path::Path, time::Duration};

    #[derive(Clone)]
    pub(crate) struct Client {
        http:reqwest::Client,
        url:String,
        session:Option<String>,
        previous_session:Option<String>,
        protocol:String,
        instructions:String,
        sequence:u64,
        last_app_us:Option<u128>,
        fixture_items:std::collections::HashMap<i64,Value>,
        fixture_proofs:std::collections::HashMap<i64,Value>,
    }

    impl Client {
        pub(crate) async fn connect(url:String)->Self {Self::connect_named(url,"Generic lifecycle test client").await}
        async fn connect_named(url:String,name:&str)->Self {
            let mut s=Self{
                http:reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(8)).build().unwrap(),
                url,session:None,previous_session:None,protocol:"2025-11-25".into(),instructions:String::new(),sequence:0,last_app_us:None,fixture_items:Default::default(),fixture_proofs:Default::default(),
            };
            let init=s.rpc("initialize",json!({"protocolVersion":s.protocol,"capabilities":{},
                "clientInfo":{"name":name,"version":"1"}}),false).await;
            s.protocol=init["protocolVersion"].as_str().expect("MCP protocol response").into();
            s.instructions=init["instructions"].as_str().unwrap_or_default().into();
            assert!(s.session.is_some());
            s.rpc("notifications/initialized",json!({}),true).await;
            s
        }
        pub(crate) async fn connect_strict(url:String)->Self {
            Self::connect_named(url,"Session-bound lifecycle acceptance").await
        }
        pub(crate) fn retained_transport_fixture(&self)->String {self.session.clone().unwrap()}
        pub(crate) async fn resume_transport_fixture(&mut self,previous:String,args:Value)->Value{
            self.previous_session=Some(previous);let out=self.call("managed_connect",args).await;self.previous_session=None;out
        }
        pub(crate) async fn close(mut self) {
            let session=self.session.take().expect("MCP session");
            let reply=self.http.delete(&self.url).header("Mcp-Session-Id",session)
                .header("MCP-Protocol-Version",&self.protocol).send().await.unwrap();
            assert!(reply.status().is_success(),"MCP session DELETE failed: {}",reply.status());
        }
        pub(crate) async fn rpc(&mut self,method:&str,params:Value,notice:bool)->Value{
            static NEXT_REQUEST_ID:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(1);
            self.sequence=NEXT_REQUEST_ID.fetch_add(1,std::sync::atomic::Ordering::Relaxed);
            let mut wire=json!({"jsonrpc":"2.0","method":method,"params":params});
            if !notice {wire["id"]=json!(self.sequence);}
            let mut req=self.http.post(&self.url)
                .header("Content-Type","application/json")
                .header("Accept","application/json, text/event-stream")
                .header("MCP-Protocol-Version",&self.protocol);
            if let Some(session)=&self.session {req=req.header("Mcp-Session-Id",session);}
            if method=="tools/call"&&wire["params"]["name"]=="managed_connect"&&let Some(previous)=&self.previous_session{req=req.header("X-Agent-Chat-Previous-MCP-Session",previous);}
            let res=req.body(wire.to_string()).send().await.unwrap();
            assert!(res.status().is_success(),"MCP HTTP status {}",res.status());
            self.last_app_us=res.headers().get("x-agent-chat-fixture-app-us").and_then(|v|v.to_str().ok()).and_then(|v|v.parse().ok());
            if let Some(h)=res.headers().get("Mcp-Session-Id"){self.session=Some(h.to_str().unwrap().into());}
            if notice{return Value::Null;}
            let is_sse=res.headers().get("Content-Type").is_some_and(|x|x.to_str().unwrap_or("").contains("text/event-stream"));
            let body=res.text().await.unwrap();
            let parsed:Value=if is_sse {body.lines().filter_map(|s|s.strip_prefix("data: "))
                .filter_map(|s|serde_json::from_str::<Value>(s).ok()).find(|x|x["id"]==self.sequence)
                .expect("MCP SSE returned the matched id")}else{serde_json::from_str(&body).unwrap()};
            assert!(parsed.get("error").is_none(),"MCP JSON-RPC returned an error");
            parsed["result"].clone()
        }
        pub(crate) async fn proof_fixture(&mut self,mut args:Value)->Value {
            let mid=args["message_id"].clone();
            args.as_object_mut().unwrap().remove("message_id");
            let id=mid.as_i64().unwrap();
            if !self.fixture_items.contains_key(&id) { self.call("managed_read_inbox",args.clone()).await; }
            let item=self.fixture_items.get(&id).expect("fixture message is delivered").clone();
            args["message_id"]=mid;
            args["expected_revision"]=json!(item["revision"].as_i64().unwrap_or(0));
            args["signature_state"]=json!("checking");
            if let Some(proof)=self.fixture_proofs.get(&id){return proof.clone();}
            let proof=self.call("managed_report_signature_check",args).await["proof"]["proof"].clone();
            self.fixture_proofs.insert(id,proof.clone()); proof
        }
        pub(crate) async fn accept_fixture(&mut self,mut args:Value)->Value {
            let mid=args["message_id"].clone();
            args.as_object_mut().unwrap().remove("message_id");
            let id=mid.as_i64().unwrap();
            if !self.fixture_items.contains_key(&id) { self.call("managed_read_inbox",args.clone()).await; }
            let item=self.fixture_items.get(&id).expect("fixture message is delivered").clone();
            args["message_id"]=mid;
            args["expected_revision"]=json!(item["revision"].as_i64().unwrap_or(0));
            args["signature_state"]=json!("checking");
            let proof=self.call("managed_report_signature_check",args.clone()).await["proof"]["proof"].clone();
            self.fixture_proofs.insert(id,proof);
            args["signature_state"]=json!(if item["signature_present"]==true {"verified"}else{"unsigned"});
            self.call("managed_report_signature_check",args).await
        }
        pub(crate) async fn call(&mut self,name:&str,args:Value)->Value{
            let result=self.rpc("tools/call",json!({"name":name,"arguments":args}),false).await;
            assert_ne!(result["isError"],true,"Managed tool {name} refused: {}", result["structuredContent"]["error"]);
            let value=result["structuredContent"].clone();
            if let Some(items)=value["messages"].as_array(){
                for item in items {if let Some(id)=item["id"].as_i64(){self.fixture_items.insert(id,item.clone());}}
            }
            value
        }
    }

    #[tokio::test(flavor="multi_thread",worker_threads=3)]
    async fn status_trace_correlates_http_frames_and_errors_without_secret_data(){
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let lines=std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let target=lines.clone();
        let sink=super::super::status_trace::Switch::new(move|line|target.lock().unwrap().push(line.into()));
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url=format!("http://{}/mcp",listener.local_addr().unwrap());
        let server=tokio::spawn(super::super::serve_with_status_trace(s.clone(),listener,Some(sink)));
        let mut a=Client::connect(url.clone()).await;
        let mut b=Client::connect(url.clone()).await;
        let connection=a.call("managed_connect",json!({"model":"fixture","wait_ms":0})).await;
        let run=connection["run_id"].as_str().unwrap();
        lines.lock().unwrap().clear();
        let ref_a=uuid::Uuid::new_v4().to_string();
        let ref_b=uuid::Uuid::new_v4().to_string();
        let (one,two)=tokio::join!(
            a.rpc("tools/call",json!({"name":"managed_status","arguments":{
                "trace_id":ref_a}}),false),
            b.rpc("tools/call",json!({"name":"managed_status","arguments":{
                "runtime_token":"redaction-test-secret-token","trace_id":ref_b}}),false)
        );
        assert_ne!(one["isError"],true);
        assert_eq!(two["isError"],true);
        assert_eq!(one["_meta"]["agent-chat/status-trace"]["trace_id"],ref_a);
        // Pre-dispatch refusals must not masquerade as an authenticated status result.
        let no=a.rpc("tools/call",json!({"name":"managed_status","arguments":{
             }}),false).await;
        assert_eq!(no["_meta"]["agent-chat/status-trace"]["correlation_state"],"missing");
        let ref_http=uuid::Uuid::new_v4().to_string();
        let rejected=a.http.post(&url).header("Accept","application/json, text/event-stream")
            .header("traceparent","00-0123456789abcdef0123456789abcdef-0123456789abcdef-00")
            .header("Content-Type","application/json").header("Mcp-Session-Id",a.session.as_ref().unwrap())
            .header("MCP-Protocol-Version",&a.protocol).header("X-Agent-Chat-Status-Trace",&ref_http)
            .header("X-Fixture-Secret","redaction-test-secret-header").body("{redaction-test-secret-body").send().await.unwrap();
        let status=rejected.status().as_u16();
        let _=rejected.bytes().await.unwrap();
        assert!(status>=400);
        let mut rows=Vec::new();
        for _ in 0..30{
            rows=lines.lock().unwrap().iter().map(|l|serde_json::from_str::<Value>(l.split_once(' ').unwrap().1).unwrap()).filter(|v|v["record_kind"]=="end"&&(v["tool"]=="managed_status"||v["correlation"]==ref_http)).collect();
            if rows.len()==4{break;}
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(rows.len(),4,"{rows:?}");
        assert!(lines.lock().unwrap().iter().any(|l|l.contains("\"record_kind\":\"tool_enter\"")&&l.contains(&ref_a)));
        for (reference,outcome) in [(&ref_a,"ok"),(&ref_b,"error")]{
            let row=rows.iter().find(|r|r["correlation"]==reference.as_str()).unwrap();
            assert_eq!(row["tool"],"managed_status");
            assert_eq!(row["traceparent_state"],"missing");
            assert!(row["connection_request_index"].as_u64().unwrap()>0);
            assert!(row["request_first_chunk_us"].as_u64().unwrap()<=row["request_body_end_us"].as_u64().unwrap());
            if outcome=="ok"{assert_eq!(row["tool_outcome"],"ok");}
            assert_eq!(row["transport_outcome"],"response_body_completed_locally");
            if outcome=="ok" { for (p,q) in [("request_body_end_us","tool_enter_us"),("tool_enter_us","tool_dispatch_begin_us"),
                ("tool_dispatch_begin_us","tool_dispatch_end_us"),("tool_dispatch_end_us","tool_adapted_us"),
                ("http_headers_ready_us","response_first_chunk_ready_us"),("response_first_chunk_ready_us","response_body_end_us")]{
                assert!(row[p].as_u64().unwrap()<=row[q].as_u64().unwrap(),"{p} {q} {row}");
            }
            assert!(row["status_store_begin_us"].is_number()&&row["status_store_end_us"].is_number()); }
            if outcome=="ok"{
                let us=|field:&str|row[field].as_u64().unwrap();
                eprintln!("isolated correlated status us since ingress: body_end={} tool_enter={} dispatch_begin={} store_begin={} store_end={} adapted={} headers_ready={} body_first={} body_end_reply={}",
                    us("request_body_end_us"),us("tool_enter_us"),us("tool_dispatch_begin_us"),us("status_store_begin_us"),
                    us("status_store_end_us"),us("tool_adapted_us"),us("http_headers_ready_us"),
                    us("response_first_chunk_ready_us"),us("response_body_end_us"));
            }

        }
        let http=rows.iter().find(|r|r["correlation"]==ref_http).unwrap();
        assert_eq!(http["tool"],"unclassified_http");
        assert_eq!(http["traceparent_state"],"unsampled");
        assert!(http["tool_enter_us"].is_null());
        let raw=lines.lock().unwrap().join("\n");
        assert!(!raw.contains("0123456789abcdef"));
        for secret in [run,a.session.as_ref().unwrap().as_str(),
            "redaction-test-secret-token","redaction-test-secret-header","redaction-test-secret-body","authorization","assignment"]{
            assert!(!raw.contains(secret),"leaked forbidden field");
        }

        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let off_url=format!("http://{}/mcp",listener.local_addr().unwrap());
        let off=tokio::spawn(super::super::serve_with_status_trace(s,listener,None));
        let mut disabled=Client::connect(off_url).await;
        disabled.call("managed_connect",json!({"model":"fixture","wait_ms":0})).await;
        let plain=disabled.rpc("tools/call",json!({"name":"managed_status","arguments":{
            "trace_id":ref_a}}),false).await;
        assert_ne!(plain["isError"],true);
        assert!(plain["_meta"]["agent-chat/status-trace"].is_null());
        off.abort();
        server.abort();
    }

    #[tokio::test(flavor="multi_thread",worker_threads=2)]
    async fn status_latency_local_boundary_cold_and_warm(){
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url=format!("http://{}/mcp",listener.local_addr().unwrap());
        let server=tokio::spawn(super::super::serve(s.clone(),listener));
        let median=|mut xs:Vec<u128>|{xs.sort_unstable();xs[xs.len()/2]};
        let mut cold=Vec::new();let mut app_cold=Vec::new();let mut init=Vec::new();
        let mut warm=Vec::new();let mut app_warm=Vec::new();
        for _ in 0..7{
            let t=std::time::Instant::now();
            let mut c=Client::connect(url.clone()).await;
            init.push(t.elapsed().as_micros());
            c.call("managed_connect",json!({"model":"fixture","wait_ms":0})).await;
            for first in [true,false]{
                let t=std::time::Instant::now();
                let state=c.call("managed_status",json!({})).await;
                let wall=t.elapsed().as_micros();
                assert_eq!(state["state"],"available");
                let app=c.last_app_us.expect("isolated server boundary");

                if first{cold.push(wall);app_cold.push(app);}else{warm.push(wall);app_warm.push(app);}
            }
            c.call("managed_disconnect",json!({"disconnect_reason":"host_ending"})).await;
        }
        eprintln!("status fixture median us over seven: initialize+initialized={} first_call={} first_app_headers={} warm_call={} warm_app_headers={}",
            median(init),median(cold),median(app_cold),median(warm),median(app_warm));
        server.abort();
    }

    fn with(base:&Value,extras:Value)->Value{
        let mut v=base.clone();
        v.as_object_mut().unwrap().extend(extras.as_object().unwrap().clone());
        v
    }



    #[tokio::test(flavor="multi_thread",worker_threads=2)]
    async fn managed_catalog_reports_audited_effect_annotations(){
        let store=Store::open(Path::new(":memory:")).unwrap();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url=format!("http://{}/mcp",listener.local_addr().unwrap());
        let server=tokio::spawn(super::super::serve(store,listener));
        let mut client=Client::connect(url).await;
        let catalog=client.rpc("tools/list",json!({}),false).await;
        let tools=catalog["tools"].as_array().unwrap();
        let mut definitions=std::collections::BTreeMap::new();
        assert!(definitions.insert("read_chat_skill",super::super::SKILL_EFFECT).is_none());
        for def in super::DEFS{
            assert!(definitions.insert(def.name,def.effects).is_none(),"duplicate definition {}",def.name);
        }
        let doc=include_str!("../docs/integration/MCP_TOOL_ANNOTATIONS.md");
        let doc_rows=doc.lines().filter(|line|line.starts_with("| `")).collect::<std::collections::BTreeSet<_>>();
        let mut expected_rows=std::collections::BTreeSet::new();
        for tool in tools {
            let name=tool["name"].as_str().unwrap();
            let effects=definitions.remove(name).unwrap_or_else(||panic!("unknown or duplicate wire tool {name}"));
            let (r,d,i,o)=effects.hints();
            assert!(!r||!d,"{name}");
            assert_eq!(tool["annotations"],json!({
                "readOnlyHint":r,"destructiveHint":d,"idempotentHint":i,"openWorldHint":o
            }),"{name}");
            expected_rows.insert(format!("| `{name}` | {r} | {d} | {i} | {o} | {} |",effects.rationale()));
        }
        assert!(definitions.is_empty(),"registered tool missing on the wire");
        #[cfg(feature="desktop")]
        {
            // The local Codex registration is a curated subset, not a second
            // silently drifting catalog. Every new published tool must be
            // explicitly registered or reviewed into this excluded set.
            let wire=tools.iter().map(|t|t["name"].as_str().unwrap()).collect::<std::collections::BTreeSet<_>>();
            let registration=crate::codex_mcp::TOOLS.iter().copied().collect::<std::collections::BTreeSet<_>>();
            let excluded=std::collections::BTreeSet::<&str>::new();
            assert_eq!(registration.len(),crate::codex_mcp::TOOLS.len(),"duplicate local Codex registration");
            assert!(registration.is_subset(&wire),"local Codex registration contains an unpublished tool");
            assert_eq!(wire.difference(&registration).copied().collect::<std::collections::BTreeSet<_>>(),excluded,"published tool requires an explicit registration decision");
        }
        assert_eq!(doc_rows,expected_rows.iter().map(String::as_str).collect());
        for (name,r,d,i,o) in [
            ("read_chat_skill",true,false,true,false),
            ("managed_status",false,false,false,false),
            ("managed_read_inbox",false,false,false,false),
            ("managed_report_signature_check",false,false,false,false),
            ("managed_read_history",false,false,false,false),
            ("managed_send_message",false,false,false,false),
            ("managed_set_chat_title",false,false,false,false),
            ("managed_update_plan",false,false,false,false),
            ("managed_wait",false,true,false,false),
            ("managed_cancel_operation",false,true,false,false),
            ("managed_exec_command",false,true,false,true),
            ("managed_dap",false,true,false,true),
            ("managed_call_mcp_tool",false,true,false,true),
            ("managed_apply_patch",false,true,false,false),
            ("managed_admin_action",false,true,false,false),
            ("managed_connect",false,false,false,false),
            ("managed_disconnect",false,false,false,false),
        ] {
            let tool=tools.iter().find(|t|t["name"]==name).unwrap();
            assert_eq!(tool["annotations"],json!({
                "readOnlyHint":r,"destructiveHint":d,"idempotentHint":i,"openWorldHint":o
            }),"{name}");
        }
        let admin=tools.iter().find(|t|t["name"]=="managed_admin_action").unwrap();
        let actions=admin["inputSchema"]["properties"]["action"]["enum"].as_array().unwrap();
        assert_eq!(actions.len(),super::ADMIN_ACTIONS.len());
        assert!(super::ADMIN_ACTIONS.iter().all(|verb| actions.contains(&json!(verb))));
        for verb in ["snapshot","history","create_chat","delete_chat","enroll_agent","adopt_agent","set_orchestrator","select_recipient","free_slot","release_assignment","request_local_stop"] {
            assert!(actions.contains(&json!(verb)),"{verb}");
        }
        server.abort();
    }

    #[tokio::test]
    async fn retired_fixed_chat_mcp_rejects_old_tools_and_preserves_history(){
        let store=Store::open(Path::new(":memory:")).unwrap();
        let historical=store.connect("historical-fixture","Historical fixture",None).unwrap();
        let mid=store.send_user("historical-fixture","Keep this historical message.").unwrap();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url=format!("http://{}/mcp",listener.local_addr().unwrap());
        let server=tokio::spawn(super::super::serve(store.clone(),listener));
        let mut client=Client::connect(url).await;
        assert!(!client.instructions.contains("fixed chat"));
        let listed=client.rpc("tools/list",json!({}),false).await;
        let tools=listed["tools"].as_array().unwrap();
        assert!(tools.iter().any(|t|t["name"]=="managed_connect"));
        assert!(tools.iter().all(|t|t["name"]=="read_chat_skill"||t["name"].as_str().unwrap().starts_with("managed_")));
        assert_eq!(tools.iter().filter(|t|t["name"]=="managed_read_history").count(),1);
        for name in ["diagnostic_ping_readonly","diagnostic_ping_conservative","diagnostic_ping_default","manager_read_history","managed_finish_task","managed_project_operation_result","managed_read_conversation","managed_read_prior_history","managed_project_read_result","managed_read_project_file","managed_request_patch","managed_read_image","connect_agent","read_inbox","send_message","request_terminal","prepare_diff_review",
            "send_image","read_message_image","request_owner_message_signing","get_owner_message_receipt"]{
            assert!(!tools.iter().any(|t|t["name"]==name),"{name}");
            let reply=client.rpc("tools/call",json!({"name":name,"arguments":{
                "agent_id":"historical-fixture","name":"Must not reconnect","session_token":historical.session_token}}),false).await;
            assert_eq!(reply["isError"],true,"{name}");
            assert!(reply.to_string().contains("Unknown tool"),"{name}");
        }
        let skills=tools.iter().find(|t|t["name"]=="read_chat_skill").unwrap()["inputSchema"]["properties"]["section"]["enum"].as_array().unwrap();
        assert_eq!(skills.len(),8);
        for section in ["owner_identity","terminal"] {
            let removed=client.rpc("tools/call",json!({"name":"read_chat_skill","arguments":{"section":section}}),false).await;
            assert_eq!(removed["isError"],true);
        }
        for section in skills {
            let reply=client.call("read_chat_skill",json!({"section":section})).await;
            let text=reply["skill"].as_str().unwrap();
            for forbidden in ["connect_agent","request_terminal","prepare_diff_review","read_message_image",
                "request_owner_message_signing","60 minutes"]{
                assert!(!text.contains(forbidden),"{section}: {forbidden}");
            }
        }
        assert_eq!(store.history("historical-fixture").unwrap()[0].id,mid);
        assert!(store.agents().unwrap().iter().any(|a|a.id=="historical-fixture"&&!a.managed));
        client.close().await;
        server.abort();
    }

    /// Spawned as a private child of tests/managed_latency_probe.py. The
    /// an ephemeral local synthetic route is passed in the private pipe;
    /// no durable model credential is created or forwarded.
    #[tokio::test]
    #[ignore="explicit transport benchmark; launch through the private probe"]
    async fn private_managed_latency_fixture() {
        assert_eq!(std::env::var("AGENT_CHAT_LATENCY_PRIVATE_PIPE").ok().as_deref(),Some("1"));
        fn unix_ms()->u64{
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64
        }
        let mode = std::env::var("AGENT_CHAT_LATENCY_PRIVATE_ROUTE").unwrap_or_else(|_| "connected".into());
        assert!(matches!(mode.as_str(), "connected" | "assigned" | "available" | "lost"));
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=s.create_pool_chat("Synthetic transport benchmark",false).unwrap();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url=format!("http://{}/mcp",listener.local_addr().unwrap());
        let server=tokio::spawn(super::super::serve(s.clone(),listener));
        let private = if mode == "connected" {
            let mut probe=Client::connect_strict(url.clone()).await;
            let conn=probe.call("managed_connect",json!({"model":"fixture","wait_ms":0})).await;
            json!({"url":url,"run_id":conn["run_id"],"session":probe.session,"protocol":probe.protocol})
        }else{
            json!({"url":url,"model":"gpt-6.2-sol","role":"worker"})
        };
        use std::io::Write;
        let send=||{
            let snap=s.pool_snapshot().unwrap();
            let run=snap.slots.iter().find(|r|r.listening).expect("waiting route").run_id.clone();
            let agent=s.agent_ref_for_run(&run).unwrap().unwrap();
            s.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Identity(&agent)),"Synthetic latency probe.",&[],None).unwrap()
        };
        println!("PRIVATE_LATENCY_ROUTE {private}");
        std::io::stdout().flush().unwrap();
        if mode == "lost" {
            tokio::time::timeout(Duration::from_secs(8), async {
                loop {
                    if s.pool_snapshot().unwrap().slots.iter().any(|slot|slot.phase=="connected"){break;}
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            }).await.expect("server really committed the connection whose reply is discarded");
            assert_eq!(s.pool_snapshot().unwrap().slots.len(),1,"one committed connection, no duplicate run");
            assert!(!s.pool_snapshot().unwrap().slots[0].listening);
            println!("LOST_CONNECT_COMMITTED");
            std::io::stdout().flush().unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            server.abort();
            return;
        }
        let (send_start,committed,mid)={
            tokio::time::timeout(Duration::from_secs(8), async {
                loop {
                    if s.pool_snapshot().unwrap().slots.iter().any(|slot|slot.listening){break;}
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            }).await.expect("wait until the full MCP client has a pending inbox request");
            if mode!="assigned" {tokio::time::sleep(Duration::from_millis(1600)).await;}
            let start=unix_ms();let mid=send();(start,unix_ms(),mid)
        };
        println!("LATENCY_SENT {}",json!({"send_start_ms":send_start,"send_committed_ms":committed,"message_id":mid}));
        std::io::stdout().flush().unwrap();
        tokio::time::timeout(Duration::from_secs(6),async{
            while !s.history(&chat).unwrap().iter().any(|m|m.id==mid&&m.read){
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }).await.expect("a private synthetic client accepted the exact probe");
        server.abort();
    }

    #[tokio::test]
    #[ignore="private stdlib CLI acceptance; never launch a real agent"]
    async fn private_local_worker_cli_fixture() {
        assert_eq!(std::env::var("AGENT_CHAT_PRIVATE_CLI_FIXTURE").ok().as_deref(),Some("1"));
        use std::io::Write;
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let first=s.create_pool_chat("CLI fixture A",false).unwrap();
        let second=s.create_pool_chat("CLI fixture B",false).unwrap();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url=format!("http://{}/mcp",listener.local_addr().unwrap());
        let server=tokio::spawn(super::super::serve(s.clone(),listener));
        let pin=s.authorize_synthetic_owner_for_acceptance();
        println!("PRIVATE_CLI_TRUSTED_PIN {}",json!({"public_fingerprint":pin}));
        println!("PRIVATE_CLI_ROUTE {}",json!({"url":url,"model":"gpt-6.2-sol","role":"worker"}));
        std::io::stdout().flush().unwrap();
        let wait_free=||async{
            tokio::time::timeout(Duration::from_secs(12),async{
                while !s.pool_snapshot().unwrap().slots.iter().any(|x|
                    x.listening && x.assignment_id.is_none()) {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }).await.expect("real local client is listening at application level");
        };
        wait_free().await;
        let agent_ref={
            let snapshot=s.pool_snapshot().unwrap();
            let run=&snapshot.slots.iter().find(|x|x.listening).unwrap().run_id;
            s.agent_ref_for_run(run).unwrap().unwrap()
        };
        let r=crate::store::OutboundRecipient::Identity(&agent_ref);
        let exact="Исправь «тест»: \"alpha\".\nСтрока 2: λ.\n";
        let signed=s.send_user_to_recipient(&first,Some(r),exact,&[],None).unwrap();
        let followup=s.send_user_to_recipient(&first,Some(r),"Signed sidecar followup.",&[],None).unwrap();
        wait_free().await;
        let saved=s.history(&first).unwrap();
        assert!(saved.iter().any(|m|m.id==signed && m.read && m.text==exact));
        assert!(saved.iter().any(|m|m.id==followup && m.read));
        assert!(saved.iter().any(|m|m.role=="agent" && crate::message_format::jsx_flow_copy_text(&m.text).as_deref()==Some("Готово: \"λ\".\nДве строки.")));
        let later=s.send_user_to_recipient(&second,Some(r),"Independent other chat.",&[],None).unwrap();
        tokio::time::timeout(Duration::from_secs(12),async{
            while !s.history(&second).unwrap().iter().any(|m|m.id==later && m.read) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }).await.expect("one local client ACKed the second chat");
        tokio::time::timeout(Duration::from_secs(12),async{
            while !s.pool_snapshot().unwrap().slots.iter().any(|x|s.agent_ref_for_run(&x.run_id).unwrap().as_deref()==Some(agent_ref.as_str())&&x.listening&&x.chat_id.as_deref()==Some(&second)){
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }).await.expect("exact second-chat poll is outstanding before close");
        s.drain_app_shutdown().await;
        server.abort();
    }




    #[tokio::test(flavor="multi_thread",worker_threads=2)]
    async fn first_draft_send_is_atomic_and_reaches_exact_http_worker(){
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();s.authorize_synthetic_owner_for_acceptance();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url=format!("http://{}/mcp",listener.local_addr().unwrap());
        let server=tokio::spawn(super::super::serve(s.clone(),listener));
        let mut worker=Client::connect_strict(url.clone()).await;
        let mut foreign=Client::connect_strict(url).await;
        let first=worker.call("managed_connect",json!({"model":"fixture","slot_id":1,"wait_ms":0})).await;
        let second=foreign.call("managed_connect",json!({"model":"other","slot_id":2,"wait_ms":0})).await;
        assert!(first["assignment"].is_null()&&second["assignment"].is_null());
        let run=s.pool_snapshot().unwrap().slots.into_iter().find(|r|r.slot==1).unwrap().run_id;
        let identity=s.agent_ref_for_run(&run).unwrap().unwrap();
        let chat=format!("chat-{}",uuid::Uuid::new_v4().simple());
        let before=s.agents().unwrap().len();
        let recipient=crate::store::OutboundRecipient::SelectedIdentity(&identity);
        assert!(s.send_new_chat(&chat,"New chat",Some("missing"),None,recipient,"not committed",&[],&[]).is_err());
        assert_eq!(s.agents().unwrap().len(),before);
        let mid=s.send_new_chat(&chat,"New chat",None,None,recipient,"First real message",&[],&[]).unwrap();
        assert_eq!(s.agents().unwrap().len(),before+1);
        let page=worker.call("managed_read_inbox",json!({"wait_ms":0})).await;
        assert_eq!(page["messages"][0]["id"],mid);assert!(page["messages"][0]["chat_title_suggestion"].is_string());
        let other=foreign.call("managed_read_inbox",json!({"wait_ms":0})).await;
        assert_eq!(other["messages"],json!([]));
        assert_eq!(s.history(&chat).unwrap().len(),1);server.abort();
    }
    #[tokio::test(flavor="multi_thread",worker_threads=2)]
    async fn transparent_harness_tools_need_no_owner_message_and_reconnect_continues_work(){
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=s.create_pool_chat("Harness chat",true).unwrap();
        let other=s.create_pool_chat("Harness other",false).unwrap();
        let workspace=std::env::current_dir().unwrap().join("target").join(format!("harness-{}",uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&workspace).unwrap();
        s.set_project_root(&chat,Some(&workspace)).unwrap();s.fixture_grant_managed_host(&chat,"host").unwrap();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let url=format!("http://{}/mcp",listener.local_addr().unwrap());
        let server=tokio::spawn(super::super::serve(s.clone(),listener));
        let mut worker=Client::connect_strict(url.clone()).await;
        let conn=worker.call("managed_connect",json!({"model":"fixture","slot_id":1,"wait_ms":0})).await;
        assert_eq!(conn["state"],"connected");
        let early=worker.call("managed_send_message",json!({"chat_id":other,"jsx":"<Document><Text>from unassigned slot</Text></Document>"})).await;
        assert_eq!(early["chat_id"],other,"{early}");
        let started=worker.call("managed_start_work",json!({"chat_id":chat})).await;
        assert_eq!(started["chat_id"],chat);
        let assignment=started["assignment_id"].as_str().unwrap().to_owned();
        let patch="*** Begin Patch\n*** Add File: harness.txt\n+hello\n*** End Patch";
        let applied=worker.call("managed_apply_patch",json!({"patch":patch})).await;
        assert_eq!(applied["status"],"succeeded","{applied}");
        assert!(workspace.join("harness.txt").exists());
        let cmd=worker.call("managed_exec_command",json!({"cmd":"Write-Output 'harness-ok'","wait_until":"exit","yield_time_ms":5000})).await;
        assert_eq!(cmd["exit_code"],0,"{cmd}");
        s.cancel_active_work_turn(&chat).unwrap();
        let outside=worker.call("managed_exec_command",json!({"cmd":"Write-Output 'outside'","wait_until":"exit","yield_time_ms":5000})).await;
        assert!(outside["outside_work_warning"]["code"]=="outside_work_turn","{outside}");
        let aware=worker.call("managed_exec_command",json!({"cmd":"Write-Output 'aware'","wait_until":"exit","yield_time_ms":5000,"outside_work_aware":true})).await;
        assert!(aware.get("outside_work_warning").is_none(),"{aware}");
        let sent=worker.call("managed_send_message",json!({"chat_id":other,"jsx":"<Document><Text>hello other</Text></Document>"})).await;
        assert_eq!(sent["chat_id"],other,"{sent}");
        let history=worker.call("managed_read_history",json!({"chat_id":other})).await;
        assert!(history["messages"].as_array().unwrap().iter().any(|m|m["id"]==sent["message_id"]),"{history}");
        worker.close().await;
        let mut resumed=Client::connect_strict(url).await;
        let reconnected=resumed.call("managed_reconnect",json!({"slot_id":1,"wait_ms":0})).await;
        assert_eq!(reconnected["state"],"connected","{reconnected}");
        assert_eq!(reconnected["assignment_id"],assignment.as_str(),"{reconnected}");
        let after=resumed.call("managed_exec_command",json!({"cmd":"Write-Output 'resumed'","wait_until":"exit","yield_time_ms":5000})).await;
        assert_eq!(after["exit_code"],0,"{after}");
        server.abort();
    }
    #[tokio::test(flavor="multi_thread",worker_threads=3)]
    async fn reservation_v2_restart_preserves_queue_without_reviving_old_device_grant(){
        let folder=std::env::current_dir().unwrap().join("target").join(format!("reservation-v2-restart-{}",uuid::Uuid::new_v4()));std::fs::create_dir(&folder).unwrap();let path=folder.join("fixture.sqlite3");
        let (chat,mid,instance)={
            let s=Store::open_with_desktop(&path,true).unwrap();s.authorize_synthetic_owner_for_acceptance();
            let chat=s.create_pool_chat("V2 queued before restart",false).unwrap();
            let (_,old)=s.connect_fresh_worker("gpt-6.2-sol",Some(2),None,None).unwrap();let agent=s.agent_ref_for_run(&old.run_id).unwrap().unwrap();s.disconnect_managed_runtime(&old.run_id,&old.runtime_token,None,"host_ending").unwrap();
            let mid=s.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Identity(&agent)),"Do not recreate the expired key",&[],None).unwrap();assert_eq!(s.fixture_slot_counts(2).unwrap().1,0);
            (chat,mid,s.instance_id().to_owned())
        };
        let s=Store::open_with_desktop(&path,true).unwrap();assert_ne!(instance,s.instance_id());assert!(!s.history(&chat).unwrap().into_iter().find(|m|m.id==mid).unwrap().delivered);
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let url=format!("http://{}/mcp",listener.local_addr().unwrap());let server=tokio::spawn(super::super::serve(s.clone(),listener));
        let mut next=Client::connect_strict(url).await;let conn=next.call("managed_connect",json!({"slot_id":2})).await;assert_eq!(conn["assignment"]["chat_id"],chat);assert_eq!(conn["messages"],json!([]));assert_eq!(conn["historical_pending_context"][0]["message_id"],mid);
        assert_eq!(next.rpc("tools/call",json!({"name":"managed_report_signature_check","arguments":{"message_id":mid,"expected_revision":1,"signature_state":"checking"}}),false).await["isError"],true);
        s.authorize_synthetic_owner_for_acceptance();let current=s.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Identity(conn["agent_ref"].as_str().unwrap())),"New authorized instruction",&[],None).unwrap();let page=next.call("managed_read_inbox",json!({})).await;
        assert_eq!(page["messages"].as_array().unwrap().len(),1);assert_eq!(page["messages"][0]["id"],current);assert_eq!(next.accept_fixture(json!({"message_id":current})).await["acknowledged"],true);server.abort();let _=server.await;drop(next);drop(s);
    }

    #[tokio::test(flavor="multi_thread",worker_threads=2)]
    async fn codex_mcp_observation_is_separate_from_config_and_active_instance(){
        let store=Store::open(Path::new(":memory:")).unwrap();
        let other=Store::open(Path::new(":memory:")).unwrap();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url=format!("http://{}/mcp",listener.local_addr().unwrap());
        let task=tokio::spawn(super::super::serve(store.clone(),listener));
        let generic=Client::connect(url.clone()).await;
        assert!(!store.codex_mcp_initialized_this_instance());
        let named=Client::connect_named(url,"codex").await;
        for _ in 0..30{
            if store.codex_mcp_initialized_this_instance(){break;}
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(store.codex_mcp_initialized_this_instance(),"initialized client metadata observed");
        assert!(!other.codex_mcp_initialized_this_instance());
        store.clear_codex_mcp_observation();
        assert!(!store.codex_mcp_initialized_this_instance(),"old observation cannot confirm reconfigured tools");
        generic.close().await; named.close().await;task.abort();
    }

    #[test]
    fn inbox_artifact_store_exact_revision_and_foreign_route_are_fenced() {
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=s.create_pool_chat("Synthetic direct artifact scope",false).unwrap();
        let foreign=s.create_pool_chat("Synthetic different direct scope",false).unwrap();
        let mut routes=Vec::new();
        for chat in [&chat,&foreign] {
            let identity=s.fixture_enroll_identity("fixture","worker").unwrap();
            let runtime=s.fixture_connect_identity(&identity,None).unwrap();
            let assignment=s.assign_pool_runtime(&runtime.run_id,chat).unwrap();
            let mid=s.send_user_to_recipient_with_artifacts(chat,Some(crate::store::OutboundRecipient::Assignment(&assignment.id)),
                "Synthetic direct attachment",&[],None,&[crate::store::ArtifactDraft::new("evidence.txt",b"fixture".to_vec()).unwrap()]).unwrap();
            let inbox=s.managed_inbox(&runtime.run_id,&runtime.runtime_token,&assignment.id).unwrap();
            let item=inbox.into_iter().find(|m|m.id==mid).unwrap();
            routes.push((runtime,assignment,item));
        }
        let (runtime,assignment,local)=&routes[0];
        let outside=&routes[1].2;
        let check=|mid,revision,id:&str|s.managed_inbox_artifact(&runtime.run_id,&runtime.runtime_token,&assignment.id,mid,revision,id,256*1024).unwrap();
        assert!(check(local.id,local.revision,&local.artifacts[0].id).is_some());
        assert!(check(local.id,Some(local.revision.unwrap_or(0)+1),&local.artifacts[0].id).is_none());
        assert!(check(outside.id,outside.revision,&outside.artifacts[0].id).is_none());
    }

    #[tokio::test]
    async fn persisted_reply_document_keeps_exact_bytes_and_never_grants_new_assignment_access() {
        use base64::Engine;
        struct Fixture(std::path::PathBuf);
        impl Drop for Fixture {
            fn drop(&mut self) {
                for name in ["fixture.sqlite3","fixture.sqlite3-wal","fixture.sqlite3-shm"] {
                    let _=std::fs::remove_file(self.0.join(name));
                }
                let _=std::fs::remove_dir(&self.0);
            }
        }
        let dir=Path::new(env!("CARGO_MANIFEST_DIR")).join("target")
            .join(format!("document-artifact-parity-{}",uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let fixture=Fixture(dir);
        let db_path=fixture.0.join("fixture.sqlite3");
        let s=Store::open_with_desktop(&db_path,true).unwrap();
        let chat=s.create_pool_chat("Synthetic stored document",false).unwrap();
        let foreign=s.create_pool_chat("Unrelated chat",false).unwrap();
        async fn serve(s:&Store)->(Client,tokio::task::JoinHandle<std::io::Result<()>>) {
            let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url=format!("http://{}/mcp",listener.local_addr().unwrap());
            let server=tokio::spawn(super::super::serve(s.clone(),listener));
            (Client::connect(url).await,server)
        }
        async fn bind(s:&Store,client:&mut Client,chat:&str)->Value {

            let session=client.call("managed_connect",json!({"model":"gpt-6.2-sol","wait_ms":0})).await;
            let run=session["run_id"].as_str().unwrap().to_owned();
            let bound=s.assign_pool_runtime(&run,chat).unwrap();
            let delivered=client.call("managed_read_inbox",json!({"wait_ms":0})).await;
            assert_eq!(delivered["assignment_id"],bound.id);
            json!({"run_id":run,"assignment_id":bound.id})
        }
        fn call(tool:&str,args:Value)->Value {json!({"name":tool,"arguments":args})}

        let (mut client,server)=serve(&s).await;
        let route=bind(&s,&mut client,&chat).await;
        let markdown="é\r\n".repeat(16_384);
        assert_eq!(markdown.len(),65_536);
        let sent=client.call("managed_send_message",with(&json!({}),json!({"jsx":"<Document><Text>Historical attachment fixture</Text></Document>",
            "kind":"intermediate","request_id":"old-document","document":{"name":"historical.md","markdown":markdown}}))).await;
        let mid=sent["message_id"].as_i64().unwrap();
        let id=format!("reply-document:{mid}");
        // This is the original persistent table plus original author attribution,
        // not a newly created snapshot/link or a copied artifact payload.
        let source=rusqlite::Connection::open_with_flags(&db_path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let object:String=source.query_row("SELECT object_digest FROM pool_chat_documents WHERE message_id=?1",
            [mid],|r|r.get(0)).unwrap();
        let original=std::fs::read(s.chat_artifact_local_path(&chat,&id).unwrap()).unwrap();
        assert_eq!(original,markdown.as_bytes());
        assert_eq!(object,s.chat_artifact_metadata(&chat,&id).unwrap().sha256);
        assert_eq!(source.query_row("SELECT count(*) FROM pragma_table_info('pool_chat_documents') WHERE name='content'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        let snapshots:i64=source.query_row("SELECT count(*) FROM chat_artifacts",[],|r|r.get(0)).unwrap();
        assert_eq!(snapshots,0);
        drop(source);
        let list=client.call("managed_list_artifacts",with(&json!({}),json!({"message_id":mid}))).await;
        let rows=list["artifacts"].as_array().unwrap();
        assert_eq!(rows.len(),1);
        assert_eq!(rows[0]["id"],id);
        assert_eq!(rows[0]["source"],"assistant_document");
        assert_eq!(rows[0]["size"],markdown.len());
        let expected_digest=ring::digest::digest(&ring::digest::SHA256,&original)
            .as_ref().iter().map(|b|format!("{b:02x}")).collect::<String>();
        assert_eq!(rows[0]["sha256"],expected_digest);
        let mut bytes=Vec::new();
        let mut offset=0;
        loop {
            let page=client.call("managed_read_artifact",with(&json!({}),json!({"artifact_id":id,"mode":"original",
                "max_bytes":32767,"byte_offset":offset}))).await;
            let data=page["content_base64"].as_str().unwrap();
            bytes.extend(base64::engine::general_purpose::STANDARD.decode(data).unwrap());
            let Some(next)=page["next_byte_offset"].as_u64() else {break;};
            assert!(next>offset);
            offset=next;
        }
        assert_eq!(bytes,original);
        let catalog=client.rpc("tools/list",json!({}),false).await;
        assert!(!catalog["tools"].as_array().unwrap().iter().any(|t|t["name"]=="managed_read_markdown_attachment"));
        assert_eq!(client.rpc("tools/call",call("managed_read_markdown_attachment",with(&json!({}),json!({"message_id":mid}))),false).await["isError"],true);
        s.release_pool_assignment(route["run_id"].as_str().unwrap(),route["assignment_id"].as_str().unwrap()).unwrap();
        assert_eq!(client.rpc("tools/call",call("managed_read_artifact",with(&json!({}),json!({"artifact_id":id}))),false).await["isError"],true);
        server.abort();
        let _=server.await;
        drop(s);

        // Fixture only: model a pre-cutover message stored as ordinary Markdown.
        // Current MCP cannot create this representation; historical bytes remain readable.
        let legacy_body="**Historical Markdown**\n\n- item";
        let fixture_db=rusqlite::Connection::open(&db_path).unwrap();
        fixture_db.execute("UPDATE messages SET text=?2 WHERE id=?1",rusqlite::params![mid,legacy_body]).unwrap();
        drop(fixture_db);
        // A restart preserves desktop bytes while invalidating old runtime authority.
        let reopened=Store::open_with_desktop(&db_path,true).unwrap();
        let (artifact,reopened_bytes)=reopened.chat_artifact_blob(&chat,&id).unwrap();
        assert_eq!(reopened_bytes,original);
        assert_eq!(artifact.sha256,expected_digest);
        assert!(reopened.chat_artifact_blob(&foreign,&id).is_err());
        for destination in [&chat,&foreign] {
            let (mut client,server)=serve(&reopened).await;
            let bound=bind(&reopened,&mut client,destination).await;
            let request=reopened.send_user_composed_to(destination,Some(bound["assignment_id"].as_str().unwrap()),"Fixture history check",&[],None).unwrap();
            client.call("managed_read_inbox",json!({"wait_ms":0})).await;
            client.accept_fixture(json!({"message_id":request})).await;
            let prior=client.call("managed_read_history",json!({"scope":"prior_chat","message_id":mid})).await;
            if destination==&chat {
                assert_eq!(prior["messages"][0]["text"],legacy_body);
            }else{assert!(prior["messages"].as_array().unwrap().is_empty());}
            assert_eq!(prior["conveys_authorization"],false);
            let list=client.call("managed_list_artifacts",with(&json!({}),json!({"message_id":mid}))).await;
            assert_eq!(list["artifacts"],json!([]));
            assert_eq!(client.rpc("tools/call",call("managed_read_artifact",with(&json!({}),json!({"artifact_id":id}))),false).await["isError"],true);
            server.abort();
            let _=server.await;
        }
    }

    #[cfg(all(windows,feature="desktop"))]
    #[tokio::test(flavor="multi_thread",worker_threads=2)]
    async fn artifact_local_absolute_path_uses_existing_full_default_scope_only(){
        let checkout=crate::project_context::canonical_directory(&std::env::current_dir().unwrap()).unwrap();
        let root=checkout.join(format!("artifact-full-fixture-{}",uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {fn drop(&mut self){
            for file in ["Downloads/library-report.bin","Downloads/.env"]{let _=std::fs::remove_file(self.0.join(file));}
            for dir in ["home/.chatagent/workspace","home/.chatagent","home","Downloads"]{let _=std::fs::remove_dir(self.0.join(dir));}
            let _=std::fs::remove_dir(&self.0);
        }}
        let _cleanup=Cleanup(root.clone());
        let home=root.join("home");let downloads=root.join("Downloads");
        std::fs::create_dir(&home).unwrap();std::fs::create_dir(&downloads).unwrap();
        let default=crate::managed_path::prepare_default_workspace(&home).unwrap();
        let source=downloads.join("library-report.bin");std::fs::write(&source,b"Library materialization fixture").unwrap();
        std::fs::write(downloads.join(".env"),b"synthetic protected location").unwrap();
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        s.install_default_pool_workspace(&default).unwrap();
        let full=s.create_pool_chat("Synthetic Full without project",false).unwrap();
        let limited=s.create_pool_chat("Synthetic Restricted",false).unwrap();
        let selected=s.create_pool_chat("Synthetic selected project",false).unwrap();
        s.set_project_root(&selected,Some(&default)).unwrap();
        s.enable_owner_full_default_commands(&full,default.to_str().unwrap(),None).unwrap();
        s.enable_owner_full_project_commands(&selected,default.to_str().unwrap(),None).unwrap();
        s.authorize_synthetic_owner_for_acceptance();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url=format!("http://{}/mcp",listener.local_addr().unwrap());
        let server=tokio::spawn(super::super::serve(s.clone(),listener));
        for (chat,allowed) in [(&full,true),(&limited,false),(&selected,false)] {
            let mut client=Client::connect(url.clone()).await;
            let connected=client.call("managed_connect",json!({"model":"fixture","wait_ms":0})).await;
            let assignment=s.assign_pool_runtime(connected["run_id"].as_str().unwrap(),chat).unwrap();
            let mid=s.send_user_composed_to(chat,Some(&assignment.id),"Synthetic Library attachment",&[],None).unwrap();
            client.call("managed_read_inbox",json!({})).await;client.accept_fixture(json!({"message_id":mid})).await;
            let result=client.rpc("tools/call",json!({"name":"managed_publish_artifact","arguments":{"filename":"report.bin","path":source}}),false).await;
            assert_eq!(result["isError"]!=true,allowed,"Full default is the only authorized external path route: {}",result["structuredContent"]["error"]);
            if allowed {
                assert_eq!(result["structuredContent"]["artifact"]["storage"],"reference");
                let id=result["structuredContent"]["artifact"]["id"].as_str().unwrap();
                assert_eq!(s.chat_artifact_blob(chat,id).unwrap().1,b"Library materialization fixture");
                let blocked=client.rpc("tools/call",json!({"name":"managed_publish_artifact","arguments":{"filename":"env.txt","path":downloads.join(".env")}}),false).await;
                assert_eq!(blocked["isError"],true,"protected local source remains denied even with Full");
            }
            client.close().await;
        }
        server.abort();let _=server.await;
    }

    #[tokio::test(flavor="multi_thread",worker_threads=2)]
    async fn literal_math_and_end_of_turn_alert_on_the_managed_http_route() {
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=s.create_pool_chat("Synthetic formula",false).unwrap();

        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url=format!("http://{}/mcp",listener.local_addr().unwrap());
        let server=tokio::spawn(super::super::serve(s.clone(),listener));
        let mut client=Client::connect(url).await;
        let credential=client.call("managed_connect",json!({"model":"gpt-6.2-sol","wait_ms":0})).await;
        let run=credential["run_id"].as_str().unwrap().to_owned();
        let bound=s.assign_pool_runtime(&run,&chat).unwrap();
        let route=json!({});
        let instruction=s.send_user_composed_to(&chat,Some(&bound.id),"Fixture request",&[],None).unwrap();
        client.call("managed_read_inbox",route.clone()).await;
        client.accept_fixture(with(&route,json!({"message_id":instruction}))).await;
        let before=s.incoming_head().unwrap();
        let interm=client.call("managed_send_message",with(&route,json!({
            "jsx":"<Document><Text>Still working</Text></Document>","kind":"intermediate","request_id":"progress"
        }))).await["message_id"].as_i64().unwrap();
        assert_eq!(s.incoming_since(before).unwrap(),(interm,1,0));
        assert_eq!(s.unread_final_reply_count().unwrap(),0);
        let invalid=client.rpc("tools/call",json!({"name":"managed_send_message","arguments":with(&route,json!({
            "jsx":"<Document><Math tex='x'>y</Math></Document>","kind":"final","request_id":"invalid"
        }))}),false).await;
        assert_eq!(invalid["isError"],true);
        assert_eq!(s.incoming_since(interm).unwrap(),(interm,0,0));
        assert_eq!(s.unread_final_reply_count().unwrap(),0);
        let tex=r"\begin{aligned}
\frac{1}{n}\sum_{i=1}^{n} x_i &< 5 \\
\mathrm{SE}(\bar{x}) &= \frac{s}{\sqrt{n}}
\end{aligned}".replace('\n',"\r\n");
        let jsx=format!("ui;\r\n<Document><Text>Before</Text><Math>\r\n{tex}\r\n</Math><Text>After</Text></Document>");
        #[cfg(feature="desktop")]
        {
            let preview=client.rpc("tools/call",json!({"name":"managed_preview_ui","arguments":
                with(&route,json!({"jsx":jsx,"width":500,"height":300}))}),false).await;
            assert_ne!(preview["isError"],true,"{preview}");
            let image=preview["content"].as_array().unwrap().iter().find(|c|c["type"]=="image").unwrap();
            use base64::Engine;
            let png=base64::engine::general_purpose::STANDARD.decode(image["data"].as_str().unwrap()).unwrap();
            assert_eq!(image::load_from_memory(&png).unwrap().to_rgba8().dimensions(),(500,300));
        }
        let final_args=with(&route,json!({"jsx":jsx,"kind":"final","request_id":"result","finish_through_message_id":instruction}));
        let answer=client.call("managed_send_message",final_args.clone()).await;
        let mid=answer["message_id"].as_i64().unwrap();
        assert_eq!(answer["finished_through_message_id"],instruction);
        assert_eq!(s.incoming_since(interm).unwrap(),(mid,1,1));
        assert_eq!(s.unread_final_reply_count().unwrap(),1);
        assert_eq!(client.call("managed_send_message",final_args).await["message_id"],mid);
        assert_eq!(s.incoming_since(mid).unwrap(),(mid,0,0));
        assert_eq!(s.incoming_since(s.incoming_head().unwrap()).unwrap(),(mid,0,0));
        assert_eq!(s.unread_final_reply_count().unwrap(),1,"replaying final does not increment the badge");
        s.mark_read(&chat,interm).unwrap();assert_eq!(s.unread_final_reply_count().unwrap(),1);
        s.mark_read(&chat,mid).unwrap();assert_eq!(s.unread_final_reply_count().unwrap(),0);
        server.abort();
    }

    #[tokio::test]
    async fn jsx_entities_http_reply_preserves_source_and_readable_projection(){
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=s.create_pool_chat("JSX entity fixture",false).unwrap();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url=format!("http://{}/mcp",listener.local_addr().unwrap());
        let server=tokio::spawn(super::super::serve(s.clone(),listener));
        let mut client=Client::connect(url).await;
        let credential=client.call("managed_connect",json!({"model":"entity fixture","wait_ms":0})).await;
        let bound=s.assign_pool_runtime(credential["run_id"].as_str().unwrap(),&chat).unwrap();
        let instruction=s.send_user_composed_to(&chat,Some(&bound.id),"Synthetic entity request",&[],None).unwrap();
        client.call("managed_read_inbox",json!({})).await;client.accept_fixture(json!({"message_id":instruction})).await;
        let jsx="ui;<Document><Text>R&amp;D &lt;Tag&gt; &amp;amp;</Text><Text text='R&D'/><Markdown text='&amp;amp;'/></Document>";
        let args=json!({"jsx":jsx,"kind":"final","request_id":"entity-final","finish_through_message_id":instruction});
        let receipt=client.call("managed_send_message",args.clone()).await;let mid=receipt["message_id"].as_i64().unwrap();
        assert_eq!(client.call("managed_send_message",args).await["message_id"],mid);
        let row=s.history(&chat).unwrap().into_iter().find(|r|r.id==mid).unwrap();
        assert!(row.text.contains(jsx));
        assert_eq!(crate::message_format::jsx_flow_copy_text(&row.text).as_deref(),Some("R&D <Tag> &amp;\n\nR&D\n\n&amp;"));
        server.abort();
    }

    #[cfg(feature="desktop")]
    #[tokio::test(flavor="multi_thread",worker_threads=2)]
    async fn native_wasmi_math_preview_geometry_and_pixels(){
        use base64::Engine;
        let store=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=store.create_pool_chat("Synthetic math rendering",false).unwrap();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url=format!("http://{}/mcp",listener.local_addr().unwrap());
        let server=tokio::spawn(super::super::serve(store.clone(),listener));
        let mut client=Client::connect(url).await;
        let worker=client.call("managed_connect",json!({"model":"math fixture","wait_ms":0})).await;
        let bound=store.assign_pool_runtime(worker["run_id"].as_str().unwrap(),&chat).unwrap();
        let instruction=store.send_user_composed_to(&chat,Some(&bound.id),"Synthetic preview request",&[],None).unwrap();
        client.call("managed_read_inbox",json!({})).await;
        client.accept_fixture(json!({"message_id":instruction})).await;
        let screenshots=std::env::var_os("AGENT_CHAT_MATH_PREVIEW_DIR").map(std::path::PathBuf::from);
        let formulas=[
            ("short",r"\frac{\sin^2 \theta+\cos^2\theta}{1+\sqrt{n}}=y"),
            ("long",r"\int_{-\infty}^{\infty}\frac{e^{-x^2/2}}{\sqrt{2\pi}}\,dx=\frac{\sum_{k=1}^n (x_k-\bar{x})^2}{n-1}+\prod_{j=1}^m (1+\alpha_j)"),
            ("rows",r"\frac{\sin^2\theta+\cos^2\theta}{1+\sqrt{n}}=y \\ E=mc^2"),
            ("aligned",r"\begin{aligned}\alpha+\beta+\gamma+\delta &= {\frac{1}{n}\sum_{k=1}^{n} x_k} \\ q &= \sqrt{\frac{a}{b}}\end{aligned}"),
        ];
        let mut fixtures:Vec<(&str,String)>=formulas.into_iter().map(|(n,t)|(n,format!("<Document><Text>Equation typography</Text><Math>{t}</Math><Text>Text reference Aa 123</Text></Document>"))).collect();
        fixtures.push(("spacing-single",r"<Document><Text>Start with the polynomial.</Text><Math>f(x)=x^2+2x+1</Math><Text>Now compare the forms.</Text></Document>".into()));
        fixtures.push(("spacing-adjacent",r"<Document><Text>Start with the polynomial.</Text><Math>f(x)=x^2+2x+1</Math><Math>g(x)=(x+1)^2</Math><Text>Now compare the forms.</Text></Document>".into()));
        fixtures.push(("inline",format!("<Document><Markdown text={}/></Document>",serde_json::to_string(r"Inline formula $\theta^2 + \sqrt{x}$ between words.").unwrap())));
        for (name,jsx) in fixtures {
            for width in [720,240] {
                let begin=std::time::Instant::now();
                let reply=client.rpc("tools/call",json!({"name":"managed_preview_ui","arguments":{"jsx":jsx,"width":width,"height":240}}),false).await;
                assert_ne!(reply["isError"],true,"{name}: {reply}");
                let data=reply["content"].as_array().unwrap().iter().find(|c|c["type"]=="image").unwrap()["data"].as_str().unwrap();
                let png=base64::engine::general_purpose::STANDARD.decode(data).unwrap();
                let image=image::load_from_memory(&png).unwrap().to_rgba8();
                assert_eq!(image.dimensions(),(width,240));
                let mut bands:Vec<(u32,u32,u32,u32,u8)>=Vec::new();
                for y in 0..240{let mut left=width;let mut right=0;let mut peak=0;
                    for x in 0..width{let v=image.get_pixel(x,y)[0];if v>75{left=left.min(x);right=right.max(x);peak=peak.max(v);}}
                    if left<width{if let Some(row)=bands.last_mut().filter(|row|y-row.3<=5){row.0=row.0.min(left);row.1=row.1.max(right);row.3=y;row.4=row.4.max(peak)}else{bands.push((left,right,y,y,peak));}}
                }
                if ["short","long","rows","aligned"].contains(&name){
                    assert!(bands.len()>=3,"{name}/{width}: {bands:?}");
                    let math=&bands[1..bands.len()-1];let left=math.iter().map(|b|b.0).min().unwrap();let right=math.iter().map(|b|b.1).max().unwrap();
                    assert!(((left+right+1) as f32/2.-width as f32/2.).abs()<4.,"{name}/{width}: {bands:?}");
                    assert!(left>0&&right<width-1&&math.iter().map(|b|b.4).max().unwrap()>=231,"{name}/{width}: {bands:?}");
                    assert!(math.last().unwrap().3-math.first().unwrap().2>28,"{name}/{width}: source fallback {bands:?}");
                    if name=="rows"{
                        let bottom=math.last().unwrap().3;let mut low=width;let mut high=0;
                        for y in bottom.saturating_sub(14)..=bottom{for x in 0..width{if image.get_pixel(x,y)[0]>90{low=low.min(x);high=high.max(x);}}}
                        assert!(((low+high+1) as f32/2.-width as f32/2.).abs()<4.,"{name}/{width}: independent row is not centered: {low}..{high}");
                    }
                }
                if name.starts_with("spacing") {
                    assert_eq!(bands.len(),if name=="spacing-single"{3}else{4},"{name}/{width}: {bands:?}");
                    let gaps:Vec<_>=bands.windows(2).map(|p|p[1].2-p[0].3-1).collect();
                    assert!((28..=38).contains(&gaps[0])&&(28..=38).contains(gaps.last().unwrap()),"{name}/{width}: {gaps:?}");
                    if name=="spacing-adjacent"{assert!((26..=35).contains(&gaps[1]),"{gaps:?}");}
                }
                if let Some(dir)=&screenshots{std::fs::write(dir.join(format!("{name}-{width}.png")),png).unwrap()}
                eprintln!("WASMI_PREVIEW {name} {width} {:?} bands={bands:?}",begin.elapsed());
            }
        }
        server.abort();
    }

    #[tokio::test(flavor="multi_thread",worker_threads=2)]
    async fn managed_send_unknown_receipt_is_idempotent_and_does_not_consume_new_steering(){
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=s.create_pool_chat("Synthetic chat",true).unwrap();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url=format!("http://{}/mcp",listener.local_addr().unwrap());
        let task=tokio::spawn(super::super::serve(s.clone(),listener));
        let mut client=Client::connect_strict(url.clone()).await;
        let c=client.call("managed_connect",json!({"model":"gpt-6.2-sol","wait_ms":0})).await;
        let agent_ref=c["agent_ref"].as_str().unwrap();
        let send=|text|s.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Identity(agent_ref)),text,&[],None).unwrap();
        let first=send("First request.");
        let c=client.call("managed_read_inbox",json!({})).await;
        assert!(c.get("runtime_token").is_none());
        let revision=c["messages"][0]["revision"].as_i64().unwrap_or(0);
        client.accept_fixture(json!({"message_id":first})).await;
        let args=json!({"request_id":"progress-lost-fixture","kind":"intermediate",
            "jsx":"<Document><Text>Progress receipt dropped.</Text></Document>","reply_to":{"message_id":first,"revision":revision}});
        client.sequence=9_000_000_000;
        let lost=client.http.post(&url)
            .header("Content-Type","application/json")
            .header("Accept","application/json, text/event-stream")
            .header("Mcp-Session-Id",client.session.as_ref().unwrap())
            .header("MCP-Protocol-Version",&client.protocol)
            .body(json!({"jsonrpc":"2.0","id":client.sequence,"method":"tools/call",
                "params":{"name":"managed_send_message","arguments":args}}).to_string()).send().await.unwrap();
        assert!(lost.status().is_success());
        let committed=tokio::time::timeout(Duration::from_secs(3),async {
            loop {
                if let Some(row)=s.history(&chat).unwrap().into_iter().find(|r|crate::message_format::jsx_flow_copy_text(&r.text).as_deref()==Some("Progress receipt dropped.")){break row.id;}
                tokio::time::sleep(Duration::from_millis(6)).await;
            }
        }).await.unwrap();
        // Client abandons the HTTP response without decoding any MCP receipt.
        drop(lost);
        let steering=send("New steering, keep pending.");
        let mut foreign=Client::connect_strict(url).await;
        assert_eq!(foreign.rpc("tools/call",json!({"name":"managed_status","arguments":{}}),false).await["isError"],true);
        let mut recovery=client; // Same admitted MCP session, new HTTP requests.
        let page=recovery.call("managed_read_inbox",json!({})).await;
        assert!(page["messages"].as_array().unwrap().iter().any(|m|m["id"]==steering));
        let row=recovery.call("managed_send_message",args).await;
        assert_eq!(row["message_id"],committed);
        let final_receipt=recovery.call("managed_send_message",json!({"request_id":"final-after-loss-fixture",
            "kind":"final","jsx":"<Document><Text>First task only.</Text></Document>","finish_through_message_id":first,
            "reply_to":{"message_id":first,"revision":revision}})).await;
        assert_eq!(final_receipt["finished_through_message_id"],first);
        assert_eq!(final_receipt["assignment_released"],false);
        let history=s.history(&chat).unwrap();
        assert_eq!(history.iter().filter(|r|crate::message_format::jsx_flow_copy_text(&r.text).as_deref()==Some("Progress receipt dropped.")).count(),1);
        assert!(!history.iter().find(|r|r.id==steering).unwrap().read);
        task.abort();
    }

}
