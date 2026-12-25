mod file_update;
mod parser;
mod seek_sequence;
mod search;
pub(crate) mod lsp;
pub(crate) mod dap;
pub(crate) use search::Options as SearchOptions;
mod streaming_parser;
mod text_file;

use parser::Hunk;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "name", rename_all = "snake_case", deny_unknown_fields)]
pub enum Tool {
    Mcp { request: crate::codex_mcp::bridge::Request },
    ExecCommand {
        cmd: String,
        workdir: Option<String>,
        shell: Option<String>,
        login: bool,
        interactive: bool,
        #[serde(default,skip_serializing_if="Option::is_none")]
        terminal_size: Option<crate::local_tool::PtySize>,
        timeout_seconds: u64,
    },
    ReadFile {
        path: String,
        offset: u64,
        limit: usize,
    },
    ReadFiles { files: Vec<crate::file_read::ReadSpec> },
    #[serde(alias="rust_navigation")]
    Lsp { #[serde(default)] server:lsp::Server, #[serde(default)] project:Option<String>, queries:Vec<lsp::Query>, timeout_seconds:u64 },
    Dap { project:Option<String>, action:dap::Action, timeout_seconds:u64, wait_ms:u64, max_session_seconds:u64 },
    Search { path:String, query:String, scope:String, limit:usize, #[serde(default)] options:SearchOptions, #[serde(default)] assignment_key:String },
    ListDir {
        path: String,
        offset: usize,
        limit: usize,
    },
    ApplyPatch {
        patch: String,
    },
    ViewImage {
        path: String,
    },
}
impl Tool {
    pub fn requires_signed_owner_task(&self)->bool {
        matches!(self,Self::ExecCommand{..}|Self::Lsp{..}|Self::Dap{..})||matches!(self,Self::Mcp{request} if !request.read_only())
    }
    pub fn read_only(&self) -> bool {
        if let Self::Mcp{request}=self{return request.read_only()}
        matches!(
            self,
            Self::ReadFile { .. } | Self::ReadFiles { .. } | Self::Search { .. } | Self::ListDir { .. } | Self::ViewImage { .. }
        )
    }
    pub fn label(&self) -> String {
        match self {
            Self::Mcp{request}=>request.label(),
            Self::ExecCommand { cmd, .. } => format!(
                "exec_command · {}",
                cmd.lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(120)
                    .collect::<String>()
            ),
            Self::Lsp { server,queries,.. }=>format!("lsp: {} · {} queries",server.name(),queries.len()),
            Self::Dap{action,..}=>format!("DAP: {}",action.label()),
            Self::Search { path,.. }=>format!("search_files · {path}"),
            Self::ReadFiles { files }=>format!("read_file · {} files",files.len()),
            Self::ReadFile { path, .. } => format!("read_file · {path}"),
            Self::ListDir { path, .. } => format!("list_dir · {path}"),
            Self::ApplyPatch { patch } => format!("apply_patch · {} bytes", patch.len()),
            Self::ViewImage { path } => format!("view_image · {path}"),
        }
    }
    pub fn run(
        &self,
        root: &Path,
        admit: &mut impl FnMut() -> Result<(), String>,
    ) -> Result<String, String> {
        admit()?;
        match self {
            Self::Mcp{..}|Self::ExecCommand { .. }|Self::Lsp{..}|Self::Dap{..} => Err("Use process runner".into()),
            Self::ReadFiles { files }=>crate::file_read::execute_scoped(root,files,admit),
            Self::Search {path,query,scope,limit,options,assignment_key}=>search::run(root,path,query,scope,*limit,options,assignment_key,admit),
            Self::ReadFile {
                path,
                offset,
                limit,
            } => {
                let path=crate::managed_path::target_file(root,path)?;
                let file=crate::managed_path::checked_open(&path)?;
                admit()?;
                if !file.metadata().map_err(io_err)?.is_file() {
                    return Err("Expected a regular file".into());
                }
                let mut reader = BufReader::new(file);
                let mut bytes = Vec::new();
                let mut out = String::new();
                let mut n = 1;
                while n < offset.saturating_add(*limit as u64) {
                    bytes.clear();
                    let len = (&mut reader)
                        .take(131072)
                        .read_until(b'\n', &mut bytes)
                        .map_err(io_err)?;
                    if len == 0 {
                        break;
                    }
                    if n >= *offset {
                        if bytes.last() != Some(&b'\n') && len == 131072 {
                            return Err(
                                "Line exceeds 128 KiB. Ask for a smaller source representation.".into()
                            );
                        }
                        if out.len() + len > 262144 {
                            out.push_str(&format!("\n[continue at line {n}]"));
                            break;
                        }
                        out.push_str(&String::from_utf8_lossy(&bytes));
                    } else if bytes.last() != Some(&b'\n') && len == 131072 {
                        continue;
                    }
                    n += 1;
                }
                Ok(out)
            }
            Self::ListDir {
                path,
                offset,
                limit,
            } => {
                let dir=crate::managed_path::target_dir(root,path)?;
                let mut entries=Vec::new();
                for (i,entry) in fs::read_dir(&dir).map_err(crate::managed_path::directory_io_error)?.enumerate() {
                    if i==20000 {return Err("Directory exceeds the listing limit".into());}
                    let entry=entry.map_err(io_err)?;
                    let name=entry.file_name();
                    let Some(name)=name.to_str() else {continue};
                    if crate::managed_path::relative_source(name).is_err(){continue;}
                    let meta=fs::symlink_metadata(entry.path()).map_err(io_err)?;
                    if crate::managed_path::is_link(&meta){continue;}
                    entries.push(if meta.is_dir(){format!("{name}/")}else{name.to_owned()});
                }
                crate::managed_path::target_dir(root,path)?;
                admit()?;
                entries.sort();
                Ok(entries
                    .into_iter()
                    .skip(offset.saturating_sub(1))
                    .take(*limit)
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
            Self::ViewImage { path } => Ok(image(root, path)?.info.sha256),
            Self::ApplyPatch { patch } => apply(root, patch, admit),
        }
    }
}
pub fn image(root: &Path, path: &str) -> Result<crate::attachments::ImageAttachment, String> {
    let path=crate::managed_path::target_file(root,path)?;
    let file=crate::managed_path::checked_open(&path)?;
    if !file.metadata().map_err(io_err)?.is_file() {
        return Err("Expected image file".into());
    }
    let mut data = Vec::new();
    file.take(crate::attachments::MAX_BYTES as u64 + 1)
        .read_to_end(&mut data)
        .map_err(io_err)?;
    crate::attachments::decode("preview", data)
}
/// Keep script exit and the terminal native failure distinct from
/// PowerShell's automatic -Command failure collapse to exit 1.
fn powershell_script(source:&str)->String{
    format!(r#"$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
[Console]::InputEncoding = [System.Text.UTF8Encoding]::new($false)
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$global:LASTEXITCODE = $null
{source}
$__agent_chat_ok = $?
if (!$__agent_chat_ok) {{
    if ($null -ne $global:LASTEXITCODE -and $global:LASTEXITCODE -ne 0) {{ exit $global:LASTEXITCODE }}
    exit 1
}}
exit 0
"#)
}

pub fn command(
    cwd: &Path,
    cmd: &str,
    shell: Option<&str>,
    login: bool,
) -> Result<std::process::Command, String> {
    if cfg!(windows) && shell.is_none() && !login {
        return crate::terminal::command(crate::terminal::Backend::PowerShell,cwd,&powershell_script(cmd));
    }
    let shell = shell.unwrap_or(if cfg!(windows) {
        "powershell.exe"
    } else {
        "/bin/sh"
    });
    let name = Path::new(shell)
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut command = std::process::Command::new(shell);
    match name.as_str() {
        "powershell" | "pwsh" => {
            command.arg("-NoLogo");
            if !login {
                command.arg("-NoProfile");
            }
            command.arg("-Command").arg(powershell_script(cmd));
        }
        "cmd" => {
            command.args(["/d", "/c", cmd]);
        }
        _ => {
            command.args([if login { "-lc" } else { "-c" }, cmd]);
        }
    }
    command.current_dir(cwd);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    Ok(command)
}
fn io_err(e: std::io::Error) -> String {
    e.to_string()
}

struct Change {
    path: PathBuf,
    before: Option<Vec<u8>>,
    after: Option<Vec<u8>>,
}
impl Change {
    fn commit(&self, reverse: bool) -> Result<(), String> {
        let (before, after) = if reverse {
            (&self.after, &self.before)
        } else {
            (&self.before, &self.after)
        };
        if let Some(expected) = before {
            if fs::read(&self.path).map_err(io_err)? != *expected {
                return Err(format!("File changed: {}", self.path.display()));
            }
        }
        let Some(data) = after else {
            return fs::remove_file(&self.path).map_err(io_err);
        };
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(io_err)?;
        }
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(before.is_none())
            .truncate(before.is_some())
            .open(&self.path)
            .map_err(io_err)?;
        if let Err(e) = f.write_all(data).and_then(|_| f.flush()) {
            drop(f);
            let restored = match before {
                Some(b) => fs::write(&self.path, b),
                None => fs::remove_file(&self.path),
            };
            return Err(format!("{e}; restoration: {restored:?}"));
        }
        Ok(())
    }
}
fn apply(
    root: &Path,
    patch: &str,
    admit: &mut impl FnMut() -> Result<(), String>,
) -> Result<String, String> {
    let hunks = parser::parse_patch(patch).map_err(|e| format!("{e:?}"))?;
    if hunks.is_empty() {
        return Err("Empty patch".into());
    }
    let mut plan = Vec::new();
    for h in hunks {
        match h {
            Hunk::AddFile { path, contents } => plan.push(Change {
                path: root.join(path),
                before: None,
                after: Some(contents.into_bytes()),
            }),
            Hunk::DeleteFile { path } => {
                let path = root.join(path);
                plan.push(Change {
                    before: Some(fs::read(&path).map_err(io_err)?),
                    path,
                    after: None,
                });
            }
            Hunk::UpdateFile {
                path,
                move_path,
                chunks,
            } => {
                let path = root.join(path);
                let before = fs::read(&path).map_err(io_err)?;
                let text = std::str::from_utf8(&before).map_err(|e| e.to_string())?;
                let mut source = text_file::SourceFile::parse(text);
                let changes = file_update::compute_replacements(
                    &source.line_texts(),
                    &path.to_string_lossy(),
                    &chunks,
                )?;
                source.apply_replacements(&changes);
                let after = Some(source.into_contents().into_bytes());
                if let Some(dest) = move_path {
                    plan.push(Change {
                        path: root.join(dest),
                        before: None,
                        after,
                    });
                    plan.push(Change {
                        path,
                        before: Some(before),
                        after: None,
                    });
                } else {
                    plan.push(Change {
                        path,
                        before: Some(before),
                        after,
                    })
                }
            }
        }
    }
    let mut summary = String::new();
    for (i, step) in plan.iter().enumerate() {
        if let Err(e) = admit().and_then(|_| step.commit(false)) {
            let failures = plan[..i]
                .iter()
                .rev()
                .filter_map(|s| s.commit(true).err())
                .collect::<Vec<_>>();
            if !failures.is_empty() {
                return Err(format!(
                    "{e}; rollback failed, effects may be unknown: {failures:?}"
                ));
            }
            return Err(format!("{e} ({})", step.path.display()));
        }
        summary.push_str(&format!(
            "{} {}\n",
            if step.before.is_none() {
                "A"
            } else if step.after.is_none() {
                "D"
            } else {
                "M"
            },
            step.path.display()
        ));
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn move_preserves_crlf_and_steering_rolls_back() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("a"), b"before\r\n").unwrap();
        let patch = "*** Begin Patch\n*** Update File: a\n*** Move to: b\n@@\n-before\n+after\n*** End Patch";
        let mut count = 0;
        let error = apply(&dir, patch, &mut || {
            count += 1;
            if count == 2 {
                Err("STEERING_REQUIRED".to_owned())
            } else {
                Ok(())
            }
        })
        .unwrap_err();
        assert!(error.starts_with("STEERING_REQUIRED"));
        assert!(!dir.join("b").exists());
        assert_eq!(fs::read(dir.join("a")).unwrap(), b"before\r\n");
        apply(&dir, patch, &mut || Ok(())).unwrap();
        assert_eq!(fs::read(dir.join("b")).unwrap(), b"after\r\n");
        assert!(!dir.join("a").exists());
        fs::remove_file(dir.join("b")).unwrap();
        fs::remove_dir(&dir).unwrap();
    }
}
