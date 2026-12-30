# Agent Chat MCP annotations

[Official MCP explanation](https://blog.modelcontextprotocol.io/posts/2026-03-16-tool-annotations/).
Hints describe tool effects only. They do not change Agent Chat authentication or the active chat environment.
MCP interprets destructive and idempotent hints only on non-read-only tools; Agent Chat always emits
four Boolean fields. A hint is not a retry guarantee. Take the broadest allowed behavior and be
conservative when a downstream system can act independently. A local heartbeat or event is a write.

Add a mandatory ToolEffects profile and rationale next to the tool definition; choose based on actual
handlers, authorization checks with writes, all modes and external effects. Profiles R/A/D/X are read-only,
non-destructive local mutation, destructive local mutation, and potentially destructive open-world.
The test checks the table against the same source definitions that produce tools/list.

## Prior measurements (owner-provided)

15 sequential calls: 1.520 s total. managed_status: 6324 ms before, 93.4 ms after;
read_chat_skill: 8643 ms before, 117 ms after. Local HTTP and Codex exec-server OTLP were observed
in that prior run. The measurements do not prove review caused the former delay. In local codex-main,
core/src/mcp_tool_call.rs uses conservative absent hints in Auto; strict review and configured modes
still apply. Parallel scheduling is a separate capability.

| Tool | ReadOnly | Destructive | Idempotent | OpenWorld | Rationale |
| --- | --- | --- | --- | --- | --- |
| `read_chat_skill` | true | false | true | false | Returns embedded static Markdown without state or external I/O. |
| `managed_list_mcp_servers` | false | true | false | true | Queries Codex app-server MCP discovery, which can contact or initialize configured external servers. |
| `managed_list_mcp_tools` | false | true | false | true | Starts or contacts a configured external MCP server and requests its tool catalog; third-party effects are not guaranteed. |
| `managed_list_mcp_resources` | false | true | false | true | Contacts an external MCP server for resource discovery; connection or initialization can have effects. |
| `managed_list_mcp_resource_templates` | false | true | false | true | Contacts an external MCP server for templates; remote behavior is not guaranteed. |
| `managed_read_mcp_resource` | false | true | false | true | Reads through another MCP server; neither its transport nor its effects are local guarantees. |
| `managed_call_mcp_tool` | false | true | false | true | Invokes an authorized external tool whose effects may include external mutations. |
| `managed_tool_search` | false | true | false | true | Search can discover external MCP tools; it is not guaranteed to be only a local metadata read. |
| `managed_exec` | false | true | false | true | Schedules a Code Mode cell that can invoke execution, patching or external MCP tools. |
| `managed_wait` | false | true | false | false | Can cancel an existing cell with terminate=true; otherwise polls with runtime validation. |
| `managed_exec_command` | false | true | false | true | Runs process code that can overwrite files and contact external endpoints in the widest profile. |
| `managed_get_plan` | false | false | false | false | Read of the stored plan through live assignment validation with a possible heartbeat update. |
| `managed_goal_create` | false | false | false | false | Creates model-authored goal metadata and a local logical turn in the exact assigned chat. |
| `managed_goal_edit` | false | false | false | false | Edits goal backlog and records exact ready task claims without dispatching hosts. |
| `managed_goal_status` | false | false | false | false | Reads goal state or waits on bounded local receipt notifications in an authenticated assignment. |
| `managed_goal_current_task` | false | false | false | false | Reads current task metadata in the exact approved goal participant route. |
| `managed_goal_control` | false | false | false | false | Updates goal progress, evidence, lifecycle and local work turns without executing effects or launching hosts. |
| `managed_start_work` | false | false | false | false | Starts or resumes an active work turn for the slot, optionally in a chosen chat. |
| `managed_update_plan` | false | false | false | false | Revises the presentation plan using a checked revision in its own assignment or designated Leader target. Older plan retry receipts are bounded; chat history, files and privileges are unchanged. |
| `managed_cancel_operation` | false | true | false | false | Requests interruption or termination; previously performed effects are not rolled back. |
| `managed_resize_terminal` | false | true | false | true | Changes live PTY state; the attached process may react to the resize. |
| `managed_write_stdin` | false | true | false | true | Writes input that can drive arbitrary behavior in the exact live process. |
| `managed_apply_patch` | false | true | false | false | Can replace, move or remove workspace files. |
| `managed_read_file` | false | false | false | false | Reads bounded pages of an authorized workspace file through a recorded managed operation and heartbeat. |
| `managed_dap` | false | true | false | true | Launches and controls an owned diagnostic process in the current Full host environment; can execute the target program. |
| `managed_lsp` | false | true | false | true | Runs an installed language server in the authorized Full host profile; Rust analysis may invoke Cargo. |
| `managed_search_files` | false | false | false | false | Searches a bounded authorized workspace and records the managed operation. |
| `managed_list_dir` | false | false | false | false | Lists a bounded workspace directory through a recorded managed operation and heartbeat. |
| `managed_view_image` | false | false | false | false | Reads and converts a local workspace image through a recorded operation. |
| `managed_admin_action` | false | true | false | false | Local application administration can alter or delete chat state, manage enrolled agents and slots, and record host lifecycle reports. No host command is executed here. |
| `managed_connect` | false | false | false | false | Connects this process to the first free slot or an explicitly chosen slot. |
| `managed_reconnect` | false | false | false | false | Reconnects any process to a slot that has a paused or disconnected active work session. |
| `managed_status` | false | false | false | false | Runtime validation can update local last_seen and deliver pending inbox items; does not perform external I/O. |
| `managed_read_inbox` | false | false | false | false | Reads the exact inbox and records local delivery, heartbeat and wait presence; does not ACK, change authorization or disconnect. |
| `managed_disconnect` | false | false | false | false | Ends only its own authenticated local session; deliberate Worker stop retains prior effects and pending owner context without declaring host termination. |
| `managed_get_project_context` | false | false | false | false | Reads current project context after delivery; runtime validation may update heartbeat. |
| `managed_request_owner_authorization` | false | false | false | false | Adds a request to enable message signing for new outgoing messages and validates the runtime heartbeat. |
| `managed_report_signature_check` | false | false | false | false | Starts checking and returns scoped proof, or records the independent terminal verdict and accepts the exact verified revision. May deliver other pending inbox items without accepting them. After exact recovery, a fresh verified current owner instruction may terminally supersede unavailable historical signatures; returned recovery_superseded_messages are NOT acknowledged or verified. Records message-authorship verification only; the active chat profile governs tools. |
| `managed_send_message` | false | false | false | false | Appends a public reply to the current chat or an explicitly chosen chat. |
| `managed_set_chat_title` | false | false | false | false | Renames only the current Worker chat after acceptance of its active task; does not change message history. |
| `managed_find_repository` | false | false | false | false | Searches bounded local workspace roots after runtime validation and may update last_seen. |
| `managed_read_history` | false | false | false | false | Pages conversation after runtime validation and may update heartbeat. |
| `managed_preview_ui` | true | false | true | false | Renders supplied markup in an isolated in-memory chat renderer; no input events or stored messages. |
| `managed_list_artifacts` | false | false | false | false | Lists scoped chat artifact metadata after live runtime validation; local references are not file copies. |
| `managed_read_artifact` | false | false | false | false | Reads scoped reference or owned artifact bytes after live runtime validation. |
| `managed_publish_artifact` | false | false | false | false | Registers local references or stores genuinely inline bytes; local paths use the exact authorized workspace or existing Full host scope, with protected paths denied. |
| `managed_report_activity` | false | false | false | false | Updates local activity and heartbeat, including fresh time on repeated calls; may deliver pending inbox items. |
| `managed_list_operations` | false | false | false | false | Reads only authorized operation metadata; validates the runtime and updates its heartbeat, and may return pending inbox items. |
| `managed_get_operation` | false | false | false | false | Reads an operation result with runtime validation; not a pure stateless read. |

Operation polling and cursor replay are read observations of an existing authorized operation; they never execute a retry. The existing truthful annotations remain unchanged.
