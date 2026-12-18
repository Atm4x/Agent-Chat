# Build Agent Chat on Windows

Agent Chat is a native Rust/Rune desktop application. The checked-in source is the desktop application, local Rune Kit and RaTeX adaptations, and textual tests. Local databases, runtime credentials, discarded candidate patches, offline dependency dumps and screenshot evidence are not tracked.

Use a current Rust MSVC toolchain and the MSVC C++ Build Tools (the verified toolchain is Rust 1.100.0 on Windows). Install Node 22+ and Python 3.12+ (with `cryptography`) to build and verify the full ZIP; the first npm install requires registry access unless the cache is ready.

## From the pinned upstream sources

The repository does not replace Cargo's sources by default. Cargo.lock pins crates.io dependencies and the Rune Git revision. With access to these sources:

    pwsh -NoProfile -File tools/build-windows-package.ps1
    cargo test --locked --bin agent-chat pool

## With the verified offline export

Use the separately obtained NeuroMita dependency bundle for revision 6c20454b51db43edb59aae9616c256f34fa5b84f. Pass either the ZIP or its repository.bundle to prepare_vendor.py. The helper verifies the bundle SHA-256 and Rune pin before materializing only the two dependency directories; it creates no project checkout or worktree. The bundle is not distributed in this repository.

    python prepare_vendor.py PATH_TO_BUNDLE
    cargo --config .cargo/offline.toml build --locked --offline -j2
    cargo --config .cargo/offline.toml test --locked --offline -j2 --bin agent-chat pool

The verified local build used these pinned vendor bytes. A clean online build on a fresh machine was not independently performed. Historical experiments and proof scripts requiring omitted screenshots, generated artifacts, or candidate Rune patches are not part of this source-only release. The application and Rust pool tests do not require those artifacts. Web/WASM targets are not part of this desktop distribution.

Do not package the database or paste copied launch/stop invitations into shared chats or issues.
