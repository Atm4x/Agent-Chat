//! Windows managed process runtime with separate pipes or an explicit ConPTY. There is
//! no terminal-server or host PID interface. The child starts suspended in
//! a private Job Object; failure to contain or re-admit it never falls back.
use crate::{
    local_tool::PtySize,
    windows_process::{CANCEL_EXIT_CODE, Job},
};
use std::{
    ffi::{OsStr, c_void},
    fs::File,
    io,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{
            HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation, WAIT_OBJECT_0,
            WAIT_TIMEOUT,
        },
        Security::{EqualSid, GetTokenInformation, IsValidSid, PSID, SECURITY_CAPABILITIES, TOKEN_APPCONTAINER_INFORMATION, TOKEN_QUERY, TokenAppContainerSid},
        System::Threading::*,
    },
    core::{PCWSTR, PWSTR},
};

#[repr(C)]
struct Coord {
    x: i16,
    y: i16,
}
type H = *mut c_void;
type Create = unsafe extern "system" fn(Coord, H, H, u32, *mut H) -> i32;
type Resize = unsafe extern "system" fn(H, Coord) -> i32;
type Close = unsafe extern "system" fn(H);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> H;
    fn GetProcAddress(module: H, name: *const u8) -> H;
    fn CreatePipe(read: *mut H, write: *mut H, attributes: *const c_void, size: u32) -> i32;
}
#[derive(Clone, Copy)]
struct Api {
    create: Create,
    resize: Resize,
    close: Close,
}
fn api() -> Result<Api, String> {
    static API: std::sync::OnceLock<Option<Api>> = std::sync::OnceLock::new();
    API.get_or_init(|| unsafe {
        let dll = wide(OsStr::new("kernel32.dll")).ok()?;
        let module = GetModuleHandleW(dll.as_ptr());
        if module.is_null() {
            return None;
        }
        let create = GetProcAddress(module, c"CreatePseudoConsole".as_ptr().cast());
        let resize = GetProcAddress(module, c"ResizePseudoConsole".as_ptr().cast());
        let close = GetProcAddress(module, c"ClosePseudoConsole".as_ptr().cast());
        if create.is_null() || resize.is_null() || close.is_null() {
            return None;
        }
        Some(Api {
            create: std::mem::transmute::<H, Create>(create),
            resize: std::mem::transmute::<H, Resize>(resize),
            close: std::mem::transmute::<H, Close>(close),
        })
    })
    .ok_or_else(|| "Windows ConPTY is unavailable on this system".into())
}
pub(crate) fn available() -> bool {
    api().is_ok()
}
fn wide(s: &OsStr) -> Result<Vec<u16>, String> {
    let mut w = s.encode_wide().collect::<Vec<_>>();
    if w.contains(&0) {
        return Err("NUL in process argument".into());
    }
    w.push(0);
    Ok(w)
}
fn coord(size: PtySize) -> Coord {
    Coord {
        x: size.cols as i16,
        y: size.rows as i16,
    }
}
fn pipe() -> Result<(OwnedHandle, OwnedHandle), String> {
    let (mut read, mut write) = (std::ptr::null_mut(), std::ptr::null_mut());
    // Default pipe handles are not inheritable. ConPTY receives only the
    // endpoints passed to CreatePseudoConsole, not the app's handles.
    if unsafe { CreatePipe(&mut read, &mut write, std::ptr::null(), 0) } == 0 {
        return Err(io::Error::last_os_error().to_string());
    }
    Ok(unsafe {
        (
            OwnedHandle::from_raw_handle(read),
            OwnedHandle::from_raw_handle(write),
        )
    })
}
struct Console {
    handle: H,
    api: Api,
}
// All access or transfer is under the endpoint's mutex. A sole owner closes it.
unsafe impl Send for Console {}
impl Drop for Console {
    fn drop(&mut self) {
        unsafe {
            (self.api.close)(self.handle);
        }
    }
}
#[derive(Clone)]
pub(crate) struct Endpoint(Arc<Mutex<Option<Console>>>);
impl Endpoint {
    pub(crate) fn resize(&self, size: PtySize) -> Result<(), String> {
        let guard = self.0.lock().unwrap();
        let con = guard.as_ref().ok_or("Terminal has already closed")?;
        let hr = unsafe { (con.api.resize)(con.handle, coord(size)) };
        if hr < 0 {
            Err(format!("ConPTY resize failed: 0x{:08x}", hr as u32))
        } else {
            Ok(())
        }
    }
    fn close(&self) {
        let con = self.0.lock().unwrap().take();
        // Older Windows may block in ClosePseudoConsole while its final VT
        // frame drains. The capture thread stays alive and keeps reading.
        if let Some(con) = con {
            std::thread::spawn(move || drop(con));
        }
    }
}
struct Attributes {
    _aligned: Vec<usize>,
    p: LPPROC_THREAD_ATTRIBUTE_LIST,
}
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe {
            DeleteProcThreadAttributeList(self.p);
        }
    }
}
impl Attributes {
    /// value must stay valid through CreateProcessW (an opaque HPCON value
    /// for the pseudoconsole attribute, an array for the handle allowlist).
    fn new(kind: u32, value: *const c_void, len: usize) -> Result<Self, String> {
        Self::from_entries(&[(kind,value,len)])
    }
    fn from_entries(entries: &[(u32,*const c_void,usize)]) -> Result<Self,String> {
        let count=entries.len() as u32;
        let mut bytes = 0;
        unsafe {
            let _ = InitializeProcThreadAttributeList(None, count, None, &mut bytes);
        }
        if bytes == 0 {
            return Err("Windows startup attributes unavailable".into());
        }
        let mut aligned = vec![0usize; bytes.div_ceil(std::mem::size_of::<usize>())];
        let p = LPPROC_THREAD_ATTRIBUTE_LIST(aligned.as_mut_ptr().cast());
        unsafe { InitializeProcThreadAttributeList(Some(p), count, None, &mut bytes) }
            .map_err(|e| e.to_string())?;
        let out = Self {
            _aligned: aligned,
            p,
        };
        for &(kind,value,len) in entries {
            unsafe { UpdateProcThreadAttribute(out.p, 0, kind as usize, Some(value), len, None, None) }
                .map_err(|e| e.to_string())?;
        }
        Ok(out)
    }
}
fn program_path(program: &OsStr) -> Result<PathBuf, String> {
    let p = Path::new(program);
    if p.is_absolute() && p.is_file() {
        return Ok(p.to_owned());
    }
    if p.components().count() != 1 {
        return Err("Managed executable must be an absolute path or a shell name".into());
    }
    let mut name = program.to_os_string();
    if p.extension().is_none() {
        name.push(".exe");
    }
    if !Path::new(&name)
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|x| x.eq_ignore_ascii_case("exe"))
    {
        return Err("Managed runtime requires a Windows executable".into());
    }
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|x| std::env::split_paths(&x).collect::<Vec<_>>())
        .filter(|root| root.is_absolute())
        .map(|root| root.join(&name))
        .find(|x| x.is_file())
        .ok_or_else(|| "Managed shell is not installed".into())
}
fn quote_argument(out: &mut Vec<u16>, arg: &OsStr) -> Result<(), String> {
    let units = wide(arg)?;
    // Always quote. A run of backslashes before a literal quote or the
    // enclosing quote must be doubled by the Windows argv convention.
    const SLASH: u16 = b'\\' as u16;
    const QUOTE: u16 = b'"' as u16;
    out.push(QUOTE);
    let mut slashes = 0;
    for &u in &units[..units.len() - 1] {
        if u == SLASH {
            slashes += 1;
            continue;
        }
        out.extend(std::iter::repeat_n(
            SLASH,
            if u == QUOTE { slashes * 2 + 1 } else { slashes },
        ));
        slashes = 0;
        out.push(u);
    }
    out.extend(std::iter::repeat_n(SLASH, slashes * 2));
    out.push(QUOTE);
    Ok(())
}
pub(crate) struct Child {
    process: OwnedHandle,
    job: Job,
    endpoint: Option<Endpoint>,
}
impl Child {
    pub(crate) fn try_wait(&self) -> Result<Option<i32>, String> {
        let process = HANDLE(self.process.as_raw_handle());
        match unsafe { WaitForSingleObject(process, 0) } {
            WAIT_TIMEOUT => Ok(None),
            WAIT_OBJECT_0 => {
                let mut status = 0;
                unsafe { GetExitCodeProcess(process, &mut status) }.map_err(|e| e.to_string())?;
                Ok(Some(status as i32))
            }
            _ => Err(io::Error::last_os_error().to_string()),
        }
    }
    pub(crate) fn stop(&self) -> (bool, Option<i32>) {
        let signal = self.job.signal();
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut code = None;
        while Instant::now() < deadline {
            code = self.try_wait().ok().flatten();
            if signal && code.is_some() && self.job.active_processes() == Ok(0) {
                return (true, code);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        (false, code)
    }
    pub(crate) fn close_console(&self) {
        if let Some(endpoint) = &self.endpoint {
            endpoint.close();
        }
    }
    pub(crate) fn is_cancel_status(code: Option<i32>) -> bool {
        code.is_some_and(|c| c as u32 == CANCEL_EXIT_CODE)
    }
}
impl Drop for Child {
    fn drop(&mut self) {
        self.close_console();
    }
}
fn spawn_child(
    cmd: &Command,
    attributes: &Attributes,
    handles: [HANDLE; 3],
    endpoint: Option<Endpoint>,
    expected_appcontainer: Option<PSID>,
    cargo_offline: bool,
    before_resume: impl FnOnce() -> Result<(), String>,
) -> Result<Child, String> {
    if cmd.get_envs().next().is_some() {
        return Err("Explicit managed process environment overrides are not supported".into());
    }
    let program = program_path(cmd.get_program())?;
    let program_w = wide(program.as_os_str())?;
    let directory=cmd.get_current_dir().ok_or("Missing terminal working directory")?;
    let directory=if expected_appcontainer.is_some(){
        // PowerShell's provider drops a verbatim DOS working directory to
        // its drive root even though CreateProcessW accepted the path.
        let native=directory.as_os_str().to_str().ok_or("AppContainer cwd must be Unicode")?;
        let dos=native.strip_prefix(r"\\?\").unwrap_or(native);
        let bytes=dos.as_bytes();
        if bytes.len()<3 || !bytes[0].is_ascii_alphabetic() || bytes[1]!=b':' || bytes[2]!=b'\\' {
            return Err("AppContainer cwd must be a validated local drive directory".into());
        }
        OsStr::new(dos)
    } else { directory.as_os_str() };
    let cwd=wide(directory)?;
    let mut args = Vec::new();
    quote_argument(&mut args, program.as_os_str())?;
    for a in cmd.get_args() {
        args.push(b' ' as u16);
        quote_argument(&mut args, a)?;
    }
    args.push(0);
    if args.len() > crate::terminal::WINDOWS_COMMAND_LINE_LIMIT {
        return Err(crate::terminal::windows_command_line_error());
    }
    let job = Job::new()?;
    let startup = STARTUPINFOEXW {
        StartupInfo: STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOEXW>() as u32,
            dwFlags: STARTF_USESTDHANDLES,
            hStdInput: handles[0],
            hStdOutput: handles[1],
            hStdError: handles[2],
            ..Default::default()
        },
        lpAttributeList: attributes.p,
    };
    let pipes = endpoint.is_none();
    let mut flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED;
    if pipes {
        flags |= CREATE_NO_WINDOW;
    }
    let clean_environment=if expected_appcontainer.is_some(){
        flags|=CREATE_UNICODE_ENVIRONMENT;
        // These paths are the tested minimal bootstrap environment for the
        // registered AppContainer. Do not pass arbitrary desktop variables.
        let mut block=Vec::new();
        for key in ["LOCALAPPDATA","SystemRoot","USERPROFILE"] {
            let value=std::env::var_os(key).ok_or_else(||format!("Windows {key} is unavailable"))?;
            if !Path::new(&value).is_absolute(){return Err(format!("Windows {key} is not absolute"));}
            block.extend(key.encode_utf16());
            block.push(b'=' as u16);
            block.extend(wide(&value)?);
        }
        block.push(0);
        Some(block)
    }else if cargo_offline {
        flags|=CREATE_UNICODE_ENVIRONMENT;
        // Only the fixed Rust-analyzer launch uses this mode. Preserve the Full
        // host environment, but force network-offline Cargo and Rustup.
        let mut vars=std::env::vars_os().filter(|(k,_)|!["CARGO_NET_OFFLINE","RUSTUP_NO_UPDATE_CHECK","RUSTUP_TOOLCHAIN"].iter().any(|name|k.to_string_lossy().eq_ignore_ascii_case(name))).collect::<Vec<_>>();
        vars.push(("CARGO_NET_OFFLINE".into(),"true".into()));
        vars.push(("RUSTUP_NO_UPDATE_CHECK".into(),"1".into()));
        // Pin the already-installed analyzer's matching toolchain instead of
        // allowing a project toolchain override to auto-install on first use.
        vars.push(("RUSTUP_TOOLCHAIN".into(),if cfg!(target_arch="aarch64"){"stable-aarch64-pc-windows-msvc"}else{"stable-x86_64-pc-windows-msvc"}.into()));
        vars.sort_by_key(|(k,_)|k.to_string_lossy().to_uppercase());
        let mut block=Vec::new();
        for (k,v) in vars{
            let mut k=wide(&k)?;k.pop();block.extend(k);
            block.push(b'=' as u16);block.extend(wide(&v)?);
        }
        block.push(0);Some(block)
    }else{None};
    let environment=clean_environment.as_ref().map(|block|block.as_ptr().cast());
    let mut info = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessW(
            PCWSTR(program_w.as_ptr()),
            Some(PWSTR(args.as_mut_ptr())),
            None,
            None,
            pipes,
            flags,
            environment,
            PCWSTR(cwd.as_ptr()),
            &startup.StartupInfo,
            &mut info,
        )
    }
    .map_err(|e| format!("Managed process creation: {e}"))?;
    let process = unsafe { OwnedHandle::from_raw_handle(info.hProcess.0) };
    let thread = unsafe { OwnedHandle::from_raw_handle(info.hThread.0) };
    // Assignment and refreshed authorization precede the first instruction
    // of the user command. Failure never falls back to an uncontained child.
    let setup = (|| {
        job.assign(info.hProcess)?;
        if let Some(sid)=expected_appcontainer { check_child_appcontainer(info.hProcess,sid)?; }
        before_resume()?;
        if unsafe { ResumeThread(HANDLE(thread.as_raw_handle())) } == u32::MAX {
            return Err(format!(
                "Could not resume admitted process: {}",
                io::Error::last_os_error()
            ));
        }
        Ok(())
    })();
    if let Err(error) = setup {
        unsafe {
            let _ = TerminateProcess(info.hProcess, CANCEL_EXIT_CODE);
        }
        return Err(error);
    }
    Ok(Child {
        process,
        job,
        endpoint,
    })
}
pub(crate) fn spawn(
    cmd: &Command,
    size: PtySize,
    before_resume: impl FnOnce() -> Result<(), String>,
) -> Result<(Child, Endpoint, File, File), String> {
    let api = api()?;
    let (con_in, agent_writer) = pipe()?;
    let (agent_reader, con_out) = pipe()?;
    let mut handle = std::ptr::null_mut();
    let code = unsafe {
        (api.create)(
            coord(size),
            con_in.as_raw_handle(),
            con_out.as_raw_handle(),
            0,
            &mut handle,
        )
    };
    if code < 0 || handle.is_null() {
        return Err(format!("ConPTY unavailable: 0x{:08x}", code as u32));
    }
    let endpoint = Endpoint(Arc::new(Mutex::new(Some(Console { handle, api }))));
    // The pseudoconsole attribute holds the HPCON value itself, not &HPCON.
    let launched = Attributes::new(
        PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
        handle.cast_const(),
        std::mem::size_of::<H>(),
    )
    .and_then(|attributes| {
        spawn_child(
            cmd,
            &attributes,
            [INVALID_HANDLE_VALUE; 3],
            Some(endpoint.clone()),
            None,
            false,
            before_resume,
        )
    });
    drop(con_in);
    drop(con_out);
    match launched {
        Ok(child) => Ok((
            child,
            endpoint,
            File::from(agent_writer),
            File::from(agent_reader),
        )),
        Err(e) => {
            endpoint.close();
            Err(e)
        }
    }
}
pub(crate) fn spawn_pipes(
    cmd: &Command,
    before_resume: impl FnOnce() -> Result<(), String>,
) -> Result<(Child, File, File, File), String> {
    spawn_pipes_with_appcontainer(cmd,None,false,before_resume)
}

/// Fixed analyzer launch only, with the same native job and suspended admission.
pub(crate) fn spawn_rust_analyzer_pipes(cmd:&Command,before_resume:impl FnOnce()->Result<(),String>)->Result<(Child,File,File,File),String>{
    spawn_pipes_with_appcontainer(cmd,None,true,before_resume)
}

/// Internal launch adapter. The caller must independently provision and
/// authorize a registered AppContainer and its filesystem scope. No fallback.
///
/// # Safety
/// The SID must point to a live Win32 SID for this entire call.
pub(crate) unsafe fn spawn_appcontainer_pipes(cmd:&Command,sid:PSID,before_resume:impl FnOnce()->Result<(),String>) -> Result<(Child,File,File,File),String> {
    if sid.0.is_null() || !unsafe{IsValidSid(sid)}.as_bool(){return Err("Invalid AppContainer identity".into());}
    spawn_pipes_with_appcontainer(cmd,Some(sid),false,before_resume)
}

pub(crate) fn spawn_registered_appcontainer_pipes(cmd:&Command,sid_text:&str,before_resume:impl FnOnce()->Result<(),String>) -> Result<(Child,File,File,File),String> {
    use windows::Win32::{Foundation::{HLOCAL,LocalFree},Security::Authorization::ConvertStringSidToSidW};
    if !sid_text.starts_with("S-1-15-2-") || sid_text.len()>192 {
        return Err("Invalid registered AppContainer identity".into());
    }
    let encoded=wide(OsStr::new(sid_text))?;
    let mut sid=PSID::default();
    unsafe{ConvertStringSidToSidW(PCWSTR(encoded.as_ptr()),&mut sid)}.map_err(|e|e.to_string())?;
    let result=unsafe{spawn_appcontainer_pipes(cmd,sid,before_resume)};
    let _=unsafe{LocalFree(Some(HLOCAL(sid.0)))};
    result
}

fn spawn_pipes_with_appcontainer(cmd:&Command,sid:Option<PSID>,cargo_offline:bool,before_resume:impl FnOnce()->Result<(),String>) -> Result<(Child,File,File,File),String> {
    let (child_in, input) = pipe()?;
    let (stdout, child_out) = pipe()?;
    let (stderr, child_err) = pipe()?;
    let handles = [
        HANDLE(child_in.as_raw_handle()),
        HANDLE(child_out.as_raw_handle()),
        HANDLE(child_err.as_raw_handle()),
    ];
    // Exactly the stdio child ends, never the app's handles or the parent's
    // pipe ends. They are closed here immediately after Win32 duplicates them.
    for h in handles {
        unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) }
            .map_err(|e| e.to_string())?;
    }
    let mut entries=vec![(PROC_THREAD_ATTRIBUTE_HANDLE_LIST,handles.as_ptr().cast(),std::mem::size_of_val(&handles))];
    let caps=sid.map(|sid|SECURITY_CAPABILITIES{AppContainerSid:sid,..Default::default()});
    if let Some(caps)=&caps {
        entries.push((PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,(caps as *const SECURITY_CAPABILITIES).cast(),std::mem::size_of_val(caps)));
    }
    let attr=Attributes::from_entries(&entries)?;
    let child = spawn_child(cmd, &attr, handles, None, sid, cargo_offline, before_resume)?;
    Ok((
        child,
        File::from(input),
        File::from(stdout),
        File::from(stderr),
    ))
}


fn check_child_appcontainer(process:HANDLE,expected:PSID)->Result<(),String>{
    let mut token=HANDLE::default();
    unsafe{OpenProcessToken(process,TOKEN_QUERY,&mut token)}.map_err(|e|format!("Cannot verify AppContainer child token: {e}"))?;
    let token=unsafe{OwnedHandle::from_raw_handle(token.0)};
    let mut needed=0u32;
    let h=HANDLE(token.as_raw_handle());
    let _=unsafe{GetTokenInformation(h,TokenAppContainerSid,None,0,&mut needed)};
    if !(std::mem::size_of::<TOKEN_APPCONTAINER_INFORMATION>() as u32..=65536).contains(&needed){
        return Err("AppContainer child token has invalid SID information".into());
    }
    let mut result=vec![0usize;(needed as usize).div_ceil(std::mem::size_of::<usize>())];
    unsafe{GetTokenInformation(h,TokenAppContainerSid,Some(result.as_mut_ptr().cast()),needed,&mut needed)}
        .map_err(|e|format!("Cannot read AppContainer child SID: {e}"))?;
    let actual=unsafe{(*result.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>()).TokenAppContainer};
    if actual.0.is_null(){return Err("Managed child did not receive an AppContainer token".into());}
    unsafe{EqualSid(actual,expected)}.map_err(|_|"Managed child AppContainer identity did not match".into())
}

#[cfg(test)]
#[test]
fn restricted_launch_denies_invalid_identity_before_admission() {
    let result=unsafe{spawn_appcontainer_pipes(&Command::new("must-not-launch"),PSID::default(),
        ||panic!("Invalid identity must fail before admission"))};
    assert!(matches!(result,Err(ref e) if e=="Invalid AppContainer identity"));
}

#[cfg(test)]
#[test]
#[ignore = "requires the isolated registered AppContainer fixture harness"]
fn registered_appcontainer_native_pipe_fixture() {
    use windows::Win32::{Foundation::{HLOCAL,LocalFree},Security::Authorization::ConvertStringSidToSidW};
    use std::io::{Read,Write};
    let get=|key|std::env::var_os(key).expect("missing isolated fixture setting");
    let root=PathBuf::from(get("AGENT_CHAT_APPCONTAINER_FIXTURE_DIR"));
    let canonical=crate::project_context::canonical_directory(&root).unwrap();
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    assert_eq!(canonical.parent(),Some(target.as_path()));
    assert_eq!(canonical.file_name(),Some(OsStr::new("appcontainer-process-probe")));
    let sid_text=wide(&get("AGENT_CHAT_APPCONTAINER_FIXTURE_SID")).unwrap();
    let mut sid=PSID::default();
    unsafe{ConvertStringSidToSidW(PCWSTR(sid_text.as_ptr()),&mut sid)}.unwrap();
    let mut command=Command::new(root.join("fixture-rust-pipes.exe"));
    command.current_dir(&root)
        .arg(root.join(get("AGENT_CHAT_APPCONTAINER_FIXTURE_ALLOWED")))
        .arg(root.join(get("AGENT_CHAT_APPCONTAINER_FIXTURE_DENIED")));
    let launched=unsafe{spawn_appcontainer_pipes(&command,sid,||Ok(()))};
    let _=unsafe{LocalFree(Some(HLOCAL(sid.0)))};
    let (child,mut stdin,mut stdout,mut stderr)=launched.unwrap();
    stdin.write_all(b"stdin-fixture").unwrap();
    drop(stdin);
    let deadline=Instant::now()+Duration::from_secs(8);
    let status=loop{
        if let Some(status)=child.try_wait().unwrap(){break status;}
        if Instant::now()>=deadline {panic!("isolated pipe fixture timed out");}
        std::thread::sleep(Duration::from_millis(10));
    };
    let mut out=String::new();stdout.read_to_string(&mut out).unwrap();
    let mut err=String::new();stderr.read_to_string(&mut err).unwrap();
    assert_eq!(status,0,"{status:?}: {out:?} {err:?}");
    assert_eq!(out.trim(),"verified-stdout");
    assert_eq!(err.trim(),"verified-stderr");
}

/// Locally provisioned zero-capability identity. Owns only its unique profile
/// and the one inheritable ACE on the application's default workspace.
#[cfg(all(windows,feature="desktop"))]
pub(crate) struct ProvisionedWorkspace {
    pub name:String, pub sid:String, root:PathBuf, retained:bool,
}
#[cfg(all(windows,feature="desktop"))]
#[link(name="userenv")]
unsafe extern "system" {
    fn CreateAppContainerProfile(name:*const u16, display:*const u16, description:*const u16,
        caps:*const c_void,count:u32,sid:*mut PSID)->i32;
    fn DeleteAppContainerProfile(name:*const u16)->i32;
}
#[cfg(all(windows,feature="desktop"))]
impl ProvisionedWorkspace {
    pub(crate) fn create(root:&Path)->Result<Self,String> {
        use windows::Win32::{Foundation::{HLOCAL,LocalFree},Security::{FreeSid,Authorization::ConvertSidToStringSidW}};
        crate::managed_path::validate_default_workspace(root)?;
        let name=format!("AgentChat.Workspace.{}",uuid::Uuid::new_v4().simple());
        let encoded=wide(OsStr::new(&name))?;
        let mut raw=PSID::default();
        let result=unsafe{CreateAppContainerProfile(encoded.as_ptr(),encoded.as_ptr(),encoded.as_ptr(),std::ptr::null(),0,&mut raw)};
        if result<0{return Err(format!("Windows refused the restricted profile (HRESULT {:#010x})",result as u32));}
        let mut owner=Self{name,sid:String::new(),root:root.to_owned(),retained:false};
        let mut output=PWSTR::null();
        let result=unsafe{ConvertSidToStringSidW(raw,&mut output)};
        let _=unsafe{FreeSid(raw)};
        result.map_err(|e|format!("Cannot read restricted profile identity: {e}"))?;
        let sid=unsafe{output.to_string()};
        let _=unsafe{LocalFree(Some(HLOCAL(output.0.cast())))};
        owner.sid=sid.map_err(|e|e.to_string())?;
        owner.acl(true)?;
        Ok(owner)
    }

    fn acl(&self, grant:bool)->Result<(),String>{
        crate::managed_path::validate_default_workspace(&self.root)?;
        let system=std::env::var_os("SystemRoot").ok_or("Windows SystemRoot is unavailable")?;
        let path=Path::new(&system);
        if !path.is_absolute(){return Err("Windows SystemRoot is not absolute".into());}
        let mut command=Command::new(path.join("System32").join("icacls.exe"));
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW.0)
            .arg(&self.root).arg(if grant{"/grant"}else{"/remove:g"});
        command.arg(if grant{format!("*{}:(OI)(CI)M",self.sid)}else{format!("*{}",self.sid)});
        let output=command.output().map_err(|e|format!("Cannot manage restricted workspace ACL: {e}"))?;
        if !output.status.success(){return Err(format!("Windows refused the restricted workspace ACL (exit {:?})",output.status.code()));}
        Ok(())
    }

    pub(crate) fn retain(mut self){self.retained=true;}

    pub(crate) fn remove(name:&str,sid:&str,root:&Path)->Result<(),String>{
        if !name.strip_prefix("AgentChat.Workspace.").is_some_and(|id|id.len()==32&&id.bytes().all(|b|b.is_ascii_hexdigit()))
            || !sid.starts_with("S-1-15-2-") || !sid.bytes().all(|b|b.is_ascii_digit()||b==b'S'||b==b'-'){
            return Err("Not an Agent Chat restricted workspace identity".into());
        }
        let instance=Self{name:name.into(),sid:sid.into(),root:root.to_owned(),retained:true};
        let acl=instance.acl(false);
        let encoded=wide(OsStr::new(name))?;
        let result=unsafe{DeleteAppContainerProfile(encoded.as_ptr())};
        if result<0{return Err(format!("Windows could not remove the restricted profile (HRESULT {:#010x})",result as u32));}
        acl
    }
}
#[cfg(all(windows,feature="desktop"))]
impl Drop for ProvisionedWorkspace {
    fn drop(&mut self){
        if self.retained{return;}
        if self.sid.is_empty(){
            if let Ok(name)=wide(OsStr::new(&self.name)){unsafe{DeleteAppContainerProfile(name.as_ptr());}}
        }else if let Err(e)=Self::remove(&self.name,&self.sid,&self.root){
            eprintln!("Restricted profile rollback did not complete: {e}");
        }
    }
}
