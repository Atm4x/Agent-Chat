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
| 6 | Allow app-issued Worker identities without a legacy Dot grant; preserve historical grant bindings, exact run links, and Restore requests. |
| 7 | Record optional self-reported host session references and latest slot-to-identity links. For old connections, recover only the known local slot binding; do not infer a host reference. |
| 8 | Remove signed Dot administration. Normalize `dot_delegated` inbox kinds and message origins to neutral `dot`, drop legacy grant, approval, request, nonce and signed-sender schema, and rebuild identity/run/restore/host-reference/slot-last-identity tables without `grant_id` while preserving their rows. |
| 9 | Owner-selected per-chat shell timeout, with separate terminal timeout observation. |
| 10 | Retire the durable identity credential column. Preserve local identity metadata, run/slot/host references, Restore records and message provenance. Only the separate designated Leader recovery approval is held in the current app instance, bound to the exact validated MCP session; reopening does not restore an outstanding approval. |
| 11 | Retain exact Code Mode input in a separate owner-only tool receipt table. Old operations lack source and remain readable without fabricated code. |
| 12 | Preserve explicit per-chat timeout rows, extend choices to longer finite intervals or no local timer, and store owner-selected default command profile/timeout for newly created conversations. Existing chat profiles and explicit timeouts are unchanged; implicit timeout defaults to 30 minutes. |
| 13 | Start local aggregate MCP call statistics (including Code Mode nested invocations). No call payloads, client IDs or private results; prior call history is not reconstructed. |
| 14 | Streaming artifact chunks. |
| 15 | Reference and owned artifacts; existing path sources are referenced and byte-only payloads stored once. |
| 16 | Persistent project catalog. |
| 17 | Make the existing application command timeout authoritative for every chat; drop obsolete per-chat timeout overrides. Preserve existing per-chat access profiles and the global configured value. |

The final projection exposes only current occupied slots, including an
offline Worker in reconciliation. Earlier backfill steps also created
addresses for vacant historical slots; version 5 prunes those unused
addresses. Detached addresses with unfinished assignments or undelivered
mail are retained for exact adoption, not shown as new composer choices.
No historical execution or message is deleted. Owner message signatures remain
on their original records. Legacy Dot grant tables, nonces, signed-sender state
and administration proofs are removed by version 8, while historical
`dot_delegated` rows remain readable as neutral `dot` records with no signature
or delegated permission. These migrations do not grant credentials, accept a host
report, reserve a slot, rewrite message text, or transfer signatures to a new
route. Historical identity records and exact previous-host settlement evidence remain stored. New Worker connects create fresh identities and do not inherit old queues or signed owner messages. The separate
designated Leader route retains owner approval. Historical messages retain their original
provenance. Uncertain
queues stay in history instead of being assigned to a different runtime. A
pre-existing signature tied to a previous application process remains subject
to verification availability and never becomes a new signed owner message.

Future schema/data upgrades append a new step and test an isolated older
format, failed-step rollback and reopen. Do not edit a step already shipped.
