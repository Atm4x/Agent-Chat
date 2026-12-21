"""Build a diagnostic EXE in-place; restore exact vendor bytes even on build failure."""
import hashlib
import json
from pathlib import Path
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parents[1]
RUNE = ROOT / "vendor-rune/rune"
TARGET = ROOT / "target/ui-turn-diagnostic"
HOOKS = {
    "src/lib.rs": [("mod frame;", "mod frame;\n#[path = \"agent_chat_turn_diag.rs\"]\nmod turn_diag;")],
    "src/window/host/any_host.rs": [
        ("self.in_turn(|h| h.about_to_wait_in_turn(event_loop))", 'self.in_turn(|h| { let _trace = crate::turn_diag::span("idle_work"); h.about_to_wait_in_turn(event_loop) })'),
        ("let _stages = self.observability.scope_stages(None);\n        self.meter.waited();\n        self.handle_user_event", '''let _trace = crate::turn_diag::span(match &event {
            WakeEvent::App(_) => "wake_app",
            WakeEvent::Live(_) => "wake_live",
            WakeEvent::DisplayTick(_) => "wake_display",
            _ => "wake_other",
        });
        let _stages = self.observability.scope_stages(None);
        self.meter.waited();
        self.handle_user_event'''),
        ("let is_redraw = matches!(event, WindowEvent::RedrawRequested);", '''let is_redraw = matches!(event, WindowEvent::RedrawRequested);
        let _trace = crate::turn_diag::span(match &event {
            WindowEvent::MouseWheel { .. } => "wheel",
            WindowEvent::RedrawRequested => "os_redraw",
            WindowEvent::CursorMoved { .. } => "cursor_move",
            _ => "window_other",
        });'''),
        ("RedrawEffect::Request => w.window.request_redraw(),", 'RedrawEffect::Request => { crate::turn_diag::mark("request_os"); w.window.request_redraw(); },'),
        ("RedrawEffect::PaintNow => {", 'RedrawEffect::PaintNow => {\n                crate::turn_diag::mark("paint_inline");'),
    ],
    "src/window/surface/win.rs": [
        ("if effect == RedrawEffect::Request { self.window.request_redraw(); }", '''if matches!(event, RedrawEvent::Ask(_)) {
            crate::turn_diag::mark(if effect == RedrawEffect::Request { "invalidate_request" } else { "invalidate_coalesced" });
        }
        if effect == RedrawEffect::Request { crate::turn_diag::mark("request_os"); self.window.request_redraw(); }'''),
    ],
    "src/window/host/events/paint.rs": [
        ("pub(in crate::window) fn paint(&mut self, event_loop: &ActiveEventLoop) {", 'pub(in crate::window) fn paint(&mut self, event_loop: &ActiveEventLoop) {\n        let _trace = crate::turn_diag::span("paint_host");'),
    ],
    "src/runtime/driver.rs": [
        ("app_call!(poll, self.state, clock, tx)", '''let _trace = crate::turn_diag::span("app_tick");
        let changed = app_call!(poll, self.state, clock, tx);
        if changed { crate::turn_diag::mark("app_tick_changed"); }
        changed'''),
    ],
    "src/window/handler.rs": [
        ("fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {", '''fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        let _trace = crate::turn_diag::span(match &cause {
            StartCause::Poll => "loop_poll",
            StartCause::ResumeTimeReached { .. } => "loop_deadline",
            StartCause::WaitCancelled { .. } => "loop_woken",
            StartCause::Init => "loop_init",
        });'''),
        ("event_loop.set_control_flow(if animating { ControlFlow::Poll }", '''crate::turn_diag::mark(if animating { "wait_poll" } else if deadline.is_some() { "wait_deadline" } else { "wait_event" });
            event_loop.set_control_flow(if animating { ControlFlow::Poll }'''),
    ],
    "src/window/host/draw.rs": [
        ("pub(in crate::window) fn redraw(&mut self) {", 'pub(in crate::window) fn redraw(&mut self) {\n        let _trace = crate::turn_diag::span("redraw");'),
    ],
    "src/runtime/paint/content/shape_patch.rs": [
        ("    let (w, h) = ((a.r[2] - a.r[0]).max(0.0), (a.r[3] - a.r[1]).max(0.0));",
         "    let _trace = crate::turn_diag::span(\"shape_emit\");\n    let (w, h) = ((a.r[2] - a.r[0]).max(0.0), (a.r[3] - a.r[1]).max(0.0));"),
    ],
    "src/runtime/paint/shape.rs": [
        ("                let tris = crate::shape::triangulate(points);\n                push_triangles(out, points, &tris, *anti_alias, at, |_| fill, clip, fade);",
         "                let tris = { let _trace = crate::turn_diag::span(\"shape_triangulate_simple\"); crate::shape::triangulate(points) };\n                push_triangles(out, points, &tris, *anti_alias, at, |_| fill, clip, fade);"),
        ("                let (verts, tris) = crate::shape::triangulate_compound(contours, *rule);\n                push_triangles(out, &verts, &tris, *anti_alias, at, |_| fill, clip, fade);",
         "                let (verts, tris) = { let _trace = crate::turn_diag::span(\"shape_triangulate_compound\"); crate::shape::triangulate_compound(contours, *rule) };\n                push_triangles(out, &verts, &tris, *anti_alias, at, |_| fill, clip, fade);"),
    ],
    "src/window/host/window_script.rs": [
        ("let mut handled = false;\n            app.with_driver", '''let _trace = crate::turn_diag::span(if matches!(&e.kind, Kind::Wheel(..) | Kind::WheelEvent(_)) { "script_wheel" } else { "script_other" });
            let mut handled = false;
            app.with_driver'''),
    ],
    "src/window/host/events/window/pointer.rs": [
        ("let scale = l.window.scale_factor() as f32;\n        let (phase, cancelled) = gesture_step(phase);", 'let _trace = crate::turn_diag::span("wheel_route");\n        let scale = l.window.scale_factor() as f32;\n        let (phase, cancelled) = gesture_step(phase);'),
    ],
}

TRACE = r'''
use std::{cell::RefCell, io::Write, time::Instant};

struct Sink {
    origin: Instant,
    writer: std::io::BufWriter<std::fs::File>,
    rows: u32,
}

thread_local! {
    static SINK: RefCell<Option<Sink>> = RefCell::new(
        std::env::var_os("AGENT_CHAT_TURN_TRACE").and_then(|path| {
            let file = std::fs::OpenOptions::new().write(true).create_new(true).open(path).ok()?;
            Some(Sink { origin: Instant::now(), writer: std::io::BufWriter::new(file), rows: 0 })
        })
    );
}

fn emit(name: &'static str, edge: &'static str) -> bool {
    SINK.with_borrow_mut(|s| {
        let Some(s) = s.as_mut() else { return false };
        if s.rows >= 32768 { return false }
        let ns = s.origin.elapsed().as_nanos();
        s.rows += 1;
        if writeln!(s.writer, "{ns},{name},{edge}").is_err() { s.rows = 32768; return false }
        if s.rows == 1 || s.rows % 64 == 0 { let _ = s.writer.flush(); }
        true
    })
}

pub(crate) struct Span(Option<&'static str>);
impl Drop for Span {
    fn drop(&mut self) {
        if let Some(name) = self.0 { emit(name, "end"); }
    }
}
pub(crate) fn span(name: &'static str) -> Span {
    Span(emit(name, "begin").then_some(name))
}
pub(crate) fn mark(name: &'static str) { emit(name, "mark"); }
'''


def main():
    # These source offsets belong to the old monolithic Rune runtime. The
    # current build uses split packages and would ignore mutations to this export.
    legacy_pin = "6efcb2210897bbeac44dcb50f72edeec2c490586"
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    if manifest["dependencies"]["rune"].get("rev") != legacy_pin:
        raise SystemExit("Legacy input-turn overlay requires Rune 6efcb221; no files changed. "
                         "The current build still supports AGENT_CHAT_FRAME_PROFILE.")
    checksum = RUNE / ".cargo-checksum.json"
    original_checksum = checksum.read_bytes()
    files = json.loads(original_checksum)
    originals = {}
    updates = {}
    for relative, hooks in HOOKS.items():
        path = RUNE / relative
        raw = path.read_bytes()
        if hashlib.sha256(raw).hexdigest() != files["files"][relative]:
            raise SystemExit(f"Unverified vendor file; not changing {relative}")
        source = raw.decode("utf-8")
        for before, after in hooks:
            if source.count(before) != 1:
                raise SystemExit(f"Vendor anchor not unique; not changing {relative}: {before}")
            source = source.replace(before, after)
        originals[path] = raw
        updates[path] = source.encode()
        files["files"][relative] = hashlib.sha256(updates[path]).hexdigest()
    module = RUNE / "src/agent_chat_turn_diag.rs"
    try:
        with module.open("xb") as file:
            file.write(TRACE.encode())
    except FileExistsError:
        raise SystemExit("Previous diagnostic overlay still present; refusing to overwrite")
    try:
        files["files"]["src/agent_chat_turn_diag.rs"] = hashlib.sha256(TRACE.encode()).hexdigest()
        overlay_checksum = json.dumps(files).encode()
        for path, data in updates.items():
            path.write_bytes(data)
        checksum.write_bytes(overlay_checksum)
        # Cargo treats directory-replaced git packages as immutable. Force a Rune
        # rebuild in the dedicated diagnostic target rather than reusing a stale rlib.
        TARGET.mkdir(parents=True, exist_ok=True)
        stamp = TARGET / "turn-overlay.sha256"
        variant = hashlib.sha256(checksum.read_bytes()).hexdigest()
        if not stamp.exists() or stamp.read_text(encoding="ascii") != variant:
            subprocess.run(["cargo", "--config", ".cargo/offline.toml", "clean", "--offline",
                            "--target-dir", str(TARGET), "-p", "rune"], cwd=ROOT, check=True)
            stamp.write_text(variant, encoding="ascii")
        subprocess.run(["cargo", "--config", ".cargo/offline.toml", "build", "--locked", "--offline",
                        "--target-dir", str(TARGET), "-j2", "--features",
                        "ui-turn-diagnostic-snapshot", "--bin", "agent-chat"], cwd=ROOT, check=True)
    finally:
        conflicts = []
        for path, data in originals.items():
            current = path.read_bytes()
            if current == updates[path]:
                path.write_bytes(data)
            elif current != data:
                conflicts.append(path)
        if checksum.read_bytes() == overlay_checksum:
            checksum.write_bytes(original_checksum)
        elif checksum.read_bytes() != original_checksum:
            conflicts.append(checksum)
        if module.read_bytes() == TRACE.encode():
            module.unlink()
        else:
            conflicts.append(module)
        if conflicts:
            raise SystemExit(f"Concurrent vendor edits, not overwritten: {conflicts}")


if __name__ == "__main__":
    main()
