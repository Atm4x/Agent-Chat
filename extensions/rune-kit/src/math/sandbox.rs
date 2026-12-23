//! Agent Chat native RaTeX worker transport. The host retains Rune's wire and raster bounds.
use super::{
    MathKey, finish_job,
    raster::{self, Rasterized},
    wire,
};
use rune::Color;
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    sync::{OnceLock, mpsc},
    time::{Duration, Instant},
};
pub(super) const MAX_INPUT_BYTES: usize = 16 * 1024;
const DEADLINE: Duration = Duration::from_millis(750);
struct Job {
    key: MathKey,
    em_pt: f32,
    ink: Color,
    scale: f32,
}
pub(super) fn eval_wire(source: &str) -> Option<Vec<u8>> {
    if source.is_empty() || source.len() > MAX_INPUT_BYTES {
        return None;
    }
    let mut child = Command::new(std::env::current_exe().ok()?)
        .arg("--math-worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let started = Instant::now();
    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let src = source.to_owned();
    let writer = std::thread::spawn(move || stdin.write_all(src.as_bytes()));
    let stdout = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .take(wire::MAX_WIRE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        Some(bytes)
    });
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if started.elapsed() < DEADLINE => {
                std::thread::sleep(Duration::from_millis(5))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let written = writer.join().ok()?.is_ok();
    let bytes = reader.join().ok()??;
    if !ok || !written || started.elapsed() > DEADLINE {
        return None;
    }
    Some(bytes)
}
fn render(job: &Job) -> Option<Rasterized> {
    let dl = wire::decode(&eval_wire(&job.key.src)?)?;
    raster::rasterize(&dl, job.em_pt, job.ink, job.scale, job.key.inline_ink)
}
static WORKER: OnceLock<Option<mpsc::SyncSender<Job>>> = OnceLock::new();
pub(super) fn enqueue(key: MathKey, em_pt: f32, ink: Color, scale: f32) -> bool {
    WORKER
        .get_or_init(|| {
            let (tx, rx) = mpsc::sync_channel::<Job>(64);
            std::thread::Builder::new()
                .name("ratex-native".into())
                .spawn(move || {
                    while let Ok(job) = rx.recv() {
                        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render(&job))).ok().flatten();
                        finish_job(job.key, res);
                    }
                })
                .ok()?;
            Some(tx)
        })
        .as_ref()
        .is_some_and(|tx| {
            tx.try_send(Job {
                key,
                em_pt,
                ink,
                scale,
            })
            .is_ok()
        })
}
