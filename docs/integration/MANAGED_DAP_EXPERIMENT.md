# Managed DAP experiment

Experimental Windows LLVM DAP through `managed_dap`. It runs an owned diagnostic process in
the active chat's Full host environment and can execute the target program. It is not a
sandbox; platform/executor limits still apply.

## Tool contract

`managed_dap(action, project?, timeout_ms?, wait_ms?, yield_time_ms?, request_id?)`

- `action` is the only required functional argument.
- No `owner_message_id` or signature argument exists.
- `project` is an explicit authorized local directory or the selected chat project.
- Defaults: `timeout_ms=30000`, `wait_ms=5000`.
- Requires the active chat's Full profile and a resolvable project.
- Subject to the active chat's timeout, workspace and write policy.

Example launch:

```json
{"action":{"kind":"launch","program":"target/debug/myapp.exe","args":[],"breakpoints":[{"path":"src/main.rs","line":42}]}}
```

Supported actions: `launch`, `inspect`, `variables`, `set_breakpoints`, `continue`,
`step_over`, `wait`, `terminate`. DAP breakpoint lines are 1-based. The returned
`debug_session` identifies the diagnostic instance, not authority. Use exact `stop_id` and
variable references from the current snapshot; never guess from a prior stop. A running
result is not failure: observe the operation with `managed_get_operation` and do not repeat
launch/resume. Terminate the owned instance when done.

No arbitrary attach, expression evaluation, arbitrary debugger commands, global/register
access or external terminal. Only the existing LLVM adapter on the local host is supported;
no auto-install. Missing symbols, unsupported Rust renderings or missing source paths are
not proofs of a cause.
