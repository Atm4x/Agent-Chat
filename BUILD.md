# Build Agent Chat on Windows

Agent Chat is a native Rust/Rune desktop application. The checked-in source is the desktop application, local Rune Kit and RaTeX adaptations, and textual tests. Local databases, runtime credentials, discarded candidate patches, offline dependency dumps and screenshot evidence are not tracked.

Use a current Rust MSVC toolchain and the MSVC C++ Build Tools (the verified toolchain is Rust 1.100.0 on Windows). Install Node 22+ and Python 3.12+ (with `cryptography`) to build and verify the full ZIP; the first npm install requires registry access unless the cache is ready.

## From the pinned upstream sources

The repository does not replace Cargo's sources by default. Cargo.lock pins crates.io dependencies and the Rune Git revision. With access to these sources:

    pwsh -NoProfile -File tools/build-windows-package.ps1
    cargo test --locked --bin agent-chat pool

## With an offline export

Generate a fresh dependency export from the locked public sources, then use
the checked-in config for subsequent offline builds. Do not mix it with an
older local Cargo source replacement:

```powershell
cargo vendor --locked --versioned-dirs target/rune-offline-vendor
cargo --config .cargo/offline.toml build --locked --offline -j2
cargo --config .cargo/offline.toml test --locked --offline --bin agent-chat pool
```

The previous NeuroMita export and preparation script target the historical
Rune 6efcb221 pin and are not inputs to this build. For the optional native
history preview, use the separate [verified overlay](tools/rune_preview/README.md)
instead of applying old vendor patches. The default Windows desktop build has
no overlay requirement. The historical `tools/ui_turn_diagnostic.py` input-turn
overlay is intentionally tied to its old Rune layout; the current frame tracer
(`AGENT_CHAT_FRAME_PROFILE`) remains available. Web/WASM targets are not part of
this desktop distribution.

Do not package the database or paste copied launch/stop invitations into shared chats or issues.

## Shared message rendering

`crates/agent-chat-presentation` owns the message framing, the Agent Chat
JSX/JSON grammar and validation, render plans and the shared Rune report
builders. Agent Chat supplies its own effects and resource access. The
standalone report preview uses only the library and a local preview host.

```powershell
cargo test --locked -p agent-chat -p agent-chat-presentation --lib --bins
Get-Content -Raw path-to-message.md | cargo run --locked -p agent-chat-presentation --example report_preview -- 720
```

The example accepts a complete message from stdin and returns measured Rune
label geometry; it opens no window or database. It previews Markdown and
grouped code, and the portable JSX report nodes `Document`, `Section`,
`Text`, `Markdown`, `Metrics`, and `Bars`. It explicitly refuses other rich
nodes, derived state and datasets for now. Agent Chat still renders those
through its existing specialized adapters; this is not a second renderer or
an implicit conversion of unsupported blocks. The tests compare the same
report in the desktop presentation and the standalone host at two widths.
