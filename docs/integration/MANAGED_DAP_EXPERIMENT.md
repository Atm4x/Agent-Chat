# Experimental managed DAP (Windows)

This branch adds an optional diagnostic capability to the managed worker route.
It is not a debugger installer, a replacement for ordinary shell commands or
LSP, a new access profile, or an authorization credential. It does not expose
arbitrary attach, debugger expressions or memory writes.

## Host preparation for the experiment

Agent Chat resolves the owner-selected application-process environment
`AGENT_CHAT_EXPERIMENT_DAP_BIN` (an exact canonical local directory containing
`lldb-dap.exe` or `lldb-vscode.exe`), otherwise `%ProgramFiles%\LLVM\bin`.
It never accepts an adapter executable or environment override from an MCP
caller or downloads an adapter. The ordinary host profile and project admission
apply to the target EXE; the adapter itself starts from its trusted installation
directory, under the existing kill-on-close Windows Job.

Verified DIARAL experimental backend:

- LLVM [22.1.8 official Windows release](https://github.com/llvm/llvm-project/releases/tag/llvmorg-22.1.8), revision
  `ca7933e47d3a3451d81e72ac174dcb5aa28b59d1`. The release asset
  `LLVM-22.1.8-win64.exe` is 455545840 bytes, SHA-256
  `16e5709785fef73c854646241c4a92c5cd574318d1b33c63330dd7721903e55c`.
  It was **extracted, not installed**: only `bin/liblldb.dll`,
  `bin/lldb-dap.exe`, `bin/lldb.exe`, `bin/lldb-server.exe`, and
  `bin/lldb-argdumper.exe` in the ignored experiment target.
- That build needs `python311.dll`: [official Python 3.11.9 Windows
  embeddable 64-bit package](https://www.python.org/downloads/release/python-3119/)
  `python-3.11.9-embed-amd64.zip` (published MD5
  `6d9aa08531d48fcc261ba667e2df17c4`). Extracted beside the experiment;
  append its directory to the **process-local** PATH before launching
  the test app. Do not edit the machine PATH.
- Older installed LLVM 17.0.6 `lldb-vscode` requires `python310.dll`
  and was also exercised. It supports the earlier DAP launch ordering,
  but on current Rust MSVC PDB some live locals were absent or invalid
  before the function prologue. LLVM 22.1.8 resolved the specific
  unavailable scalar case. Do not equate any version with comprehensive
  Rust expression/pretty-printer support.

See [LLDB DAP launch documentation](https://lldb.llvm.org/use/lldbdap.html)
and the [Debug Adapter Protocol overview](https://microsoft.github.io/debug-adapter-protocol/overview).
The implementation handles both launch response-before-initialized and
launch response-after-configurationDone.

Example environment for the explicitly isolated tests:

```powershell
$env:AGENT_CHAT_EXPERIMENT_DAP_BIN = (Resolve-Path target/dap-experiment/llvm22/bin).Path
$env:PATH += ";" + (Resolve-Path target/dap-experiment/python311).Path
```

## Model contract

`managed_dap(owner_message_id, project?, action, wait_ms?, timeout_ms?, request_id?)`,
also `tools.dap(...)` in Code Mode or the worker `dap` command.
Read the actual MCP schema. The owner-selected **Full** host profile and the
current verified signed task are checked on each call, both before admission and
while operating. Project defaults to the current selected project; if absent,
pass an explicit authorized project directory. Keep it identical for calls
belonging to the same diagnostic instance.

Launch a project-local regular built EXE. The conventional
`target/debug/*.exe` path is accepted only as a checked executable under the
authorized root, never as a generic protected file read. Matching PDB and source
breakpoints are required for useful symbolic debugging.

```json
{"owner_message_id":123,"action":{"kind":"launch","program":"target/debug/myapp.exe","args":[],"breakpoints":[{"path":"src/main.rs","line":42}]}}
```

DAP lines are **1-based** (not LSP coordinates). The result carries
`dap.debug_session`, `state`, `stop_id`, exact verified breakpoint result,
bounded output events and an automatically fetched stack/locals snapshot when
stopped. Out-of-project stack source paths are null. A running result is not a
failure: use wait, or pursue independent authorized work. The exact stopped
generation fences variable references and resume actions. Use a returned
reference, never a guess from an earlier stop. Only Locals/Arguments are exposed
for the selected frame; raw nested values depend on the adapter and debug
information. No fabricated causal labels or semantic pretty-printing.

Actions:

- `{kind:"inspect",session,frame:0}` (0..15 stack index)
- `{kind:"variables",session,stop_id,reference,start:0}` (bounded page,
  `next_start` where backend may have more)
- `{kind:"set_breakpoints",session,path,lines}`
- `{kind:"continue",session,stop_id}`
- `{kind:"step_over",session,stop_id}`
- `{kind:"wait",session}`
- `{kind:"terminate",session}`

Do not repeat uncertain launches or resumes; use the recorded operation ID
or request ID as for other managed tools. A debug session is an opaque handle,
not an access credential. Exact assignment/session, project, owner task and
access epoch remain checked. New steering, final settlement of the exact owner task (even when the
assigned slot stays connected), revoked assignment/profile or app closure
terminate the owned process tree. The existing global command timeout
is captured at launch (0 means unlimited). The idle transport is not an
unbounded buffer: background adapter output is continuously drained, output
chunks explicitly omitted on overflow, and control event overflow fails closed.
Debuggee stdout may be labeled console by newer LLDB adapters; the received
category is preserved. Prior target effects are not rolled back.

Experimental limits: four simultaneous diagnostic contexts, one per exact
assignment, bounded requests, stack frames, locals, variable refs and output.
No arbitrary attach, expression evaluation, write memory, register scope,
external terminal, debugger commands from the model, or UI integration.

## Test entry point

The ignored `dap_http_actual_rust_pdb_and_four_cli_comparisons` test exercises
real loopback HTTP MCP, real Rust MSVC PDB, equivalent CLI backend, nested Code
Mode, independent signed foreign assignment denial, steering and termination.
It also runs the high-volume output case and checks Rust nested variables.
The ordinary suite includes pure protocol/bounded-spool regression tests.

```powershell
cargo test --locked --offline --target-dir target/rune-update-verified/package-validation/native-history-8660c028f3b93c1e --bin agent-chat --features rune-native-history dap_http_actual_rust_pdb_and_four_cli_comparisons -- --ignored --nocapture
```

`dap_live_sol_acceptance` is an explicit, ignored, interactive integration
fixture with an in-memory synthetic owner, exact separately verified test pin
and a non-production loopback port. Its target directory contains standalone
synthetic source/test programs, not a copy of the user's project. It is not a
production authorization route or a deployment command.

A single non-interactive, batched LLDB CLI command can be faster than the
multiple HTTP calls needed by DAP. The purpose of DAP is structured live
interaction and reusable observations, not a guaranteed speedup over a known
one-shot command. Report actual case time, probes, reruns and verified regression
separately from transport latency.
