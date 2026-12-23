# Agent Chat: Workers and an optional Leader

Native Rust/Rune candidate based on v0.125.0. The package and pinned Rune version do not change; migration adds control tables without rewriting chat history. There are exactly two managed roles. A **Worker** handles a conversation. At most one optional **Leader** has its own persistent conversation and a separate typed control feed. The local ledger holds up to 33 sessions: all can be Workers with orchestration off; with orchestration on, one is reserved for the Leader and up to 32 can be Workers. Historical fixed-chat threads remain viewable. New agent work uses managed invitations; retired threads are not converted or reassigned. Upgrading the six-slot database preserves existing run, slot, assignment and history IDs. This is application capacity only; provider-side launch limits and quotas still apply.

## Desktop workflow

1. Use **New chat** to create a conversation. Right-click a conversation, use its ellipsis, or press **Shift+F10** while it is focused to act on that conversation without selecting it. Archiving and deleting ask separately for confirmation. The Leader conversation is reserved. Deleting Main explicitly replaces it with a new empty Main. Deletion does not stop a host and is blocked while the conversation has an active assignment or pending operation.
2. In the composer toolbar, **Choose agent** shows every occupied slot. Only available Workers with recent authenticated contact can be chosen. Busy, inactive, pending and Leader slots stay visible with a reason and cannot be selected. Sending to an idle Worker acquires the conversation only for that task; finishing returns it to the shared pool unless newer work in the same chat is pending. Choosing a Worker never delivers previous chat messages. The current model and status are in the header; the optional project sits below the editor at the left.
3. **Choose agent → Launch worker** (or **+** in **Agents**) chooses a requested model from GPT-6.3 Astra or GPT-6.2 Sol. Ordinary launches always request a Worker. This creates a durable request, not a live model. **Copy launch handoff** is the operator fallback when there is no Leader/controller listener.
4. **Restore** on an inactive agent and **Reset session** request a fresh connection from the trusted host controller. Local history is retained. The old session is not disconnected by that button. Independently verify that the old host session stopped or is absent before reserving a fresh connection in its slot. A new authenticated MCP connection confirms the new run; it does not imply the old provider inference context resumed.
5. The top-right **Agent sessions** gear opens one compact overlay. Initially it shows six positions: six Workers with orchestration off, or five Workers and one Leader with it on. The list grows when the visible seats fill. Every occupied slot remains visible in the scrollable list, including a restored high-numbered slot. Use **+** beside the desired empty Worker slot. If no Leader is available, copy the private request from the pending slot and send it to your trusted host controller yourself. Accepted means only the controller accepted; the Agent Chat connection must authenticate separately. An inactive slot may have no recent signal and is not reported as connected.
6. The sidebar search filters conversation and project names locally. The chat header ellipsis offers only actions for the current conversation and its session; use the chat list ellipsis for **Archived chats**. The local MCP address is available under **App settings**. Archives stay available and read-only.
7. **App settings** contains the desktop language, Windows Hello, and a separate **Codex MCP** page. Codex registration is off by default. See [local Worker transport](AGENT_WORKER_TRANSPORT.md).

## Set up the host controller and optional Leader

- Enable **Enable orchestrator** in the agent panel to allow new Leader nominations. Any connected local MCP process can toggle this with unsigned `managed_admin_action` action `set_orchestrator` while the app runs. Copy the request from the Leader slot and give it to a trusted host controller that can already reach this local app over a supported path. The controller still decides and launches only with owner authorization. Enabling orchestration requires one free slot. Cancel an unaccepted Leader request or end the Leader session before disabling orchestration. The switch itself never moves, hides or stops a session. The endpoint is loopback `/mcp`, normally `http://127.0.0.1:8765/mcp`. Do not expose it as an unauthenticated local administration surface.
- Leader setup uses ordinary unsigned local administration. `managed_admin_action` can inspect readiness and manage identities through `snapshot`, `list_chats`, `enroll_agent`, `rotate_agent`, `record_host` and the guarded session or host lifecycle actions. There is no pairing token, signed Leader enrollment, grant or nonce. The controller asks the human whether they want **GPT-6.3 Astra**, **GPT-6.2 Sol**, or **no Leader** and acts only after that explicit choice. An existing Leader must be explicitly stopped or cancelled before replacing it. No administration action launches a real host, and none grants shell, project or platform credentials.
- For a requested Leader, the trusted host controller handles the resulting typed launch request, gives the one-time launch invitation only to the intended runtime, and passes the separate [Leader prompt](skill_sections/leader.md), also available as `read_chat_skill(section=leader)`.
- The Leader reads `managed_control_events` with its authenticated role, `after_seq`, and an optional wait up to 60 seconds. Resume from `next_after_seq`, relay only current pending button events to the trusted host controller, and use the exact request ID/revision to record actual outcomes. Polling is cooperative and bounded; this does not keep a platform agent alive indefinitely. A paused or unavailable Leader can be bypassed via the authorized manual handoff and a controller reading the same queue.
- A plain message or tool result is **never** a control command. The trusted host controller must decide whether it has an actual supported and authorized host action. Local accepted status is not proof of launch or stop. The confirmed launch or replacement receipt requires the actual managed MCP handshake. A confirmed stop is specifically a controller report that it verified the host outcome. Agent Chat does not independently observe the provider.

## Worker idleness and project access

- An authenticated Worker waits up to **20 minutes** for its first task or **15 minutes** after finishing. Active work is not interrupted by an idle timer. An exact final reply or explicit finish settles only the acknowledged prefix; pending work in the same conversation is not lost.
- On quiet expiry the Worker uses the typed local disconnect. Without a graceful receipt the app reconciles the stale route; neither path is proof that the remote host stopped. The Leader is exempt from Worker idle timers. Restart never resumes the old model or assignment silently.
- Managed filesystem scope and the native platform's permissions are separate. The app does not expose a provider quota feed, automatically launch or stop a host, intercept native host tool calls, or keep a model alive indefinitely. Optional commands run through the managed bridge only under the chat's owner-enabled Local commands profile and a current verified owner-signed instruction. See [managed instructions](skill_sections/managed_pool.md) for the host-facing protocol.

## Validate

```powershell
cargo build --locked --offline -j2 --bins
cargo test --locked --offline -j2 --bin agent-chat
.\target\debug\agent-chat.exe --pool-demo
```

The debug demo ignores the normal database and uses an in-memory scripted transcript, fixture runtimes and the actual native UI. It has no provider traffic. Local evidence for this iteration goes in `evidence/agent-pool-leader/`. Do not use real controller or runtime credentials in smoke fixtures.


A project’s square-and-pencil button (revealed on row hover or keyboard focus) creates and opens a new chat bound to that exact project directory. It does not launch a Worker or copy any project grants. A pending launch occupies one row; click it to reopen the separate copy popover. Copying neither sends the request nor acknowledges it.

## Managed harness limits

The Leader speaks in its dedicated pinned conversation; regular text and budget/task advice are not control events. Ctrl-channel events remain privileged, and advice never launches a host or updates authorization. The current assignment is the scope for all transcript cursors. The owner's full desktop history is retained; agents cannot page before their own assignment fence. Only managed_read_inbox delivers messages for ACK; history queries do not.

Markdown is an immutable UTF-8 payload (up to 64 KiB), not a path. Agent identity, model/run assignment, name, size and digest belong to the message. Save from the visible message into a new file via the native dialog. No trimming, newline normalization, or resolving supplied filenames as paths.

The attachment menu has a **Paste clipboard image** fallback that reads only the current item once, after a click. A Windows clipboard-history choice remains an OS action; Agent Chat does not read or enumerate clipboard history or paste on window activation. A changed chat/recipient during async clipboard delivery discards the result.

### Windows Hello and managed owner messages

Use **App settings → Windows Hello** to authorize this installation.
One successful device authorization signs native outgoing owner messages for
connected managed Workers and the Leader for up to 24 hours in this process.
Renewing, revoking or restarting ends the old signer. No private signing key is
saved or exported. Copy only the public fingerprint from these settings and
share it out of band with the trusted host controller for independent
verification. The controller may privately relay the already-confirmed current
public fingerprint to the intended Worker or Leader at launch or restore; you
need not send it again for the same registration. Owner Windows Hello message
signing is the only message-authorship signature. Administration uses unsigned
local `managed_admin_action` calls and carries no owner signature or grant.

The Worker can read bounded source files in its active assignment from the
selected project or the dedicated default workspace. Windows Hello, a signature and a read switch are not
required for reads. Protected names, links and out-of-scope paths are denied.
**Forbid project writes** applies across this project's managed chats; it
cancels queued work and blocks new managed effects. It cannot undo or stop an
already-running command; use the explicit stop action for that. Turning it off
requires a fresh signed task before work resumes.

For writes, send the work instruction after authorizing; previous messages are
not signed retroactively. A current, acknowledged and independently verified
signed task allows bounded source patches (including multiple files and additions)
without a second diff confirmation. Explicit deletions require the exact paths
in the signed task; affected paths and checkpoints appear in the tool receipt.
A Worker may post a typed request for identity authorization in an ordinary chat.
Confirm Windows Hello yourself; this does not approve any task. All new messages
you send are signed automatically, with no second prompt.
The owner's **Local commands** chat profile allows the managed shell after the current signed instruction is verified. That shell can build and test the selected workspace, but its working folder is not an OS sandbox and does not override platform approvals.

### Isolated owner-operated acceptance

From this checkout, set `AGENT_CHAT_PORT=0`, then launch
`.\target\debug\agent-chat.exe --owner-auth-smoke <new UUID>` on Windows.
This uses a memory DB and one disposable project under `target/harness-smoke`.
It does not launch a model, use a test key, open production data or copy a project.
Give the one-time handoff only to the intended Worker via the trusted host controller.
The owner sends an ordinary initial message while unauthorized. Worker can read
the fixture, write is refused, and Worker invokes the typed identity request.
Owner confirms real Windows Hello in app settings, then supplies only the public
fingerprint in the private host-controller conversation. After trust is anchored,
owner sends a new ordinary message asking to fix the fixture. Only the intended
Worker receives the owner-provided fingerprint independently of MCP. It verifies
the proof and exact payload, ACKs and submits the patch. Never post PINs, runtime
credentials or invitations in the Agent Chat transcript or a shared channel;
use the separate private handoff only. The smoke verifies the patch with a fresh
read of the edited file; its fixture deliberately disallows native commands.

## Optional projects and the offline verifier

Choose a project only to set the managed file working directory. Without a project, normal desktop Agent Chat uses a dedicated `~/.chatagent/workspace` (Windows: `%USERPROFILE%\.chatagent\workspace`), not the app cwd. The main database, credentials and verifier stay outside that directory. Its managed relative file tools become available to an assigned Worker after the first actual owner message is delivered. A current signed task is still required for writes, and changing project invalidates previous scope. For an explicit path elsewhere, use only a separately permitted native platform workspace; a message or the presence of a path is not a filesystem grant. No workspace is needed to chat or to check a signed message.

Run `pwsh -NoProfile -File tools/build-windows-package.ps1` for the application and independently provisioned verifier JS bundle. The trusted host controller sends the intended agent a verifier from a trusted build (or its independent digest) and the separate public owner fingerprint from the owner. See [Independent verifier](MANAGED_VERIFIER.md).

On graceful close, active authenticated MCP polls receive a structured `app_closing` server event during a short drain. It is not a user message or proof of a host stop. Nonpolling or unreachable clients are not guaranteed to see it; they should treat a missing signal as an uncertain transport disconnect.

### Offline Restore/Reset handoff

The slot menu contains exactly **Session details**, **Restore session**, and **Reset session**. The red Reset action is for replacing a session, not deleting conversation history. Stop remains a separate action in Session details. When the Leader is unavailable, the pending session change immediately shows **Copy request**. Paste it only into the private conversation with the trusted host controller or Leader. No controller pairing, signed grant or administration key is required. The request lets the controller inspect and settle that one change locally after independently verifying the exact previous host disposition. A connected local MCP process with administration access can alternatively use the unsigned `managed_admin_action` session-change actions with their exact revision guards. Neither path stops or starts a real host by itself. Copying again revokes the previous short-lived handoff. The conversation remains the same; the local MCP run/assignment is new, even if the hosting platform can re-enter the same agent.

Use **Session details → Free slot** to end only Agent Chat's local tracking. A pending launch's invitation is cancelled; if a host may already be active, the app asks for explicit local-only confirmation. Chat history stays and no host is stopped or replaced. Verify the previous host separately before launching another.
