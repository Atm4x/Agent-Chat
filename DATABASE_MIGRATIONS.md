# Database migrations

`src/store/schema_migrations.rs` contains ordered, append-only steps. The
`schema_migrations(version, name, applied_at)` ledger records completed steps.
The runner accepts only a known prefix and refuses unknown or inconsistent
versions. Steps and ledger records share the startup pool transaction: a
failed step rolls back its data and the earlier unapplied steps in that
transaction. Existing base schema initialization precedes the runner.

| Version | Change |
| --- | --- |
| 1 | Add pending historical Worker addresses. |
| 2 | Backfill offline Worker addresses from exact historical runs. |
| 3 | Add the ledger for retained exact pending assignments. |
| 4 | Retain eligible open legacy queues without changing their original routing. |
| 5 | Remove detached historical recipient rows with no pending route; remove composer selections that no longer belong to a current slot. |
| 6 | Allow app-issued Worker identities with no Dot grant; preserve old grant bindings, exact run links, and Restore requests. |
| 7 | Record optional self-reported host session references and latest slot-to-identity links. For old connections, recover only the known local slot binding; do not infer a host reference. |

The final projection exposes only current occupied slots, including an
offline Worker in reconciliation. Earlier backfill steps also created
addresses for vacant historical slots; version 5 prunes those unused
addresses. Detached addresses with unfinished assignments or undelivered
mail are retained for exact adoption, not shown as new composer choices.
No historical execution, message, receipt, or signature is deleted. This does not
grant credentials, accept a host report, reserve a slot, rewrite messages,
or transfer signatures to a new route. This lets a user queue a message
immediately. Connecting to that queue requires signed admin adoption after
independent confirmation of the exact old host disposition, then the
intended agent must authenticate normally. An eligible pre-upgrade open queue retains its original run, assignment, and
message provenance and cannot be delivered until exact adoption. Uncertain
queues stay in history instead of being assigned to a different runtime. A
pre-existing signature tied to a previous application process remains subject
to verification availability and never becomes new execution authority.

Future schema/data upgrades append a new step and test an isolated older
format, failed-step rollback and reopen. Do not edit a step already shipped.
