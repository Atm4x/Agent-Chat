use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, io::Read, path::{Path, PathBuf, Component}, process::{Command, Stdio}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}};

pub(crate) fn unix_ms() -> i64 {
    i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis()).unwrap_or(i64::MAX)
}

#[derive(Clone, Copy)]
pub(crate) struct ProcessMark {
    pub(crate) mono: Instant,
    pub(crate) unix_ms: i64,
}
impl ProcessMark {
    fn now() -> Self {
        Self { mono: Instant::now(), unix_ms: unix_ms() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag="kind", rename_all="snake_case", deny_unknown_fields)]
pub enum Operation { CodeMode { cell_id: String, code_bytes: usize }, Coding { tool: crate::coding::Tool }, GitStatus, GitFetchOrigin, DeleteFile { path: String }, ReadFile { path: String }, ReadFiles { files: Vec<crate::file_read::ReadSpec> }, ApplyPatch { patch: String }, RestoreCheckpoint { checkpoint_id: i64 }, Terminal { backend: crate::terminal::Backend, command: String, timeout_seconds: u64 } }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    pub operation: Operation, pub root: String, pub status: String, pub expires_at: u64,
    pub stdout: String, pub stderr: String, pub exit_code: Option<i32>, pub elapsed_ms: Option<u64>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub output: Option<OutputSummary>,
    #[serde(default, skip_serializing_if="std::ops::Not::not")]
    pub cancel_requested: bool,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub trace: Option<ToolTrace>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub diagnostics:Vec<crate::compiler_diagnostics::Diagnostic>,
}

/// Added only by the actual router; no tool input can supply this provenance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolTrace {
    pub parent_message_id: i64,
    pub invocation: u64,
}
impl Call {
    pub fn in_flight(&self) -> bool {
        matches!(self.status.as_str(), "pending" | "queued" | "running")
    }
    /// OS exit is evidence only for a real process, not for a file or MCP operation.
    pub fn process_exit_code(&self) -> Option<i32> {
        self.operation.captures_process_output().then_some(self.exit_code).flatten()
    }
    pub fn failure_code(&self) -> Option<&'static str> { self.failure_code_with(&self.stderr) }
    pub(crate) fn failure_code_with(&self, detail:&str) -> Option<&'static str> {
        match self.status.as_str() {
            "expired" if detail.starts_with("STEERING_REQUIRED") => Some("steering_required"),
            "expired" => Some("not_run"),
            "interrupted" => Some("interrupted"),
            "denied" => Some("access_denied"),
            "cancelled" => Some("cancelled"),
            "unknown" => Some("unknown_outcome"),
            "failed" if self.process_exit_code().is_some() => Some("process_exit"),
            "failed" if matches!(self.operation,Operation::Coding{tool:crate::coding::Tool::ListDir{..}})
                && detail.starts_with(crate::managed_path::DIRECTORY_NOT_FOUND) => Some("directory_not_found"),
            "failed" if matches!(self.operation, Operation::Coding { tool: crate::coding::Tool::Mcp { .. } }) => Some("mcp_error"),
            "failed" => Some("tool_failed"),
            _ => None,
        }
    }
}
impl Operation {
    pub(crate) fn captures_process_output(&self)->bool{matches!(self,Self::Coding{tool:crate::coding::Tool::ExecCommand{..}}|Self::Terminal{..}|Self::GitStatus|Self::GitFetchOrigin)}
    pub fn supports_running_cancel(&self)->bool{
        if matches!(self,Self::CodeMode{..}){return true;}
        if matches!(self,Self::Coding{tool:crate::coding::Tool::Lsp{..}|crate::coding::Tool::Dap{..}}){return cfg!(windows);}
        if !self.captures_process_output(){return false;}
        #[cfg(unix)] { true }
        #[cfg(windows)] {
            if matches!(self,Self::Coding{tool:crate::coding::Tool::ExecCommand{terminal_size:Some(_),..}}){
                return crate::windows_pty::available();
            }
            if matches!(self,Self::Coding{tool:crate::coding::Tool::ExecCommand{..}}){return true;}
            crate::windows_process::enabled()&&!matches!(self,Self::Terminal{backend:crate::terminal::Backend::Wsl,..})
        }
        #[cfg(not(any(unix,windows)))] { false }
    }
    pub fn read_only(&self)->bool{match self{Self::CodeMode{..}=>true,Self::Coding{tool}=>tool.read_only(),Self::ReadFile{..}|Self::ReadFiles{..}=>true,_=>false}}
    pub fn display(&self) -> String { match self { Self::CodeMode{..}=>"Code Mode".into(),Self::Coding{tool}=>tool.label(),Self::GitStatus=>"git status --short".into(),Self::GitFetchOrigin=>"git fetch --no-recurse-submodules origin".into(),Self::DeleteFile{path}=>format!("Remove file: {path}"),Self::ReadFile{path}=>format!("Read file: {path}"),Self::ReadFiles{files}=>if let [file]=files.as_slice(){format!("Read {}",file.label())}else{format!("Read {} files",files.len())},Self::ApplyPatch{patch}=>format!("Apply patch · {} bytes",patch.len()),Self::RestoreCheckpoint{checkpoint_id}=>format!("Restore checkpoint #{checkpoint_id}"),Self::Terminal{backend,command,..}=>{let first=command.lines().next().unwrap_or_default();let short:String=first.chars().take(100).collect();format!("{} · {}{}",backend.label(),short,if first.chars().count()>100||command.contains('\n'){"…"}else{""})} } }
    pub fn validate(&self)->Result<(),String>{match self{Self::CodeMode{..}=>return Err("Code Mode observations cannot be submitted as tools".into()),Self::DeleteFile{path}|Self::ReadFile{path}=>{relative(path)?;},Self::ReadFiles{files}=>crate::file_read::validate(files)?,Self::ApplyPatch{patch}=>crate::patch::validate(patch)?,Self::RestoreCheckpoint{checkpoint_id} if *checkpoint_id<=0=>return Err("Invalid checkpoint ID".into()),Self::Terminal{command,timeout_seconds,..}=>crate::terminal::validate(command,*timeout_seconds)?,_=>{}} Ok(())}
}
pub(crate) fn relative(path:&str)->Result<&Path,String>{
    if crate::navigation::relative_path(path).as_deref()!=Some(path)||path.is_empty()||path.len()>1024||path.contains(['\\',':','\0'])||path.chars().any(|c|c.is_control())||path.split('/').any(|p|p.is_empty()||p=="."||p==".."||p.eq_ignore_ascii_case(".git")||p.ends_with(['.',' '])||p.contains(['<','>','|','?','*','"'])) {return Err("Use a regular project-relative path with / separators".into());}
    let p=Path::new(path); if p.components().any(|c|!matches!(c,Component::Normal(_))){return Err("Path escapes project".into());} Ok(p)
}
pub(crate) fn file_target(root:&Path,path:&str)->Result<PathBuf,String>{
    let mut target=root.to_path_buf(); for c in relative(path)?.components(){target.push(c);let m=std::fs::symlink_metadata(&target).map_err(|e|e.to_string())?;if m.file_type().is_symlink(){return Err("Symbolic links are not allowed".into());}}
    let canonical=crate::project_context::canonical_existing(&target)?;
    if !canonical.starts_with(root)||canonical!=target||!std::fs::symlink_metadata(&target).map_err(|e|e.to_string())?.is_file(){return Err("Only a regular file inside the project is allowed".into());} Ok(target)
}
fn git(root:&Path,op:&Operation,progress:&mut impl FnMut(Progress),runtime:&ProcessRuntime,admit:&mut impl FnMut()->Result<(),String>)->Result<RunOutput,String>{
    if !root.join(".git").exists(){return Err("Configured directory must be the repository root".into());}
    let mut cmd=Command::new("git");cmd.current_dir(root).args(["-c","core.fsmonitor=false","-c","protocol.ext.allow=never","--no-optional-locks"]);
    match op{Operation::GitStatus=>{cmd.args(["status","--short"]);},Operation::GitFetchOrigin=>{cmd.args(["fetch","--no-recurse-submodules","origin"]);},_=>unreachable!()};
    for (k,_) in std::env::vars_os(){if k.to_string_lossy().starts_with("GIT_"){cmd.env_remove(k);}}
    cmd.env("GIT_TERMINAL_PROMPT","0");
    run_command_with_runtime(cmd,60,8192,progress,runtime,true,admit)
}
// A command has one execution record, a bounded live preview and immutable raw
// output at settlement. Live byte pages borrow the same bounded buffers.
pub const MAX_STREAM_BYTES: usize = 2 * 1024 * 1024;
pub(crate) const LIVE_TAIL_BYTES:usize=256*1024;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamSummary {
    pub observed_bytes: u64,
    pub stored_bytes: usize,
    pub complete: bool,
    pub utf8_text: bool,
    pub sha256: Option<String>,
    pub limitation: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputSummary { pub stdout: StreamSummary, pub stderr: StreamSummary }
#[derive(Default)]
struct Captured { bytes: Vec<u8>, tail:VecDeque<u8>, observed: u64, done: bool, read_error: bool, frozen: bool, last_byte: Option<ProcessMark> }
impl Captured {
    fn text(&self, finished:bool, preview_limit:usize)->String {
        let prefix=&self.bytes[..self.bytes.len().min(preview_limit)];
        let context=&self.bytes[..self.bytes.len().min(prefix.len().saturating_add(crate::output_text::LOOKAHEAD))];
        let mut s=match crate::output_text::project(context,0..prefix.len()){
            Some(p) if p.end==prefix.len()||prefix.len()<self.bytes.len()=>p.text,
            _=>{use base64::Engine;format!("[binary output; base64: {}]",base64::engine::general_purpose::STANDARD.encode(prefix))}
        };
        if self.observed>prefix.len() as u64 {s.push_str("\n[output truncated; use recorded output if available]");}
        if finished && !self.done {s.push_str("\n[output incomplete: pipe still open]");}
        if self.read_error {s.push_str("\n[output read error]");}
        s
    }
    fn snapshot(&mut self)->CapturedStream {
        self.frozen=true;
        CapturedStream { bytes:self.bytes.clone(), observed:self.observed,
            limitation:if self.read_error{Some("pipe_read_error")}else if !self.done{Some("pipe_still_open")}else if self.observed>self.bytes.len() as u64{Some("capture_limit")}else{None} }
    }
}
#[derive(Debug)]
pub struct CapturedStream { pub bytes:Vec<u8>, pub observed:u64, pub limitation:Option<&'static str> }
#[derive(Debug)]
pub struct CapturedOutput { pub stdout:CapturedStream, pub stderr:CapturedStream }
impl CapturedStream {
    pub fn summary(&self, stored:bool)->StreamSummary {
        let digest=stored.then(||ring::digest::digest(&ring::digest::SHA256,&self.bytes).as_ref().iter().map(|b|format!("{b:02x}")).collect());
        StreamSummary{observed_bytes:self.observed,stored_bytes:if stored{self.bytes.len()}else{0},complete:stored&&self.limitation.is_none(),utf8_text:stored&&crate::output_text::utf8_text(&self.bytes).is_some(),sha256:digest,limitation:if stored{self.limitation.map(str::to_owned)}else{Some("chat_storage_quota".into())}}
    }
}
/// Text preview of combined ConPTY output, not a VT screen emulator. The
/// durable capture still contains the original exact bytes.
#[cfg(any(feature="desktop",test))]
pub(crate) fn vt_preview(raw:&str)->String{
    let mut out=String::new();
    let mut it=raw.chars();
    while let Some(c)=it.next(){
        match c{
            '\u{1b}'=>match it.next(){
                Some('[')=>{for x in it.by_ref(){if ('@'..='~').contains(&x){break;}}},
                Some(']'|'P'|'_'|'^')=>{let mut esc=false;for x in it.by_ref(){if x=='\u{7}'||(esc&&x=='\\'){break;}esc=x=='\u{1b}';}},
                _=>{}
            },
            '\r'=>{},
            x if !x.is_control()||x=='\n'||x=='\t'=>out.push(x),
            _=>{}
        }
    }
    out
}

#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PtySize {pub cols:u16,pub rows:u16}
impl PtySize {
    pub fn new(cols:u16,rows:u16)->Result<Self,String>{
        if !(10..=400).contains(&cols)||!(3..=160).contains(&rows){
            return Err("Terminal size must be 10–400 columns by 3–160 rows".into());
        }
        Ok(Self{cols,rows})
    }
}
#[derive(Default)]
pub(crate) struct ProcessRuntime {
    trace:Option<(i64,crate::mcp::status_trace::Trace)>,
    pub(crate) started: Option<Instant>,
    phase: Mutex<(Option<ProcessMark>, Option<ProcessMark>)>,
    pub(crate) changed: Arc<tokio::sync::Notify>,
    pub(crate) cancel: AtomicBool,
    pub(crate) stdin: Mutex<Option<Box<dyn std::io::Write+Send>>>,
    interactive: AtomicBool,
    timed_out: AtomicBool,
    #[cfg(test)] fixture_timeout_ms_per_second:u64,
    #[cfg(windows)]
    require_native_job: AtomicBool,
    #[cfg(windows)]
    pub(crate) appcontainer_sid: Mutex<Option<String>>,
    pty_size: Mutex<Option<PtySize>>,
    #[cfg(windows)]
    pub(crate) pty: Mutex<Option<crate::windows_pty::Endpoint>>,
    stdout: Arc<Mutex<Captured>>,
    stderr: Arc<Mutex<Captured>>,
}
impl ProcessRuntime {
    pub(crate) fn new(cancelled:bool)->Self {
        Self{started:Some(Instant::now()),cancel:AtomicBool::new(cancelled),..Self::default()}
    }
    #[cfg(test)]
    pub(crate) fn fixture_timeout_scale(&mut self,ms_per_second:u64){self.fixture_timeout_ms_per_second=ms_per_second;}
    fn command_lifetime(&self,seconds:u64)->Duration{
        #[cfg(test)] if self.fixture_timeout_ms_per_second>0{return Duration::from_millis(seconds.saturating_mul(self.fixture_timeout_ms_per_second));}
        Duration::from_secs(seconds)
    }
    pub(crate) fn set_trace(&mut self,mid:i64,trace:crate::mcp::status_trace::Trace){self.trace=Some((mid,trace));}
    pub(crate) fn trace_event(&self,phase:&'static str){
        if let Some((id,trace))=&self.trace{trace.process_event(*id,phase);}
    }
    // Called only after CreateProcess/ResumeThread or std::process::spawn
    // actually succeeds, before any capture thread publishes bytes.
    fn spawned(&self) -> Instant {
        let stamp=ProcessMark::now();
        self.phase.lock().unwrap().0 = Some(stamp);
        self.trace_event("process_started");
        self.changed.notify_waiters();
        stamp.mono
    }
    fn reaping(&self) {
        self.phase.lock().unwrap().1 = Some(ProcessMark::now());
        self.changed.notify_waiters();
    }
    pub(crate) fn observe(&self) -> ProcessObservation {
        let (spawned, reaping) = *self.phase.lock().unwrap();
        ProcessObservation {
            spawned,
            reaping,
            timed_out:self.timed_out.load(Ordering::Acquire),
            stdout: self.stdout.lock().unwrap().last_byte,
            stderr: self.stderr.lock().unwrap().last_byte,
        }
    }
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn copy_snapshot(&self) -> CapturedOutput {
        // Unlike final settlement, a user copy never freezes a pipe.
        fn stream(buffer:&Mutex<Captured>) -> CapturedStream {
            let buffer=buffer.lock().unwrap();
            let limitation=if buffer.read_error {Some("pipe_read_error")}
                else if buffer.observed>buffer.bytes.len() as u64 {Some("capture_limit")}
                else {Some("capture_in_progress")};
            CapturedStream{bytes:buffer.bytes.clone(),observed:buffer.observed,limitation}
        }
        CapturedOutput{stdout:stream(&self.stdout),stderr:stream(&self.stderr)}
    }
    pub(crate) fn page(&self,stream:&str,offset:usize,limit:usize)->Result<(Vec<u8>,usize,u64,Option<&'static str>),String> {
        let buffer=match stream {"stdout"=>&self.stdout,"stderr"=>&self.stderr,_=>return Err("Invalid output stream".into())};
        let g=buffer.lock().unwrap();
        if offset>g.bytes.len(){return Err("Output offset exceeds available length".into());}
        let end=offset.saturating_add(limit).min(g.bytes.len());
        let limitation=if g.read_error{Some("pipe_read_error")}else if g.observed>g.bytes.len() as u64{Some("capture_limit")}else if g.frozen&&!g.done{Some("pipe_still_open")}else{Some("capture_in_progress")};
        Ok((g.bytes[offset..end].to_vec(),g.bytes.len(),g.observed,limitation))
    }

    fn stream(&self,stream:&str)->Result<&Mutex<Captured>,String>{
        match stream {"stdout"=>Ok(&self.stdout),"stderr"=>Ok(&self.stderr),_=>Err("Invalid output stream".into())}
    }

    pub(crate) fn managed_page(&self,stream:&str,offset:u64,limit:usize)->Result<ProcessOutputPage,String>{
        let g=self.stream(stream)?.lock().unwrap();
        if offset>g.observed{return Err("Output offset exceeds observed bytes".into());}
        let prefix=g.bytes.len() as u64;
        let tail_start=g.observed-g.tail.len() as u64;
        let (start,bytes,context_start,context)=if offset<prefix||(!g.tail.is_empty()&&tail_start<=prefix) {
            let end=offset.saturating_add(limit as u64).min(if tail_start<=prefix{g.observed}else{prefix});
            let context_end=end.saturating_add(crate::output_text::LOOKAHEAD as u64).min(if tail_start<=prefix{g.observed}else{prefix});
            let mut context=g.bytes[..(context_end.min(prefix) as usize)].to_vec();
            if context_end>prefix{context.extend(g.tail.range((prefix-tail_start) as usize..(context_end-tail_start) as usize).copied());}
            (offset,context[offset as usize..end as usize].to_vec(),0,context)
        }else if !g.tail.is_empty(){
            let start=offset.max(tail_start);
            let head=(start-tail_start) as usize;
            let end=(head+limit).min(g.tail.len());
            let context=g.tail.range(..(end+crate::output_text::LOOKAHEAD).min(g.tail.len())).copied().collect();
            (start,g.tail.range(head..end).copied().collect(),tail_start,context)
        }else{(offset,vec![],offset,vec![])};
        let gap=tail_start>prefix&&!g.tail.is_empty();
        let limitation=if g.read_error{Some("pipe_read_error")}
            else if gap{Some("output_overrun")}
            else if g.frozen&&!g.done{Some("pipe_still_open")}else{None};
        Ok(ProcessOutputPage{start,bytes,context_start,context,available_prefix:prefix,
            tail_start:(!g.tail.is_empty()).then_some(tail_start),observed:g.observed,
            limitation:limitation.map(str::to_owned)})
    }

    pub(crate) fn saved_tail(&self,stream:&str)->Result<Option<(u64,Vec<u8>)>,String>{
        let g=self.stream(stream)?.lock().unwrap();
        Ok((!g.tail.is_empty()).then(||(g.observed-g.tail.len() as u64,g.tail.iter().copied().collect())))
    }
}
pub(crate) struct ProcessOutputPage {
    pub(crate) start:u64,
    pub(crate) bytes:Vec<u8>,
    pub(crate) context_start:u64,
    pub(crate) context:Vec<u8>,
    pub(crate) available_prefix:u64,
    pub(crate) tail_start:Option<u64>,
    pub(crate) observed:u64,
    pub(crate) limitation:Option<String>,
}
#[derive(Default)]
pub(crate) struct ProcessObservation {
    pub(crate) timed_out: bool,
    pub(crate) spawned: Option<ProcessMark>,
    pub(crate) reaping: Option<ProcessMark>,
    pub(crate) stdout: Option<ProcessMark>,
    pub(crate) stderr: Option<ProcessMark>,
}

fn capture_into(mut reader:impl Read+Send+'static,limit:usize,target:Arc<Mutex<Captured>>, changed:Option<Arc<tokio::sync::Notify>>){
    // A detached descendant may keep a pipe open after settlement. Continue
    // draining as before, but do not retain or extend a finalized capture.
    let target=Arc::downgrade(&target);
    std::thread::spawn(move||{let mut buf=[0;4096];loop{match reader.read(&mut buf){
        Ok(0)=>{if let Some(target)=target.upgrade(){let mut out=target.lock().unwrap();if !out.frozen{out.done=true;}}break;},
        Ok(n)=>{if let Some(target)=target.upgrade(){
            let added = {
                let mut out=target.lock().unwrap();
                if out.frozen { false } else {
                    out.last_byte=Some(ProcessMark::now());
                    out.observed=out.observed.saturating_add(n as u64);
                    let keep=n.min(limit.saturating_sub(out.bytes.len()));
                    out.bytes.extend_from_slice(&buf[..keep]);
                    if keep<n {
                        let overflow=(out.tail.len()+n-keep).saturating_sub(LIVE_TAIL_BYTES);
                        out.tail.drain(..overflow);
                        out.tail.extend(&buf[keep..n]);
                    }
                    true
                }
            };
            if added { if let Some(changed)=&changed { changed.notify_waiters(); } }
        }},
        Err(e) if e.kind()==std::io::ErrorKind::Interrupted=>continue,
        Err(_)=>{if let Some(target)=target.upgrade(){let mut out=target.lock().unwrap();if !out.frozen{out.done=true;out.read_error=true;}}break;}
    }}});
}
#[cfg(test)]
fn capture(reader:impl Read+Send+'static,limit:usize)->Arc<Mutex<Captured>>{
    let buffer=Arc::new(Mutex::new(Captured::default()));capture_into(reader,limit,buffer.clone(),None);buffer
}
struct RunOutput {code:Option<i32>,stdout:String,stderr:String,unknown:bool,cancelled:bool, captured:Option<CapturedOutput>}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {pub stdout:String,pub stderr:String,pub elapsed_ms:u64}
#[cfg(test)]
fn run_command(cmd:Command,timeout_seconds:u64,limit:usize)->Result<RunOutput,String>{
    run_command_live(cmd,timeout_seconds,limit,&mut |_|{})
}
#[cfg(test)]
fn run_command_live(cmd:Command,timeout_seconds:u64,limit:usize,progress:&mut impl FnMut(Progress))->Result<RunOutput,String>{
    run_command_cancellable(cmd,timeout_seconds,limit,progress,&AtomicBool::new(false))
}

#[derive(Default)]
struct ProcessControl {
    #[cfg(windows)]
    job: Option<crate::windows_process::Job>,
}

impl ProcessControl {
    fn spawn(mut cmd: Command, _native_windows: bool, cancel: &AtomicBool, admit: &mut impl FnMut()->Result<(),String>) -> Result<(std::process::Child, Self),String> {
        let mut before_start = || -> Result<(),String> {
            if cancel.load(Ordering::Acquire) { return Err("CANCELLED_BEFORE_START".into()); }
            admit()?;
            if cancel.load(Ordering::Acquire) { return Err("CANCELLED_BEFORE_START".into()); }
            Ok(())
        };
        #[cfg(windows)]
        if _native_windows && crate::windows_process::enabled() {
            let executable=std::env::current_exe().map_err(|e|e.to_string())?;
            let (child, job)=crate::windows_process::Job::spawn(&cmd,&executable,before_start)?;
            return Ok((child,Self{job:Some(job)}));
        }
        #[cfg(unix)] {use std::os::unix::process::CommandExt;cmd.process_group(0);}
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        before_start()?;
        let child=cmd.spawn().map_err(|e| {
            #[cfg(windows)] { crate::terminal::windows_spawn_error(e) }
            #[cfg(not(windows))] { e.to_string() }
        })?;
        Ok((child,Self::default()))
    }

    /// The Unix leader is owned and unreaped when signalling its process group.
    /// A Windows job is identified by its private handle, never by a cached PID.
    fn terminate(&self,child:&mut std::process::Child)->(bool,Option<std::process::ExitStatus>) {
        #[cfg(unix)] {
            let pgid=child.id() as libc::pid_t;
            let signalled=unsafe{libc::kill(-pgid,libc::SIGKILL)}==0;
            if !signalled {let _=child.kill();}
            (signalled,child.wait().ok())
        }
        #[cfg(not(unix))] {
            #[cfg(windows)]
            if let Some(job)=&self.job {return job.terminate(child);}
            let _=child.kill();(false,child.wait().ok())
        }
    }

    fn confirmed_cancel(&self,signalled:bool,status:Option<std::process::ExitStatus>)->bool {
        #[cfg(unix)] { use std::os::unix::process::ExitStatusExt;signalled&&status.is_some_and(|s|s.signal()==Some(libc::SIGKILL)) }
        #[cfg(windows)] {self.job.is_some()&&signalled&&status.and_then(|s|s.code()).is_some_and(|c|c as u32==crate::windows_process::CANCEL_EXIT_CODE)}
        #[cfg(not(any(unix,windows)))] {let _=(signalled,status);false}
    }

    fn cancellation_unverified(&self,signalled:bool)->bool {
        #[cfg(windows)] {self.job.is_some()&&!signalled}
        #[cfg(not(windows))] {let _=signalled;false}
    }
}
enum Running {
    Pipes(std::process::Child,ProcessControl),
    #[cfg(windows)]
    WindowsManaged(crate::windows_pty::Child),
}
impl Running {
    fn status(&mut self)->Result<Option<Option<i32>>,String>{
        match self{
            Self::Pipes(child,_)=>child.try_wait().map(|s|s.map(|s|s.code())).map_err(|e|e.to_string()),
            #[cfg(windows)]
            Self::WindowsManaged(child)=>child.try_wait().map(|s|s.map(Some)),
        }
    }
    fn terminate(&mut self)->(Option<i32>,bool,bool){
        match self{
            Self::Pipes(child,ctrl)=>{
                let (signalled,status)=ctrl.terminate(child);
                let code=status.and_then(|s|s.code());
                (code,ctrl.confirmed_cancel(signalled,status),ctrl.cancellation_unverified(signalled))
            }
            #[cfg(windows)]
            Self::WindowsManaged(child)=>{
                let (signalled,code)=child.stop();
                (code,signalled&&crate::windows_pty::Child::is_cancel_status(code),!signalled)
            }
        }
    }
}
#[cfg(test)]
fn run_command_cancellable(cmd:Command,timeout_seconds:u64,limit:usize,progress:&mut impl FnMut(Progress),cancel:&AtomicBool)->Result<RunOutput,String>{
    run_command_capture(cmd,timeout_seconds,limit,progress,cancel,&ProcessRuntime::default(),true,&mut ||Ok(()))
}
fn run_command_with_runtime(cmd:Command,timeout_seconds:u64,limit:usize,progress:&mut impl FnMut(Progress),runtime:&ProcessRuntime,native_windows:bool,admit:&mut impl FnMut()->Result<(),String>)->Result<RunOutput,String>{
    run_command_capture(cmd,timeout_seconds,limit,progress,&runtime.cancel,runtime,native_windows,admit)
}
fn run_command_capture(cmd:Command,timeout_seconds:u64,limit:usize,progress:&mut impl FnMut(Progress),cancel:&AtomicBool,runtime:&ProcessRuntime,native_windows:bool,admit:&mut impl FnMut()->Result<(),String>)->Result<RunOutput,String>{
    if cancel.load(Ordering::Acquire){return Err("CANCELLED_BEFORE_START".into());}
    let out=&runtime.stdout;let err=&runtime.stderr;
    let size=*runtime.pty_size.lock().unwrap();
    #[cfg(windows)]
    let managed=(||->Result<Option<(Running,Instant)>,String>{
        let sid=runtime.appcontainer_sid.lock().unwrap().clone();
        if sid.is_some()&&size.is_some(){return Err("Restricted Windows commands require separate pipes; no PTY fallback".into());}
        if sid.is_none()&&size.is_none()&&!runtime.require_native_job.load(Ordering::Acquire){return Ok(None);}
        let start=||{
            if cancel.load(Ordering::Acquire){return Err("CANCELLED_BEFORE_START".into());}
            admit()?;
            if cancel.load(Ordering::Acquire){return Err("CANCELLED_BEFORE_START".into());}
            Ok(())
        };
        let (child,started)=if let Some(size)=size{
            let (child,endpoint,input,output)=crate::windows_pty::spawn(&cmd,size,start)?;
            *runtime.stdin.lock().unwrap()=Some(Box::new(input));
            *runtime.pty.lock().unwrap()=Some(endpoint);
            let started=runtime.spawned();
            capture_into(output,MAX_STREAM_BYTES,out.clone(),Some(runtime.changed.clone()));
            err.lock().unwrap().done=true;
            (child,started)
        }else{
            let (child,input,stdout,stderr)=if let Some(sid)=sid.as_deref(){
                crate::windows_pty::spawn_registered_appcontainer_pipes(&cmd,sid,start)?
            }else{
                crate::windows_pty::spawn_pipes(&cmd,start)?
            };
            if runtime.interactive.load(Ordering::Acquire){
                *runtime.stdin.lock().unwrap()=Some(Box::new(input));
            }else{drop(input);}
            let started=runtime.spawned();
            capture_into(stdout,MAX_STREAM_BYTES,out.clone(),Some(runtime.changed.clone()));
            capture_into(stderr,MAX_STREAM_BYTES,err.clone(),Some(runtime.changed.clone()));
            (child,started)
        };
        Ok(Some((Running::WindowsManaged(child),started)))
    })()?;
    #[cfg(not(windows))]
    let managed=if size.is_some(){
        return Err("PTY is not supported on this OS; use the default separate pipes".into());
    }else{None};
    let (mut child,started)=if let Some(managed)=managed{managed}else{
        let (mut child,control)=ProcessControl::spawn(cmd,native_windows,cancel,admit)?;
        if runtime.interactive.load(Ordering::Acquire) {
            *runtime.stdin.lock().unwrap()=child.stdin.take().map(|w|Box::new(w) as Box<dyn std::io::Write+Send>);
        }else{drop(child.stdin.take());}
        let started=runtime.spawned();
        capture_into(child.stdout.take().ok_or("Missing stdout pipe")?,MAX_STREAM_BYTES,out.clone(),Some(runtime.changed.clone()));
        capture_into(child.stderr.take().ok_or("Missing stderr pipe")?,MAX_STREAM_BYTES,err.clone(),Some(runtime.changed.clone()));
        (Running::Pipes(child,control),started)
    };
    // No local deadline only when the exact managed admission authorized zero.
    // Compare elapsed Duration rather than constructing a potentially overflowing Instant.
    let lifetime=(timeout_seconds!=0).then(||runtime.command_lifetime(timeout_seconds));
    let mut last_publish=started;let mut previous=(String::new(),String::new());
    let (code,detail,mut cancelled,mut unknown)=loop{
        if cancel.load(Ordering::Acquire){
            runtime.trace_event("process_cancel_requested");
            // Check before reaping: an owned, unreaped leader's PID cannot
            // have been reused for an unrelated process group.
            let (code,stopped,unverified)=child.terminate();
            if stopped {break(None,Some("Cancellation confirmed for the managed process scope; effects remain; external or detached processes may survive".to_owned()),true,false);}
            if unverified{break(None,Some("Cancellation attempted; job termination could not be verified; effects may be unknown".to_owned()),false,true);}
            if let Some(code)=code{break(Some(code),Some("Cancellation raced with process exit; recorded actual exit code; effects may remain".to_owned()),false,false);}
            break(None,Some("Cancellation attempted; termination or effects may be unknown".to_owned()),false,true);
        }
        let now=Instant::now();
        if now.duration_since(last_publish)>=Duration::from_millis(250){
            let stdout=out.lock().unwrap().text(false,limit);let stderr=err.lock().unwrap().text(false,limit);
            if stdout!=previous.0||stderr!=previous.1||now.duration_since(last_publish)>=Duration::from_secs(1){
                previous=(stdout.clone(),stderr.clone());last_publish=now;
                progress(Progress{stdout,stderr,elapsed_ms:now.duration_since(started).as_millis() as u64});
            }
        }
        match child.status(){
        Ok(Some(code))=>{runtime.trace_event("process_exit_observed");break(code,None,false,false)},
        Ok(None) if lifetime.is_none_or(|limit|started.elapsed()<limit)=>std::thread::sleep(Duration::from_millis(25)),
        Ok(None)=>{runtime.timed_out.store(true,Ordering::Release);runtime.trace_event("process_timeout");let _=child.terminate();break(None,Some("Command timed out; effects may be unknown".to_owned()),false,true);},
        Err(e)=>{break(None,Some(format!("Process status unavailable; effects may be unknown: {e}")),false,true);}
    }};
    runtime.reaping();
    runtime.trace_event("process_wait_ended");
    // A native Windows job owns descendants for the entire call lifetime.
    // Closing it kills remaining members before pipe drainage.
    // Do not wait on a possibly blocked stdin writer while shutting down.
    if let Ok(mut input)=runtime.stdin.try_lock(){input.take();}
    #[cfg(windows)]
    {
        runtime.pty.lock().unwrap().take();
        if let Running::WindowsManaged(pty)=&child{pty.close_console();}
    }
    drop(child);
    let drain_deadline=Instant::now()+Duration::from_secs(1);
    while Instant::now()<drain_deadline && !(out.lock().unwrap().done&&err.lock().unwrap().done) {std::thread::sleep(Duration::from_millis(10));}
    let (stdout,stdout_raw)={let mut g=out.lock().unwrap();(g.text(true,limit),g.snapshot())};
    let (mut stderr,stderr_raw)={let mut g=err.lock().unwrap();(g.text(true,limit),g.snapshot())};
    // Keep captured bytes and byte cursor intact. Only the completed, bounded
    // text preview is normalized, never raw page data.
    if stderr_raw.bytes.starts_with(b"#< CLIXML\r\n")||stderr_raw.bytes.starts_with(b"#< CLIXML\n"){
        if stderr_raw.limitation.is_none() {
            if let Some(preview)=crate::terminal::clixml_text(&stderr_raw.bytes){
                let mut end=limit.min(preview.len());
                while !preview.is_char_boundary(end){end-=1;}
                stderr=preview[..end].to_owned();
                if end<preview.len(){stderr.push_str("\n[output truncated; use recorded output if available]");}
            }else{stderr.push_str("\n[CLIXML preview unavailable; raw bytes retained]");}
        }
    }
    if cancelled && (stdout_raw.limitation==Some("pipe_still_open")||stderr_raw.limitation==Some("pipe_still_open")){cancelled=false;unknown=true;stderr.push_str("\n[Cancellation incomplete: output pipe remains open]");}
    if let Some(detail)=detail{if !stderr.is_empty(){stderr.push('\n');}stderr.push_str(&format!("[{detail}]"));}
    Ok(RunOutput{code,stdout,stderr,unknown,cancelled,captured:Some(CapturedOutput{stdout:stdout_raw,stderr:stderr_raw})})
}
pub(crate) fn execute(mut call:Call,mut progress:impl FnMut(Progress),mut admit:impl FnMut()->Result<(),String>,mut managed:impl FnMut(&Path,&Operation)->Result<String,String>,runtime:&ProcessRuntime, scoped_managed_fs:bool)->(Call,Option<CapturedOutput>){
    let started=Instant::now();let result=(||{let root=crate::project_context::canonical_directory(Path::new(&call.root))?;if root!=Path::new(&call.root){return Err("Local project scope changed".into());}match &call.operation{
        Operation::CodeMode{..}=>return Err("Code Mode is not a proxy job".into()),
        Operation::Coding{tool:crate::coding::Tool::ExecCommand{cmd,workdir,shell,login,interactive,terminal_size,timeout_seconds}}=>{
            if !scoped_managed_fs{return Err("Managed worker required".into())}
            crate::terminal::validate_managed(cmd,*timeout_seconds)?;
            let cwd=crate::managed_path::target_dir(&root,workdir.as_deref().unwrap_or(".")).map_err(|e|format!("INVALID_WORKDIR: use an existing directory relative to the workspace root (even in Full): {e}"))?;
            #[cfg(windows)]
            let restricted_command=if runtime.appcontainer_sid.lock().unwrap().is_some(){
                if shell.is_some()||*login{return Err("The restricted Windows profile requires the default non-login PowerShell".into());}
                let cwd=cwd.to_str().ok_or("Restricted work directory must be Unicode")?;
                let cwd=cwd.strip_prefix(r"\\?\").unwrap_or(cwd).replace(char::from(39),"''");
                // A shell provider may reset its location during startup.
                // Never execute the user script if initializing the exact
                // managed cwd fails, even though the OS token is restricted.
                Some(format!("try {{ [Environment]::CurrentDirectory = '{cwd}' }} catch {{ [Console]::Error.WriteLine('Restricted OS working directory rejected: ' + $_.Exception.GetBaseException().GetType().Name); exit 1 }}\ntry {{ New-PSDrive -Name AgentChatWorkspace -PSProvider FileSystem -Root '{cwd}' -Scope Script -ErrorAction Stop | Out-Null; Set-Location -LiteralPath 'AgentChatWorkspace:\\' -ErrorAction Stop }} catch {{ [Console]::Error.WriteLine('Restricted PowerShell working directory rejected: ' + $_.Exception.GetBaseException().GetType().Name); exit 1 }}\n{cmd}"))
            }else{None};
            #[cfg(windows)]
            let cmd=restricted_command.as_deref().unwrap_or(cmd);
            let command=crate::coding::command(&cwd,cmd,shell.as_deref(),*login)?;
            runtime.interactive.store(*interactive,Ordering::Release);
            #[cfg(windows)]
            runtime.require_native_job.store(true,Ordering::Release);
            *runtime.pty_size.lock().unwrap()=terminal_size.map(|size|PtySize::new(size.cols,size.rows)).transpose()?;
            run_command_with_runtime(command,*timeout_seconds,65536,&mut progress,runtime,true,&mut admit)
        }
        Operation::Coding{tool:crate::coding::Tool::Lsp{..}|crate::coding::Tool::Dap{..}}=>{
            if !scoped_managed_fs{return Err("Managed worker required".into())}
            admit()?;
            let stdout=managed(&root,&call.operation)?;
            Ok(RunOutput{code:Some(0),stdout,stderr:String::new(),unknown:false,cancelled:false,captured:None})
        }
        Operation::Coding{tool:crate::coding::Tool::Mcp{..}}=>{
            if !scoped_managed_fs{return Err("Managed worker required".into())}
            admit()?;
            let stdout=managed(&root,&call.operation)?;
            let failed=serde_json::from_str::<serde_json::Value>(&stdout).is_ok_and(|v|v["isError"]==true);
            Ok(RunOutput{code:if failed{None}else{Some(0)},stdout,stderr:String::new(),unknown:false,cancelled:false,captured:None})
        }
        Operation::Coding{tool}=>{
            if !scoped_managed_fs{return Err("Managed worker required".into())}
            let stdout=tool.run(&root,&mut admit)?;
            Ok(RunOutput{code:Some(0),stdout,stderr:String::new(),unknown:false,cancelled:false,captured:None})
        }
        Operation::DeleteFile{..}|Operation::ApplyPatch{..}|Operation::RestoreCheckpoint{..}=>{let stdout=managed(&root,&call.operation)?;Ok(RunOutput{code:Some(0),stdout,stderr:String::new(),unknown:false,cancelled:false,captured:None})},Operation::ReadFile{path}=>{let path=if scoped_managed_fs{crate::managed_path::target_file(&root,path)?}else{file_target(&root,path)?};admit()?;let f=if scoped_managed_fs{crate::managed_path::checked_open(&path)?}else{std::fs::File::open(path).map_err(|e|e.to_string())?};let m=f.metadata().map_err(|e|e.to_string())?;if !m.is_file()||m.len()>65536{return Err("Read requires a regular UTF-8 file of at most 64 KiB".into());}let mut b=Vec::new();f.take(65537).read_to_end(&mut b).map_err(|e|e.to_string())?;if b.len()>65536{return Err("Read exceeds 64 KiB".into());}let stdout=String::from_utf8(b).map_err(|_|"Read requires UTF-8")?;Ok(RunOutput{code:Some(0),stdout,stderr:String::new(),unknown:false,cancelled:false,captured:None})},Operation::ReadFiles{files}=>{let stdout=crate::file_read::execute(&root,files,&mut admit)?;Ok(RunOutput{code:Some(0),stdout,stderr:String::new(),unknown:false,cancelled:false,captured:None})},Operation::Terminal{backend,command,timeout_seconds}=>{call.operation.validate()?;let cmd=crate::terminal::command(*backend,&root,command)?;run_command_with_runtime(cmd,*timeout_seconds,65536,&mut progress,runtime,*backend!=crate::terminal::Backend::Wsl,&mut admit)},op=>{git(&root,op,&mut progress,runtime,&mut admit)}}})();
    call.elapsed_ms=Some(started.elapsed().as_millis() as u64);let mut captured=None;match result{Ok(out)=>{call.status=if out.unknown{"unknown"}else if out.cancelled{"cancelled"}else if out.code==Some(0){"succeeded"}else{"failed"}.into();call.exit_code=out.code;call.stdout=out.stdout;call.stderr=out.stderr;captured=out.captured;},Err(e)=>{call.status=if matches!(e.as_str(),"CANCELLED_BEFORE_START"|"CANCELLED_ANALYZER"|"CANCELLED_DEBUGGER"){"cancelled"}else if e.contains("effects may be unknown"){"unknown"}else if e.starts_with("STEERING_REQUIRED"){"expired"}else{"failed"}.into();call.stderr=if e=="CANCELLED_BEFORE_START"{"Cancelled before process start".into()}else if e=="CANCELLED_DEBUGGER"{"DAP process tree terminated; prior effects are not rolled back.".into()}else if e=="CANCELLED_ANALYZER"{"Analyzer process tree terminated; prior effects are not rolled back.".into()}else{e};}}(call,captured)
}
#[cfg(test)]mod tests{use super::*;#[test]fn rejects_paths(){for p in ["../x","a/../x","/x","C:/x",".git/config","a//b","a/.","a\\b","a:stream"]{assert!(relative(p).is_err(),"{p}");}assert!(relative("src/main.rs").is_ok());}#[test]fn bounds_output(){let c=capture(std::io::Cursor::new(vec![b'a';12000]),8192);for _ in 0..100 {if c.lock().unwrap().done{break;}std::thread::sleep(Duration::from_millis(5));}let s=c.lock().unwrap().text(true,8192);assert!(s.contains("[output truncated;"));assert!(s.len()<8300);}#[test]fn file_scope(){let root=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());std::fs::create_dir(&root).unwrap();let root=crate::project_context::canonical_directory(&root).unwrap();std::fs::write(root.join("x"),b"x").unwrap();assert_eq!(file_target(&root,"x").unwrap(),root.join("x"));assert!(file_target(&root,"missing").is_err());#[cfg(unix)]{std::os::unix::fs::symlink(root.join("x"),root.join("link")).unwrap();assert!(file_target(&root,"link").is_err());}std::fs::remove_dir_all(root).unwrap();}}

#[cfg(all(test,unix))]
#[test]
fn captures_output_before_timeout(){
    let mut cmd=Command::new("/bin/sh");cmd.args(["-c","printf 'before timeout'; exec sleep 10"]);
    let r=run_command(cmd,1,65536).unwrap();assert!(r.unknown);assert_eq!(r.stdout,"before timeout");assert!(r.stderr.contains("timed out"));assert!(r.code.is_none());
}

#[cfg(all(test,unix))]
#[test]
fn live_output_precedes_exit() {
    let mut cmd=Command::new("/bin/sh");
    cmd.args(["-c","printf 'first\\n'; sleep 1; printf 'second\\n' >&2; sleep 1; printf 'done\\n'"]);
    let mut updates=Vec::new();
    let result=run_command_live(cmd,10,65536,&mut |p|updates.push(p)).unwrap();
    assert!(updates.iter().any(|p|p.stdout=="first\n"&&p.stderr.is_empty()));
    assert!(updates.iter().any(|p|p.stderr=="second\n"&&!p.stdout.contains("done")));
    assert!(updates.windows(2).all(|p|p[0].elapsed_ms<=p[1].elapsed_ms));
    assert!(updates.iter().all(|p|!p.stdout.contains("[output incomplete")));
    assert_eq!(result.stdout,"first\ndone\n");assert_eq!(result.stderr,"second\n");
}

#[cfg(all(test,unix))]
#[test]
fn process_capture_is_bounded_and_preserves_binary_tail_and_exit_code(){
    let mut cmd=Command::new("/bin/sh");cmd.args(["-c","head -c 2097153 /dev/zero; printf '\\377A' >&2; exit 7"]);
    let result=run_command(cmd,10,8192).unwrap();assert_eq!(result.code,Some(7));assert!(!result.unknown);assert!(result.stdout.contains("[output truncated;"));
    let raw=result.captured.unwrap();assert_eq!(raw.stdout.bytes.len(),MAX_STREAM_BYTES);assert_eq!(raw.stdout.observed,MAX_STREAM_BYTES as u64+1);assert_eq!(raw.stdout.limitation,Some("capture_limit"));assert_eq!(raw.stderr.bytes,vec![255,b'A']);assert!(raw.stderr.limitation.is_none());
}

#[cfg(all(test,unix))]
#[test]
fn cancellation_stops_managed_descendants_and_keeps_captured_output() {
    use std::sync::Arc;
    let root=std::env::temp_dir().join(format!("ac-process-stop-{}",uuid::Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    let cancel=Arc::new(AtomicBool::new(false));let worker_cancel=cancel.clone();
    let worker_root=root.clone();
    let worker=std::thread::spawn(move||{
        let mut cmd=Command::new("/bin/sh");cmd.current_dir(worker_root).args(["-c","(printf 'child started\n'; touch ready; sleep 2; touch escaped) & wait"]);
        run_command_cancellable(cmd,10,65536,&mut |_|{},&worker_cancel).unwrap()
    });
    let start=Instant::now();while !root.join("ready").exists(){assert!(start.elapsed()<Duration::from_secs(5));std::thread::sleep(Duration::from_millis(10));}
    cancel.store(true,Ordering::Release);
    let result=worker.join().unwrap();
    assert!(result.cancelled,"{}",result.stderr);assert!(!result.unknown);assert!(result.code.is_none());
    assert!(result.stdout.contains("child started"));assert!(result.captured.unwrap().stdout.limitation.is_none());
    std::thread::sleep(Duration::from_millis(2200));assert!(!root.join("escaped").exists(),"descendant kept executing");
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(all(test,unix))]
#[test]
fn cancellation_before_spawn_has_no_effects() {
    let root=std::env::temp_dir().join(format!("ac-process-not-started-{}",uuid::Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    let mut cmd=Command::new("/bin/sh");cmd.current_dir(&root).args(["-c","touch unexpected"]);
    let result=run_command_cancellable(cmd,10,65536,&mut |_|{},&AtomicBool::new(true));
    assert_eq!(result.err().as_deref(),Some("CANCELLED_BEFORE_START"));assert!(!root.join("unexpected").exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(all(test,unix))]
#[test]
fn live_byte_pages_are_exact_and_share_the_settled_prefix(){
    let root=std::env::temp_dir().join(format!("ac-live-output-{}",uuid::Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    let runtime=Arc::new(ProcessRuntime::default());let worker_runtime=runtime.clone();let worker_root=root.clone();
    let worker=std::thread::spawn(move||{
        let mut cmd=Command::new("/bin/sh");cmd.current_dir(worker_root).args(["-c",r"head -c 100000 /dev/zero; printf '\377A' >&2; touch ready; while [ ! -f release ]; do sleep 0.05; done; printf 'tail' "]);
        run_command_with_runtime(cmd,10,8192,&mut |_|{},&worker_runtime,true,&mut ||Ok(())).unwrap()
    });
    let start=Instant::now();let mut recovered=Vec::new();
    while recovered.len()<100000 {
        let page=runtime.page("stdout",recovered.len(),32768).unwrap();
        recovered.extend_from_slice(&page.0);
        assert!(start.elapsed()<Duration::from_secs(8));
        if page.0.is_empty(){std::thread::sleep(Duration::from_millis(10));}
    }
    assert_eq!(recovered,vec![0;100000]);
    assert!(runtime.page("stdout",100001,1).is_err());
    assert_eq!(runtime.page("stdout",100000,1).unwrap().0,Vec::<u8>::new());
    std::fs::write(root.join("release"),b"").unwrap();
    let result=worker.join().unwrap();let raw=result.captured.unwrap();
    assert_eq!(result.code,Some(0));assert_eq!(raw.stdout.bytes[..100000],recovered);
    assert_eq!(raw.stdout.bytes[100000..],*b"tail");
    assert_eq!(runtime.page("stdout",100000,10).unwrap().0,b"tail");
    assert_eq!(runtime.page("stderr",0,10).unwrap().0,vec![255,b'A']);
    assert!(raw.stdout.limitation.is_none());
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(all(test,unix))]
#[test]
fn frozen_capture_does_not_expose_late_bytes(){
    use std::{io::Write,os::unix::net::UnixStream};
    let (reader,mut writer)=UnixStream::pair().unwrap();let target=Arc::new(Mutex::new(Captured::default()));
    capture_into(reader,1024,target.clone(),None);writer.write_all(b"prefix").unwrap();
    let start=Instant::now();let snapshot=loop{let mut g=target.lock().unwrap();if g.bytes==b"prefix"{break g.snapshot();}drop(g);assert!(start.elapsed()<Duration::from_secs(3));std::thread::sleep(Duration::from_millis(5));};
    assert_eq!(snapshot.limitation,Some("pipe_still_open"));writer.write_all(b"late").unwrap();drop(writer);
    std::thread::sleep(Duration::from_millis(50));let g=target.lock().unwrap();assert_eq!(g.bytes,b"prefix");assert_eq!(g.observed,6);
}

#[cfg(all(test, unix))]
#[test]
fn process_start_rechecks_admission_and_cancellation_without_effects() {
    let root = std::env::temp_dir().join(format!("ac-process-admission-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    let command = || {
        let mut cmd = Command::new("/bin/sh");
        cmd.current_dir(&root).args(["-c", "touch unexpected"]);
        cmd
    };
    let cancel = AtomicBool::new(false);
    let denied = ProcessControl::spawn(command(), true, &cancel, &mut || Err("STEERING_REQUIRED: fixture".into()));
    assert_eq!(denied.err().as_deref(), Some("STEERING_REQUIRED: fixture"));
    assert!(!root.join("unexpected").exists());
    let cancelled = ProcessControl::spawn(command(), true, &cancel, &mut || {
        cancel.store(true, Ordering::Release);
        Ok(())
    });
    assert_eq!(cancelled.err().as_deref(), Some("CANCELLED_BEFORE_START"));
    assert!(!root.join("unexpected").exists());
    cancel.store(false, Ordering::Release);
    let mut admitted = 0;
    let (mut child, control) = ProcessControl::spawn(command(), true, &cancel, &mut || {
        admitted += 1;
        Ok(())
    }).unwrap();
    assert_eq!(admitted, 1);
    assert!(child.wait().unwrap().success());
    drop(control);
    assert!(root.join("unexpected").exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(all(windows, test))]
mod appcontainer_backend_probe {
    use std::ffi::c_void;

    // A non-mutating prerequisite check. Deriving a SID is not enough to
    // sandbox a process or grant it access to an existing workspace.
    #[link(name = "userenv")]
    unsafe extern "system" {
        fn DeriveAppContainerSidFromAppContainerName(
            name: *const u16, sid: *mut *mut c_void,
        ) -> i32;
    }
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn IsValidSid(sid: *mut c_void) -> i32;
        fn FreeSid(sid: *mut c_void) -> *mut c_void;
    }

    #[repr(C)]
    struct SecurityCapabilities {
        app_container_sid: *mut c_void,
        capabilities: *const c_void,
        capability_count: u32,
        reserved: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn InitializeProcThreadAttributeList(
            list: *mut c_void, count: u32, flags: u32, size: *mut usize,
        ) -> i32;
        fn UpdateProcThreadAttribute(
            list: *mut c_void, flags: u32, attribute: usize, value: *mut c_void,
            size: usize, previous: *mut c_void, returned: *mut usize,
        ) -> i32;
        fn DeleteProcThreadAttributeList(list: *mut c_void);
    }

    fn prepare_capability_attribute(sid: *mut c_void) -> std::io::Result<()> {
        const PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES: usize = 0x0002_0009;
        let mut size = 0usize;
        // SAFETY: Win32's initial size query uses a null buffer.
        unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size) };
        if !(1..=65536).contains(&size) {
            return Err(std::io::Error::other("Invalid process attribute storage size"));
        }
        let mut storage = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
        let list = storage.as_mut_ptr().cast();
        let mut caps = SecurityCapabilities {
            app_container_sid: sid,
            capabilities: std::ptr::null(),
            capability_count: 0,
            reserved: 0,
        };
        // SAFETY: aligned storage sized from Win32 and live throughout the call.
        if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut size) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: the SID and caps remain live until the list is deleted.
        let updated = unsafe {
            UpdateProcThreadAttribute(
                list, 0, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
                (&mut caps as *mut SecurityCapabilities).cast(),
                std::mem::size_of::<SecurityCapabilities>(),
                std::ptr::null_mut(), std::ptr::null_mut(),
            )
        };
        let result = if updated == 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) };
        unsafe { DeleteProcThreadAttributeList(list) };
        result
    }

    #[test]
    fn windows_appcontainer_sid_derivation_requires_no_profile_creation() {
        let name: Vec<u16> = "AgentChat.BackendProbe".encode_utf16().chain(Some(0)).collect();
        let mut sid = std::ptr::null_mut();
        // SAFETY: NUL-terminated input and a writable out-pointer. The Win32
        // API owns the allocation until we release it with FreeSid.
        let result = unsafe { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut sid) };
        assert!(result >= 0, "AppContainer SID derivation HRESULT: {result:#010x}");
        assert!(!sid.is_null());
        let valid = unsafe { IsValidSid(sid) };
        let attribute = prepare_capability_attribute(sid);
        let remaining = unsafe { FreeSid(sid) };
        assert!(remaining.is_null());
        assert_ne!(valid, 0);
        attribute.expect("Windows rejected capability-free AppContainer attribute");
    }
}
