# Agent Chat: Workers and an optional Leader

Native Rust/Rune candidate based on v0.125.0. The package and pinned Rune version do not change; migration adds control tables without rewriting chat history. There are exactly two managed roles. A **Worker** handles a conversation. At most one optional **Leader** listens to typed control events, not a chat. When orchestration is off, all six slots accept Workers or legacy connections. Turning it on reserves one of the six slots for the Leader; five slots remain available to Workers or legacy connections. A legacy MCP connection remains pinned to its original conversation and also counts toward the six-slot limit.

## Desktop workflow

1. Use **New chat** to create a conversation. Right-click a conversation, use its ellipsis, or press **Shift+F10** while it is focused to act on that conversation without selecting it. Archiving and deleting ask separately for confirmation. Main is protected. Deleting a conversation does not terminate any host, and cannot be done while it has a live assignment or pending operation.
2. In the composer toolbar, **Choose agent** shows every occupied slot. Only available Workers with recent authenticated contact can be chosen. Busy, inactive, pending and Leader slots stay visible with a reason and cannot be selected. To switch away from a Worker, use **Agents → ⋮ → Release from chat** first. Choosing a Worker never delivers previous chat messages. The current model and status are in the header; the optional project sits below the editor at the left.
3. **Choose agent → Launch worker** (or **+** in **Agents**) chooses a requested model from GPT-6.3 Astra or GPT-6.2 Sol. Ordinary launches always request a Worker. This creates a durable request, not a live model. **Copy launch handoff** is the operator fallback when there is no Leader/controller listener.
4. **Restore** on an inactive agent and **Reset session** request a fresh connection from Dot. Local history is retained. The old session is not disconnected by that button. Dot must verify that the old host session stopped or is absent before reserving a fresh connection in its slot. A new authenticated MCP connection confirms the new run; it does not imply the old provider inference context resumed.
5. The top-right **Agent sessions** gear opens one compact overlay. There are five Worker positions and one Leader position. Use **+** beside the desired empty Worker slot. If no Leader is available, copy the private request from the pending slot and send it to your Dot yourself. Accepted means only the controller accepted; the Agent Chat connection must authenticate separately. An inactive slot may have no recent signal and is not reported as connected.
6. The sidebar search filters conversation and project names locally. The chat header ellipsis offers only actions for the current conversation and its session; use the chat list ellipsis for **Archived chats**. The local MCP address is available under **App settings**. Archives stay available and read-only.
7. **App settings** at the bottom of the chat list opens the separate English/Русский language dialog. The choice is saved locally and does not change transcripts or MCP data.

## Set up Dot and the optional Leader

- Enable **Enable orchestrator** in the agent panel to allow new Leader nominations. Copy the request from the Leader slot and give it to a Dot that can already reach this local app over a supported path. Dot still decides and launches only with owner authorization. Enabling orchestration requires one free slot. Cancel an unaccepted Leader request or end the Leader session before disabling orchestration. The switch itself never moves, hides or stops a session. The endpoint is loopback `/mcp`, normally `http://127.0.0.1:8765/mcp`. Do not expose it as an unauthenticated relay.
- Dot consumes `managed_pair_controller` and keeps the returned scoped token private. Dot asks the human whether they want **GPT-6.3 Astra**, **GPT-6.2 Sol**, or **no Leader**. It calls `managed_choose_leader` only after that explicit choice. An existing Leader must be explicitly stopped/cancelled before replacing it. Pairing can be revoked from the active Leader's action menu; its token is not a shell, project, or platform credential.
- For a requested Leader, Dot handles the resulting typed launch request, gives the one-time launch invitation only to the intended runtime, and passes the separate [Leader prompt](skill_sections/leader.md), also available as `read_chat_skill(section=leader)`.
- The Leader reads `managed_control_events` with its authenticated role, `after_seq`, and an optional wait up to 60 seconds. Resume from `next_after_seq`, relay only current pending button events to Dot, and use the exact request ID/revision to record actual outcomes. Polling is cooperative and bounded; this does not keep a platform agent alive indefinitely. A paused or unavailable Leader can be bypassed via the authorized manual handoff and a paired Dot reading the same queue.
- A plain message or tool result is **never** a control command. Dot must decide whether it has an actual supported and authorized host action. Local accepted status is not proof of launch/stop. The confirmed launch/replacement receipt requires the actual managed MCP handshake. A confirmed stop is specifically a controller report that it verified the host outcome; Agent Chat does not independently observe the provider.

## Worker idleness and project access

- After the authenticated managed connection, a Worker has **20 minutes idle** before the first task. Sending to its exact assignment starts work and suspends the timer. A final message is not task completion by itself. After acknowledging all task messages and settling queued project reads, the Worker calls `managed_finish_task` with its current assignment and latest user message ID. That starts **15 minutes idle**.
- A timer expiring creates one typed Stop request. It does not kill a host, claim a remote exit, or free the slot. There is no idle stop while a task is active. The Leader is exempt from Worker idle timers. Legacy clients do not use the managed finish-task contract, so their connection uses its existing lifecycle. On an app restart potentially running managed sessions require reconciliation rather than an invented resume.
- The existing Windows Hello settings enroll one pinned public key per app device. Under composer **Project → Access**, optionally verify the device for up to 24 h (cleared on app restart) and explicitly grant bounded project reads to the current assignment. The managed route only reads approved UTF-8 files within that project through the existing typed proxy. Attribution and status appear in the app. A new assignment or project requires a new grant. No managed shell or writes. There is no interception of native PowerShell, external host tools or cloud reasoning.
- There is no provider quota feed, configured remote execution environment, automatic host launcher/stopper, nor unbounded background model in this app. A future remote typed adapter would require its own verified transport, explicit operation allowlist, environment identity, UI proof/approval and assignment-scoped results; it would not inherit an arbitrary terminal capability.

## Validate

```powershell
cargo build --locked --offline -j2
cargo test --locked --offline -j2 --bin agent-chat
.\target\debug\agent-chat.exe --pool-demo
```

The debug demo ignores the normal database and uses an in-memory scripted transcript, fixture runtimes and the actual native UI. It has no provider traffic. Local evidence for this iteration goes in `evidence/agent-pool-leader/`. Do not use real controller or runtime credentials in smoke fixtures.


A project’s square-and-pencil button (revealed on row hover or keyboard focus) creates and opens a new chat bound to that exact project directory. It does not launch a Worker or copy any project grants. A pending launch occupies one row; click it to reopen the separate copy popover. Copying neither sends the request nor acknowledges it.
