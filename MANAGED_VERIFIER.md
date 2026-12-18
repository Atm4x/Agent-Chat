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

## Trusted local Worker transport

A host that already owns the private bootstrap pipe may start
`tools/agent_chat_worker.py --private-stdin --owner-verifier HOST_PATH SHA256 OWNER_PUBLIC_PIN`
(or use its existing `--handoff-pipe` path). Provision the copy in a host-owned
location that untrusted tools cannot replace; the host checks its digest
before launching the Worker. Neither the digest nor the pin comes from MCP.
After an inbox delivery send `{"op":"verify_owner","message_id":123}` using that
message ID. The Worker retains the exact delivered payload, checks the current
assignment, retrieves the proof, and verifies via anonymous stdin. The result
does not acknowledge or execute the instruction. Replay state is in-memory
for that Worker; preserve your accepted cursor across a host restart if
required. Do not treat this pipe as a tool available to arbitrary Codex sessions.

Windows Hello enrollment offers ES256 first and RS256 as a separately verified
alternative. Existing ES256 keys and pins do not change. RS256 synthetic tests
do not establish Windows 10 hardware compatibility. See [Microsoft WebAuthn
version support](https://learn.microsoft.com/en-us/windows/security/identity-protection/hello-for-business/webauthn-apis).

## Verify the exact inbox message

Retain the expected scoped route from the authenticated connection and the
last accepted message ID/revision independently of the receipt. Hold the
actual inbox item as received, including its text, attachments, question
answer and image metadata. Request `managed_verify_owner_message` for exactly
that message ID and use the structured output as `proof` below. Supply the
public fingerprint as a separate argument, not from the untrusted proof:

    agent-chat-verifier verify-owner <public-fingerprint-from-Dot>

Use a host-provisioned anonymous pipe: the trusted worker host builds the
envelope in memory from the exact inbox item and the returned proof, then
writes it to the verifier's stdin and closes the writer. Only the subcommand
and independently obtained *public* fingerprint belong in argv. Do not paste
the envelope into an interactive terminal or a model-authored shell command,
put it in environment variables, or stage it in a plaintext file. The
verifier does not need the invitation, runtime token, or any secret key.
An independent host-provided verifier is preferable to a verifier supplied by
the server under test. Pinning a separately reviewed binary is equivalent
only if the Worker also trusts the host that checks and runs those exact
bytes; process stdin protects against command-line logging, not against a
host/model that can already read the task. Avoid logging input or complete
tool replies, and do not claim that platform tracing is disabled.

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
