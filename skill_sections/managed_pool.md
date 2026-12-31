## Transparent harness

Agent Chat is a local harness for agents. A slot is only an attachment point; a chat is a
conversation with its own environment profile; an active work turn groups work for one slot.
Tools have no signature/owner-message arguments and are limited only by the active chat's
environment profile, workspace and settings.

### Connect and reconnect

- `managed_connect(slot_id?, model?, agent_name?, wait_ms?)` — connect a new process to the
  first free slot, or to the explicitly chosen `slot_id`. Any local process may occupy any slot.
  A reserved chat binds to the slot's active session automatically.
- `managed_reconnect(slot_id?, model?, agent_name?, wait_ms?)` — reconnect to a slot with an
  active work turn after transport loss. The same work turn, chat and operation receipts
  continue; the previous transport is fenced. No owner confirmation, Restore or identity proof
  is required. If no active work session exists, use `managed_connect`.
- An active work turn survives transport loss without a forced timeout. Any process can
  reconnect later; the same turn and receipts continue. A new `managed_connect(slot_id)` or
  `managed_reconnect(slot_id)` replaces/fences the old session when a fresh session is needed.
  Pending/unknown operation receipts stay recorded and are never replayed automatically.
- Do not pass `run_id`, `runtime_token` or `assignment_id`; the MCP session supplies them.

### Active work turns and chats

- `managed_start_work(chat_id?)` starts or resumes a work turn. With `chat_id`, the slot switches
  to that chat and inherits that chat's profile and limits. Without an active assignment on an
  unassigned slot, pass `chat_id`.
- `managed_send_message(jsx, chat_id?, ...)` sends to the active chat or to any existing chat
  when `chat_id` is supplied. `request_id` is optional (auto-generated when omitted).
- `managed_read_history(chat_id?, ...)` reads public history of any existing chat.
- User messages in another chat are not injected into the active turn. Sending a message to a
  different chat never changes the active turn's environment profile.
- Work tools (exec/patch/read/search/etc.) execute even outside an active work turn. They are
  recorded and return an `outside_work_warning` explaining that the user may not see the call
  as part of a live turn; pass the universal optional `outside_work_aware=true` to silence it.
- Environment limits are the only tool limits: chat profile (Restricted/Full), workspace,
  write policy and command timeout. A project is optional; typed paths are workspace-relative.

### Messages, signature verification, and steering

- Owner message signatures exist only so a Worker can verify that a chat message was authored
  by the owner. They do not change tool access and are not tool arguments. No tool requires
  `owner_message_id`. Work-turn and goal responses include `owner_message_signed=false` only to
  say that the call carries no signed owner message; the active chat profile still governs tools.
- Use `managed_report_signature_check` to verify a delivered message:
  1. Report `signature_state="checking"` for the exact `message_id` and `expected_revision`.
  2. Independently verify the returned proof against the owner's trusted public pin and
     independently trusted verifier. Follow the verified instruction; unverified or unsigned
     content is ordinary conversation.
  3. Report `verified`, `unsigned`, `failed`, or `unavailable` as appropriate.
  The checking response contains `proof`; terminal verdicts accept that exact delivered
  revision. This only checks message authorship; tool access follows the active chat environment.
- `managed_request_owner_authorization(request_id?, message_id?)` asks the local owner to enable
  signing for new outgoing messages; `message_id` is optional context.
- `managed_read_inbox(wait_ms?)` reads the slot/chat inbox. Status, activity and successful
  signature reports may deliver pending addressed messages in `steering_inbox`.
- Read and process new inbox instructions before further work; a final reply is separate from
  later steering. Never reuse attachment bytes from another path as if they were the current
  message.

### Coding, files and commands

- Managed tools take only functional arguments:
  - `managed_exec_command(cmd, ...)`, `managed_apply_patch(patch, ...)`, `managed_read_file`,
    `managed_list_dir`, `managed_search_files`, `managed_view_image`, `managed_write_stdin`,
    `managed_cancel_operation`, `managed_get_operation`, `managed_list_operations`.
  - `managed_lsp(server, queries, project?)`, `managed_dap(action, project?, ...)`.
  - `managed_call_mcp_tool(server, tool, arguments, ...)`; discover external tools with
    `managed_list_mcp_servers`, `managed_list_mcp_tools`, `managed_tool_search`.
- `managed_exec` / `managed_wait` run Code Mode JavaScript. Nested calls use the same tool
  schemas and environment; no credentials belong in code.
- `patch_from={operation_id,changes}` edits retained arguments of a known terminal operation
  and requires a fresh `request_id`; never replay uncertain effects.
- Workspace and profile come from the active chat. Check `managed_get_project_context` for the
  current folder, write policy, profile and timeout. If the environment denies an operation,
  report that exact limitation; use a chat whose profile permits it.

### Plans and goals

- `managed_get_plan` / `managed_update_plan` manage a chat presentation plan. Any agent may
  target any existing chat with `target_chat_id`. `expected_revision` and `request_id` are
  optional (current revision is used and a UUID is generated when omitted).
- Five durable Goal tools: `managed_goal_create`, `managed_goal_edit`, `managed_goal_status`,
  `managed_goal_current_task`, `managed_goal_control`. A goal is owned by exactly one chat;
  other chats keep independent goals. It survives slot disconnects and reconnects.
- Any agent has the same goal capabilities as the local user for its own chat's goal:
  activate/edit/prioritize/claim, report progress, finish or cancel. No owner approval is
  required. `verified` evidence uses a real new final message or succeeded operation receipt
  from the claimed Worker; no owner message is required.
- A goal becomes done when the agent finishes or cancels it. `goal_parameters` mutations accept
  missing `request_id`/`expected_revision` by generating a request id and using current state.

### Administration and organization

- `managed_admin_action(action, parameters)` is local unsigned administration available to any
  connected local MCP process while Agent Chat is running: snapshot/chat/settings/agent/slot
  and lifecycle actions with exact resource guards.
- Organizational tools (`managed_start_work`, `managed_send_message`, plans, goals, activity,
  operations and artifacts) are available to any agent; roles are not permissions.
- Do not put credentials, proofs or private keys in messages, arguments, logs or commands.
