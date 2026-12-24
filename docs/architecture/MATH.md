# Math rendering

Agent Chat uses the pinned Rune Kit Wasmi math guest for display fences, inline TeX and JSX `<Math>`/scene formulas. The extension's `src/math/sandbox.rs`, `cache.rs`, `wire.rs` and `raster.rs` implement the upstream lifecycle. The build embeds the reviewed guest and font pack; [dependency provenance](../../THIRD_PARTY.md) lists their SHA-256 and licenses. No native RaTeX executable or native layout dependency is used.

The background worker lazily creates the sandbox. Its hard bounds include 16 KiB input, 40M fuel, 16 MiB guest memory, recursion/stack limits, 250 ms stage-checked wall deadline, 1 MiB validated wire, 4096 items and 4 MiB bitmap. It drops a quiet guest instance after 2 seconds and hibernates after 30 seconds; each window owns a cache client, and ready bitmaps are reused by source/style/ink/scale. The desktop preview worker keeps its own client alive and settles its pending equations within a bounded 750 ms budget; the main chat UI remains asynchronous.

Local visual adaptations are restricted to theme sRGB conversion, selective inline ink coverage, existing scene/flow views, and centering of explicitly independent rows. The latter uses standard gathered geometry from the very same sandbox and transfers horizontal positions only when the validated primitives and width match exactly, retaining the original vertical layout; otherwise the standard gathered result is used. Authored nested alignment environments stay intact. The optional second evaluation shares the original formula fuel and deadline. Stored TeX and copy/selection text are not rewritten.

## Verification

- `cargo test --locked --bin agent-chat native_wasmi_math_preview_geometry_and_pixels` exercises the real local HTTP MCP preview through an isolated chat; tests long, short, multiline, aligned, and spacing cases at 240 and 720 px. `tests/math_visual_probe.py` runs that test binary and saves the real PNGs.
- `python tests/inline_math_visual_probe.py <staged-debug-agent-chat.exe>` runs the native fixed-source inline Markdown/JSX pixel test; verifies exact white peak against prose and sufficiently strong antialiased strokes.
- The math module includes upstream unit tests for worker hibernation, wire and cache limits, and local ink and independent-row tests. Use the supported [package build](../development/BUILD.md) and synthetic fixtures, not the live database.
