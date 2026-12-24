# Agent Chat

**A local desktop workspace for working with agents.** Give an agent a task, send a correction while it works, and keep the conversation, tool results and files it returns together.

Agent Chat is a native Rust app built with Rune. Agents connect over MCP. Their host still runs the model and controls its permissions; Agent Chat gives you the conversation and the tools you choose to make available.

[Build and run](#build-and-run) · [Connect an agent](#connect-an-agent) · [Developer notes](#developer-notes)

## What you can do

- **Keep work in separate conversations.** Pick an available Worker from the composer. It handles the task, then becomes available for another chat. The conversation remains on your computer.
- **See what happened as the agent worked.** Message receipts distinguish queued, delivered and read. Tools that run through Agent Chat report progress, output, errors and exit codes. A quiet command and a queued command are different states.
- **Send a correction without losing the thread.** Steering lets the Worker see your newer instruction while waiting on work. Use the separate stop action when you actually want to cancel an operation.
- **Get more than plain text back.** Agents can share Markdown files, code and native interactive reports with tabs, charts and controls.
- **Keep project access intentional.** A project is optional. It sets the working folder for managed file tools. You can decide separately whether a chat may run local commands.

## Build and run

The repository contains source, not a packaged installer. **Windows** is the verified desktop setup. Install Rust with the MSVC toolchain, Git, the Microsoft C++ Build Tools with a Windows SDK, PowerShell 7, Node.js 22+ (with npm), and Python 3.12+. Install the test dependency with `python -m pip install cryptography==43.0.3`. Rust **1.100.0** was used for the verified build.

From the repository root, with access to the pinned Cargo dependencies:

```powershell
pwsh -NoProfile -File tools/build-windows-package.ps1
```

The package command prepares the checksum-verified Rune history support automatically; no manual patch step is needed. The command produces `target/AgentChat-Windows.zip` with Agent Chat, the independent ES256/RS256 verifier bundle, support scripts and SHA-256 manifest. Extract it and run `agent-chat.exe`. The [verifier guide](docs/integration/MANAGED_VERIFIER.md) explains how to provision trust independently. PR and manual [Windows package workflow](.github/workflows/windows-package.yml) runs upload that same ZIP as a build artifact, not a release.

Building offline? Follow [Build guide](docs/development/BUILD.md) for the separate, verified dependency export. The export is not included in this repository. A fresh online build was not independently checked; the verified build used the pinned offline dependencies.

**Want to look around without connecting an agent?** Run `.\agent-chat.exe --pool-demo` from the extracted Windows package. The demo uses an in-memory conversation and starts no models. If the normal TCP port is already in use, set `AGENT_CHAT_PORT=0` in a separate terminal before running the demo.

> Интерфейс доступен на русском и английском: **Настройки приложения → Язык**.

## Connect an agent

1. **Give the host a way to reach Agent Chat.** The default endpoint is `http://127.0.0.1:8765/mcp`. Use an authorized MCP client that can reach that local listener. For local Codex, open **App settings → Codex MCP → Configure**, then **Verify**. If Agent Chat offers a tool update for an existing profile, press **Configure** again and reload MCP in Codex (or restart an open Codex client). This configures that local profile; it does not connect a cloud host, select a model or launch one.
2. **Connect a Worker.** The authorized host calls `managed_connect` with optional model, slot and host-context metadata. Ordinary Worker connection requires no enrollment, invitation or retained credential. Agent sessions can request that the controlling host launch or restore a model; this is not evidence that the host started.
3. **Send a first task.** Open a chat, choose the available Worker in the composer, and send a message. The project picker is optional; the Worker gets its task from the inbox, not from launch metadata. For a first check, ask it to restate a short question or inspect a small file in an authorized folder.

You can use Workers without an orchestrator. An optional **Leader** can listen for typed requests and relay them to Dot when the host supports a private route. It has its own conversation and does not launch models on its own. See [Agent Pool guide](docs/guide/AGENT_POOL_GUIDE.md) for reconnect, Restore, Reset and how to free a slot; see [Worker transport](docs/integration/AGENT_WORKER_TRANSPORT.md) for other supported local MCP setups.

## Access and limits

- **Local administration without signatures.** While Agent Chat is running, any connected local MCP process may call `managed_admin_action` to inspect and manage chats, settings, enrolled identities, slots and guarded host lifecycle reports. There is no administration key, enrollment approval, grant, nonce or runtime-identity requirement. Exact action parameters, UUID idempotency, revisions and resource guards still apply. Administration never executes commands, launches or stops a host, widens project/OS access or replaces platform approvals. See [the local administration contract](docs/integration/LOCAL_ADMINISTRATION.md).

- **Chat without Windows Hello, or authorize signed owner instructions when needed.** In **App settings → Windows Hello**, one successful authorization signs new owner messages for up to 24 hours or until revocation or app exit. Owner Windows Hello signing is the only message-authorship signature. Tell the trusted host controller the public fingerprint privately so the agent can verify owner messages independently. The same confirmed public material can be relayed privately to a new Worker or Leader without asking you to resend it. Old messages are not signed retroactively. Dot-authored and agent-authored messages are unsigned and cannot satisfy a signed owner-task requirement.
- **Commands are opt-in.** In the chat's folder menu under **Access**, enable **Local commands** only when needed. Commands still require a current verified owner-signed instruction and any host-required approval. They run as the local OS user; selecting a folder does not sandbox them. Enable parallel commands only for independent work.
- **Keep it local.** Agent Chat listens on loopback. Do not expose it directly on a network or commit your SQLite history, private handoffs or runtime credentials. Send one-time handoffs only to their intended recipient. A page, receipt or key supplied by the MCP server cannot establish its own verification trust.
- **Local capacity and host limits are separate.** The app tracks up to 33 local sessions, including an optional Leader. The provider sets its own limits. An offline host cannot be woken by an inbox poll, and Agent Chat cannot observe tool calls run outside its bridge.

See [local administration and host handoffs](docs/integration/LOCAL_ADMINISTRATION.md) for the unsigned `managed_admin_action` contract, retained lifecycle guards, owner message signing and the difference between local reports and verified external results.

## Chat artifacts

Use **Attach files**, drop files, or paste files into the composer to register
existing files by reference. Agent-published local files use the same model:
the app records the original's name, size and digest without copying its
payload. A reference can be previewed or exported only while the exact file
is still present and unchanged; missing or changed sources are reported.
Deleting a chat does not delete these files. Clipboard raster or inline agent
bytes without a source file are stored once as app-owned local objects.
The **Artifacts** menu lists both kinds with bounded previews; an attachment
neither exposes another chat's local path nor grants general filesystem access.

## Older conversations

Existing fixed-chat transcripts and their saved content are still available locally, but the retired fixed-chat MCP route can no longer connect or send. Start new agent work in a managed conversation; old threads are not automatically converted or routed to a Worker.

## Developer notes

```powershell
# Baseline against unmodified Rune
cargo test --locked --bin agent-chat
# Supported desktop package and native wheel/selection regression gates
pwsh -NoProfile -File tools/build-windows-package.ps1 -Test
```

For the pinned offline build and test commands, see [Build guide](docs/development/BUILD.md). You need Node.js only for optional JavaScript Code Mode; see [Worker transport](docs/integration/AGENT_WORKER_TRANSPORT.md) for its setup. Tests use synthetic sessions and fixtures; do not run smoke scenarios against your normal database or paste a real handoff into a test. Current managed Rust/MCP tests and Worker transport tests are the regression gates; obsolete fixed-chat runners were removed.

| I want to… | Start here |
| --- | --- |
| Understand the MCP tool contract | [Tool reference](docs/integration/CODEX_TOOLS_SPEC.md), [agent skill](SKILL.md) |
| Write a native report or interactive message | [Intelligent UI guide](skill_sections/rich_ui.md) |
| Verify an owner message outside the app | [Independent verifier](docs/integration/MANAGED_VERIFIER.md) |
| Find the Rust entry points | [Desktop startup](src/main.rs), [MCP router](src/mcp.rs), [SQLite store](src/store.rs), [Rune UI](src/ui.rs) |
| Check dependency provenance | [Third-party notices](THIRD_PARTY.md) |

See the [documentation index](docs/README.md) for the current guides and architecture notes.
