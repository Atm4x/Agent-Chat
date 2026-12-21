# Rune history preview overlay

The default desktop uses the public Rune revision pinned in the root Cargo.lock.
The optional `rune-wheel-exhaustion-preview` additionally requires this exact
native engine overlay. The patch is not applied by default by Cargo or CI.

Use this from the Agent Chat repository root, without a stale local Cargo source
replacement (an older local vendor config can be set aside before vending):

```powershell
cargo vendor --locked --versioned-dirs target/rune-preview-vendor > target/rune-preview.toml
python -X utf8 tools/prepare_rune_wheel_preview.py target/rune-preview-vendor
cargo --config target/rune-preview.toml build --locked --offline --features rune-wheel-exhaustion-preview
cargo --config target/rune-preview.toml test --locked --offline --bin agent-chat --features rune-wheel-exhaustion-preview continuous_history_
```

The overlay refuses partial or unpinned sources. It verifies exact before/after hashes for modified packages and updates their Cargo vendor checksums. Do not edit the cached upstream checkout. Pass `--revert` to the helper if you need to restore the exact upstream bytes; rerun the normal command to reapply it. If Cargo cached the Rune package before its vendor bytes were replaced, use a fresh build directory (or clean only `rune`, `rune-el` and `rune-runtime` in the relevant build cache).

The wheel path observes fresh exhaustion only after native route selection; it
owns an accepted elastic gesture until release, even across a viewport rekey.
The selection extension is a bounded native transaction claim for an unchanged
row temporarily evicted from the virtual history. It preserves ordinary native
copy while a row is absent and ordinary endpoint validation when it returns.
Neither hook is forwarded through an approximation in Agent Chat's event handlers.

The earlier local 6efcb221 overlay is historical and targets a different runtime
layout. Do not apply it to this dependency export.
