# Build Agent Chat on Windows

Agent Chat is a native Rust/Rune desktop application. The checked-in source is the desktop application, local Rune Kit adaptation and its pinned embedded Wasmi math guest, and textual tests. Local databases, runtime credentials, discarded candidate patches, offline dependency dumps and screenshot evidence are not tracked.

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
pwsh -NoProfile -File tools/build-windows-package.ps1 -OfflineCargo -Test
```

The package command automatically verifies and prepares the pinned
[Rune overlay](../../tools/rune_preview/README.md) inside the generated dependency
export. It compiles into an intermediate directory keyed by the exact patch
digest so an old upstream build cannot supply stale Rune objects. Do not mix
this with older NeuroMita or turn-diagnostic overlays. A bare Cargo build
against unmodified Rune is a development control and omits the native
exhausted-wheel/selection hooks. Web/WASM targets are not part of this desktop
distribution.

Run the complete native application suite plus package gates with `-FullSuite`:

```powershell
pwsh -NoProfile -File tools/build-windows-package.ps1 -ApplicationOnly -OfflineCargo -FullSuite
```

The test subprocesses use a unique writable scratch directory under the repository target directory, with process-local `TEMP`/`TMP`; this prevents executor-specific redirected temporary folders from contaminating LSP/project fixtures. The parent environment is restored. The optional hardware/benchmark tests retain their explicit requirements. Actual hardlink security coverage requires a host that permits creation of synthetic hardlinks; otherwise the test reports that subcase as unexercised.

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
