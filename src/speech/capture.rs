use super::{Control, ipc::PACKET};
#[cfg(windows)]
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
const BUFFER_LIMIT: usize = 16_000 * 20;

/// Rational area averaging. The phase and accumulator survive callbacks;
/// downmix and resampling produce exactly 16kHz mono with bounded storage.
struct Resampler {
    rate: u32,
    remaining: u32,
    sum: f64,
}
impl Resampler {
    fn new(rate: u32) -> Self {
        Self {
            rate,
            remaining: rate,
            sum: 0.,
        }
    }
    fn sample(&mut self, v: f32, mut out: impl FnMut(f32)) {
        let mut units = 16_000u32;
        while units > 0 {
            let take = units.min(self.remaining);
            self.sum += v.clamp(-1., 1.) as f64 * take as f64;
            units -= take;
            self.remaining -= take;
            if self.remaining == 0 {
                out((self.sum / self.rate as f64) as f32);
                self.remaining = self.rate;
                self.sum = 0.;
            }
        }
    }
}
struct Buffer {
    pcm: VecDeque<f32>,
    resampler: Resampler,
    error: Option<String>,
    closed: bool,
}
pub struct Capture {
    data: Arc<Mutex<Buffer>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Capture {
    #[cfg(windows)]
    pub fn start(ctl: Control) -> Result<Self, String> {
        let data = Arc::new(Mutex::new(Buffer {
            pcm: VecDeque::new(),
            resampler: Resampler::new(16_000),
            error: None,
            closed: false,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (ready, received) = std::sync::mpsc::sync_channel(1);
        let shared = data.clone();
        let exiting = stop.clone();
        let control = ctl.clone();
        let thread = std::thread::Builder::new()
            .name("agent-chat-microphone".into())
            .spawn(move || {
                let stream = (|| -> Result<cpal::Stream, String> {
                    control.check(true)?;
                    let device = cpal::default_host()
                        .default_input_device()
                        .ok_or("No default microphone found")?;
                    let supported = device.default_input_config().map_err(|e| e.to_string())?;
                    let rate = supported.sample_rate();
                    let channels = supported.channels();
                    if rate < 8000 || rate > 384000 || channels == 0 || channels > 64 {
                        return Err("Unsupported microphone format".into());
                    }
                    shared.lock().unwrap().resampler = Resampler::new(rate);
                    let config = supported.clone().into();
                    let stream = match supported.sample_format() {
                        cpal::SampleFormat::F32 => {
                            build::<f32>(&device, &config, shared.clone(), control.clone())
                        }
                        cpal::SampleFormat::F64 => {
                            build::<f64>(&device, &config, shared.clone(), control.clone())
                        }
                        cpal::SampleFormat::I8 => {
                            build::<i8>(&device, &config, shared.clone(), control.clone())
                        }
                        cpal::SampleFormat::I16 => {
                            build::<i16>(&device, &config, shared.clone(), control.clone())
                        }
                        cpal::SampleFormat::I24 => {
                            build::<cpal::I24>(&device, &config, shared.clone(), control.clone())
                        }
                        cpal::SampleFormat::I32 => {
                            build::<i32>(&device, &config, shared.clone(), control.clone())
                        }
                        cpal::SampleFormat::I64 => {
                            build::<i64>(&device, &config, shared.clone(), control.clone())
                        }
                        cpal::SampleFormat::U8 => {
                            build::<u8>(&device, &config, shared.clone(), control.clone())
                        }
                        cpal::SampleFormat::U16 => {
                            build::<u16>(&device, &config, shared.clone(), control.clone())
                        }
                        cpal::SampleFormat::U24 => {
                            build::<cpal::U24>(&device, &config, shared.clone(), control.clone())
                        }
                        cpal::SampleFormat::U32 => {
                            build::<u32>(&device, &config, shared.clone(), control.clone())
                        }
                        cpal::SampleFormat::U64 => {
                            build::<u64>(&device, &config, shared.clone(), control.clone())
                        }
                        _ => Err("Unsupported microphone sample format".into()),
                    }?;
                    control.check(true)?;
                    if exiting.load(Ordering::Acquire) {
                        return Err("Stopped".into());
                    }
                    stream.play().map_err(|e| e.to_string())?;
                    Ok(stream)
                })();
                match stream {
                    Ok(stream) => {
                        let _ = ready.send(Ok(()));
                        // This owner stops the device independently of model IPC.
                        while !exiting.load(Ordering::Acquire)
                            && control.running()
                            && shared.lock().unwrap().error.is_none()
                        {
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        drop(stream);
                    }
                    Err(e) => {
                        let _ = ready.send(Err(e));
                    }
                }
                shared.lock().unwrap().closed = true;
            })
            .map_err(|e| e.to_string())?;
        let mut this = Self {
            data,
            stop,
            thread: Some(thread),
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(12);
        loop {
            if std::time::Instant::now() >= deadline {
                return Err("Microphone startup timed out".into());
            }
            if let Err(e) = ctl.check(true) {
                this.stop_device();
                return Err(e);
            }
            match received.recv_timeout(Duration::from_millis(50)) {
                Ok(Ok(())) => return Ok(this),
                Ok(Err(e)) => return Err(e),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("Microphone startup failed".into());
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }
    #[cfg(not(windows))]
    pub fn start(_ctl: Control) -> Result<Self, String> {
        Err("Microphone dictation currently supports Windows".into())
    }
    #[cfg(test)]
    pub fn fixture(path: &std::path::Path, ctl: Control) -> Result<Self, String> {
        let raw = std::fs::read(path).map_err(|e| e.to_string())?;
        if raw.len() % 4 != 0 || raw.len() > 16_000 * 4 * 30 {
            return Err("Invalid test PCM".into());
        }
        let pcm = raw
            .chunks_exact(4)
            .map(|p| f32::from_le_bytes(p.try_into().unwrap()))
            .collect::<Vec<_>>();
        let data = Arc::new(Mutex::new(Buffer {
            pcm: VecDeque::new(),
            resampler: Resampler::new(16_000),
            error: None,
            closed: false,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let shared = data.clone();
        let exiting = stop.clone();
        let thread = std::thread::spawn(move || {
            for chunk in pcm.chunks(PACKET) {
                if !ctl.running() || exiting.load(Ordering::Acquire) {
                    break;
                }
                shared.lock().unwrap().pcm.extend(chunk.iter().copied());
                std::thread::sleep(Duration::from_millis(100));
            }
            shared.lock().unwrap().closed = true;
        });
        Ok(Self {
            data,
            stop,
            thread: Some(thread),
        })
    }
    pub fn packet(&self) -> Result<Option<Vec<f32>>, String> {
        let mut d = self.data.lock().unwrap();
        if let Some(e) = &d.error {
            return Err(e.clone());
        }
        let n = if d.pcm.len() >= PACKET {
            PACKET
        } else if d.closed {
            d.pcm.len()
        } else {
            0
        };
        if n > 0 {
            Ok(Some(d.pcm.drain(..n).collect()))
        } else {
            Ok(None)
        }
    }
    pub fn drained(&self) -> bool {
        let d = self.data.lock().unwrap();
        d.closed && d.pcm.is_empty()
    }
    fn stop_device(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            // The start path also checks the stop flag before Stream::play.
            // A driver stuck in device enumeration cannot keep shutdown blocked.
            let deadline = std::time::Instant::now() + Duration::from_millis(250);
            while !t.is_finished() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        self.stop_device();
    }
}
#[cfg(windows)]
fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    shared: Arc<Mutex<Buffer>>,
    control: Control,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample,
    f32: cpal::FromSample<T>,
{
    let channels = config.channels as usize;
    let failure = shared.clone();
    device
        .build_input_stream(
            config,
            move |data: &[T], _| {
                if !control.running() {
                    return;
                }
                let mut b = shared.lock().unwrap();
                if b.error.is_some() {
                    return;
                }
                let Buffer {
                    pcm,
                    resampler,
                    error,
                    ..
                } = &mut *b;
                for frame in data.chunks_exact(channels) {
                    let mut mono = 0.;
                    for value in frame {
                        let v = (*value).to_sample::<f32>();
                        if !v.is_finite() {
                            *error = Some("Microphone returned non-finite audio".into());
                            return;
                        }
                        mono += v;
                    }
                    resampler.sample(mono / channels as f32, |v| {
                        if pcm.len() < BUFFER_LIMIT {
                            pcm.push_back(v)
                        } else {
                            *error = Some("Recognition could not keep up with microphone".into());
                        }
                    });
                    if error.is_some() {
                        return;
                    }
                }
            },
            move |e| {
                failure.lock().unwrap().error = Some(e.to_string());
            },
            None,
        )
        .map_err(|e| e.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rational_resampler_preserves_phase_and_rate() {
        for rate in [8000, 44100, 48000, 96000] {
            let mut r = Resampler::new(rate);
            let mut out = vec![];
            for _ in 0..rate {
                r.sample(0.25, |v| out.push(v));
            }
            assert_eq!(out.len(), 16000);
            assert!(out.iter().all(|v| (*v - 0.25).abs() < 0.0001));
        }
    }
}
