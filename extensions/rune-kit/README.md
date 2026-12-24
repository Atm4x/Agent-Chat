# Agent Chat's Rune Kit extension

Local desktop adaptation of Rune Kit at the Rune revision pinned in the root Cargo.lock. It supplies the existing component, Markdown, diagram and diff presentation APIs; the app owns the message/authorization effects. Its math module follows the upstream Wasmi worker, native raster, cache and wire validation, with explicit Agent Chat theme/inline ink and flow/scene adapters. The embedded WASM and font pack are checked by the Windows package script. No separate native RaTeX worker or browser math transport is built.

See [dependency provenance](../../THIRD_PARTY.md) and [build instructions](../../docs/development/BUILD.md). Original [MIT license](LICENSE).
