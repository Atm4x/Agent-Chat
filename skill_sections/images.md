# Agent Chat - images

The owner can paste a clipboard raster or attach an image in a draft. After sending, the image is an immutable chat attachment. The inbox gives its message ID and metadata, not arbitrary local access. A file path reference and an attached raster are different things.

- Use managed_read_image(message_id) to view a received attachment belonging to this assignment. The response includes the original metadata and a bounded MCP image preview; the original snapshot stays with the chat.
- Use managed_view_image(path) to inspect a regular image file in the workspace reported by managed_get_project_context. This reads a preview; it does not post an image as a reply.
- Send observations in Markdown or native agent-ui visuals. Existing recorded image comparisons remain visible in local history; managed replies do not accept those historical attachment handles.
