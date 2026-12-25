use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Breakpoint {
    pub path: String,
    pub line: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Action {
    Launch {
        program: String,
        #[serde(default)]
        args: Vec<String>,
        breakpoints: Vec<Breakpoint>,
    },
    Inspect {
        session: String,
        #[serde(default)]
        frame: u32,
    },
    Variables {
        session: String,
        stop_id: u64,
        reference: u64,
        #[serde(default)]
        start: u32,
    },
    SetBreakpoints {
        session: String,
        path: String,
        lines: Vec<u32>,
    },
    Continue {
        session: String,
        stop_id: u64,
    },
    StepOver {
        session: String,
        stop_id: u64,
    },
    Wait {
        session: String,
    },
    Terminate {
        session: String,
    },
}
impl Action {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Launch { .. } => "launch",
            Self::Inspect { .. } => "inspect",
            Self::Variables { .. } => "variables",
            Self::SetBreakpoints { .. } => "set_breakpoints",
            Self::Continue { .. } => "continue",
            Self::StepOver { .. } => "step_over",
            Self::Wait { .. } => "wait",
            Self::Terminate { .. } => "terminate",
        }
    }
    fn session(&self) -> Option<&str> {
        match self {
            Self::Launch { .. } => None,
            Self::Inspect { session, .. }
            | Self::Variables { session, .. }
            | Self::SetBreakpoints { session, .. }
            | Self::Continue { session, .. }
            | Self::StepOver { session, .. }
            | Self::Wait { session }
            | Self::Terminate { session } => Some(session),
        }
    }
}
fn executable_relative(p: &str) -> Result<(), String> {
    // Cargo's conventional target directory is allowed only as the prefix
    // of a validated executable, never as a generic protected file read.
    crate::managed_path::relative_source(p.strip_prefix("target/").unwrap_or(p))?;
    if !Path::new(p)
        .extension()
        .and_then(|v| v.to_str())
        .is_some_and(|v| v.eq_ignore_ascii_case("exe"))
    {
        return Err("DAP program must be a project-local .exe with debug symbols".into());
    }
    Ok(())
}
pub(crate) fn validate(a: &Action) -> Result<(), String> {
    let source = |p: &str| crate::managed_path::relative_source(p);
    let lines = |lines: &[u32]| -> Result<(), String> {
        if lines.len() > 32 || lines.contains(&0) {
            Err("DAP breakpoint lines are 1-based; at most 32 per request".into())
        } else {
            Ok(())
        }
    };
    if a.session()
        .is_some_and(|s| uuid::Uuid::parse_str(s).is_err())
    {
        return Err("Use the debug_session returned by launch".into());
    }
    match a {
        Action::Launch {
            program,
            args,
            breakpoints,
        } => {
            executable_relative(program)?;
            if args.len() > 32
                || args.iter().any(|a| a.len() > 4096 || a.contains('\0'))
                || args.iter().map(|a| a.len()).sum::<usize>() > 8192
            {
                return Err("DAP arguments exceed budget".into());
            }
            if breakpoints.is_empty() || breakpoints.len() > 32 {
                return Err("Launch requires 1–32 source breakpoints".into());
            }
            for b in breakpoints {
                source(&b.path)?;
                lines(&[b.line])?;
            }
        }
        Action::SetBreakpoints {
            path, lines: ls, ..
        } => {
            source(path)?;
            lines(ls)?;
        }
        Action::Inspect { frame, .. } if *frame >= 16 => {
            return Err("Inspect frame index must be 0..15".into());
        }
        Action::Variables {
            reference, start, ..
        } if *reference == 0 || *start > 100_000 => {
            return Err("Use a reference from the current stop and a bounded start index".into());
        }
        _ => {}
    }
    Ok(())
}
pub(crate) fn capabilities() -> Value {
    json!({"tool":"managed_dap","backend":"LLVM lldb-dap / lldb-vscode (Windows)","experimental":true,"project_argument":"explicit_or_selected_chat_project","profile_required":"full","requires_current_verified_owner_instruction":true,"launch_only":true,"actions":["launch","inspect","variables","set_breakpoints","continue","step_over","wait","terminate"],"line_base":1,"session_lifetime":"owner global command timeout captured at launch (0 = unlimited); assignment, steering, host profile and app close still fence it"})
}
pub(crate) type Lease = (String, String, i64);
#[cfg(windows)]
pub(crate) fn backend_bin() -> Result<PathBuf, String> {
    // Set only by the owner at app launch for the separate experiment. It is
    // deliberately not an MCP field or a project-controlled configuration.
    let path = std::env::var_os("AGENT_CHAT_EXPERIMENT_DAP_BIN")
        .map(PathBuf::from)
        .unwrap_or(
            PathBuf::from(std::env::var_os("ProgramFiles").ok_or("ProgramFiles unavailable")?)
                .join("LLVM/bin"),
        );
    let canonical = crate::project_context::canonical_directory(&path)?;
    if path != canonical {
        return Err("DAP backend directory must be canonical and local".into());
    }
    for ancestor in path.ancestors() {
        if crate::managed_path::is_link(
            &std::fs::symlink_metadata(ancestor)
                .map_err(|_| "DAP backend directory unavailable")?,
        ) {
            return Err("DAP backend directory cannot be redirected".into());
        }
    }
    Ok(path)
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::{
        collections::{BTreeMap, BTreeSet, VecDeque},
        io::{BufRead, BufReader, Read, Write},
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, AtomicUsize, Ordering},
            mpsc,
        },
        time::{Duration, Instant},
    };
    const MAX_CONTROL_EVENTS: usize = 64;
    const MAX_FRAME: usize = 1024 * 1024;
    const MAX_RESULT: usize = 48 * 1024;
    const MAX_EVENTS: usize = 32;
    const MAX_VARIABLES: usize = 64;
    fn adapter() -> Result<PathBuf, String> {
        let bin = backend_bin()?;
        for name in ["lldb-dap.exe", "lldb-vscode.exe"] {
            let exe = bin.join(name);
            if exe.is_file()
                && crate::project_context::canonical_existing(&exe)
                    .ok()
                    .as_ref()
                    == Some(&exe)
                && !crate::managed_path::is_link(
                    &std::fs::symlink_metadata(&exe).map_err(|_| "DAP adapter unavailable")?,
                )
            {
                return Ok(exe);
            }
        }
        Err("Installed LLVM lldb-dap/lldb-vscode unavailable; no download attempted".into())
    }
    fn executable(root: &Path, rel: &str) -> Result<PathBuf, String> {
        executable_relative(rel)?;
        let (base, file) = if let Some(rest) = rel.strip_prefix("target/") {
            let base = root.join("target");
            let meta = std::fs::symlink_metadata(&base)
                .map_err(|_| "Cargo target directory unavailable")?;
            if !meta.is_dir()
                || crate::managed_path::is_link(&meta)
                || crate::project_context::canonical_directory(&base)? != base
            {
                return Err("Cargo target must be an ordinary local directory".into());
            }
            (base, rest)
        } else {
            (root.to_path_buf(), rel)
        };
        let p = crate::managed_path::target_file(&base, file)?;
        let _ = crate::managed_path::checked_open(&p)?;
        Ok(p)
    }
    fn frame(r: &mut impl BufRead) -> Result<Value, String> {
        let mut length = None;
        let mut total = 0;
        loop {
            let mut line = Vec::new();
            let n = (&mut *r)
                .take(1025)
                .read_until(b'\n', &mut line)
                .map_err(|_| "DAP pipe read failed")?;
            if n == 0 || n > 1024 {
                return Err("DAP stream closed or invalid header".into());
            }
            total += n;
            if total > 4096 {
                return Err("DAP header budget exceeded".into());
            }
            if line == b"\r\n" || line == b"\n" {
                break;
            }
            let s = std::str::from_utf8(&line).map_err(|_| "DAP invalid header encoding")?;
            if let Some(v) = s.strip_prefix("Content-Length:") {
                if length.is_some() {
                    return Err("Duplicate DAP frame size".into());
                }
                length = v.trim().parse::<usize>().ok();
            }
        }
        let len = length
            .filter(|n| *n > 0 && *n <= MAX_FRAME)
            .ok_or("DAP frame exceeds budget")?;
        let mut b = vec![0; len];
        r.read_exact(&mut b).map_err(|_| "DAP incomplete frame")?;
        serde_json::from_slice(&b).map_err(|_| "Invalid DAP JSON".into())
    }
    fn bounded(s: &Value, max: usize) -> String {
        let text = s.as_str().unwrap_or("");
        let mut end = text.len().min(max);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text[..end].to_owned()
    }
    fn source_path(root: &Path, p: &Value) -> Option<String> {
        let absolute = Path::new(p.as_str()?);
        let canonical = crate::project_context::canonical_existing(absolute).ok()?;
        if canonical != absolute {
            return None;
        }
        let rel = canonical
            .strip_prefix(root)
            .ok()?
            .to_str()?
            .replace('\\', "/");
        if crate::managed_path::target_file(root, &rel).ok()? != canonical {
            return None;
        }
        Some(rel)
    }
    struct Permit(Arc<AtomicUsize>);
    impl Drop for Permit {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::AcqRel);
        }
    }
    impl Permit {
        fn acquire(count: &Arc<AtomicUsize>) -> Result<Self, String> {
            let mut n = count.load(Ordering::Acquire);
            loop {
                if n >= 4 {
                    return Err("All four experimental DAP contexts are occupied".into());
                }
                match count.compare_exchange_weak(n, n + 1, Ordering::AcqRel, Ordering::Acquire) {
                    Ok(_) => break,
                    Err(actual) => n = actual,
                }
            }
            Ok(Self(count.clone()))
        }
    }
    /// Read events continuously even while no MCP call is waiting. Output
    /// chunks are lossy/bounded with explicit counters; control transitions
    /// never silently disappear behind an output flood.
    #[derive(Default)]
    struct EventSpool {
        rows: VecDeque<Value>,
        omitted: u64,
        control_overflow: bool,
    }
    impl EventSpool {
        fn push(&mut self, mut v: Value) {
            let label = v["event"].as_str().unwrap_or("").to_owned();
            let body = &v["body"];
            if label == "output" {
                let category = body["category"].as_str().unwrap_or("");
                if !matches!(category, "stdout" | "stderr" | "console") {
                    return;
                }
                let output = body["output"].as_str().unwrap_or("");
                let truncated = output.len() > 512;
                v = json!({"type":"event","event":"output","body":{"category":category,"output":bounded(&body["output"],512),"truncated":truncated}});
                if self.rows.iter().filter(|x| x["event"] == "output").count() >= MAX_EVENTS {
                    if let Some(i) = self.rows.iter().position(|x| x["event"] == "output") {
                        self.rows.remove(i);
                        self.omitted += 1;
                    }
                }
            } else {
                v = match label.as_str() {
                    "initialized" | "continued" | "terminated" => json!({"event":label}),
                    "stopped" => {
                        json!({"event":label,"body":{"threadId":body["threadId"],"reason":bounded(&body["reason"],80)}})
                    }
                    "exited" => json!({"event":label,"body":{"exitCode":body["exitCode"]}}),
                    _ => return,
                };
                if self.rows.iter().filter(|x| x["event"] != "output").count() >= MAX_CONTROL_EVENTS
                {
                    self.control_overflow = true;
                    return;
                }
            }
            self.rows.push_back(v);
        }
    }
    #[cfg(test)]
    #[test]
    fn dap_event_spool_preserves_control_order_under_output_flood() {
        let mut s = EventSpool::default();
        for n in 0..1000 {
            if n == 20 {
                s.push(json!({"event":"stopped","body":{"threadId":8,"reason":"breakpoint"}}));
            }
            if n == 80 {
                s.push(json!({"event":"continued"}));
            }
            s.push(json!({"event":"output","body":{"category":"stdout","output":"x".repeat(900)}}));
        }
        s.push(json!({"event":"exited","body":{"exitCode":0}}));
        assert_eq!(s.rows.len(), MAX_EVENTS + 3);
        assert_eq!(s.omitted, 1000 - MAX_EVENTS as u64);
        assert_eq!(
            s.rows
                .iter()
                .filter(|v| v["event"] != "output")
                .map(|v| v["event"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["stopped", "continued", "exited"]
        );
        assert!(
            s.rows
                .iter()
                .filter(|v| v["event"] == "output")
                .all(|v| v["body"]["output"].as_str().unwrap().len() == 512
                    && v["body"]["truncated"] == true)
        );
        assert!(!s.control_overflow);
    }
    fn lifetime_expired(limit: u64, age: Duration) -> bool {
        limit != 0 && age >= Duration::from_secs(limit)
    }
    #[cfg(test)]
    #[test]
    fn dap_lifetime_respects_captured_owner_limit_and_unlimited() {
        assert!(!lifetime_expired(600, Duration::from_secs(599)));
        assert!(lifetime_expired(600, Duration::from_secs(600)));
        assert!(!lifetime_expired(0, Duration::from_secs(86400)));
    }
    struct Session {
        _permit: Permit,
        backend: String,
        backend_version: Option<String>,
        child: crate::windows_pty::Child,
        tx: mpsc::SyncSender<Value>,
        rx: mpsc::Receiver<Result<Value, String>>,
        spool: Arc<Mutex<EventSpool>>,
        max_seconds: u64,
        id: String,
        root: PathBuf,
        created: Instant,
        seq: u64,
        state: &'static str,
        thread: Option<u64>,
        stop_id: u64,
        references: BTreeSet<u64>,
        events: Vec<Value>,
        omitted_events: u64,
        initialized: bool,
        exit_code: Option<i64>,
    }
    impl Session {
        fn spawn(
            root: &Path,
            permit: Permit,
            max_seconds: u64,
            admit: impl FnOnce() -> Result<(), String>,
        ) -> Result<Self, String> {
            let exe = adapter()?;
            // Never load the adapter itself from a task-controlled project or cwd.
            let mut cmd = std::process::Command::new(&exe);
            cmd.current_dir(exe.parent().ok_or("Missing LLVM installation directory")?);
            let (child, mut input, out, mut err) = crate::windows_pty::spawn_pipes(&cmd, admit)?;
            let (tx, reader) = mpsc::sync_channel::<Value>(8);
            let (writer, rx) = mpsc::sync_channel(16);
            let spool = Arc::new(Mutex::new(EventSpool::default()));
            let event_sink = spool.clone();
            std::thread::spawn(move || {
                while let Ok(v) = reader.recv() {
                    let Ok(data) = serde_json::to_vec(&v) else {
                        break;
                    };
                    if write!(input, "Content-Length: {}\r\n\r\n", data.len())
                        .and_then(|_| input.write_all(&data))
                        .and_then(|_| input.flush())
                        .is_err()
                    {
                        break;
                    }
                }
            });
            std::thread::spawn(move || {
                let mut buf = BufReader::new(out);
                loop {
                    let v = frame(&mut buf);
                    match v {
                        Ok(v) if v["type"] == "event" => event_sink.lock().unwrap().push(v),
                        v => {
                            let end = v.is_err();
                            if writer.send(v).is_err() || end {
                                break;
                            }
                        }
                    }
                }
            });
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut err, &mut std::io::sink());
            });
            Ok(Self {
                _permit: permit,
                backend: exe
                    .file_stem()
                    .and_then(|v| v.to_str())
                    .unwrap_or("lldb")
                    .to_owned(),
                backend_version: None,
                child,
                tx,
                rx,
                spool,
                max_seconds,
                id: uuid::Uuid::new_v4().to_string(),
                root: root.to_path_buf(),
                created: Instant::now(),
                seq: 0,
                state: "starting",
                thread: None,
                stop_id: 0,
                references: BTreeSet::new(),
                events: vec![],
                omitted_events: 0,
                initialized: false,
                exit_code: None,
            })
        }
        fn event(&mut self, v: Value) -> Result<(), String> {
            let e = v["event"].as_str().unwrap_or("");
            let b = &v["body"];
            let result = match e {
                "initialized" => {
                    self.initialized = true;
                    None
                }
                "stopped" => {
                    self.state = "stopped";
                    self.thread = b["threadId"].as_u64();
                    self.stop_id += 1;
                    self.references.clear();
                    Some(
                        json!({"event":e,"reason":bounded(&b["reason"],80),"stop_id":self.stop_id}),
                    )
                }
                "continued" => {
                    self.state = "running";
                    self.thread = None;
                    self.references.clear();
                    Some(json!({"event":e}))
                }
                "exited" => {
                    self.exit_code = b["exitCode"].as_i64();
                    self.state = "exited";
                    self.thread = None;
                    self.references.clear();
                    Some(json!({"event":e,"exit_code":self.exit_code}))
                }
                "terminated" => {
                    self.state = "terminated";
                    self.thread = None;
                    self.references.clear();
                    Some(json!({"event":e}))
                }
                "output" => {
                    let category = b["category"].as_str().unwrap_or("");
                    let text = b["output"].as_str().unwrap_or("");
                    // LLVM versions differ: newer ones may emit target stdout as
                    // console. Preserve that category, but do not expose routine
                    // debugger startup banners, absolute executable paths or PIDs.
                    if category == "console"
                        && (text.starts_with("To get started with the debug console")
                            || text
                                .starts_with("For more information visit https://lldb.llvm.org/")
                            || text.starts_with("Running initCommands:")
                            || text.starts_with("(lldb) settings set target.load-")
                            || text.starts_with("Executable binary set to ")
                            || text.starts_with("Attached to process ")
                            || (text.starts_with("Process ")
                                && text.contains(" exited with status = ")))
                    {
                        None
                    } else if matches!(category, "stdout" | "stderr" | "console") {
                        Some(
                            json!({"event":e,"category":category,"text":bounded(&b["output"],512),"truncated":b["truncated"]==true||b["output"].as_str().is_some_and(|v|v.len()>512)}),
                        )
                    } else {
                        None
                    }
                }
                // No host PID or arbitrary adapter statistics in the model result.
                _ => None,
            };
            if let Some(v) = result {
                if self.events.len() >= MAX_EVENTS + MAX_CONTROL_EVENTS {
                    if let Some(i) = self.events.iter().position(|x| x["event"] == "output") {
                        self.events.remove(i);
                        self.omitted_events += 1;
                    } else {
                        return Err("DAP control event result budget exceeded; process state no longer certain".into());
                    }
                } else if v["event"] == "output"
                    && self
                        .events
                        .iter()
                        .filter(|x| x["event"] == "output")
                        .count()
                        >= MAX_EVENTS
                {
                    if let Some(i) = self.events.iter().position(|x| x["event"] == "output") {
                        self.events.remove(i);
                        self.omitted_events += 1;
                    }
                }
                self.events.push(v);
            }
            Ok(())
        }
        fn send(&mut self, v: Value) -> Result<(), String> {
            self.tx
                .try_send(v)
                .map_err(|_| "DAP writer unavailable or backpressured".into())
        }
        fn expired(&self) -> bool {
            lifetime_expired(self.max_seconds, self.created.elapsed())
        }
        fn drain_events(&mut self) -> Result<(), String> {
            let pending = { std::mem::take(&mut *self.spool.lock().unwrap()) };
            if pending.control_overflow {
                return Err(
                    "DAP control event budget exceeded; process state no longer certain".into(),
                );
            }
            self.omitted_events = self.omitted_events.saturating_add(pending.omitted);
            for v in pending.rows {
                self.event(v)?;
            }
            Ok(())
        }
        fn drain(&mut self) -> Result<(), String> {
            self.drain_events()?;
            for _ in 0..64 {
                match self.rx.try_recv() {
                    Ok(Ok(_)) => return Err("Unsolicited DAP message".into()),
                    Ok(Err(e)) => {
                        if matches!(self.state, "exited" | "terminated") {
                            return Ok(());
                        } else {
                            return Err(e);
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => return Ok(()),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        return if matches!(self.state, "exited" | "terminated") {
                            Ok(())
                        } else {
                            Err("DAP adapter disconnected".into())
                        };
                    }
                }
            }
            Ok(())
        }
        fn add_reference(&mut self, r: u64) -> Result<(), String> {
            if r != 0 {
                if self.references.len() >= 1024 && !self.references.contains(&r) {
                    return Err("DAP variable reference budget exceeded; inspect a new stop".into());
                }
                self.references.insert(r);
            }
            Ok(())
        }
    }
    struct Rpc<'a, F: FnMut() -> Result<(), String>> {
        s: &'a mut Session,
        admit: &'a mut F,
        cancel: &'a AtomicBool,
        closed: &'a AtomicBool,
        deadline: Instant,
        last_check: Instant,
        launch_pending: Option<u64>,
    }
    impl<F: FnMut() -> Result<(), String>> Rpc<'_, F> {
        fn check(&mut self) -> Result<(), String> {
            if self.cancel.load(Ordering::Acquire) || self.closed.load(Ordering::Acquire) {
                return Err("CANCELLED_DEBUGGER".into());
            }
            if self.s.expired() || Instant::now() >= self.deadline {
                return Err("DAP request/session deadline exceeded".into());
            }
            if self.last_check.elapsed() >= Duration::from_millis(100) {
                (self.admit)()?;
                self.last_check = Instant::now();
            }
            Ok(())
        }
        fn recv(&mut self) -> Result<Option<Value>, String> {
            self.check()?;
            self.s.drain_events()?;
            let next = self.s.rx.recv_timeout(Duration::from_millis(25));
            // The producer records events before dispatching any subsequent
            // response, so capture state before returning a completed request.
            self.s.drain_events()?;
            match next {
                Ok(Ok(v)) if v["type"] == "request" => {
                    Err("DAP reverse requests (including runInTerminal) are not supported".into())
                }
                Ok(v) => v.map(Some),
                Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
                Err(_) => Err("DAP adapter disconnected".into()),
            }
        }
        fn send_request(&mut self, command: &str, args: Value) -> Result<u64, String> {
            self.check()?;
            (self.admit)()?;
            self.s.seq += 1;
            let seq = self.s.seq;
            self.s
                .send(json!({"seq":seq,"type":"request","command":command,"arguments":args}))?;
            Ok(seq)
        }
        fn response(v: Value, seq: u64, command: &str) -> Result<Value, String> {
            if v["type"] != "response" || v["request_seq"] != seq || v["command"] != command {
                return Err("Mismatched DAP response".into());
            }
            if v["success"] != true {
                return Err(format!(
                    "DAP {command} failed: {}",
                    bounded(&v["message"], 300)
                ));
            }
            Ok(v["body"].clone())
        }
        fn launch_response(&mut self, v: Value) -> Result<(), String> {
            let seq = self.launch_pending.ok_or("Unexpected launch response")?;
            Self::response(v, seq, "launch")?;
            self.launch_pending = None;
            Ok(())
        }
        fn await_response(&mut self, seq: u64, command: &str) -> Result<Value, String> {
            loop {
                if let Some(v) = self.recv()? {
                    if self
                        .launch_pending
                        .is_some_and(|p| p != seq && v["request_seq"] == p)
                    {
                        self.launch_response(v)?;
                        continue;
                    }
                    return Self::response(v, seq, command);
                }
            }
        }
        fn call(&mut self, command: &str, args: Value) -> Result<Value, String> {
            let seq = self.send_request(command, args)?;
            self.await_response(seq, command)
        }
        fn wait_state(&mut self, ms: u64) -> Result<(), String> {
            let stop = (Instant::now() + Duration::from_millis(ms)).min(self.deadline);
            while matches!(self.s.state, "running" | "exited") && Instant::now() < stop {
                if self.recv()?.is_some() {
                    return Err("Unexpected DAP response during event wait".into());
                }
            }
            Ok(())
        }
        fn set_breakpoints(&mut self, path: &str, lines: &[u32]) -> Result<Value, String> {
            let p = crate::managed_path::target_file(&self.s.root, path)?;
            let rows=self.call("setBreakpoints",json!({"source":{"path":p},"breakpoints":lines.iter().map(|n|json!({"line":n})).collect::<Vec<_>>()}))?;
            Ok(
                json!({"path":path,"breakpoints":rows["breakpoints"].as_array().ok_or("Missing breakpoint response")?.iter().take(32).map(|v|json!({"id":v["id"],"line":v["line"],"verified":v["verified"],"message":bounded(&v["message"],200)})).collect::<Vec<_>>() }),
            )
        }
        fn vars(&mut self, r: u64, start: u32) -> Result<Value, String> {
            if !self.s.references.contains(&r) {
                return Err("Unknown variable reference for current stop".into());
            }
            let result = self.call(
                "variables",
                json!({"variablesReference":r,"start":start,"count":MAX_VARIABLES}),
            )?;
            let rows = result["variables"]
                .as_array()
                .ok_or("DAP variables unavailable")?;
            let mut values = Vec::new();
            for v in rows.iter().take(MAX_VARIABLES) {
                let next = v["variablesReference"].as_u64().unwrap_or(0);
                let row = json!({"name":bounded(&v["name"],128),"type":bounded(&v["type"],128),"value":bounded(&v["value"],384),"reference":next,"indexed":v["indexedVariables"],"named":v["namedVariables"],"value_truncated":v["value"].as_str().is_some_and(|x|x.len()>384)});
                if serde_json::to_vec(&values)
                    .map_or(true, |x| x.len() + row.to_string().len() > 8192)
                {
                    break;
                }
                self.s.add_reference(next)?;
                values.push(row);
            }
            let more = values.len() < rows.len() || rows.len() >= MAX_VARIABLES;
            let next = more.then_some(start as usize + values.len());
            Ok(
                json!({"variables":values,"start":start,"backend_returned":rows.len(),"possibly_more":more,"next_start":next}),
            )
        }
        fn inspect(&mut self, index: u32) -> Result<Value, String> {
            if self.s.state != "stopped" {
                return Err("DAP process is not stopped; wait for a breakpoint".into());
            }
            let tid = self.s.thread.ok_or("Stopped DAP event has no thread")?;
            let stack = self.call(
                "stackTrace",
                json!({"threadId":tid,"startFrame":0,"levels":16}),
            )?;
            let frames = stack["stackFrames"]
                .as_array()
                .ok_or("DAP stack unavailable")?;
            let selected = frames.get(index as usize).ok_or("Frame not available")?;
            let frame_id = selected["id"].as_u64().ok_or("Frame ID unavailable")?;
            let rows=frames.iter().take(16).enumerate().map(|(i,f)|json!({"index":i,"name":bounded(&f["name"],200),"path":source_path(&self.s.root,&f["source"]["path"]),"line":f["line"],"column":f["column"]})).collect::<Vec<_>>();
            let scopes = self.call("scopes", json!({"frameId":frame_id}))?;
            let mut local = Vec::new();
            for scope in scopes["scopes"]
                .as_array()
                .ok_or("DAP scopes unavailable")?
                .iter()
                .take(8)
            {
                if !matches!(
                    scope["presentationHint"].as_str(),
                    Some("locals" | "arguments")
                ) && !matches!(scope["name"].as_str(), Some("Locals" | "Arguments"))
                {
                    continue;
                }
                if let Some(r) = scope["variablesReference"].as_u64().filter(|v| *v != 0) {
                    self.s.add_reference(r)?;
                    local.push(json!({"name":bounded(&scope["name"],60),"reference":r,"values":self.vars(r,0)?}));
                }
            }
            Ok(
                json!({"stack":rows,"total_frames":stack["totalFrames"],"selected_frame":index,"locals":local,"stop_id":self.s.stop_id}),
            )
        }
        fn action(&mut self, a: &Action, wait_ms: u64) -> Result<Value, String> {
            self.s.drain()?;
            match a {
                Action::Launch {
                    program,
                    args,
                    breakpoints,
                } => {
                    let program = executable(&self.s.root, program)?;
                    for bp in breakpoints {
                        crate::managed_path::target_file(&self.s.root, &bp.path)?;
                    }
                    let cap=self.call("initialize",json!({"adapterID":"lldb","linesStartAt1":true,"columnsStartAt1":true,"pathFormat":"path","supportsRunInTerminalRequest":false,"supportsVariablePaging":true}))?;
                    self.s.backend_version = cap["$__lldb_version"]
                        .as_str()
                        .map(|s| s.lines().next().unwrap_or("").chars().take(200).collect());
                    if cap["supportsConfigurationDoneRequest"] != true {
                        return Err("DAP adapter lacks configurationDone capability".into());
                    }
                    // Never accept user debugger commands, attach PID, terminal reverse
                    // request, expression evaluation, or arbitrary configuration.
                    // DAP permits launch completion to be delayed until after
                    // initialized/setBreakpoints/configurationDone (LLVM 22).
                    // Older LLVM 17 responds first; accept either exact order.
                    self.launch_pending=Some(self.send_request("launch",json!({"program":program,"cwd":self.s.root,"args":args,"stopOnEntry":false,"initCommands":["settings set target.load-script-from-symbol-file false","settings set target.load-cwd-lldbinit false"]}))?);
                    while !self.s.initialized {
                        if let Some(v) = self.recv()? {
                            self.launch_response(v)?;
                        }
                    }

                    let mut groups = BTreeMap::<String, Vec<u32>>::new();
                    for b in breakpoints {
                        groups.entry(b.path.clone()).or_default().push(b.line);
                    }
                    let mut verified = vec![];
                    for (p, l) in groups {
                        verified.push(self.set_breakpoints(&p, &l)?);
                    }
                    if !verified.iter().any(|v| {
                        v["breakpoints"]
                            .as_array()
                            .is_some_and(|rows| rows.iter().any(|r| r["verified"] == true))
                    }) {
                        return Err("No breakpoint verified; ensure matching debug symbols".into());
                    }
                    self.s.state = "running";
                    self.call("configurationDone", json!({}))?;
                    if let Some(seq) = self.launch_pending.take() {
                        self.await_response(seq, "launch")?;
                    }
                    self.wait_state(wait_ms)?;
                    let snapshot = if self.s.state == "stopped" {
                        Some(self.inspect(0)?)
                    } else {
                        None
                    };
                    Ok(json!({"breakpoints":verified,"snapshot":snapshot}))
                }
                Action::Inspect { frame, .. } => self.inspect(*frame),
                Action::Variables {
                    stop_id,
                    reference,
                    start,
                    ..
                } => {
                    if self.s.state != "stopped" || self.s.stop_id != *stop_id {
                        return Err("Stale DAP stop; inspect current stopped state".into());
                    }
                    self.vars(*reference, *start)
                }
                Action::SetBreakpoints { path, lines, .. } => self.set_breakpoints(path, lines),
                Action::Continue { stop_id, .. } | Action::StepOver { stop_id, .. } => {
                    if self.s.state != "stopped" || self.s.stop_id != *stop_id {
                        return Err("Stale DAP stop; no resume sent".into());
                    }
                    let thread = self.s.thread.ok_or("No stopped thread")?;
                    self.s.state = "running";
                    self.s.thread = None;
                    self.s.references.clear();
                    self.call(
                        if matches!(a, Action::Continue { .. }) {
                            "continue"
                        } else {
                            "next"
                        },
                        json!({"threadId":thread}),
                    )?;
                    self.wait_state(wait_ms)?;
                    let snapshot = if self.s.state == "stopped" {
                        Some(self.inspect(0)?)
                    } else {
                        None
                    };
                    Ok(json!({"snapshot":snapshot}))
                }
                Action::Wait { .. } => {
                    self.wait_state(wait_ms)?;
                    let snapshot = if self.s.state == "stopped" {
                        Some(self.inspect(0)?)
                    } else {
                        None
                    };
                    Ok(json!({"snapshot":snapshot}))
                }
                Action::Terminate { .. } => {
                    self.call("disconnect", json!({"terminateDebuggee":true}))?;
                    self.s.state = "terminated";
                    Ok(json!({}))
                }
            }
        }
    }
    struct Resident {
        key: String,
        mid: i64,
        park: String,
        session: Session,
    }
    #[derive(Default)]
    pub(crate) struct Pool {
        idle: Mutex<Vec<Resident>>,
        closed: AtomicBool,
        active: Arc<AtomicUsize>,
        #[cfg(test)]
        confirmed_stops: AtomicUsize,
    }
    impl Pool {
        #[cfg(test)]
        pub(crate) fn active_count(&self) -> usize {
            self.active.load(Ordering::Acquire)
        }
        #[cfg(test)]
        pub(crate) fn confirmed_stops(&self) -> usize {
            self.confirmed_stops.load(Ordering::Acquire)
        }
        fn stop_resident(&self, session: Session) {
            let confirmed = session.child.stop().0;
            #[cfg(test)]
            if confirmed {
                self.confirmed_stops.fetch_add(1, Ordering::Relaxed);
            }
            if !confirmed {
                eprintln!(
                    "DAP resident process stop could not be confirmed; closing owned Job handle"
                );
            }
            drop(session);
        }
        pub(crate) fn shutdown(&self) {
            self.closed.store(true, Ordering::Release);
            for e in std::mem::take(&mut *self.idle.lock().unwrap()) {
                self.stop_resident(e.session);
            }
        }
        pub(crate) fn lease_alive(&self, park: &str) -> bool {
            self.idle.lock().unwrap().iter().any(|v| {
                v.park == park && !v.session.expired() && v.session.child.try_wait() == Ok(None)
            })
        }
        pub(crate) fn expire(&self, park: &str) {
            let removed = {
                let mut p = self.idle.lock().unwrap();
                p.iter()
                    .position(|v| v.park == park)
                    .map(|i| p.swap_remove(i))
            };
            if let Some(v) = removed {
                self.stop_resident(v.session);
            }
        }
        pub(crate) fn run(
            &self,
            key: &str,
            mid: i64,
            root: &Path,
            action: &Action,
            timeout: u64,
            wait_ms: u64,
            launch_limit_seconds: u64,
            cancel: &AtomicBool,
            admit: &mut impl FnMut() -> Result<(), String>,
            prior_valid: impl Fn(i64, &str) -> bool,
        ) -> Result<(String, Option<Lease>), String> {
            validate(action)?;
            admit()?;
            crate::managed_path::check_root(root)?;
            if self.closed.load(Ordering::Acquire) {
                return Err("Agent Chat closing".into());
            }
            let start = Instant::now();
            let deadline = start + Duration::from_secs(timeout);
            let mut session = if let Some(id) = action.session() {
                let resident = {
                    let mut p = self.idle.lock().unwrap();
                    let i = p
                        .iter()
                        .position(|v| v.key == key && v.session.id == id && v.session.root == root)
                        .ok_or("No authorized live DAP session; launch a new diagnostic process")?;
                    let s = &p[i].session;
                    match action {
                        Action::Continue { stop_id, .. } | Action::StepOver { stop_id, .. }
                            if s.state != "stopped" || s.stop_id != *stop_id =>
                        {
                            return Err("Stale DAP stop; no resume sent".into());
                        }
                        Action::Variables {
                            stop_id, reference, ..
                        } if s.state != "stopped"
                            || s.stop_id != *stop_id
                            || !s.references.contains(reference) =>
                        {
                            return Err("Stale stop or variable reference; no request sent".into());
                        }
                        Action::Inspect { .. } if s.state != "stopped" => {
                            return Err("Use wait to receive the next stopped event".into());
                        }
                        Action::SetBreakpoints { path, .. } => {
                            crate::managed_path::target_file(root, path)?;
                        }
                        _ => {}
                    }
                    p.swap_remove(i)
                };
                if resident.session.expired()
                    || !prior_valid(resident.mid, key)
                    || resident.session.child.try_wait() != Ok(None)
                {
                    let _ = resident.session.child.stop();
                    return Err("DAP session expired or its authorized route changed".into());
                }
                resident.session
            } else {
                // Same assignment uses one live debugger. Explicit terminate first.
                if self.idle.lock().unwrap().iter().any(|v| v.key == key) {
                    return Err("This assignment has a live DAP session; terminate it before launching another".into());
                }
                if self.idle.lock().unwrap().len() >= 4 {
                    return Err("All four experimental DAP contexts are occupied".into());
                }
                Session::spawn(
                    root,
                    Permit::acquire(&self.active)?,
                    launch_limit_seconds,
                    || {
                        if cancel.load(Ordering::Acquire) {
                            return Err("CANCELLED_BEFORE_START".into());
                        }
                        admit()
                    },
                )?
            };
            let result = {
                let mut rpc = Rpc {
                    s: &mut session,
                    admit,
                    cancel,
                    closed: &self.closed,
                    deadline,
                    last_check: Instant::now(),
                    launch_pending: None,
                };
                rpc.action(action, wait_ms)
            };
            if result.is_err()
                || cancel.load(Ordering::Acquire)
                || self.closed.load(Ordering::Acquire)
            {
                let confirmed = session.child.stop().0;
                if !confirmed {
                    return Err(
                        "DAP process tree stop could not be confirmed; effects may be unknown"
                            .into(),
                    );
                }
                return if cancel.load(Ordering::Acquire) || self.closed.load(Ordering::Acquire) {
                    Err("CANCELLED_DEBUGGER".into())
                } else {
                    result.and(Err("CANCELLED_DEBUGGER".into()))
                };
            }
            let mut body = result?;
            if let Err(e) = admit() {
                if !session.child.stop().0 {
                    return Err(
                        "DAP process tree stop could not be confirmed; effects may be unknown"
                            .into(),
                    );
                }
                return Err(e);
            }
            let ending = matches!(session.state, "exited" | "terminated");
            body["debug_session"] = json!(session.id);
            body["state"] = json!(session.state);
            body["stop_id"] = json!(session.stop_id);
            body["exit_code"] = json!(session.exit_code);
            body["events"] = json!(session.events);
            body["omitted_events"] = json!(session.omitted_events);
            body["elapsed_ms"] = json!(start.elapsed().as_millis());
            body["backend"] = json!(session.backend);
            body["backend_version"] = json!(session.backend_version);
            body["limits"] = json!({"locals_only":true,"source_paths_project_only":true,"no_evaluate":true,"owner_session_timeout_seconds":session.max_seconds});
            let data = loop {
                let data =
                    serde_json::to_string(&body).map_err(|_| "DAP output serialization failed")?;
                if data.len() <= MAX_RESULT {
                    break data;
                }
                let Some(events) = body["events"].as_array_mut() else {
                    unreachable!()
                };
                if let Some(i) = events.iter().position(|v| v["event"] == "output") {
                    events.remove(i);
                    body["omitted_events"] =
                        json!(body["omitted_events"].as_u64().unwrap_or(0) + 1);
                } else {
                    let _ = session.child.stop();
                    return Err("DAP result exceeds bounded output budget; session closed".into());
                }
            };
            if ending {
                let confirmed = session.child.stop().0;
                if !confirmed {
                    return Err(
                        "DAP process tree stop could not be confirmed; effects may be unknown"
                            .into(),
                    );
                }
                return Ok((data, None));
            }
            session.events.clear();
            session.omitted_events = 0;
            let park = uuid::Uuid::new_v4().to_string();
            let lease = (park.clone(), key.to_owned(), mid);
            let mut p = self.idle.lock().unwrap();
            if self.closed.load(Ordering::Acquire) || p.len() >= 4 {
                drop(p);
                let _ = session.child.stop();
                return Err("DAP session cannot be retained; terminated".into());
            }
            p.push(Resident {
                key: key.to_owned(),
                mid,
                park,
                session,
            });
            Ok((data, Some(lease)))
        }
    }
}
#[cfg(windows)]
pub(crate) use native::Pool;
#[cfg(not(windows))]
#[derive(Default)]
pub(crate) struct Pool;
#[cfg(not(windows))]
impl Pool {
    pub(crate) fn shutdown(&self) {}
    pub(crate) fn lease_alive(&self, _: &str) -> bool {
        false
    }
    pub(crate) fn expire(&self, _: &str) {}
    pub(crate) fn run(
        &self,
        _: &str,
        _: i64,
        _: &Path,
        _: &Action,
        _: u64,
        _: u64,
        _: u64,
        _: &std::sync::atomic::AtomicBool,
        _: &mut impl FnMut() -> Result<(), String>,
        _: impl Fn(i64, &str) -> bool,
    ) -> Result<(String, Option<Lease>), String> {
        Err("DAP requires Windows LLVM".into())
    }
}
pub(crate) fn action_schema() -> Value {
    let session = json!({"type":"string","description":"debug_session returned by launch"});
    let stop = json!({"type":"integer","minimum":1,"description":"Exact current stop_id from last result"});
    let line =
        json!({"type":"integer","minimum":1,"description":"1-based source line (unlike LSP)"});
    let path = json!({"type":"string","description":"Canonical project-relative path, / separators","minLength":1});
    let mut variants = Vec::new();
    let mut add = |kind: &str, required: &[&str], mut properties: Value| {
        properties["kind"] = json!({"const":kind});
        let mut fields = vec!["kind"];
        fields.extend_from_slice(required);
        variants.push(json!({"type":"object","additionalProperties":false,"required":fields,"properties":properties}));
    };
    add(
        "launch",
        &["program", "breakpoints"],
        json!({"program":{"type":"string","minLength":1,"description":"Project-local EXE; conventional target/debug/*.exe accepted"},"args":{"type":"array","maxItems":32,"items":{"type":"string","maxLength":4096}},"breakpoints":{"type":"array","minItems":1,"maxItems":32,"items":{"type":"object","required":["path","line"],"additionalProperties":false,"properties":{"path":path,"line":line}}}}),
    );
    add(
        "inspect",
        &["session"],
        json!({"session":session,"frame":{"type":"integer","minimum":0,"maximum":15,"default":0}}),
    );
    add(
        "variables",
        &["session", "stop_id", "reference"],
        json!({"session":session,"stop_id":stop,"reference":{"type":"integer","minimum":1},"start":{"type":"integer","minimum":0,"maximum":100000,"default":0}}),
    );
    add(
        "set_breakpoints",
        &["session", "path", "lines"],
        json!({"session":session,"path":path,"lines":{"type":"array","maxItems":32,"items":line}}),
    );
    for kind in ["continue", "step_over"] {
        add(
            kind,
            &["session", "stop_id"],
            json!({"session":session,"stop_id":stop}),
        );
    }
    for kind in ["wait", "terminate"] {
        add(kind, &["session"], json!({"session":session}));
    }
    json!({"oneOf":variants})
}
