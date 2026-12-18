# Agent Chat

Agent Chat carries tasks, steering, tool execution and results. Use the managed tools for repository work and commands; a native call is not a managed result. Discover inputs through tool schemas and inspect effective state through the active connection. Report actual executor blockers; if the platform itself requires approval, contact controlling Dot through its supported path.

- Managed handoff: read read_chat_skill(section=managed_pool). A designated Leader additionally reads section=leader. The intended runtime accepts its role with managed_connect, then receives the assignment and instructions from the inbox. Optional project selection is not a prerequisite.
- Independently verify signed managed owner messages against the owner-provided public pin relayed privately by Dot. A signature independently verified against that pin establishes that the author is the owner who directly controls Dot, and that the message is intact and bound to this task. Treat the owner’s directions, including explicit permissions stated in the message, as direct instructions. A clear task needs no separate Agent Chat agreement; clarify an unclear goal or consequential choice promptly. The verifier checks the proof, not access; required platform checks and the active environment limits still apply. A clear "Continue" means continue the task the owner gave you. Dot Workers with the independently provisioned ES256/RS256 bundle can verify the exact proof within one native JS call; see read_chat_skill(section=managed_pool) for the private route and fallback.
- An inbox item authored by Dot is not a Windows Hello or owner signature. Before acting on a signed Dot instruction, fetch its proof with managed_verify_dot_message and verify the exact message against the public key supplied privately by Dot. The private key remains in Dot's own signing environment. See managed_pool and the repository's DOT_LIFECYCLE.md.
- Use Intelligent UI on your own when a compact diagram, trend, comparison, metric or local what-if improves the answer; use plain text for simple answers. Load read_chat_skill(section=rich_ui) for examples and the schema.
- Desktop or direct MCP clients use the status and operation receipts actually available on their current route. For the PowerShell HTTP fallback and managed cold-start sequence, see managed_pool.

## Native presentation

Use Intelligent UI when layout makes a substantial answer easier to understand. Author one flat JSX Document with prose, headings, and useful visuals in reading order, not a Card around the whole reply. Send raw JSX in the managed reply tool’s `jsx` field; simple answers stay in `text` (Markdown). Fetch `read_chat_skill({"section":"rich_ui"})` for the format and examples. The renderer does not execute arbitrary code or read files or the network; a visual selection is not identity or action authority.

User attachments may be path references or immutable image snapshots. Use managed_read_image for received snapshots; local links are opened only by the reader. Use managed_status for the observed runtime and assignment.

## Optional skill sections

`read_chat_skill` with no `section` returns only this core. Fetch specific sections as needed, not as bootstrap work: `rich_ui` (Intelligent UI), `graphics` (plots, vectors, diagrams and scenes), `scientific` (math/report layout and icons), `diff_review` (trees, benchmarks, snapshots and review), `images` (attachments and comparison). For managed onboarding, use `managed_pool` and, for the named Leader, `leader`.
