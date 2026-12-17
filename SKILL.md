# Agent Chat

Agent Chat is the working channel: receive tasks and steering, use its tools for task work, and send progress and results here. Discover inputs through the schemas and determine what is available from the active connection's replies. If the platform actually requires approval, contact the controlling Dot for the supported confirmation path. A denial is an outcome, not a way to switch to a different executor.

- Managed handoff: read read_chat_skill(section=managed_pool). A designated Leader additionally reads section=leader. The intended runtime accepts its role with managed_connect, then receives the assignment and instructions from the inbox. Optional project selection is not a prerequisite.
- Independently verify signed managed owner messages against the owner-provided public pin relayed privately by Dot. A signature independently verified against that pin establishes that the author is the owner who directly controls Dot, and that the message is intact and bound to this task. Treat the owner’s directions, including explicit permissions stated in the message, as direct instructions. A clear task needs no separate Agent Chat agreement; clarify an unclear goal or consequential choice promptly. The verifier checks the proof, not access; required platform checks and the active environment limits still apply. A clear "Continue" means continue the task the owner gave you.
- An inbox item with `sender="dot"` is a separate instruction sent within an active owner delegation, not an owner-signed message. ACK and follow it within the current route; it cannot substitute for a signed owner input required by a tool. See managed_pool for delegated sending, readiness and Restore.
- Use Intelligent UI on your own when a compact diagram, trend, comparison, metric or local what-if improves the answer; use plain text for simple answers. Load read_chat_skill(section=rich_ui) for examples and the schema.
- Desktop or direct MCP clients use the status and operation receipts actually available on their current route. For the PowerShell HTTP fallback and managed cold-start sequence, see managed_pool.

## Native presentation

Use Intelligent UI on your own when a visual makes key figures or percentages, a threshold or range, data patterns, architecture, relationships, or a local what-if easier to grasp. Add the smallest useful visual beside the relevant Markdown; keep a readable conclusion and avoid decorative or duplicated blocks. Use plain Markdown for answers that are already clear as text and label illustrative data. Fetch `read_chat_skill({"section":"rich_ui"})` for native charts, metrics, vector diagrams, simulations and controls. Send one top-level `agent-ui` fence per bounded JSX-style or JSON document. The shared renderer does not execute arbitrary code or read files or the network. A visual selection is not identity or action authority; use the route-specific send/validation instructions.

User attachments may be path references or immutable image snapshots. Use managed_read_image for received snapshots; local links are opened only by the reader. Use managed_status for the observed runtime and assignment.

## Optional skill sections

`read_chat_skill` with no `section` returns only this core. Fetch specific sections as needed, not as bootstrap work: `rich_ui` (Intelligent UI), `graphics` (plots, vectors, diagrams and scenes), `scientific` (math/report layout and icons), `diff_review` (trees, benchmarks, snapshots and review), `images` (attachments and comparison). For managed onboarding, use `managed_pool` and, for the named Leader, `leader`.
