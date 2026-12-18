//! Optional local handoff of the existing Worker proof. This transports data;
//! only the independently invoked verifier can report verified origin.
use serde_json::Value;

pub(super) fn validate_nonce(nonce: &str) -> Result<(), String> {
    if nonce.len() != 32 || !nonce.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return Err("Invalid local receipt relay nonce".into());
    }
    Ok(())
}

#[cfg(windows)]
fn require_same_user(pipe: &tokio::net::windows::named_pipe::NamedPipeClient) -> Result<(), String> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows::{
        core::BOOL,
        Win32::{
            Foundation::HANDLE,
            Security::{EqualSid, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser},
            System::Threading::{GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION},
        },
    };

    // Win32 GetNamedPipeServerProcessId is available since Vista. Declared
    // locally to avoid adding unrelated SDK features to desktop builds.
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetNamedPipeServerProcessId(pipe: HANDLE, server_process_id: *mut u32) -> BOOL;
    }

    fn token_user(process: HANDLE, buffer: &mut [usize; 128]) -> windows::core::Result<()> {
        let mut token = HANDLE::default();
        let mut size = 0;
        // The aligned buffer lives through EqualSid; TOKEN_USER's SID pointer
        // references bytes in this caller-owned buffer.
        unsafe {
            OpenProcessToken(process, TOKEN_QUERY, &mut token)?;
            let _token = OwnedHandle::from_raw_handle(token.0);
            GetTokenInformation(token, TokenUser, Some(buffer.as_mut_ptr().cast()),
                std::mem::size_of_val(buffer) as u32, &mut size)?;
        }
        Ok(())
    }

    let denied = || "Local verifier pipe server identity could not be confirmed".to_string();
    let mut pid = 0;
    let mut local = [0usize; 128];
    let mut peer = [0usize; 128];
    unsafe {
        if !GetNamedPipeServerProcessId(HANDLE(pipe.as_raw_handle()), &mut pid).as_bool() || pid == 0 {
            return Err(denied());
        }
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map_err(|_| denied())?;
        let _owned = OwnedHandle::from_raw_handle(proc.0);
        token_user(GetCurrentProcess(), &mut local).map_err(|_| denied())?;
        token_user(proc, &mut peer).map_err(|_| denied())?;
        let local = &*local.as_ptr().cast::<TOKEN_USER>();
        let peer = &*peer.as_ptr().cast::<TOKEN_USER>();
        EqualSid(local.User.Sid, peer.User.Sid).map_err(|_| denied())?;
    }
    Ok(())
}

#[cfg(windows)]
pub(super) async fn send(nonce: &str, envelope: &Value) -> Result<(), String> {
    use tokio::{io::AsyncWriteExt, net::windows::named_pipe::ClientOptions, time::{Duration, timeout}};
    use windows::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;

    validate_nonce(nonce)?;
    let bytes = serde_json::to_vec(envelope).map_err(|_| "Cannot encode receipt relay envelope")?;
    if bytes.len() > 512 * 1024 {
        return Err("Receipt relay envelope exceeds 512 KiB".into());
    }
    // Never open a caller-provided path, filesystem file, or network pipe. The
    // identification-only QoS prevents the server impersonating the client.
    let path = format!(r"\\.\pipe\agentchat-owner-verify-{nonce}");
    let mut pipe = ClientOptions::new().read(false).write(true)
        .security_qos_flags(SECURITY_IDENTIFICATION.0)
        .open(&path).map_err(|_| "Local verifier pipe is not ready")?;
    require_same_user(&pipe)?;
    timeout(Duration::from_secs(5), pipe.write_all(&bytes)).await
        .map_err(|_| "Local verifier pipe timed out")?
        .map_err(|_| "Local verifier pipe did not accept the envelope")?;
    drop(pipe); // EOF terminates the single bounded envelope.
    Ok(())
}

#[cfg(not(windows))]
pub(super) async fn send(_: &str, _: &Value) -> Result<(), String> {
    Err("Local receipt relay is supported only on Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_fixed_local_pipe_suffix_can_be_supplied() {
        assert!(validate_nonce("0123456789abcdef0123456789abcdef").is_ok());
        for malformed in ["", "/", r"\\other\pipe\agentchat-owner-verify", "0123456789abcdef0123456789abcdEf",
            "0123456789abcdef0123456789abcdef0", "0123456789abcdef0123456789abcde/", "0123456789abcdef0123456789abcde\n"] {
            assert!(validate_nonce(malformed).is_err());
        }
    }
}
