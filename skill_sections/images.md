# Agent Chat - artifacts and images

The chat's **Artifacts** library holds immutable originals, not file paths.
Owner picker/drop snapshots and clipboard images appear as typed `artifacts`
metadata on the exact message in the inbox. Treat those files as part of the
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
  works for images and text. Never execute, auto-open or infer a file's contents
  from its name or extension.
- Publish supplied file bytes with
  `managed_publish_artifact(filename, text OR content_base64)`.
  The filename is not a path and does not authorize file reads. The application
  retains the exact original for download; an image preview may be resized.
  To attach a published file to the actual reply, pass its returned ID in
  `managed_send_message(artifact_ids=[...])` in the same assignment. Pass at
  most eight distinct IDs. This uses the same original without republishing it.
  Use the returned PNG ID in the reply rather than pasting base64, e.g.
  `<ArtifactImage artifactId="…"/>` inside a JSX Document or
  `![Short description](artifact:…)` in an ordinary Markdown reply.

File-manager paste and clipboard raster paste use the same typed draft as
the picker and drop. After sending, the exact message's `artifacts` list
contains their IDs. An attached file never grants access to the original path.

- Use `managed_read_artifact(artifact_id)` for a new clipboard image. The older `managed_view_image(message_id)` route still serves historical image receipts in their original scope.
- Use managed_view_image(path) to inspect a regular image file in the workspace reported by managed_get_project_context. This reads a preview; it does not post an image as a reply.
- Send observations in Markdown or native agent-ui visuals. Existing recorded image comparisons remain visible in local history; managed replies do not accept those historical attachment handles.
