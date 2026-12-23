# Independent Agent Chat owner verifier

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
including exact payload, assignment, role, message ID, revision, validity
and replay floor. It does not grant tool, OS or platform permissions.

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
   of these expected values from the proof.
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
