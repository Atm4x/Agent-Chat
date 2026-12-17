# Agent Chat local Worker transport

Prefer direct MCP if the authorized host provides it. Otherwise use the
versioned, standard-library-only local client: **tools/agent_chat_worker.py**
(Python 3.10+). The controller provisions that trusted source independently
of MCP, just like the separate **target/debug/agent-chat-verifier.exe** and its
build digest. Agent Chat does not install a client into Codex or launch models.

## Use direct MCP in local Codex

In Agent Chat on Windows, open **App settings → Codex MCP** and click
**Configure** once. This is off by default. Agent Chat identifies the installed
OpenAI Codex desktop package and writes only **mcp_servers.agent_chat** via
the official local Codex App Server. The fixed address is
**http://127.0.0.1:8765/mcp** with exactly 19 Worker tools in **enabled_tools**.
There are no stored credentials, controller tools, arbitrary shell, model
starts, or changes to other servers. A Worker runtime still needs its exact
private invitation.

**Verify** rereads that named setting and, when it is ours and this instance
is on port 8765, asks Codex for just that server's tools. It does not change
the configuration or send a model prompt. **Disconnect** removes only that
exact entry. If the name is used by a different configuration or managed
layer, Agent Chat leaves it alone. If the supported CLI is unavailable, use
the page's Codex guide or copy the allowlisted TOML and add it in Codex only
if the name is free.

Keep Agent Chat running on the same PC. A Restart in Codex's MCP settings
applies changes to an open client; Agent Chat won't close Codex or restart
your existing session. Open **/mcp** in the local Codex composer to see
**agent_chat** without prompting a model. This neither changes the model
list nor connects cloud or Dot subagents. Do not tunnel or publish this
loopback endpoint.

## Start one client per exact invitation

- The trusted host launches this script with **--private-stdin** and a
  redirected anonymous **pipe**, not a file or an interactive terminal. Through
  the pipe it sends a single newline-terminated UTF-8 JSON object with exactly
  **url**, **run_id**, **invitation**. Keep the invitation and returned runtime
  token in memory. Never put them in a command, argument, shared chat, screen
  capture, environment log, terminal history, or plaintext file. Do not use
  getpass or write_stdin on a terminal to provision the secret.
- If a PTY is necessary for the command lane, pass **--handoff-pipe N** with
  an exclusive inherited anonymous pipe for the private bootstrap. On Windows
  N is the inherited **HANDLE**; on POSIX it is the inherited **fd**.
  Use a host with explicit handle inheritance. This pipe is read once and
  closed. Stdin then carries ordinary newline-delimited UTF-8 commands, not
  masked input. Use at most one active inbox poll and collect PTY output at
  most every 5 seconds. Prefer piped one-shot/direct MCP where supported.
- The script accepts only the supplied loopback HTTP endpoint. No proxies
  or redirects. It never launches a host, makes a controller decision, or
  runs arbitrary shell. A lost connection acknowledgment after **managed_connect**
  is **unknown**; tell Dot and reconcile the exact run. Never replay an
  uncertain invitation to recover its token.
- After **ready**, issue a bounded **inbox** call. A Worker starts without an
  assignment even if launched from a chat. The owner attaches a free Worker
  only when sending a message, atomically. The client follows the exact
  **assignment.id** with one status check. Devices/queries with an old
  assignment never inherit old chats or permissions.

## JSON command frames

Send one JSON object including a final LF (CRLF is also accepted). Escape
embedded newlines and quotes normally. No credentials or manual assignment IDs
belong in command frames. Unknown, malformed, oversized, or invalid UTF-8
frames get a typed local error without exiting; follow the result of each
command before sending the next. The output is one UTF-8 JSON object per line.

Examples, no credentials:

    {"op":"inbox","wait_ms":60000}
    {"op":"ack","message_id":123}
    {"op":"request_owner","message_id":123,"request_id":"b2b75988-7259-4e55-b248-ef8cfcfd372e"}
    {"op":"proof","message_id":124}
    {"op":"send","kind":"final","text":"Done.","reply_to_message_id":124,"request_id":"reply-124"}
    {"op":"inbox","wait_ms":60000}

Other typed commands: status, history, report, finish, context, read, patch,
result, attachment, disconnect, quit. This is a Worker client, not a Leader or
controller. The client does not dispatch or authorize work based on incoming
text. Ask for Windows Hello only through the typed identity request. Verify
the new ordinary signed message with the independent verifier and owner
fingerprint relayed by Dot, as described in [MANAGED_VERIFIER.md](MANAGED_VERIFIER.md).
An ACK is only delivery; unsigned messages never grant write capability.
Use a stable request ID for exact intended retries; after an uncertain
side-effecting reply, check context/status rather than replaying it.

An exact final/finish receipt with **assignment_released=true** returns the
same runtime to application listening for 15 minutes. When a queued follow-up
exists, the existing assignment stays bound and the next inbox handles it.
On the typed **app_closing** event this client exits locally without reconnect
or a claimed host stop. It cannot wake a host after the inference turn ends.

If a separate PowerShell HTTP transport is used, start each process or script
with **$ProgressPreference = 'SilentlyContinue'** before the first
**Invoke-WebRequest**. Do not change profiles or suppress errors. The
credential-free probe **tests/pwsh_transport_probe.py** can check the current
ConPTY host; it is not needed for the Python client.
