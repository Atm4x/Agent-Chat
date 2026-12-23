# Agent Chat UI turn trace (local diagnostic)

Run `python tools/ui_turn_diagnostic.py` from the existing checkout with its
verified offline vendor tree. Do not run another Cargo build against that
vendor tree concurrently. The script instruments the vendor in place only
while building, restores the exact original checked bytes on exit, and puts
the candidate in `target/ui-turn-diagnostic/debug/agent-chat.exe`. It never
replaces the installed executable.

Set `AGENT_CHAT_TURN_TRACE` to a new file to enable the bounded trace; the
diagnostic does not overwrite existing logs. Rows contain only a monotonic
elapsed time (ns), a fixed category, and begin/end/mark. There are no input
payloads, coordinates, text, key values, URLs, or message identifiers.
Use `python tools/analyze_ui_turn_trace.py FILE --start SEC --end SEC` to
summarize the precise interval. Use a new run for each comparison.

* `wheel` is delivery to the native Rune host, not hardware input time.
  `script_wheel` is a controlled Rune replay, not an OS mouse event.
* `invalidate_request` / `invalidate_coalesced` are redraw policy outcomes;
  `request_os` is the actual call requesting a winit redraw. There can be
  several requests for one paint or a platform expose without a request.
* `os_redraw` / `paint_inline` distinguish system delivery from an inline
  repaint. `paint_host` starts before `redraw`, and includes host work.
* `app_tick`, `wake_*`, and `idle_work` are callback durations; nested
  spans overlap and must not be added as independent costs.
* `wait_poll`, `wait_deadline`, and `wait_event` report the chosen event
  loop policy, not proof that the OS slept until a specific time.

Use the real GUI with `--pool-demo`, `AGENT_CHAT_PORT=0`, and Rune
`--window-script` for the isolated replay. The demo uses an in-memory store
and does not register with Codex. Independently validate the stock live
chat between controlled inputs before assigning a root cause to it. Do not
open a live database with a diagnostic build of unverified provenance.

The diagnostic build also supports `--ui-turn-snapshot` when the stock app
has closed. Set `AGENT_CHAT_UI_SNAPSHOT_SOURCE` to an explicit checkpointed
database, and set a new trace path as above. The source is opened immutable
and read-only, with a Windows sharing guard against a writable connection;
a non-empty WAL is refused. The GUI uses an in-memory backup, won't start
MCP, and doesn't load shared user preferences. This is a replay of history
and visuals, not a test of live worker activity. No snapshot file is created.
Use the same Rune `--window-script` for demo and history comparisons.
