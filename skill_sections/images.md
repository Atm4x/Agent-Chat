# Agent Chat - artifacts and images

The chat's **Artifacts** library indexes local file references and owned file objects.
Owner picker/drop files and clipboard images appear as typed `artifacts`
metadata on the exact message in the inbox. `storage=reference` records an existing file without copying its payload; `storage=owned` stores supplied bytes once when there is no local source. Neither grants arbitrary file access. Treat those files as part of the
request when relevant, even when the owner did not write “read the attachment.”
Names and paths alone are not evidence of a file's contents.
The structured artifact index is not the signed message text. Keep the exact
text and revision unchanged when independently verifying the owner; do not
append filenames, hashes, extracted contents, or preview labels to it. A
successful artifact read is scoped receipt data, not separate authorization.

- Use `managed_list_artifacts(message_id?)` to enumerate the allowed artifacts
  for the active assignment. It includes a model's ordinary `document` attachment
  without a separate publish call. An ID is not a grant. Do not copy IDs or references
  from other chats or out-of-scope messages.
- For an incoming image, use one `managed_read_artifact(artifact_id)` to request
  the typed MCP image preview. Listing and inbox metadata do not carry the
  image pixels. If your client does not expose the typed image, report that
  the image could not be inspected rather than inferring what it contains.
- For Markdown or text, the same read tool returns a UTF-8 page. Keep fetching
  with `byte_offset=next_byte_offset` until null when the full text is needed.
- For an opaque artifact, the default response gives metadata only. If the
  task needs the original, use `managed_read_artifact(artifact_id, mode="original")`
  and follow `next_byte_offset`; each page is standard base64. This mode also
  works for images and text. A reference can be read only while the registered
  source remains available and unchanged. Missing or modified source is an
  explicit error, never a silent replacement by newer bytes. Never execute, auto-open or infer a file's contents
  from its name or extension.
- For a local file already generated in the authorized working folder, publish
  directly with `managed_publish_artifact(filename, path)`. Supply a plain
  display filename and the existing regular file path (workspace-relative with
  forward slashes, or canonical absolute within that workspace). With an
  already-authorized Windows Full host profile and no selected/enrolled
  project, an ordinary absolute local path is also supported. Traversal, links,
  system and protected files are denied in all cases.
  The app opens the file through the same existing scope checks, records its
  exact size/SHA-256 and a local reference (`storage=reference`), and returns
  metadata with an artifact ID. It does not duplicate the file into a database
  or object directory. Keep the source at the registered location unchanged;
  deleting the chat does not delete the source.
  Do not base64-encode or send a large file through MCP. If an input is in a
  Library or other host-only location, materialize it using the authorized
  host transfer route. With Full and no project, use the actual absolute local
  path directly; otherwise materialize inside the existing permitted workspace.
  Do not enlarge or change the scope merely to publish a file.
  For small genuinely inline generated material without a local file, provide
  `text` or `content_base64` instead of `path` (`storage=owned`: bytes stored
  once as an app-owned local object). Exactly one source. The entire HTTP JSON
  request is bounded to 4 MiB; base64's usable decoded capacity is below 3 MiB
  after the envelope. Local file size is not limited by this transport budget.
  Previews are bounded, may be unavailable, and never replace the original.
  To attach published files to the reply, pass distinct IDs returned by
  `managed_publish_artifact` in the same assignment as
  `managed_send_message(artifact_ids=[...])`. This associates the artifact ID
  without copying its payload. For a reference, availability still depends on
  the unchanged source. There is no eight-file count limit.
  Use the returned PNG ID in the reply rather than pasting base64, e.g.
  `<ArtifactImage artifactId="…"/>` inside a JSX Document or
  `![Short description](artifact:…)` in an ordinary Markdown reply.

File-manager paste and picker/drop of existing files create references.
Clipboard raster bytes (without a file) create owned objects. After sending,
the exact message's `artifacts` list contains their IDs. An attachment never
grants general access to the original path or exposes that path across routes.

- Use `managed_read_artifact(artifact_id)` for a new clipboard image. The older `managed_view_image(message_id)` route still serves historical image receipts in their original scope.
- Use managed_view_image(path) to inspect a regular image file in the workspace reported by managed_get_project_context. This reads a preview; it does not post an image as a reply.
- Send observations in Markdown or native agent-ui visuals. Existing recorded image comparisons remain visible in local history; managed replies do not accept those historical attachment handles.
