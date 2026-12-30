# Independent Agent Chat owner verifier

> **Harness note:** signature verification exists only so an agent can check that a chat
> message was authored by the owner. It is not a tool permission, no tool requires
> `owner_message_id`, and verification never gates workspace, commands, patches, plans, Goals
> or reconnect. The rest of this document describes the optional verification contour.

Agent Chat transports the proof; it does not establish trust in its own key.
Use the separate public verifier JS bundle and the owner's current public
Windows Hello fingerprint, both provisioned independently of the MCP instance
being checked. A verifier, digest, or fingerprint returned by that instance
is not an independent trust anchor.

## One verifier, two execution paths

The unified verifier accepts **ES256** and **RS256**. It selects the algorithm
from the independently pinned public key encoding, not from an untrusted
algorithm hint and never by retrying another algorithm after a failed
signature. It verifies the Hello delegation and detached message signature,
including exact payload, role, message ID, revision, validity and replay floor. It verifies message authorship and integrity only; it does not grant or limit tool, OS or platform permissions.

Build the Windows package with `pwsh -NoProfile -File tools/build-windows-package.ps1`.
The ZIP contains `agent-chat.exe`, `verifier/owner-verifier.js`,
`verifier/live-probe.js`, the optional Worker pipe client and its Node adapter,
licenses and `SHA256SUMS`. There is no separate verifier executable. Prefer a
reviewed build or CI artifact acquired through a trusted channel independent
of Agent Chat. Confirm the bundle, helper and any host adapter against its
manifest, and separately relay the expected digest(s) and public owner pin to the
intended Worker. A digest delivered together with a bundle by an untrusted
party does not establish provenance. The pinned npm lockfile and esbuild script
make the public JS bundle reproducible; the Windows EXE and ZIP need not be
byte-identical across machines.

### Native Dot Worker

1. Launch the model only as the intended Dot subagent, not through Codex CLI.
   Use the existing Agent Chat native MCP bridge. Retain the expected device,
   app instance, run, chat, assignment and explicit accepted role
   (`worker` or `leader`) independently of the proof. Keep the last accepted
   message ID/revision independently as the replay floor. Do not recover any
   expected values from the proof. For v2 use the authenticated delivery
   `owner_reservation_scope` projection (reservation ID, slot, profile/project
   digests and owner/write epochs); compare against any retained expected
   reservation values. The proof alone cannot determine its expected scope.
2. With the reviewed helper and in-memory MCP authentication, call
   `verifyLiveOwner(prepare, auth, expectedRoute, replayAfter, deliveredPage)`. Pass an async
   function `prepare` that loads the independently digest-checked bundle and
   resolves the independently supplied owner pin and returns `{Verifier,pin}`.
   Do not evaluate that function in advance. The helper checks the inbox
   binding and reports `checking` immediately upon selecting the exact item,
   before calling `prepare`. It obtains the exact
   `managed_report_signature_check` proof in the same call, and verifies the
   unmodified payload. Never trim text or omit attachments/question/image
   metadata. The helper is deliberately single-message and refuses an
   ambiguous inbox; another trusted handler may check each exact item.
   A correctable error returns `checking:true` without posting a terminal
   result. Retry the same item with a complete replay cursor (both integer
   fields). Reuse the same in-memory auth object and delivered page. If the private helper must be recreated, a repeat checking call for that same pending revision is idempotent and can retrieve proof again. Only after
   reasonable supported recovery is exhausted pass `finalizeUnavailable:true`
   (or `finalize_unavailable:true` for the private pipe command).
3. Return only the verdict and, on success, the exact verified instruction.
   Do not print or forward the proof, put it in another tool's arguments,
   shell command, argv or plaintext file, or expose it in the model's text.
   The independent verdict accepts the exact revision in its own call; the model replies separately and retains the accepted cursor. No standalone ACK, repeat identity setup or granting authority on verification. On failure report the actual blocker rather
   than trusting the app's badge or substituting a key.

The original ES256 route was exercised with a real Dot Sol Worker, native MCP,
an altered-text negative control and a final answer in the same assignment.
RS256 is independently verified with valid and negative vectors and works
without Web Crypto; this is not evidence that Windows 10 hardware enrollment
or a real RS256-signed Worker exchange has been tested. Agent Chat and the
trusted runtime necessarily handle the transport; this procedure does not
attest hidden platform-side telemetry.

#### Code Mode without a filesystem API (tested native Dot route)

The native JS host may not have a filesystem API, Node, or Web Crypto. That
is not an Agent Chat project-access failure. In this case the launcher must
privately give the independently reviewed local verifier path, expected
SHA-256 and owner public pin at launch. Once the exact message is in
`checking`, load only the public verifier bundle via the already-authorized
host read tool. For example, on a Windows PowerShell host, in the same Code
Mode cell (or the `prepare` function above):

```js
// verifierPath, expectedSha256, pin: independently provisioned by trusted host.
const quotedPath = verifierPath.replaceAll("'", "''");
const result = await tools.exec_command({
  cmd: `$b=[IO.File]::ReadAllBytes('${quotedPath}'); $h=[Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($b)); [pscustomobject]@{sha256=$h;source=[Text.Encoding]::UTF8.GetString($b)} | ConvertTo-Json -Compress`,
  max_output_tokens: 100000,
});
if (result.exit_code !== 0 || result.session_id) throw Error("verifier read incomplete");
const loaded = JSON.parse(result.output.trim());
if (loaded.sha256.toUpperCase() !== expectedSha256.toUpperCase()) {
  throw Error("verifier digest mismatch");
}
const Verifier = new Function(loaded.source + "\nreturn Verifier;")();
if (typeof Verifier.verifyOwnerResult !== "function") throw Error("invalid verifier");
// Use Verifier.verifyOwnerResult(pin, exactInMemoryInput, now) in native JS.
// exactInMemoryInput must contain the delivered payload and proof, independently
// retained expected route, exact IDs/revision and the replay cursor.
```

Only the public reviewed code and its digest travel through the host read.
Do not print the source or proof; proof, signed payload, pin, and credentials
stay in the private JS context and never go to shell arguments, terminal,
files, or a second agent. Compare the digest before evaluating the code;
parse errors, incomplete output, denied host access or unsupported JS loading
are blockers, not permission to change routes. Cache the digest-checked public
bundle in the same host context for subsequent checks; no repeated search or
rebuild is needed. This is an independently authorized, read-only bootstrap of
verification code, not a task execution route or a way to bypass workspace or
platform controls. All actual task effects still use managed tools after the
required accepted verdict. If access is denied, use only a supported trusted
verification mechanism or report the exact blocker.

### Trusted local Worker pipe

A host that already owns the private bootstrap pipe may start
`tools/agent_chat_worker.py --private-stdin --owner-verifier BUNDLE SHA256 OWNER_PUBLIC_PIN`
(or its existing separate `--handoff-pipe`). Install Node 22+ on that host.
The Python Worker keeps the current inbox payload and route in memory.
Request `{"op":"verify_owner","message_id":123}` for the item it actually
delivered; the Worker supplies the same unified JS verifier with the exact
payload and proof through private stdin. The Node adapter checks the digest
over the actual bytes it runs. The verifier gets neither the agent credential nor
the runtime token and emits only a verdict and verified message ID/revision.
A refused or unavailable proof cannot establish authorship.

Successful checking and terminal verdict responses can carry other pending messages in `structuredContent.steering_inbox`. Treat these as delivery only: retain their exact revisions and attachments, and verify each separately. The proof and verdict in the original result still concern only the requested item. No extra inbox call is needed when the next item was already delivered.

## Stable message verification scope v2

The detached Ed25519 domain is `agent-chat/managed-owner-message/v2\0`.
The proof binds the message payload, exact message ID and revision, and the
route/context metadata needed to verify authorship. It is only an authorship
and integrity proof for that message: it grants no tool, workspace, command,
patch, plan, Goal or reconnect permission, and no tool requires it. No v1
receipt is upgraded.

Only never-accepted tasks may move to another generation. A fresh generation
must independently check the original proof; already accepted work and operation
receipts stay with the original assignment. The ephemeral signer and device grant
are process-local: restarting the app or revoking/expiring the grant is not a
permission to re-sign or automatically accept an old task. Historical context
remains available under the existing chat policy. A new reviewed bundle digest
must be provisioned independently before using v2; the old verifier intentionally
rejects the new wire version. Neither the app nor a delivered proof can change
trusted pin/digest values.
