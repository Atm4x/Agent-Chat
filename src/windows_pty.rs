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
        let mut bytes = 0;
        unsafe {
            let _ = InitializeProcThreadAttributeList(None, 1, None, &mut bytes);
        }
        if bytes == 0 {
            return Err("Windows startup attributes unavailable".into());
        }
        let mut aligned = vec![0usize; bytes.div_ceil(std::mem::size_of::<usize>())];
        let p = LPPROC_THREAD_ATTRIBUTE_LIST(aligned.as_mut_ptr().cast());
        unsafe { InitializeProcThreadAttributeList(Some(p), 1, None, &mut bytes) }
            .map_err(|e| e.to_string())?;
        let out = Self {
            _aligned: aligned,
            p,
        };
        unsafe { UpdateProcThreadAttribute(out.p, 0, kind as usize, Some(value), len, None, None) }
            .map_err(|e| e.to_string())?;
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
    before_resume: impl FnOnce() -> Result<(), String>,
) -> Result<Child, String> {
    if cmd.get_envs().next().is_some() {
        return Err("Explicit managed process environment overrides are not supported".into());
    }
    let program = program_path(cmd.get_program())?;
    let program_w = wide(program.as_os_str())?;
    let cwd = wide(
        cmd.get_current_dir()
            .ok_or("Missing terminal working directory")?
            .as_os_str(),
    )?;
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
    let mut info = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessW(
            PCWSTR(program_w.as_ptr()),
            Some(PWSTR(args.as_mut_ptr())),
            None,
            None,
            pipes,
            flags,
            None,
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
    let attr = Attributes::new(
        PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
        handles.as_ptr().cast(),
        std::mem::size_of_val(&handles),
    )?;
    let child = spawn_child(cmd, &attr, handles, None, before_resume)?;
    Ok((
        child,
        File::from(input),
        File::from(stdout),
        File::from(stderr),
    ))
}
