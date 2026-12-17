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
**http://127.0.0.1:8765/mcp** with exactly 38 Worker tools in **enabled_tools**.
Configure stores no credentials and starts no model. It does not expose controller tools. A Worker still needs its exact private invitation. Configuring the server does not grant native shell or external MCP access; those also require the explicit Local commands profile for the receiving chat and (for shell/mutations) a current signed owner task.

**Verify** rereads that named setting and, when it is ours and this instance
is on port 8765, asks Codex for just that server's tools and verifies the
new accept_role schema, not just the unchanged tool count. It does not change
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

The owner queues a slot and uses the private launch handoff. Agent Chat's
Windows secret clipboard copy opts out of clipboard history and sync and
clears after two minutes if unchanged. Paste it only to your private Dot.
Dot only starts
the exact named host; the intended runtime itself sends
**managed_connect(run_id, invitation, accept_role="worker")**. The server
atomically verifies and consumes the invitation and returns that role and
reserved slot, with no chat context. No controller ACK is required. Old
clients can still omit accept_role after explicit legacy acceptance. Do not
retry the same invite after uncertain connect; do not try a different role.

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
  or redirects. It forwards coding requests to Agent Chat for execution. A lost connection acknowledgment after **managed_connect**
  is **unknown**; tell Dot and reconcile the exact run. Never replay an
  uncertain invitation to recover its token.
- After **ready**, issue a bounded **inbox** call. A Worker starts without an
  assignment even if launched from a chat. The owner attaches a free Worker
  only when sending a message, atomically. The client follows the exact
  **assignment.id** with one status check. Devices/queries with an old
  assignment never inherit old chats or permissions.

## Working folder and Host access

After the first real inbox message, use get_project_context once. Typed tools see
only the selected project or the dedicated .chatagent/workspace, never the
app's current folder or a user's entire account. Missing from this folder is not
missing from the PC. Use a separately approved native workspace only if the task
permits that route; otherwise ask once for the exact repo path or its binding.

For managed_shell=false, check managed_shell_profile. The owner can turn on
Local commands in this chat's folder menu > Access. The profile persists
across tasks, Worker reassignments and app restarts in this chat only. It
does not transfer to a changed working folder or override project writes
being forbidden. It does not require the project picker or a fresh Hello.
Shell still needs the latest signed instruction and actual platform approval.
There is no read-only shell: use typed file tools by default. Revocation
fences future effects and inputs but does not roll back a running process.

## Coding and steering

For compound tasks use **exec** with an async JavaScript body and **wait** with the returned cell_id. Node.js 22.15 was tested. Use **list_mcp_servers**, **list_mcp_tools**, **tool_search**, **list_mcp_resources**, **list_mcp_resource_templates**, **read_mcp_resource** and **call_mcp_tool** for configured Codex MCP servers. See CODEX_TOOLS_SPEC.md for the full contracts.

File commands use the authorized workspace and take workspace-relative paths.
`apply_patch` requires the current verified `owner_message_id`; it uses the
same signed and bounded route as `patch`. An invitation is not a shell grant.
Optional `exec_command` needs the explicit **Local commands** chat profile
and the exact current independently verified signed owner_message_id. External
MCP keeps its existing scope and authorization checks. The starting folder
is not an OS sandbox; selecting ConPTY does not change permissions. Start with
`"output_cursor":{"stdout":0,"stderr":0}`. Poll the returned session_id using
`write_stdin`, empty `chars`, and the last processed `next_output_cursor`. In compact mode, each sample's text/bytes
appear only in `output_delta.stdout.data` and `output_delta.stderr.data`. Without
a cursor the shell returns a cumulative `output` preview. `output_format="legacy"`
is available for clients needing the old aliases. Default `max_output_tokens=10000`
uses a byte estimate capped at 32 KiB of raw output per sample, not a tokenizer.
Cursor windows are independent lossless UTF-8/base64 streams. Poll retries
use the last committed cursor; there is no server-side consumption.
`has_more_output` can remain true after settlement. For a stream exceeding the
2 MiB archive prefix plus its rolling 256 KiB suffix, `start_offset` and
`dropped_bytes` identify skipped bytes. `capture_limited` and `limitation`
describe gaps or retention failures. Poll time,
queue delay, actual process age and age of last output are separate fields.
Use `yield_time_ms:0` for a snapshot, not a spin loop. Omit the cursor only
to interoperate with older clients using cumulative previews. Do not retry
nonempty input. Shell operations default to separate pipes; set pipe_input
for stdin without changing that. Explicit tty:true starts a Windows ConPTY
only when supported and separately authorized; output becomes a combined VT
stream. Windows managed commands use private Job containment for default pipes
and ConPTY. Use resize or cancel only on the exact tracked operation. Separately,
get_plan and update_plan are conversation metadata, not automation.
Cargo JSON mode can return structured diagnostics while retaining raw streams.

The owner may opt into **Parallel local commands** in the already-enabled
chat's Access panel. `managed_shell_schedule` shows `host` or `host_parallel`.
This does not add permissions or isolate workspaces. Only schedule unrelated
commands there; shell text cannot prove absence of file or other conflicts.

Check **steering** after every response. A wait can return early without
canceling admitted work. Where possible, keep a separate authenticated inbox
poll while awaiting a long operation (one inbox poll per Worker); ACK only
after actual delivery and processing. If the owner changes course, replan and
never replay stale operations. The timeline only shows Agent Chat's own
receipts and output, not host-native Dot or Codex activity.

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
