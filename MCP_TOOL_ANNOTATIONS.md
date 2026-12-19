# Agent Chat MCP annotations

[Official MCP explanation](https://blog.modelcontextprotocol.io/posts/2026-03-16-tool-annotations/).
Hints describe effects, not authority. They do not change Agent Chat authentication or execution policy.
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
| `managed_update_plan` | false | false | false | false | Revises the agent plan for the exact active acknowledged task using a checked revision. Older plan retry receipts are bounded; chat history, files and privileges are unchanged. |
| `managed_cancel_operation` | false | true | false | false | Requests interruption or termination; previously performed effects are not rolled back. |
| `managed_resize_terminal` | false | true | false | true | Changes live PTY state; the attached process may react to the resize. |
| `managed_write_stdin` | false | true | false | true | Nonempty input can drive arbitrary behavior in the live process; empty polling is narrower. |
| `managed_apply_patch` | false | true | false | false | Can replace, move or remove workspace files. |
| `managed_read_file` | false | false | false | false | Reads a bounded workspace file through a recorded managed operation and heartbeat. |
| `managed_list_dir` | false | false | false | false | Lists a bounded workspace directory through a recorded managed operation and heartbeat. |
| `managed_view_image` | false | false | false | false | Reads and converts a local workspace image through a recorded operation. |
| `managed_choose_leader` | false | false | false | false | Reserves the sole new Leader slot only when enabled and unoccupied; never replaces an existing Leader. |
| `managed_control_events` | false | false | false | false | Leader authentication can refresh heartbeat and bounded polling records wait state. |
| `managed_control_feedback` | false | true | false | false | Advances the revision and changes disposition of a pending local request. |
| `managed_control_handoff` | false | true | false | false | Issues or rotates a capability, invalidating a prior credential. |
| `managed_prepare_replacement` | false | true | false | false | Settles the old local run and prepares a replacement after host verification. |
| `managed_session_change_status` | true | false | true | false | Queries a current ticket and its captured target without consuming or renewing it. |
| `managed_session_change_feedback` | false | true | false | false | Changes the outcome of an exact ticket and advances its state. |
| `managed_complete_session_change` | false | true | false | false | Consumes ticket and changes the old run/replacement state. |
| `managed_dot_access_challenge` | false | true | false | false | Allocates a challenge and may expire previous requests conservatively. |
| `managed_dot_access_submit` | false | true | false | false | Records proof completion and changes pending enrollment state. |
| `managed_dot_access_status` | false | false | false | false | Consumes a replay nonce even though the result is an enrollment status lookup. |
| `managed_dot_access_action` | false | true | false | false | Signed application admin multiplexer can alter or delete chat state and manage slots; no host command is executed here. |
| `managed_host_launch_handoff` | false | false | false | false | Reads, claims, or reports an exact owner-exported reservation; never changes sender trust, stops a host, or changes an existing host binding. |
| `managed_host_read` | true | false | true | false | Scoped snapshot/history reads use SQL queries only; the transaction does not consume the read token. |
| `managed_host_bind_sender` | false | true | false | false | Binds a trusted signer to a launch claim; mutates authority state. |
| `managed_host_send_signed` | false | false | false | false | Adds a verified message and provenance to the exact chat. |
| `managed_verify_dot_message` | false | false | false | false | Reads signature proof but checks runtime and may update its heartbeat. |
| `managed_finish_task` | false | false | false | false | Settles the exact acknowledged task prefix only after operations settle. May release its own assignment; follow-ups and history remain. |
| `managed_ack_launch` | false | true | false | false | Records disposition of an invitation and changes the pending run state. |
| `managed_update_stop` | false | true | false | false | Changes local stop-request state; does not establish that the external host stopped. |
| `managed_connect` | false | false | false | false | Consumes its own exact role-bounded invitation and establishes the authorized runtime. It does not change owner policy or take another agent’s slot. |
| `managed_status` | false | false | false | false | Runtime validation can update local last_seen; does not perform external I/O. |
| `managed_read_inbox` | false | false | false | false | Reads the exact inbox and records local delivery, heartbeat and wait presence; does not ACK, change authorization or disconnect. |
| `managed_disconnect` | false | false | false | false | Voluntarily ends only its own idle local session and releases its own assignment; pending work blocks disconnect and no host termination is claimed. |
| `managed_get_project_context` | false | false | false | false | Reads current project context after delivery; runtime validation may update heartbeat. |
| `managed_request_owner_authorization` | false | false | false | false | Adds a request for the owner and validates the runtime heartbeat; does not grant authorization. |
| `managed_verify_owner_message` | false | false | false | false | Retrieves proof for the exact route with live runtime validation. |
| `managed_ack_message` | false | false | false | false | Marks the exact delivered receipt read and advances the local task/pass frontier; does not change author proof, policy or chat content. |
| `managed_report_signature_check` | false | false | false | false | Updates display-only signature check progress for this exact delivered revision; no ACK, proof verification or authorization effect. |
| `managed_send_message` | false | false | false | false | Appends a public reply and may settle its acknowledged task prefix and release the assignment on a final reply. |
| `managed_read_prior_history` | false | false | false | false | Pages eligible prior messages after authenticated assignment and can refresh heartbeat. |
| `managed_find_repository` | false | false | false | false | Searches bounded local workspace roots after runtime validation and may update last_seen. |
| `managed_read_conversation` | false | false | false | false | Pages conversation after runtime validation and may update heartbeat. |
| `managed_read_markdown_attachment` | false | false | false | false | Reads a bound local attachment after live runtime validation. |
| `managed_wait_leader` | false | false | false | false | Polls the dedicated Leader inbox and control feed, records delivery, heartbeat and wait presence; does not ACK, change grants, or act on a control request. |
| `managed_propose_allocation` | false | false | false | false | Adds an allocation proposal to the app control lane; does not launch a host. |
| `managed_read_leader_advice` | true | false | true | false | Reads an advice page after paired token lookup without runtime heartbeat. |
| `managed_report_activity` | false | false | false | false | Updates local activity and heartbeat, including fresh time on repeated calls. |
| `managed_read_image` | false | false | false | false | Reads a delivered local image with runtime validation. |
| `managed_read_project_file` | false | false | false | false | Schedules a managed local file read and records operation state. |
| `managed_request_patch` | false | true | false | false | Schedules an authorized patch that can remove or replace existing files. |
| `managed_project_operation_result` | false | false | false | false | Reads an operation result with runtime validation; not a pure stateless read. |
| `managed_project_read_result` | false | false | false | false | Reads a recorded local read result with runtime validation. |
| `managed_dot_chat_action` | false | false | false | false | Reads scoped chat state or creates a new chat through the existing signed admin grant. Cannot delete, archive, or change permissions. |
| `managed_dot_slot_action` | false | false | false | false | Reserves or reports an exact host, settles a disconnected run, restores a settled run, releases idle assignments, or frees an unexported reservation. No forced cleanup or host termination. |
