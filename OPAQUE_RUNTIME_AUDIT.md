# External Agent Control Plane — integration audit (v0.28.0)

Basis: supplied `AGENT_CHAT_OPAQUE_RUNTIME_SPEC.md`, compared against v0.27 source. The specification is a proposal, not the current runtime contract.

| Proposal | Decision | Existing authority / implemented change |
|---|---|---|
| Tool dispatcher, inbox, admission, worker fencing | Retain | `mcp.rs`, `store/steering_store.rs`, `store/proxy_store.rs`, `local_tool.rs`; no second dispatcher. New operations still require the prior gate and local review. Exact retry now looks up the original operation before applying admission to a new one. |
| Lifecycle and observed meter | Adapt now | `observation_store.rs` tracks authenticated RPCs and durable last contact. UI separates registered session, actual observed RPCs/local operations, inbox/approval status and agent self-report. No inference-state estimate. |
| Independent approvals | Retain | Existing persisted local operation reviews and owner authorization; no generic duplicate approval authority. Structured architectural A/B decisions deferred; text and ACK never grant execution. |
| Event journal | Extend existing | `steering_audit` adds queue, approval and output persistence/quota events. Existing operation records remain authoritative. No new replay bus or generic hooks; not full event sourcing. |
| Persistent jobs | Retain and improve | Existing request/result/wait by operation ID already outlives RPC. Do not add a competing job state machine. Interactive stdin, parallel process manager, cancellation and OS process reconciliation need separate design. |
| Artifact spilling | Adapt now | `proxy_output` stores exact bounded settled stdout/stderr under original operation identity. Preserve preview, exit code and explicit completeness; cursor reads, raw copy, direct diff snapshot import. No general filesystem or artifact handle API. |
| Managed checkpoint/undo | Defer | Current patch staging is not durable pre/postimage history. Need bounded snapshots, conflict checks, explicit authorization and revision updates; never promise shell rollback. |
| Goals, external notes | Defer | Existing conversation, project binding and message UI suffice for now. No evidence that mandatory goal store improves the active workflow. |
| Code Mode, lazy discovery | Defer | Current MCP catalog small enough; arbitrary JS runtime adds an isolation boundary and nested authorization burden. No host-native dynamic schema claim. |
| Native stop, steer, channels, turn/context/token metrics, hidden rewind | Do not implement | Opaque inference and unsupported host capabilities. No fabricated state, no polling of an unknown model runtime. Native host adapter only with verified API. |

## v0.28 contract and limits

- Raw output retention: 2 MiB per stream, 64 MiB total raw data per conversation. Stored when a command settles; cap is not a guarantee of full capture. All pipe bytes that were read are counted, capture limitations explicitly recorded. Preview limits unchanged. Existing records cannot reconstruct missing bytes. GUI offers captured output copy (base64 for binary). No raw live cursor, search over raw logs or quota reclamation beyond conversation deletion. Raw data and operation summary committed together; if quota/storage fails, preserve outcome with explicit unavailability. Unknown effects remain unknown; no automatic retry.
- `read_local_tool_output` has byte offset and up to 32768 bytes per page, UTF-8 or base64. Authorization is current chat/session; immutable prior operation results readable by resumed chat. Diff provenance continues to require originating session and successful complete UTF-8 terminal output. Raw import does not send the full patch through the model.
- Original operation request id is idempotent for matching operation parameters; changed arguments conflict. Resume may inspect outcome but cannot re-execute old operation. Terminal request construction still depends on current backend configuration; use recorded result lookup if backend changes. No exactly-once effect guarantee across process crash.
- Active RPC count is observed on the server, not active inference. Last contact is last authenticated receipt, reported activity is voluntary and subject to existing TTL. Active local count covers reserved/running records, not an OS PID census. GUI projection uses current existing refresh mechanism, not a new event bus. Existing local access policy and steering remain unchanged. No promise about tools outside proxy.
