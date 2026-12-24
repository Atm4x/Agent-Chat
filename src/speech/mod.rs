//! One local, lazily started dictation service. No network audio and no
//! microphone access until an explicit, installed recording command.
mod capture;
mod install;
mod ipc;
pub use install::{DOWNLOAD_BYTES, installed_hint, root};
use std::{
    future::Future,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
        mpsc,
    },
    time::Duration,
};
const RUN: u8 = 0;
const FINISH: u8 = 1;
const CANCEL: u8 = 2;
#[derive(Clone)]
pub struct Control(Arc<AtomicU8>);
impl Control {
    fn new() -> Self {
        Self(Arc::new(AtomicU8::new(RUN)))
    }
    pub fn finish(&self) {
        let _ = self
            .0
            .compare_exchange(RUN, FINISH, Ordering::AcqRel, Ordering::Acquire);
    }
    pub fn cancel(&self) {
        self.0.store(CANCEL, Ordering::Release);
    }
    fn running(&self) -> bool {
        self.0.load(Ordering::Acquire) == RUN
    }
    fn cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire) == CANCEL
    }
    fn check(&self, stop_cancel: bool) -> Result<(), String> {
        if self.cancelled() {
            Err("Cancelled".into())
        } else if stop_cancel && !self.running() {
            Err("Stopped".into())
        } else {
            Ok(())
        }
    }
    async fn wait<F: Future>(
        &self,
        f: F,
        stop_cancel: bool,
        timeout: Duration,
    ) -> Result<F::Output, String> {
        self.check(stop_cancel)?;
        tokio::pin!(f);
        let deadline = tokio::time::sleep(timeout);
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                biased;
                _=tokio::time::sleep(Duration::from_millis(25))=>self.check(stop_cancel)?,
                _=&mut deadline=>return Err("Native speech operation timed out".into()),
                out=&mut f=>{self.check(stop_cancel)?;return Ok(out);}
            }
        }
    }
}
#[derive(Debug)]
pub enum Event {
    Download {
        file: &'static str,
        done: u64,
        total: u64,
    },
    Verifying,
    Installed,
    Initialized,
    Unloaded,
    Preparing,
    Recording,
    Finishing,
    Delta(String),
    Boundary,
    Stopped,
    Failed(String),
}
fn emit(events: &mpsc::Sender<Event>, event: Event) {
    let _ = events.send(event);
}
enum Command {
    Install(Control),
    Initialize(Control),
    Record(Control),
    Shutdown,
}
pub struct Service {
    commands: mpsc::Sender<Command>,
    pub events: mpsc::Receiver<Event>,
    thread: Option<std::thread::JoinHandle<()>>,
    current: Option<Control>,
}
impl Service {
    pub fn start(root: PathBuf) -> Result<Self, String> {
        Self::start_inner(root, install::Source::Remote, None)
    }
    #[cfg(test)]
    pub fn start_fixture(root: PathBuf, assets: PathBuf, pcm: PathBuf) -> Result<Self, String> {
        Self::start_inner(root, install::Source::Fixture(assets), Some(pcm))
    }
    fn start_inner(
        root: PathBuf,
        install_source: install::Source,
        fixture_pcm: Option<PathBuf>,
    ) -> Result<Self, String> {
        let (commands, receive) = mpsc::channel();
        let (events, event_rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("agent-chat-speech-supervisor".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(r) => r,
                    Err(e) => {
                        emit(&events, Event::Failed(e.to_string()));
                        return;
                    }
                };
                let mut worker = None;
                loop {
                    match receive.recv_timeout(Duration::from_secs(1)) {
                        Ok(Command::Install(ctl)) => {
                            if let Some(w) = worker.take() {
                                runtime.block_on(ipc::Worker::shutdown(w));
                                emit(&events, Event::Unloaded);
                            }
                            match runtime.block_on(install::install(
                                &root,
                                install_source.clone(),
                                &ctl,
                                &events,
                            )) {
                                Ok(_) => emit(&events, Event::Installed),
                                Err(_) if ctl.cancelled() => emit(&events, Event::Stopped),
                                Err(e) => emit(&events, Event::Failed(e)),
                            }
                        }
                        Ok(Command::Initialize(ctl)) => {
                            let result = runtime.block_on(async {
                                if worker.is_none() {
                                    let installed = install::Installed::checked(&root, &ctl)?;
                                    worker = Some(ipc::Worker::start(&installed, &ctl).await?);
                                }
                                ctl.check(true)
                            });
                            match result {
                                Ok(()) => emit(&events, Event::Initialized),
                                Err(e) => {
                                    worker.take();
                                    emit(&events, Event::Unloaded);
                                    if ctl.cancelled() {
                                        emit(&events, Event::Stopped)
                                    } else {
                                        emit(&events, Event::Failed(e))
                                    }
                                }
                            }
                        }
                        Ok(Command::Record(ctl)) => {
                            emit(&events, Event::Preparing);
                            let result = runtime.block_on(async {
                                let worker = worker
                                    .as_mut()
                                    .ok_or("Speech model is not initialized".to_owned())?;
                                record(worker, &ctl, &events, fixture_pcm.as_deref()).await
                            });
                            if result.is_err() {
                                // Lost/cancelled responses cannot be replayed; drop this worker.
                                worker.take();
                                emit(&events, Event::Unloaded);
                            }
                            match result {
                                Ok(()) => emit(&events, Event::Stopped),
                                Err(e) if e == "Cancelled" || e == "Stopped" => {
                                    emit(&events, Event::Stopped)
                                }
                                Err(e) => emit(&events, Event::Failed(e)),
                            }
                        }
                        Ok(Command::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                            if let Some(w) = worker.take() {
                                runtime.block_on(ipc::Worker::shutdown(w));
                            }
                            break;
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            // Explicitly initialized model stays warm until app shutdown;
                            // a worker that exits on its own must not be shown as ready.
                            if worker.as_mut().is_some_and(|w| !w.alive()) {
                                worker.take();
                                emit(&events, Event::Unloaded);
                            }
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            commands,
            events: event_rx,
            thread: Some(thread),
            current: None,
        })
    }
    pub fn install(&mut self) -> Result<Control, String> {
        let ctl = Control::new();
        self.commands
            .send(Command::Install(ctl.clone()))
            .map_err(|_| "Speech supervisor stopped".to_owned())?;
        self.current = Some(ctl.clone());
        Ok(ctl)
    }
    pub fn initialize(&mut self) -> Result<Control, String> {
        let ctl = Control::new();
        self.commands
            .send(Command::Initialize(ctl.clone()))
            .map_err(|_| "Speech supervisor stopped".to_owned())?;
        self.current = Some(ctl.clone());
        Ok(ctl)
    }
    pub fn record(&mut self) -> Result<Control, String> {
        let ctl = Control::new();
        self.commands
            .send(Command::Record(ctl.clone()))
            .map_err(|_| "Speech supervisor stopped".to_owned())?;
        self.current = Some(ctl.clone());
        Ok(ctl)
    }
    pub fn shutdown(&mut self) {
        if let Some(ctl) = self.current.take() {
            ctl.cancel();
        }
        let _ = self.commands.send(Command::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
impl Drop for Service {
    fn drop(&mut self) {
        self.shutdown();
    }
}

async fn record(
    worker: &mut ipc::Worker,
    ctl: &Control,
    events: &mpsc::Sender<Event>,
    fixture_pcm: Option<&std::path::Path>,
) -> Result<(), String> {
    let mut utterance = worker.stream(ctl).await?;
    #[cfg(test)]
    let capture = if let Some(path) = fixture_pcm {
        capture::Capture::fixture(path, ctl.clone())?
    } else {
        capture::Capture::start(ctl.clone())?
    };
    #[cfg(not(test))]
    let capture = {
        let _ = fixture_pcm;
        capture::Capture::start(ctl.clone())?
    };
    emit(events, Event::Recording);
    let mut finishing = false;
    loop {
        ctl.check(false)?;
        if !ctl.running() && !finishing {
            emit(events, Event::Finishing);
            finishing = true;
        }
        if let Some(packet) = capture.packet()? {
            if utterance.samples + packet.len() as u64 > ipc::MAX_SAMPLES {
                let delta = worker.finish(utterance, ctl).await?;
                if !delta.is_empty() {
                    emit(events, Event::Delta(delta));
                }
                emit(events, Event::Boundary);
                utterance = worker.stream_continue(ctl).await?;
            }
            let delta = worker.push(&mut utterance, &packet, ctl).await?;
            if !delta.is_empty() {
                emit(events, Event::Delta(delta));
            }
        } else if capture.drained() {
            break;
        } else {
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    }
    emit(events, Event::Finishing);
    let delta = worker.finish(utterance, ctl).await?;
    if !delta.is_empty() {
        emit(events, Event::Delta(delta));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancelled_and_corrupt_install_never_publish() {
        let root = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!("speech-failure-{}", uuid::Uuid::new_v4().simple()));
        let files = root.join("bad-source");
        let install_root = root.join("install");
        std::fs::create_dir_all(&files).unwrap();
        std::fs::write(files.join("gigaam-v3_v1.0.2_win_x86_64.zip"), b"bad zip").unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (tx, _) = mpsc::channel();
        let err = rt
            .block_on(install::install(
                &install_root,
                install::Source::Fixture(files.clone()),
                &Control::new(),
                &tx,
            ))
            .err()
            .unwrap();
        assert!(err.contains("size mismatch"));
        assert!(!install::installed_hint(&install_root));
        assert_eq!(std::fs::read_dir(&install_root).unwrap().count(), 0);
        let ctl = Control::new();
        ctl.cancel();
        assert!(
            rt.block_on(install::install(
                &install_root,
                install::Source::Fixture(files),
                &ctl,
                &tx
            ))
            .is_err()
        );
        assert_eq!(std::fs::read_dir(install_root).unwrap().count(), 0);
    }
    #[test]
    #[ignore = "explicit verified published GigaAM worker fixture; requires AGENT_CHAT_SPEECH_ASSET_FIXTURE"]
    fn published_worker_installer_and_real_e2e_stream() {
        let assets = PathBuf::from(
            std::env::var_os("AGENT_CHAT_SPEECH_ASSET_FIXTURE").expect("fixture path"),
        );
        let root = std::env::current_dir()
            .unwrap()
            .join("target")
            .join("gigaam-runtime-fixture");
        let (tx, rx) = mpsc::channel();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let ctl = Control::new();
            let start = std::time::Instant::now();
            let installed =
                install::install(&root, install::Source::Fixture(assets.clone()), &ctl, &tx)
                    .await
                    .unwrap();
            eprintln!(
                "M1 exact verified install: {:.3}s",
                start.elapsed().as_secs_f64()
            );
            assert!(install::installed_hint(&root));
            assert!(
                rx.try_iter()
                    .any(|e| matches!(e,Event::Download{done,total,..}if done==total))
                    || install::Installed::checked(&root, &ctl).is_ok()
            );
            let start = std::time::Instant::now();
            let mut worker = ipc::Worker::start(&installed, &ctl).await.unwrap();
            eprintln!(
                "M2 exact CPU worker startup+load+warmup: {:.3}s",
                start.elapsed().as_secs_f64()
            );
            let mut stream = worker.stream(&ctl).await.unwrap();
            let pcm = std::fs::read(assets.join("ru-01.f32")).unwrap();
            let samples = pcm
                .chunks_exact(4)
                .map(|p| f32::from_le_bytes(p.try_into().unwrap()))
                .collect::<Vec<_>>();
            assert_eq!(samples.len(), 119040);
            let mut text = String::new();
            let mut timings = vec![];
            let mut nonempty = 0;
            for packet in samples.chunks(ipc::PACKET) {
                let start = std::time::Instant::now();
                let delta = worker.push(&mut stream, packet, &ctl).await.unwrap();
                timings.push(start.elapsed().as_secs_f64() * 1000.);
                nonempty += usize::from(!delta.is_empty());
                text.push_str(&delta);
            }
            assert!(nonempty >= 3);
            assert_eq!(stream.samples, samples.len() as u64);
            text.push_str(&worker.finish(stream, &ctl).await.unwrap());
            assert_eq!(
                text,
                "Он сказал, что создал дверной звонок, работающий от Wi-Fi."
            );
            timings.sort_by(f64::total_cmp);
            eprintln!(
                "M2 {} packets: p50={:.2}ms p95={:.2}ms peak={:.2}ms, nonempty={nonempty}",
                timings.len(),
                timings[timings.len() / 2],
                timings[(timings.len() as f64 * 0.95).ceil() as usize - 1],
                timings.last().unwrap()
            );
            let stream = worker.stream(&ctl).await.unwrap();
            worker.cancel_stream(&stream).await.unwrap();
            let stream = worker.stream(&ctl).await.unwrap();
            worker.cancel_stream(&stream).await.unwrap();
            worker.shutdown().await;
            assert!(!std::fs::read_dir(&root).unwrap().any(|e| {
                e.unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with("speech-input-")
            }));
        });
    }
}
