# Agent Chat: Workers, slots and chats

## Desktop workflow

1. New chat opens an unsent draft; `+` on a project opens the same draft with that project
   selected. A chat appears in the sidebar after the first message. Project directories are
   managed on the project itself. Existing chats can move via the ellipsis.
2. Choose a Worker slot in the composer. The picker preserves the selected slot across
   disconnect/reconnect; occupied offline slots are visible too.
3. An agent attaches with `managed_connect(slot_id?, model?, agent_name?, wait_ms?)`. Omitting
   `slot_id` picks the first free slot; an explicit `slot_id` attaches to that slot and fences
   any previous transport. No enrollment, invitation, identity proof or owner confirmation is
   required. Any local process may occupy a slot.
4. After transport loss, any process calls `managed_reconnect(slot_id?, ...)` to reattach to the
   slot's active work session. The same work turn, chat and operation receipts continue. An
   active work turn persists across transport loss; reconnect later or connect again to the
   same slot to replace a stale session. No forced idle timeout disconnects a connected agent.
5. A chat is a conversation plus an environment profile (workspace, write policy, command
   profile, timeout). It reserves a slot only for the active work session. Starting a turn in a
   chat with `managed_start_work(chat_id?)` makes the turn inherit that chat's profile.
6. Agents can send messages to any chat (`managed_send_message(chat_id?)`), read public history
   of any chat (`managed_read_history(chat_id?)`), and organize work with plans and Goals.
   A user message in another chat is not injected into the active turn.
7. Work tools run even outside an active work turn; they are recorded and return an
   `outside_work_warning` unless `outside_work_aware=true` is passed.
8. Settings are a separate page. Codex MCP Configure writes the canonical profile on request.
   Message signing is only the agent-facing authorship verification contour; no tool requires
   a signature or `owner_message_id`.

## Limits

The only limits for tools are the active chat environment: profile (Restricted/Full),
workspace paths, write policy, command timeout and app availability. Host/platform limits
still apply. Agent Chat does not run provider models or attest external host lifecycle.

## Validation

Run commands from the repository root. `pwsh -NoProfile -File tools/build-windows-package.ps1 -Test`
builds and runs the native package regression gates. `agent-chat.exe --pool-demo` uses a
synthetic in-memory conversation and no provider traffic. Never point isolated smoke tests at
the live database.
