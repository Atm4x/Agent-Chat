use serde::{Deserialize, Serialize};
use std::{path::Path, process::Command};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    #[serde(rename = "powershell")]
    PowerShell,
    Wsl,
    Sh,
}

impl Backend {
    pub fn configured(native_opt_in: bool) -> Result<Self, String> {
        Self::from_configuration(std::env::var("AGENT_CHAT_TERMINAL_BACKEND"), native_opt_in)
    }

    fn from_configuration(value: Result<String,std::env::VarError>, native_opt_in: bool) -> Result<Self,String> {
        let value = match value {
            Ok(value) => value,
            Err(std::env::VarError::NotPresent) if native_opt_in => {
                if cfg!(windows) { "powershell".to_owned() } else if cfg!(unix) { "sh".to_owned() } else { return Err("No native shell on this OS".into()); }
            },
            Err(std::env::VarError::NotPresent) => return Err("Terminal disabled: enable local execution for the native shell or configure AGENT_CHAT_TERMINAL_BACKEND locally".into()),
            Err(_) => return Err("Invalid terminal backend configuration".into()),
        };
        let backend = match value.as_str() {
            "disabled" => return Err("Terminal explicitly disabled by launcher".into()),
            "powershell" => Self::PowerShell,
            "wsl" => Self::Wsl,
            "sh" => Self::Sh,
            _ => return Err("Unsupported terminal backend".into()),
        };
        if !backend.supported() {
            return Err("Terminal backend is not supported on this OS".into());
        }
        Ok(backend)
    }

    fn supported(self) -> bool {
        match self {
            Self::PowerShell | Self::Wsl => cfg!(windows),
            Self::Sh => cfg!(unix),
        }
    }

    pub fn running_cancellation(self) -> &'static str {
        #[cfg(unix)]
        if self == Self::Sh { return "managed_process_group"; }
        #[cfg(windows)]
        if self == Self::PowerShell && crate::windows_process::enabled() { return "windows_job_object_preview"; }
        "unsupported"
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::PowerShell => "PowerShell",
            Self::Wsl => "WSL / sh",
            Self::Sh => "sh",
        }
    }
}

pub(crate) const DEFAULT_SHELL_TIMEOUT_SECONDS:u64=1800;

pub fn validate(command: &str, timeout_seconds: u64) -> Result<(), String> {
    validate_with_timeout_limit(command, timeout_seconds, 600)
}

pub(crate) fn validate_managed(command:&str,timeout_seconds:u64)->Result<(),String>{
    // Zero is the internal no-timer sentinel, never an implicit authorization.
    // The exact chat-specific ceiling is enforced by Store at queue and spawn admission.
    let _=timeout_seconds;
    validate_command_text(command)
}

fn validate_with_timeout_limit(command:&str,timeout_seconds:u64,max:u64)->Result<(),String>{
    validate_command_text(command)?;
    if !(1..=max).contains(&timeout_seconds) {return Err(format!("Timeout must be between 1 and {max} seconds"));}
    Ok(())
}

fn validate_command_text(command:&str)->Result<(),String>{
    if command.trim().is_empty() {
        return Err("Command must not be empty".into());
    }
    if command.chars().any(|c| (c.is_control() && c != '\n' && c != '\t') || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200b}'..='\u{200f}' | '\u{feff}')) {
        return Err("Command contains unsupported invisible control characters".into());
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) const WINDOWS_COMMAND_LINE_LIMIT: usize = 32_767; // includes terminating NUL

#[cfg(windows)]
pub(crate) fn windows_command_line_error() -> String {
    "Encoded command line exceeds the Windows CreateProcess limit (32,767 UTF-16 code units including arguments and terminator); use a shorter command or invoke an existing script from the authorized workspace".into()
}

#[cfg(windows)]
pub(crate) fn windows_spawn_error(error: std::io::Error) -> String {
    if error.raw_os_error() == Some(206) { // ERROR_FILENAME_EXCED_RANGE can also be a long path.
        format!("Windows rejected the command line or executable path as too long: {error}. Use a shorter command or invoke an existing script from the authorized workspace")
    } else {
        error.to_string()
    }
}

#[cfg(windows)]
fn windows_executable(relative: &str) -> Result<std::path::PathBuf, String> {
    let root = std::env::var_os("SystemRoot").ok_or("SystemRoot is missing")?;
    let root = std::path::PathBuf::from(root);
    if !root.is_absolute() { return Err("SystemRoot is not absolute".into()); }
    Ok(root.join("System32").join(relative))
}

#[cfg(windows)]
fn wsl_directory(root: &Path) -> Result<String, String> {
    let path = root.to_str().ok_or("Invalid Windows path")?;
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    if path.as_bytes().get(1) != Some(&b':') || !path.as_bytes()[0].is_ascii_alphabetic() {
        return Err("WSL backend requires a local drive directory (not UNC)".into());
    }
    Ok(path.to_owned())
}

pub fn command(backend: Backend, root: &Path, script: &str) -> Result<Command, String> {
    if !backend.supported() { return Err("Backend is unsupported on this OS".into()); }
    let mut cmd = match backend {
        Backend::Sh => {
            let mut c = Command::new("/bin/sh");
            c.args(["-c", script]);
            c
        }
        #[cfg(windows)]
        Backend::PowerShell => {
            use base64::Engine;
            use std::os::windows::ffi::OsStrExt;
            let program = windows_executable(r"WindowsPowerShell\v1.0\powershell.exe")?;
            let args = ["-NoLogo", "-NoProfile", "-NonInteractive", "-EncodedCommand"];
            // Executable quotes, argument spaces, and the final NUL all count.
            let prefix = program.as_os_str().encode_wide().count() + 2
                + args.iter().map(|arg| 1 + arg.len()).sum::<usize>() + 2;
            let encoded_len = script.encode_utf16().count().saturating_mul(2).div_ceil(3).saturating_mul(4);
            if prefix.saturating_add(encoded_len) > WINDOWS_COMMAND_LINE_LIMIT {
                return Err(windows_command_line_error());
            }
            let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let encoded = base64::engine::general_purpose::STANDARD.encode(utf16);
            let mut c = Command::new(program);
            c.args(args).arg(encoded);
            c
        }
        #[cfg(windows)]
        Backend::Wsl => {
            let mut c = Command::new(windows_executable("wsl.exe")?);
            c.arg("--cd").arg(wsl_directory(root)?).args(["--exec", "/bin/sh", "-c", script]);
            c
        }
        #[cfg(not(windows))]
        _ => return Err("Windows terminal backend is unavailable".into()),
    };
    cmd.current_dir(root);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    Ok(cmd)
}

// EncodedCommand on Windows PowerShell 5.1 can serialize redirected error and
// warning streams as CLIXML. This is deliberately NOT a general XML parser:
// only the exact, flat PowerShell text-stream envelope is accepted. No object
// materialization, DTD, external entity, nesting or recursive expansion.
pub(crate) fn clixml_text(bytes: &[u8]) -> Option<String> {
    if bytes.len() > 128*1024 { return None; }
    let text=std::str::from_utf8(bytes).ok()?;
    let text=text.strip_prefix("#< CLIXML\r\n").or_else(||text.strip_prefix("#< CLIXML\n"))?;
    let mut body=text.strip_prefix("<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\">")?
        .trim_end().strip_suffix("</Objs>")?;
    let mut out=String::new();
    let mut records=0;
    while !body.is_empty(){
        let b=body.strip_prefix("<S S=\"")?;
        let (kind,rest)=b.split_once("\">")?;
        if !["error","warning","verbose","debug","information"].iter().any(|k|kind.eq_ignore_ascii_case(k)){return None;}
        let (encoded,next)=rest.split_once("</S>")?;
        if encoded.contains('<'){return None;}
        records+=1;
        if records>1024{return None;}
        let mut xml=String::new();
        let mut input=encoded;
        while let Some((prefix,entity))=input.split_once('&'){
            xml.push_str(prefix);
            let (entity,rest)=entity.split_once(';')?;
            let c=match entity {
                "amp"=>'&',"lt"=>'<',"gt"=>'>',"quot"=>'"',"apos"=>'\'',
                numeric if numeric.starts_with("#x")=>char::from_u32(u32::from_str_radix(&numeric[2..],16).ok()?)?,
                numeric if numeric.starts_with('#')=>char::from_u32(numeric[1..].parse().ok()?)?,
                _=>return None,
            };
            xml.push(c);input=rest;
        }
        xml.push_str(input);
        // PowerShell escapes UTF-16 code units, including surrogate pairs.
        // Consume once: an escaped underscore must not introduce another escape.
        let mut units=Vec::new();
        let mut input=xml.as_str();
        while !input.is_empty(){
            let b=input.as_bytes();
            if b.len()>=7 && b.starts_with(b"_x") && b[6]==b'_' && b[2..6].iter().all(u8::is_ascii_hexdigit){
                units.push(u16::from_str_radix(&input[2..6],16).ok()?);
                input=&input[7..];
            }else{
                let c=input.chars().next()?;
                units.extend(c.encode_utf16(&mut [0;2]).iter().copied());
                input=&input[c.len_utf8()..];
            }
        }
        out.push_str(&String::from_utf16(&units).ok()?);
        body=next;
    }
    (records>0).then_some(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn native_backend_requires_explicit_owner_enable_and_respects_override(){
        use super::Backend;
        assert!(Backend::from_configuration(Err(std::env::VarError::NotPresent),false).is_err());
        #[cfg(unix)] assert_eq!(Backend::from_configuration(Err(std::env::VarError::NotPresent),true).unwrap(),Backend::Sh);
        #[cfg(windows)] assert_eq!(Backend::from_configuration(Err(std::env::VarError::NotPresent),true).unwrap(),Backend::PowerShell);
        assert!(Backend::from_configuration(Ok("disabled".into()),true).is_err());
        assert!(Backend::from_configuration(Ok("bad".into()),true).is_err());
    }
    use super::*;
    #[test]
    fn command_admission() {
        assert!(validate("git status\nWrite-Output 'hello'", 120).is_ok());
        for s in ["", "  ", "x\0y", "x\u{202e}y"] { assert!(validate(s, 1).is_err()); }
        assert!(validate("x", 0).is_err());
        assert!(validate("x", 601).is_err());
        assert!(validate(&format!("{}\nx", "# x\n".repeat(1800)), 1).is_ok());
    }
    #[test]
    fn clixml_never_interprets_objects_or_entities(){
        let prefix="#< CLIXML\r\n<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\">";
        let raw=format!("{prefix}<S S=\"Error\">Ошибка &lt; &amp; _xD83D__xDE42__x000D__x000A_</S></Objs>");
        assert_eq!(clixml_text(raw.as_bytes()).as_deref(),Some("Ошибка < & 🙂\r\n"));
        for invalid in [format!("{prefix}<S S=\"Error\">&xxe;</S></Objs>"),format!("{prefix}<Obj/></Objs>"),
            format!("{prefix}<S S=\"Error\">x"),"#< CLIXML ordinary text".into()]{
            assert!(clixml_text(invalid.as_bytes()).is_none());
        }
        let huge=format!("{prefix}<S S=\"Error\">{}</S></Objs>","a".repeat(130*1024));
        assert!(clixml_text(huge.as_bytes()).is_none());
    }
    #[cfg(windows)]
    #[test]
    fn encoded_windows_powershell_emits_real_clixml(){
        let root=std::env::temp_dir();
        let output=command(Backend::PowerShell,&root,"$ProgressPreference='SilentlyContinue'; [Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); Write-Error 'Ошибка 🙂'; exit 7")
            .unwrap().output().unwrap();
        assert_eq!(output.status.code(),Some(7));
        assert!(output.stderr.starts_with(b"#< CLIXML"));
        let preview=clixml_text(&output.stderr).expect("flat real error stream");
        assert!(preview.contains("Ошибка 🙂"));
    }
    #[cfg(windows)]
    #[test]
    fn managed_windows_powershell_utf8_read_and_exit_status(){
        let root=std::env::temp_dir().join(format!("agent-chat-utf8-{}",uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let plain=root.join("plain [test].txt");
        let bom=root.join("BOM [test].txt");
        let phrase="Кириллица 🙂";
        std::fs::write(&plain,phrase).unwrap();
        let with_bom=[b"\xef\xbb\xbf".as_slice(),phrase.as_bytes()].concat();
        std::fs::write(&bom,&with_bom).unwrap();
        let script="Get-Content -LiteralPath 'plain [test].txt' -Encoding UTF8; Get-Content -LiteralPath 'BOM [test].txt' -Encoding UTF8; exit 7";
        for shell in [None,Some("pwsh.exe")] {
            if shell.is_some() && std::process::Command::new("pwsh.exe").arg("-Version").output().is_err(){continue;}
            let result=crate::coding::command(&root,script,shell,false).unwrap().output().unwrap();
            assert_eq!(result.status.code(),Some(7));
            let text=String::from_utf8(result.stdout).unwrap();
            assert_eq!(text.lines().collect::<Vec<_>>(),[phrase,phrase]);
            let warn=crate::coding::command(&root,"[Console]::Error.WriteLine('warning'); exit 0",shell,false).unwrap().output().unwrap();
            assert!(warn.status.success());
            assert!(String::from_utf8_lossy(&warn.stderr).contains("warning"));
        }
        assert_eq!(std::fs::read(&plain).unwrap(),phrase.as_bytes());
        assert_eq!(std::fs::read(&bom).unwrap(),with_bom);
        std::fs::remove_file(plain).unwrap();
        std::fs::remove_file(bom).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
    #[cfg(unix)]
    #[test]
    fn shell_preserves_script_and_directory() {
        let root = std::env::temp_dir();
        let out = command(Backend::Sh, &root, "printf '%s' 'a b'; printf '%s' 'error' >&2; exit 7").unwrap().output().unwrap();
        assert_eq!(out.stdout, b"a b");
        assert_eq!(out.stderr, b"error");
        assert_eq!(out.status.code(), Some(7));
    }
}
