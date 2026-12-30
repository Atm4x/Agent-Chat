# Managed harness workflow

Agent Chat is a transparent harness for agents. It is not a permission director: the only
limit for tools is the active chat environment (profile, workspace, write policy, timeout,
platform/OS limits). Message signatures exist only so an agent can verify that a message was
authored by the owner.

## Supported contract

- Published catalog: **49 tools** = `read_chat_skill` + 48 `managed_*`. The local Codex
  registration contains the same 49 names.
- No tool requires `owner_message_id`, a signature, an owner task, owner approval, or a
  Leader role.
- `managed_connect(slot_id?, model?, agent_name?, wait_ms?)` attaches a process to the first
  free or explicitly chosen slot. Any local process may occupy a slot.
- `managed_reconnect(slot_id?, model?, agent_name?, wait_ms?)` reattaches any process to a
  slot with an active work session. The previous transport is fenced; the same work turn,
  chat, assignment and operation receipts continue. There is no forced inactivity timeout;
  a new connect/reconnect to the same slot replaces a stale session.
- `managed_start_work(chat_id?)` starts/resumes a work turn, optionally switching the slot to
  another chat and inheriting that chat's environment. `managed_send_message(chat_id?, ...)`
  and `managed_read_history(chat_id?, ...)` work with any available chat. User messages in
  another chat are not injected into the active turn.
- Work tools execute with only functional arguments. Calls outside an active work turn are
  recorded and return `outside_work_warning`; pass `outside_work_aware=true` to silence it.
- Plans are presentation metadata for any existing chat; `expected_revision` and `request_id`
  are optional. Durable Goals live per chat, survive reconnect/restart, need no owner approval
  and give agents the same capabilities as the user.
- Local administration uses unsigned `managed_admin_action` with exact action/state guards.
- Legacy host launch/handoff, session-change and controller/Leader control tools were removed
  from the catalog.

## Message verification

`managed_report_signature_check` verifies an exact delivered message against the owner's
independently trusted pin and verifier. The signature proves authorship and integrity of that
message only. It does not change the active chat profile or which tools are available, and it
is not required to read messages, start work, use tools, update plans or manage goals.
Work-turn and goal responses include `owner_message_signed=false` only to say that the call
carries no signed owner message; it is not a read-only or permission state.

## What is still a real limit

The active chat environment: Restricted/Full profile, workspace path boundaries, write
policy, command timeout, Agent Chat running, and actual Windows/OS platform checks. Agent Chat
does not execute provider models or attest external host lifecycle.
