# Typed Agent Chat action receipt (v0.8.0 source overlay)
This is local Agent Chat evidence, not Dot registration or platform authorization.
Supported actions are the agent's own connection/listening status and graceful close of this very Agent Chat instance. No shell, files, or external operations.

1. User sends the request in the actual Agent Chat conversation. The caller retains
   exact UTF-8 bytes and the MCP-assigned user message ID. The caller proposes only
   the explicitly supported action.
2. Generate a fresh 32-byte random base64url challenge and call
   request_owner_action_confirmation with the existing agent/session credentials,
   audience, verifier_challenge, message_id, and
   {"kind":"agent_chat.read_connection_status","scope":"this_agent_session"}
   or {"kind":"agent_chat.close_gracefully","app_instance_id":"<current instance>"}.
3. The native card shows the original message and scoped action consequences. It offers
   Allow once with Windows Hello or Cancel. Hello uses the existing background worker.
4. Poll get_owner_identity_status or wait_owner_identity during the same session.
   Only proof_ready carries evidence. No proof after denial, expiry, or disconnect.
5. The standalone verifier in tests/action_receipt.py consumes the proof once under
   a lock, checking a separately pinned public fingerprint, the retained expected
   request and verifier-created nonce, exact action/message, app/device/session,
   deadline, and the WebAuthn signature/origin/RP/UP/UV. Use ONE in-memory Receipt per
   fresh nonce. Discard rather than restore pending challenges on restart. The caller
   must cancel/discard if the local broker reports cancellation/disconnect, and check
   the session before use. Offline evidence does not establish current broker state.
6. If the caller is independently authorized for the exact action, use the existing
   authenticated agent_status for read-only status. For close, submit the verified
   receipt with its original request_id to execute_signed_agent_chat_close while the
   same session is active. The app checks and reserves it once, then the existing
   GUI close gate independently rechecks the receipt, rejects unsaved drafts, saves
   its history and dispatches a normal quit. The signed card alone never closes
   the app. A reserved/dispatched result is not proof of process exit; do not retry
   an uncertain operation. This path does not replace controller authorization.

Run: cargo test --locked --offline (after restoring exact vendors per README);
and python tests/test_action_receipt.py (requires cryptography).

## Proof-only proposals for external tools

Use `request_owner_proposal_confirmation` with `message_id`, a verifier-generated
`verifier_challenge` (32 random bytes, base64url without padding), an explicit
`audience`, and the usual Agent Chat session credentials. Example descriptor:

    {"tool":"library.list","target":"Project reports","effect":"Read file names only","args":{"include_archived":false,"limit":5}}

The inline trusted card shows the exact tool, target, human intent, arguments and
verifier audience next to the original user message. The mixed-type argument map
has at most six distinct keys, sorted by ASCII key, and accepts bounded single-line
strings, booleans and exact safe integers. Unsupported structures, control/bidi
formatting and oversized values are rejected. The request signs the full canonical
proposal, its sorted argument hash, and the original message ID/hash under the same
audience, fresh nonce, device/app/session and expiration as typed receipts.

Poll `get_owner_identity_status` (or wait using `wait_owner_identity`). Only
`proof_ready` can carry the signed assertion. Instantiate `Receipt` with the
*independently retained* proposal, exact message bytes, audience, session, nonce and
trusted public fingerprint; then consume the returned evidence once. Do not copy
expected fields or the trusted fingerprint out of the evidence. Cancel on expiry,
denial or session rotation; a stored proof is not evidence that the broker is still
active. The flow does not dispatch proposals: even a valid proposal with the same
tool spelling as a local action is rejected by the local close executor. A tool host
must independently validate its actual destination, action/effects, access and
permission rules. This contract does not replace built-in approvals, change computer
permissions, or bypass a takeover/stop.
