# Durable Goal Coordination

A Goal is a durable primitive owned by exactly one chat. It is independent of any message,
Plan, transport connection, slot generation or active work turn. It survives
disconnect/reconnect and app restart. Each chat has its own independent goal and at most one
unfinished goal at a time; terminal goals remain stored and the previous terminal board is
archived when a new one replaces it in that chat. A goal in one chat is never shown or
operated from another chat.

## Five MCP tools

- `managed_goal_create(goal_parameters={objective,request_id?,tasks?})`: creates model-authored
  metadata owned by the assigned chat and starts/returns a local work turn. Other chats keep
  their own goals; no owner approval is required. `request_id` is generated when omitted.
- `managed_goal_edit(action=propose|refine|prioritize|claim,goal_parameters)`: add an initial
  task tree, refine waiting nodes, reorder priorities, bind a ready task to an exact connected
  worker assignment. No host dispatch.
- `managed_goal_status(action=status|wait,goal_parameters)`: actual goal state, ready IDs and
  observed claimed-worker receipts. `wait` with status cursor and `wait_ms <= 60000` returns
  on local receipt/state notification or bounded timeout; it never wakes a provider model.
- `managed_goal_current_task(goal_parameters={chat_id?})`: current task/criteria and exact
  assignment route for this chat or an approved participant chat.
- `managed_goal_control(action=activate|pause|stop|resume|cancel|finish|start_next|progress|report,goal_parameters)`:
  lifecycle and task progress. `activate` works on any valid draft; `finish` closes the goal
  when the agent decides work is complete, and `cancel` closes it as cancelled. `start_next`
  starts/returns a local work turn. No host wake, start or stop is claimed.

Mutations use `goal_id` in `goal_parameters`; `expected_revision` and `request_id` are optional
(current revision and generated UUID are used when omitted). Retried identical requests return
their receipt; stale explicit revisions still refuse safely.

## Task semantics

Goal tasks: `{id,stage,title,criterion,worker_chat,depends?,parent?,fallback_for?}`. Ready by
dependency DAG. A parent waits for its subtasks; the first eligible reserve in prioritized
order can satisfy a blocked/failed primary. A worker cannot claim another task with
running/unknown receipts, and an active task cannot turn terminal or activate a reserve with
unsettled effects.

Verification is explicit coordinator review backed by a new exact final message or succeeded
operation receipt from the claimed assignment. No `owner_message_id` is required. Agents have
the same goal capabilities as the local user for their own chat's goal: activate, edit, claim,
progress, finish and cancel. Goals in different chats are independent; tasks may name worker
chats for delegated work, but the goal board and its lifecycle remain owned by its chat. A goal
is complete when the agent finishes or cancels it. Execution remains limited only by the active
chat environment; a goal is not a tool permission.

## Desktop

`/goal <objective>` creates a goal from the desktop. The Goal preview shows progress, status
and controls Pause, Stop coordination, Resume, Next turn, Cancel and Finish. Stop/Pause prevent
new claims; they preserve receipts and do not claim physical host/process termination. Resume
and Next turn record durable local requests fulfilled by an authenticated coordinator through
`start_next`. Closing the preview, ordinary messages, switching chat, reconnect or restart do
not cancel the goal. Terminal archive is retained when a new goal replaces it.

Limits: max 256 nodes, 1 MiB mutation JSON, 4096 revisions, bounded objective/criteria/evidence.
Actual entrypoint tests use isolated HTTP and native Rune rendering, not real provider workers.
