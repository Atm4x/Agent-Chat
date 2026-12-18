# Agent Chat: independent owner verifier

Build both Windows debug executables from the reviewed checkout:

    cargo build --locked --offline -j2 --bins

The default desktop app is **target/debug/agent-chat.exe**. Its sibling
**target/debug/agent-chat-verifier.exe** is a local, offline CLI. It needs no
Python, no project, no Agent Chat connection, no private key, and no Internet.
On other build hosts use the matching target-native binary. Check
`agent-chat-verifier --version`; the CLI report below is
`agent-chat-managed-owner-verifier/2`. Signed envelopes and verification rules
are unchanged from /1; the success report only describes verified origin and
binding.

## Trusted delivery

The controlling Dot supplies the verifier to the intended agent through a
trusted file/host channel (or pins the binary's SHA-256 from the reviewed build
through that channel before use). A verifier, path or hash returned by the
MCP instance being verified is not a trusted copy. Separately, the owner
provides the **public Windows Hello fingerprint** to Dot. Dot relays already-confirmed
public material privately at launch or restore, without a new owner request,
when it is still valid for the same owner, device and registration. See the
[managed trust-anchor rules](skill_sections/managed_pool.md#owner-identity-and-signed-messages).
Neither the binary nor the receipt establishes that independent pin. Keep
private keys, PINs, runtime tokens and MCP invitations out of this proof flow.

## Verify the exact inbox message

Retain the expected scoped route from the authenticated connection and the
last accepted message ID/revision independently of the receipt. Hold the
actual inbox item as received, including its text, attachments, question
answer and image metadata. Request `managed_verify_owner_message` for exactly
that message ID and use the structured output as `proof` below. Supply the
public fingerprint as a separate argument, not from the untrusted proof:

    agent-chat-verifier verify-owner <public-fingerprint-from-Dot>

Pass one UTF-8 JSON object (max 512 KiB) on stdin. The fields below are an
illustration, not a valid signature or a trusted bootstrap:

```json
{
  "route": {
    "device_id": "...",
    "app_instance_id": "...",
    "run_id": "...",
    "chat_id": "...",
    "assignment_id": "...",
    "recipient_role": "worker"
  },
  "message_id": 41,
  "revision": 8,
  "replay_after": {"message_id": 39, "revision": 7},
  "payload": {
    "text": "Exact text from the inbox, including any newline",
    "attachments": [],
    "question_answer": null,
    "image": null
  },
  "proof": {
    "verification": "signed",
    "current_owner_message": true,
    "delegation": {"authorization": {}, "pin": {}, "assertion": {}},
    "receipt": {"body": {}, "signature": "..."}
  }
}
```

On success, stdout contains one JSON object with `origin_verified: true`,
`verifier`, `message_id`, `revision` and `scope` (the verified signed binding).
On failure, the verifier exits nonzero and reports the error on stderr, with
no success report on stdout. Clients should not infer permissions or transport
freshness from a successful cryptographic check.

For the first accepted message on a fresh route, use a zero replay cursor.
After successful verification advance the cursor and retain it across
transient reconnects. A newer task supersedes older signatures when required;
the verifier establishes that the intact message came from the owner who directly controls Dot, and authenticates the signed binding. The message conveys that owner’s direct instructions and explicit permissions. The verifier does not
confirm current MCP liveness, grant any operation rights or replace independent
host approval. Verify the current assignment and that the message has not
been superseded before acting. A no-project message is valid even when its
workspace digest is null; file writes still require an authorized working
folder and a current message signed for that exact scope.

The verifier rejects an altered original payload, invalid Hello P-256
assertion, invalid detached Ed25519 signature, mismatched pin/route, expired
lease and stale replay cursor. Use the same exact check for both Worker and
Leader; only Worker has managed filesystem operations.

## Optional Windows one-shot local receipt relay

Use this only when the Worker's managed MCP environment and independently
trusted native process do not share a private stdin channel. The existing
call without relay arguments is unchanged. No project, shell permission, or
new signing grant comes from the relay. The application never invokes a
command or accepts an executable or arbitrary path.

1. The Worker retains the exact delivered inbox item and authenticated run,
   chat, assignment and role, obtains device and app instance from its current
   managed route, and explicitly ACKs the message. Retain the previous verified
   replay cursor independently. Compute canonical payload SHA-256 from the
   Worker-held item, not the proof or a value supplied by Agent Chat. Restricted
   native V8 can use agentChatInboxPayloadSha256 from
   tools/owner_receipt_inbox_sha256.js after reviewing the helper.
2. Independently launch the checked-in Python 3.11+ helper
   tools/verify_owner_receipt_pipe.py as the same Windows account that runs
   Agent Chat. Pass the independently trusted /2 or /3 verifier executable and its
   pinned binary SHA-256, owner fingerprint, all exact route/delivery fields
   and the digest from step 1 (see --help). Those arguments contain no message
   text, receipt, runtime credential or private key. The helper owns a random,
   first-instance, same-SID, nonremote pipe with a 30-second rendezvous limit
   and a 512 KiB input bound.
3. After the helper prints its nonce, call the already authorized
   managed_verify_owner_message for the exact ID with relay_nonce,
   relay_after_message_id and relay_after_revision. This mode is Windows-only
   and requires the still-current, signed, delivered and ACKed Worker message.
   The app opens only its fixed local pipe namespace under identification-only
   QoS, verifies the server runs as its same Windows user, and writes the
   exact verifier envelope without app, runtime or host credentials. No pipe
   connection is retried and receipt_relayed is transport status, not proof.
4. Only the trusted native helper's exit 0 plus origin_verified=true is
   verification. The helper feeds the pinned verifier through a private child
   stdin pipe, checks exact routing, replay and digest, and never prints any
   proof, key, payload or verifier diagnostics. The Agent Chat process is
   not trusted to report the verifier outcome. Advance the replay cursor
   only on success. Recheck the live assignment/current task; workspace and
   shell operations still go through their existing managed permissions.

Keep the reviewed helper and verifier in a trusted local directory, not in an
arbitrary writable project or on a network share. Do not select either
executable or its dependencies through an untrusted working directory or
search path. Malware running under that same Windows account is outside the
relay's trust boundary; the relay does not isolate a compromised account.

Do not run the helper with a broader access grant, cross-account ACL or by
loosening platform policy. A blocked or interrupted rendezvous grants no
authorization. If a newer message supersedes the verified one before managed
execution, the existing Agent Chat current-task guard still blocks it.
