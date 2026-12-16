#![cfg(windows)]

#[path = "../src/process_gate.rs"]
mod process_gate;
#[path = "../src/windows_process.rs"]
mod windows_process;

use base64::Engine;
use std::{
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};
use windows_process::{CANCEL_EXIT_CODE, Job};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("agent-chat job {}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn helper() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_agent-chat"))
}
fn encode(script: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(
        script
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    )
}
fn powershell(root: &Path, script: &str) -> Command {
    let ps = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut command = Command::new(ps);
    command.current_dir(root).env("AC40_ROOT", root).args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-EncodedCommand",
        &encode(script),
    ]);
    command
}
fn wait_for_marker(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !path.exists() {
        assert!(Instant::now() < deadline, "marker not created: {path:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}
#[test]
fn rejected_admission_never_launches_the_target() {
    let root = Fixture::new();
    let command = powershell(
        &root.0,
        "[IO.File]::WriteAllText((Join-Path $env:AC40_ROOT 'unexpected'), 'bad')",
    );
    let result = Job::spawn(&command, helper(), || {
        Err("STEERING_REQUIRED: fixture".into())
    });
    assert_eq!(result.err().as_deref(), Some("STEERING_REQUIRED: fixture"));
    assert!(!root.0.join("unexpected").exists());
}
#[test]
fn ordinary_job_preserves_stdout_stderr_exit_code_environment_and_directory() {
    let root = Fixture::new();
    let mut command = powershell(
        &root.0,
        "if ((Get-Location).Path -ne $env:AC40_ROOT -or $env:AC40_EXTRA -ne 'value with spaces') {exit 99}; [Console]::Write('out'); [Console]::Error.Write('err'); exit 7",
    );
    command.env("AC40_EXTRA", "value with spaces");
    let (child, job) = Job::spawn(&command, helper(), || Ok(())).unwrap();
    let result = child.wait_with_output().unwrap();
    assert_eq!(result.status.code(), Some(7));
    assert_eq!(result.stdout, b"out");
    assert_eq!(result.stderr, b"err");
    assert_eq!(job.active_processes().unwrap(), 0);
}
#[test]
fn cancelling_one_job_stops_descendants_but_not_another_job() {
    let root = Fixture::new();
    let descendant = "[IO.File]::WriteAllText((Join-Path $env:AC40_ROOT 'ready'), 'ready'); Start-Sleep -Seconds 5; [IO.File]::WriteAllText((Join-Path $env:AC40_ROOT 'escaped'), 'bad')";
    let mut command = powershell(
        &root.0,
        "$p = Start-Process -FilePath (Join-Path $PSHOME 'powershell.exe') -ArgumentList @('-NoProfile','-NonInteractive','-EncodedCommand',$env:AC40_CHILD) -NoNewWindow -PassThru; $p.WaitForExit(); exit $p.ExitCode",
    );
    command.env("AC40_CHILD", encode(descendant));
    let (mut child, job) = Job::spawn(&command, helper(), || Ok(())).unwrap();
    let other = powershell(
        &root.0,
        "Start-Sleep -Seconds 1; [IO.File]::WriteAllText((Join-Path $env:AC40_ROOT 'other'), 'ok'); exit 0",
    );
    let (mut other_child, other_job) = Job::spawn(&other, helper(), || Ok(())).unwrap();
    wait_for_marker(&root.0.join("ready"));
    assert!(job.active_processes().unwrap() >= 3);
    let (confirmed, status) = job.terminate(&mut child);
    assert!(confirmed);
    assert_eq!(status.unwrap().code().unwrap() as u32, CANCEL_EXIT_CODE);
    assert_eq!(job.active_processes().unwrap(), 0);
    assert!(other_child.wait().unwrap().success());
    drop(other_job);
    assert!(root.0.join("other").exists());
    std::thread::sleep(Duration::from_secs(5));
    assert!(!root.0.join("escaped").exists());
}
