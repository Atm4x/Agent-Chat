use super::{
    Control,
    install::{Installed, MODEL_ID, digest_hex},
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
};
const MAX_FRAME: usize = 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(25);
pub(super) const MAX_SAMPLES: u64 = 4_800_000;
pub(super) const PACKET: usize = 6400;
pub struct Worker {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    directory: InputDir,
}
struct InputDir(PathBuf);
impl InputDir {
    fn new(base: &Path) -> Result<Self, String> {
        let base = std::fs::canonicalize(base).map_err(|e| e.to_string())?;
        let root = base.join(format!("speech-input-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir(&root).map_err(|e| e.to_string())?;
        Ok(Self(root))
    }
}
impl Drop for InputDir {
    fn drop(&mut self) {
        if self
            .0
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|s| s.starts_with("speech-input-"))
            && std::fs::canonicalize(&self.0).is_ok_and(|p| p == self.0)
        {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
struct PacketFile(PathBuf);
impl Drop for PacketFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
impl Worker {
    pub(super) fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
    pub async fn start(installation: &Installed, ctl: &Control) -> Result<Self, String> {
        ctl.check(true)?;
        let directory = InputDir::new(
            installation
                .dir
                .parent()
                .ok_or("Missing speech model directory")?,
        )?;
        let mut cmd = Command::new(installation.dir.join("gigaam-rs.exe"));
        cmd.args(["--ipc-stdio", "--backend", "cpu", "--model-id", MODEL_ID])
            .arg("--checkpoint")
            .arg(installation.dir.join("v4_rnnt.ckpt"))
            .arg("--raw-tokenizer")
            .arg(installation.dir.join("v4_rnnt_raw_tokenizer.model"))
            .arg("--e2e-tokenizer")
            .arg(installation.dir.join("v4_rnnt_e2e_tokenizer.model"))
            .arg("--input-dir")
            .arg(&directory.0)
            .current_dir(&installation.dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            cmd.creation_flags(0x08000000);
        }
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let input = child.stdin.take().ok_or("Worker stdin unavailable")?;
        let output = BufReader::new(child.stdout.take().ok_or("Worker stdout unavailable")?);
        let mut worker = Self {
            child,
            input,
            output,
            directory,
        };
        let caps = worker.call("capabilities", json!({}), ctl, true).await?;
        let stream = &caps["gigaam_capability"]["streaming"];
        if caps["model_id"] != MODEL_ID
            || caps["gigaam_contract_version"] != 1
            || stream["pcm_format"] != "f32le"
            || stream["sample_rate_hz"] != 16000
            || stream["channels"] != 1
            || stream["max_active_streams"] != 1
            || stream["max_packet_bytes"].as_u64().unwrap_or(0) < (PACKET * 4) as u64
        {
            return Err("Worker does not support the required native streaming contract".into());
        }
        if worker
            .call("load", json!({"model_id":MODEL_ID}), ctl, true)
            .await?["loaded"]
            != true
        {
            return Err("Worker did not load GigaAM".into());
        }
        if worker.call("warmup", json!({}), ctl, true).await?["warm"] != true {
            return Err("Worker did not warm GigaAM".into());
        }
        let status = worker.call("status", json!({}), ctl, true).await?;
        if status["phase"] != "ready"
            || status["model_id"] != MODEL_ID
            || status["active_stream"] != Value::Null
        {
            return Err("Worker did not reach ready state".into());
        }
        Ok(worker)
    }
    async fn call(
        &mut self,
        command: &str,
        payload: Value,
        ctl: &Control,
        stop_cancel: bool,
    ) -> Result<Value, String> {
        ctl.check(stop_cancel)?;
        let id = uuid::Uuid::new_v4().to_string();
        let mut frame =
            serde_json::to_vec(&json!({"version":1,"id":id,"command":command,"payload":payload}))
                .map_err(|e| e.to_string())?;
        frame.push(b'\n');
        if frame.len() > MAX_FRAME {
            return Err("Oversized worker request".into());
        }
        let future = async {
            self.input
                .write_all(&frame)
                .await
                .map_err(|e| e.to_string())?;
            self.input.flush().await.map_err(|e| e.to_string())?;
            let mut line = Vec::new();
            let n = (&mut self.output)
                .take((MAX_FRAME + 1) as u64)
                .read_until(b'\n', &mut line)
                .await
                .map_err(|e| e.to_string())?;
            if n == 0 || n > MAX_FRAME || line.last() != Some(&b'\n') {
                return Err("Invalid or missing worker response".into());
            }
            let response: Value = serde_json::from_slice(&line)
                .map_err(|_| "Malformed worker response".to_owned())?;
            if response["version"] != 1 || response["id"] != id {
                return Err("Worker response correlation mismatch".into());
            }
            if response["ok"] != true {
                return Err(response["error"]
                    .as_str()
                    .unwrap_or("Native worker rejected the request")
                    .chars()
                    .take(400)
                    .collect());
            }
            Ok(response["result"].clone())
        };
        let duration = if matches!(command, "load" | "warmup") {
            Duration::from_secs(180)
        } else if command == "shutdown" {
            Duration::from_secs(2)
        } else {
            REQUEST_TIMEOUT
        };
        ctl.wait(future, stop_cancel, duration).await?
    }
    pub async fn stream(&mut self, ctl: &Control) -> Result<Utterance, String> {
        self.start_stream(ctl, true).await
    }
    pub async fn stream_continue(&mut self, ctl: &Control) -> Result<Utterance, String> {
        self.start_stream(ctl, false).await
    }
    async fn start_stream(
        &mut self,
        ctl: &Control,
        stop_cancel: bool,
    ) -> Result<Utterance, String> {
        let r = self
            .call(
                "stream_start",
                json!({"gigaam_version":1,"future_context_ms":160}),
                ctl,
                stop_cancel,
            )
            .await?;
        let id = r["stream_id"]
            .as_str()
            .filter(|s| uuid::Uuid::parse_str(s).is_ok())
            .ok_or("Missing stream ID")?
            .to_owned();
        if r["next_packet_index"] != 0 {
            return Err("Unexpected initial packet index".into());
        }
        Ok(Utterance {
            id,
            seq: 0,
            samples: 0,
        })
    }
    pub async fn push(
        &mut self,
        u: &mut Utterance,
        pcm: &[f32],
        ctl: &Control,
    ) -> Result<String, String> {
        if pcm.is_empty()
            || pcm.len() > PACKET
            || pcm.iter().any(|v| !v.is_finite())
            || u.samples + pcm.len() as u64 > MAX_SAMPLES
        {
            return Err("Invalid PCM packet or utterance limit".into());
        }
        let bytes: Vec<u8> = pcm.iter().flat_map(|f| f.to_le_bytes()).collect();
        let name = format!("packet-{}.f32", uuid::Uuid::new_v4().simple());
        let packet = PacketFile(self.directory.0.join(&name));
        std::fs::write(&packet.0, &bytes).map_err(|e| e.to_string())?;
        let response=self.call("stream_push",json!({"stream_id":u.id,"packet_index":u.seq,"input":{"file_name":name,"size_bytes":bytes.len(),"sha256":digest_hex(&bytes)}}),ctl,false).await?;
        u.samples += pcm.len() as u64;
        let delta = u.validate(&response, false)?;
        u.seq += 1;
        Ok(delta)
    }
    pub async fn finish(&mut self, u: Utterance, ctl: &Control) -> Result<String, String> {
        let r = self
            .call(
                "stream_finish",
                json!({"stream_id":u.id,"packet_index":u.seq}),
                ctl,
                false,
            )
            .await?;
        u.validate(&r, true)
    }
    pub async fn cancel_stream(&mut self, u: &Utterance) -> Result<(), String> {
        self.call(
            "stream_cancel",
            json!({"stream_id":u.id}),
            &Control::new(),
            false,
        )
        .await
        .map(|_| ())
    }
    pub async fn shutdown(mut self) {
        let _ = self
            .call("shutdown", json!({}), &Control::new(), false)
            .await;
        let _ = tokio::time::timeout(Duration::from_secs(2), self.child.wait()).await;
    }
}
pub struct Utterance {
    id: String,
    seq: u64,
    pub samples: u64,
}
impl Utterance {
    fn validate(&self, r: &Value, finished: bool) -> Result<String, String> {
        if r["gigaam_version"] != 1
            || r["stream_id"] != self.id
            || r["packet_index"] != self.seq
            || r["accepted_samples"] != self.samples
            || r["finished"] != finished
        {
            return Err("Worker stream identity, sequence or sample count changed".into());
        }
        r["heads"]["e2e"]["text"]
            .as_str()
            .map(str::to_owned)
            .ok_or("Missing E2E delta".into())
    }
}
