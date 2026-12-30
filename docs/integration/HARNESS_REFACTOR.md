# Transparent Agent Chat harness refactor

Goal: turn Agent Chat into a transparent harness for agents instead of a strict director.
The only limiter for tools is the chat/environment profile. Message signatures exist only
to let an agent verify that a chat message was authored by Dots.

## Status

### 1. Signature isolation — done
- [x] Removed `owner_message_id` from public tool arguments and dispatch
  (`managed_exec_command`, `managed_apply_patch`, `managed_lsp`, `managed_dap`,
  `managed_call_mcp_tool`, `managed_update_plan`).
- [x] Removed signed-owner-task admission from coding/effect tools, workspace, artifacts,
  context, title, plans, DAP/LSP leases and goals.
- [x] `managed_report_signature_check` + signing storage remain the only signature contour.
- [x] Removed signature wording from unrelated tool descriptions and skill instructions.

### 2. Tools work without an active work turn — done
- [x] Work tools execute without an active work pass and return an `outside_work_warning`.
- [x] Universal optional `outside_work_aware=true` suppresses the notice.
- [x] Calls continue to be recorded in operation/usage/audit history.

### 3. Slot / session model — done
- [x] `managed_connect` attaches to the first free or explicitly chosen slot; slots are not
  blocked by previous identity, pending operations, unfinished messages or owner lifecycle.
- [x] Added `managed_reconnect`: any process can reattach to a slot with an active work session;
  the previous transport is fenced and the same session/assignment continues without owner
  confirmation or continuity headers.
- [x] Active work survives transport loss without forced idle expiry; reconnect or an explicit new slot connection replaces the old session when needed.
- [x] Slot reservation belongs only to the active session; switching work chat releases the old
  reservation and claims the new chat/slot.

### 4. Chats and messages — done
- [x] Agents can read public history of any chat via `managed_read_history(chat_id=...)`.
- [x] `managed_send_message(chat_id=...)` can write to any available chat.
- [x] `managed_start_work(chat_id=...)` can start/switch an active turn in a chosen chat,
  including from an unassigned slot.
- [x] Active turn inherits the profile/limits of its chosen chat; sending to another chat does
  not change its rights.
- [x] Plans are no longer Leader-only; any agent may target an existing chat.
- [x] Steering and unacknowledged inbox items no longer hard-block work tools.

### 5. Goal — done
- [x] Multi-chat goals need no owner approval.
- [x] Goal evidence no longer requires `owner_message_id`; operation/final receipts suffice.
- [x] Agent can activate/create/edit/claim/report/finish/cancel; finish works without
  acceptance checkbox coupling.
- [x] Missing goal `request_id` / `expected_revision` are auto-filled.
- [x] Goal remains stored per chat and survives slot disconnect/reconnect.

### 6. UX — done
- [x] Composer shows a stop square when input is empty and a work turn is active.
- [x] Stopping appends a harness notice to the chat telling the agent the user interrupted
  the turn and fences queued proxy work.

## Non-negotiable environment limits (not "director" restrictions)
- Windows/OS isolation and chosen chat profile (Restricted/Full).
- Workspace paths and chat write policy.
- Command timeout and chat access settings.
- Agent Chat app must be running for local operations.

## Follow-up audit notes
- Catalog cleanup done: removed legacy host-launch/handoff/session-change/controller/Leader
  control tools from the published catalog (`managed_control_events`, `managed_control_feedback`,
  `managed_control_handoff`, `managed_decline_launch`, `managed_update_stop`, `managed_wait_leader`,
  `managed_propose_allocation`, `managed_read_leader_advice`, `managed_host_launch_handoff`,
  `managed_host_read`, `managed_complete_session_change`, `managed_session_change_status`,
  `managed_session_change_feedback`). Published catalog is now 49 tools (48 managed + read_chat_skill),
  and the local Codex allowlist matches all 49.
- Legacy tests asserting the removed signed-task, owner-approval, Leader-only, owner-Restore/
  continuity, old skill wording, unsigned-rejection and removed-tool behavior were retired.
- Second cleanup pass removed the remaining legacy paths:
  - `managed_admin_action` no longer exposes `request_session_change`, `cancel_session_change`,
    `record_host`, `stop`, `settle` or `restore`; active local actions are snapshot/history/chat/
    settings/agent/slot cleanup, `free_slot`, `release_assignment`, `request_local_stop`,
    `select_recipient`, `set_orchestrator` and the UI/admin helpers.
  - Store session-change handoff (`export/status/feedback/complete/cancel_pool_session_change`,
    `refresh_owner_session_change`, `owner_session_change_handoff`), old recovery
    (`request/approve/decline_agent_recovery`, `consume_owner_worker_restore`,
    `resume_worker_transport`) and MCP handoff dispatch arms were removed.
  - Desktop UI session-change/restore/reset controls, transport-recovery confirmation cards,
    stop-handoff copy buttons and launch-handoff popovers were removed; composer/slot details keep
    local `Free slot`, `Release from chat`, `Request local stop` and `Session details`.
  - `host_launch.rs` MCP handoff entrypoint was removed; only internal test/demo fixture helpers
    (`queue_pool_launch`/`pool_handoff`/`ack_pool_launch`) remain for `--pool-demo` and tests.
    `host_read.rs` keeps the admin `snapshot`/`history` projections.
- Binary test suite after cleanup: `516 passed, 0 failed, 37 ignored`. New harness tests
  cover connect/reconnect, chat switching, any-chat send/history, outside-work warning,
  cancel-turn UI/store behavior, signature-free coding tools, catalog annotations and config.
- Removed permission-sounding response fields: work-turn/goal `execution_authority` is now
  `owner_message_signed` (it only reports that no signed owner message is attached), historical
  context uses `in_current_inbox`/`historical_context_note`, and history responses no longer
  emit `conveys_authorization` or per-message `authority`.
- Forced idle disconnects were fully removed: no background idle tick, idle deadline column,
  reconnect timeout, `idle_timeout` reason, or `idle_expired` inbox response remains. Any newer
  `managed_connect`/`managed_reconnect` may replace a stale session.
