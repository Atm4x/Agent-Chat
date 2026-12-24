use std::{
    ffi::OsString,
    io::Write,
    os::windows::{io::{AsRawHandle,FromRawHandle,OwnedHandle}, process::CommandExt},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::HANDLE,
        System::JobObjects::*,
    },
    core::PCWSTR,
};

pub(crate) const CHILD_MODE: &str = "--managed-windows-process-child";
pub(crate) const CANCEL_EXIT_CODE: u32 = 0xE043_0040;

pub(crate) fn enabled() -> bool {
    std::env::var_os("AGENT_CHAT_WINDOWS_JOB_OBJECTS").as_deref() == Some(std::ffi::OsStr::new("1"))
}

// Owned kernel handles can safely move between worker/watchdog threads.
pub(crate) struct Job(OwnedHandle);

impl Job {
    pub(crate) fn new() -> Result<Self, String> {
        let handle=unsafe { CreateJobObjectW(None, PCWSTR::null()) }.map_err(|e| e.to_string())?;
        let job=Self(unsafe{OwnedHandle::from_raw_handle(handle.0)});
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        unsafe {
            SetInformationJobObject(
                HANDLE(job.0.as_raw_handle()),
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limits) as u32,
            )
        }
        .map_err(|e| e.to_string())?;
        Ok(job)
    }

    pub(crate) fn assign(&self,process:HANDLE)->Result<(),String>{
        unsafe{AssignProcessToJobObject(HANDLE(self.0.as_raw_handle()),process)}.map_err(|e|format!("Windows Job Object assignment failed: {e}"))
    }
    pub(crate) fn signal(&self)->bool{unsafe{TerminateJobObject(HANDLE(self.0.as_raw_handle()),CANCEL_EXIT_CODE)}.is_ok()}
    pub(crate) fn spawn(
        command: &Command,
        executable: &Path,
        before_start: impl FnOnce() -> Result<(), String>,
    ) -> Result<(Child, Self), String> {
        let job = Self::new()?;
        // The helper cannot launch the requested executable until the parent
        // has assigned it to the private job and revalidated admission.
        let mut gate = Command::new(executable);
        gate.arg(CHILD_MODE)
            .arg(command.get_program())
            .args(command.get_args());
        if let Some(dir) = command.get_current_dir() {
            gate.current_dir(dir);
        }
        for (key, value) in command.get_envs() {
            match value {
                Some(value) => {
                    gate.env(key, value);
                }
                None => {
                    gate.env_remove(key);
                }
            }
        }
        gate.creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = gate.spawn().map_err(crate::terminal::windows_spawn_error)?;
        let setup = (|| {
            job.assign(HANDLE(child.as_raw_handle().cast()))?;
            before_start()?;
            let input = child.stdin.as_mut().ok_or("Missing process start gate")?;
            input
                .write_all(&[crate::process_gate::RELEASE])
                .map_err(|e| e.to_string())?;
            Ok::<_, String>(())
        })();
        if let Err(error) = setup {
            drop(child.stdin.take());
            // No release was sent on failed assignment or admission. Do not
            // fall back to an uncontained launch.
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        Ok((child, job))
    }

    pub(crate) fn active_processes(&self) -> Result<u32, String> {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        unsafe {
            QueryInformationJobObject(
                Some(HANDLE(self.0.as_raw_handle())),
                JobObjectBasicAccountingInformation,
                (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                std::mem::size_of_val(&info) as u32,
                None,
            )
        }
        .map_err(|e| e.to_string())?;
        Ok(info.ActiveProcesses)
    }

    pub(crate) fn terminate(&self, child: &mut Child) -> (bool, Option<ExitStatus>) {
        let signalled = self.signal();
        if !signalled {
            let _ = child.kill();
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut status = None;
        loop {
            if status.is_none() {
                status = child.try_wait().ok().flatten();
            }
            if signalled && status.is_some() && self.active_processes() == Ok(0) {
                return (true, status);
            }
            if Instant::now() >= deadline {
                return (false, status);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

pub(crate) fn run_child(mut args: impl Iterator<Item = OsString>) -> i32 {
    let Some(program) = args.next() else {
        return 125;
    };
    if crate::process_gate::await_release(std::io::stdin().lock()).is_err() {
        return 125;
    }
    match Command::new(program)
        .args(args)
        .creation_flags(0x08000000)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
    {
        Ok(status) => status.code().unwrap_or(125),
        Err(error) => {
            eprintln!("Managed process failed to start: {error}");
            125
        }
    }
}
