//! Decode rustc/Cargo's documented JSON diagnostics. Does not reinterpret a
//! command, infer its exit code from text, or execute paths from diagnostics.
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Diagnostic {
    pub level: String,
    pub message: String,
    pub code: Option<String>,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub column: Option<u32>,
}
#[derive(Deserialize)]
struct Packet {
    reason: Option<String>,
    #[serde(rename = "$message_type")]
    message_type: Option<String>,
    message: Option<serde_json::Value>,
    #[serde(flatten)]
    direct: std::collections::BTreeMap<String, serde_json::Value>,
}
#[derive(Deserialize)]
struct RustDiagnostic {
    message: String,
    level: String,
    code: Option<DiagnosticCode>,
    #[serde(default)]
    spans: Vec<Span>,
}
#[derive(Deserialize)]
struct DiagnosticCode {
    code: String,
}
#[derive(Deserialize)]
struct Span {
    file_name: String,
    line_start: u32,
    column_start: u32,
    is_primary: bool,
}
pub(crate) fn parse(bytes: &[u8]) -> Vec<Diagnostic> {
    let mut result = Vec::new();
    for row in bytes.split(|&b| b == b'\n') {
        if result.len() == 48 {
            break;
        }
        let Ok(line) = std::str::from_utf8(row) else {
            continue;
        };
        let line = line.trim();
        if !line.starts_with('{') || line.len() > 128 * 1024 {
            continue;
        }
        let Ok(packet) = serde_json::from_str::<Packet>(line) else {
            continue;
        };
        let diag = if packet.reason.as_deref() == Some("compiler-message") {
            packet
                .message
                .and_then(|m| serde_json::from_value::<RustDiagnostic>(m).ok())
        } else if packet.message_type.as_deref() == Some("diagnostic") {
            let fields = packet
                .direct
                .into_iter()
                .chain(packet.message.map(|m| ("message".to_owned(), m)))
                .collect();
            serde_json::from_value(serde_json::Value::Object(fields)).ok()
        } else {
            None
        };
        let Some(diag) = diag else { continue };
        if !matches!(
            diag.level.as_str(),
            "error" | "warning" | "note" | "help" | "failure-note" | "fatal"
        ) {
            continue;
        }
        let mut spans = diag
            .spans
            .iter()
            .filter(|s| {
                s.is_primary
                    && s.line_start > 0
                    && s.column_start > 0
                    && s.file_name.len() <= 1024
                    && !s.file_name.chars().any(|c| {
                        c.is_control()
                            || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                    })
            })
            .take(3)
            .map(Some)
            .collect::<Vec<_>>();
        if spans.is_empty() {
            spans.push(None);
        }
        for span in spans {
            let item = Diagnostic {
                level: diag.level.clone(),
                message: diag
                    .message
                    .chars()
                    .map(|c| {
                        if c.is_control()
                            || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                        {
                            ' '
                        } else {
                            c
                        }
                    })
                    .take(600)
                    .collect(),
                code: diag.code.as_ref().map(|c| {
                    c.code
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric())
                        .take(24)
                        .collect()
                }),
                file: span.map(|s| s.file_name.clone()),
                line: span.map(|s| s.line_start),
                column: span.map(|s| s.column_start),
            };
            if !result.contains(&item) {
                result.push(item);
            }
            if result.len() == 48 {
                break;
            }
        }
    }
    result
}

#[cfg(any(feature = "desktop", test))]
pub(crate) struct Preview {
    pub name: String,
    pub line: u32,
    pub column: u32,
    pub text: Vec<(u32, String)>,
}
#[cfg(any(feature = "desktop", test))]
pub(crate) fn preview(root: &Path, cwd: &Path, diag: &Diagnostic) -> Result<Preview, String> {
    let file = diag.file.as_deref().ok_or("This diagnostic has no file")?;
    let filename = Path::new(file);
    let absolute = if filename.is_absolute() {
        filename.to_owned()
    } else {
        cwd.join(filename)
    };
    let canonical = crate::project_context::canonical_existing(&absolute)?;
    let relative = canonical
        .strip_prefix(root)
        .map_err(|_| "Diagnostic points outside the authorized workspace")?;
    let relative = relative
        .to_str()
        .ok_or("Invalid diagnostic path")?
        .replace('\\', "/");
    // Resolve both spelling and open handle again. Do not follow a link,
    // a sensitive destination, or a stale path outside this tool's root.
    if absolute != canonical {
        return Err("Diagnostic path is not a canonical workspace file".into());
    }
    let path = crate::managed_path::target_file(root, &relative)?;
    let mut lines=crate::file_io::Lines::new(crate::managed_path::checked_open(&path)?);
    let stamp=crate::file_io::stamp(&lines.metadata()?)?;
    let line = diag.line.ok_or("This diagnostic has no line")?;
    let column = diag.column.ok_or("This diagnostic has no column")?;
    let start = line.saturating_sub(6).max(1);
    let mut excerpt=Vec::new();
    for i in 1..=start.saturating_add(12) {
        let Some(row)=lines.next(0,if i>=start{1444}else{0},&mut ||Ok(()))? else{break;};
        if i>=start{let text=row.content().map(Ok).unwrap_or_else(||row.fragment())?;excerpt.push((i,text.chars().take(360).collect()));}
    }
    if crate::file_io::stamp(&lines.metadata()?)?!=stamp{return Err("Source changed during preview".into());}
    if !excerpt.iter().any(|(n, _)| *n == line) {
        return Err("Source changed since compilation: this line no longer exists".into());
    }
    Ok(Preview {
        name: relative,
        line,
        column,
        text: excerpt,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn cargo_json_is_bounded_and_plain_logs_remain_plain() {
        use super::*;
        let raw = r#"not JSON
{"reason":"compiler-artifact","message":{"message":"not a diagnostic"}}
{"reason":"compiler-message","message":{"level":"error","message":"bad","code":{"code":"E0101"},"spans":[{"file_name":"src/main.rs","line_start":2,"column_start":3,"is_primary":true}]}}
{"$message_type":"diagnostic","level":"warning","message":"warnings","spans":[]}
{"reason":"compiler-message","message":{"level":"error","message":"incomplete""#;
        let got = parse(raw.as_bytes());
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].file.as_deref(), Some("src/main.rs"));
        assert_eq!((got[0].line, got[0].column), (Some(2), Some(3)));
        assert_eq!(got[1].level, "warning");
    }
}
