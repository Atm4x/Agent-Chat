# Agent Chat: Workers and an optional Leader

## Desktop workflow

1. New chat opens an unsent draft; `+` on a project opens the same draft with that project selected. A chat appears in the sidebar after the first message. Project directories are managed on the project itself. Existing chats can move via the ellipsis.
2. Choose a Worker slot in the composer. The picker preserves your selected slot across disconnect/reconnect; it shows occupied offline slots too. An offline message remains undelivered until its intended route is available. The chat is not reordered by read status.
3. An ordinary Worker uses `managed_connect` with optional model, `slot_id`, `agent_name`, `agent_ref` and `wait_ms`. No enrollment, approval request or long-lived credential is required. A fresh MCP connection owns a new server-side session binding, and targets the exact slot or latest known historical seat, or picks a free seat when no target is known. A blocked target returns a reason, never another slot. A name or slot is not proof of identity. New connections never inherit old authorized execution, an unrelated inbox, or an active host's route. Subsequent tools omit private runtime routing fields.
4. Agent sessions can request a launch/Restore or Reset from the actual host controller. Requests are not proof that a model started, that the old host exited, or that its model context was restored. Local Free Slot is not a host stop. For a live host or unresolved Reset/Stop, verify the real host outcome before settling the exact request. Agent Chat does not run provider models itself.
5. A Worker waits up to 20 minutes for first work or 15 minutes after the last completed response. Active work is not interrupted by idle timeout. A completed response settles only the exact accepted prefix; newer steering remains pending. Close/expiry does not prove a host stopped.
6. Settings are a separate page. Codex MCP Configure writes the canonical profile on request. Signatures are for independent verification of owner messages; project and platform permissions remain separate. Mic dictation has its own [settings](GIGAAM_DICTATION.md).

## Host/controller routes

The optional designated Leader has a separate typed control feed and separately approved recovery route. Ordinary Worker connect does not use it. See [Leader skill](../../skill_sections/leader.md), [managed Worker skill](../../skill_sections/managed_pool.md), [local administration](../integration/LOCAL_ADMINISTRATION.md), [Worker transport](../integration/AGENT_WORKER_TRANSPORT.md), and [independent verifier](../integration/MANAGED_VERIFIER.md) for the actual contracts. Only the controlling host can launch/stop a real model or preserve its native conversation context.

## Validation

Run commands from the repository root. `pwsh -NoProfile -File tools/build-windows-package.ps1 -Test` builds and runs the native package regression gates. `agent-chat.exe --pool-demo` uses a synthetic in-memory conversation and no provider traffic. Never point isolated smoke tests at the live database.
