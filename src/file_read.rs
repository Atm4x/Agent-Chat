//! Bounded structured reads through the existing local-operation worker.
use serde::{Deserialize, Serialize};
use std::{io::Read, path::Path};

const MAX_FILES: usize = 16;
const MAX_SCAN_BYTES: usize = 4 * 1024 * 1024;
const MAX_RESULT_BYTES: usize = 65536;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadSpec {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_line: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
}

impl ReadSpec {
    pub(crate) fn label(&self) -> String {
        match (self.start_line, self.end_line) {
            (None, None) => self.path.clone(),
            (start, Some(end)) => format!("{}:{}–{}", self.path, start.unwrap_or(1), end),
            (Some(start), None) => format!("{}:{}–EOF", self.path, start),
        }
    }
}

pub(crate) fn validate(files: &[ReadSpec]) -> Result<(), String> {
    if files.is_empty() || files.len() > MAX_FILES {
        return Err("Read requires 1–16 files".into());
    }
    for spec in files {
        crate::local_tool::relative(&spec.path)?;
        let start = spec.start_line.unwrap_or(1);
        if start == 0 || spec.end_line.is_some_and(|end| end < start) {
            return Err("Invalid inclusive 1-based line range".into());
        }
    }
    Ok(())
}

#[derive(Serialize)]
struct FilePage<'a> {
    path: &'a str,
    status: &'static str,
    start_line: Option<usize>,
    end_line: Option<usize>,
    total_lines: Option<usize>,
    text: &'a str,
    truncated: bool,
    next_start_line: Option<usize>,
    error: Option<String>,
}

fn encode(page: &FilePage<'_>) -> Result<String, String> {
    serde_json::to_string(page).map_err(|e| e.to_string())
}
fn error_page(spec: &ReadSpec, error: String) -> Result<String, String> {
    encode(&FilePage {
        path: &spec.path,
        status: "error",
        start_line: None,
        end_line: None,
        total_lines: None,
        text: "",
        truncated: false,
        next_start_line: None,
        error: Some(error.chars().take(256).collect()),
    })
}
fn load(root: &Path, spec: &ReadSpec) -> Result<String, String> {
    let target = crate::local_tool::file_target(root, &spec.path)?;
    let f = std::fs::File::open(target).map_err(|e| e.to_string())?;
    let m = f.metadata().map_err(|e| e.to_string())?;
    if !m.is_file() || m.len() > MAX_SCAN_BYTES as u64 {
        return Err("Structured read requires a regular UTF-8 file of at most 4 MiB".into());
    }
    let mut bytes = Vec::new();
    f.take((MAX_SCAN_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_SCAN_BYTES {
        return Err("Read exceeds 4 MiB scan limit".into());
    }
    if bytes.contains(&0) {
        return Err("Read requires text without NUL bytes".into());
    }
    String::from_utf8(bytes).map_err(|_| "Read requires UTF-8".into())
}
fn page(spec: &ReadSpec, text: &str, budget: usize) -> Result<String, String> {
    let total = text.bytes().filter(|&b| b == b'\n').count()
        + usize::from(!text.is_empty() && !text.ends_with('\n'));
    let start = spec.start_line.unwrap_or(1) as usize;
    let end = (spec.end_line.unwrap_or(u32::MAX) as usize).min(total);
    let requested = if start <= end { end - start + 1 } else { 0 };
    let mut lines = text.split_inclusive('\n').skip(start.saturating_sub(1));
    let first = if requested != 0 { lines.next() } else { None };
    let base = first
        .map(|s| s.as_ptr() as usize - text.as_ptr() as usize)
        .unwrap_or(0);
    let mut ends = vec![0usize];
    for line in first.into_iter().chain(lines).take(requested) {
        let next = ends.last().unwrap() + line.len();
        if next > budget {
            break;
        }
        ends.push(next);
    }
    let render = |n: usize| {
        encode(&FilePage {
        path: &spec.path, status: if n == 0 && requested > 0 { "error" } else { "ok" },
        start_line: (n != 0).then_some(start), end_line: if n == 0 { None } else { Some(start + n - 1) },
        total_lines: Some(total), text: &text[base..base + ends[n]],
        truncated: n < requested, next_start_line: (n < requested).then_some(start + n),
        error: (n == 0 && requested > 0).then(|| "Next whole line does not fit the result budget; retry with fewer files or a different range".into()),
    })
    };
    let full = render(ends.len() - 1)?;
    if full.len() <= budget {
        return Ok(full);
    }
    let mut lo = 1usize;
    let mut hi = ends.len() - 1;
    let mut best = render(0)?;
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        let candidate = render(mid)?;
        if candidate.len() <= budget {
            best = candidate;
            lo = mid + 1;
        } else {
            hi = mid - 1;
        }
    }
    if best.len() > budget {
        return Err("File result metadata exceeds budget".into());
    }
    Ok(best)
}
pub(crate) fn execute(
    root: &Path,
    files: &[ReadSpec],
    mut admit: impl FnMut() -> Result<(), String>,
) -> Result<String, String> {
    validate(files)?;
    let mut output = String::from("[");
    // Reserve delimiters and allocate a fair share of the remaining budget.
    let mut remaining = MAX_RESULT_BYTES - files.len() - 1;
    for (i, spec) in files.iter().enumerate() {
        admit()?;
        let budget = remaining / (files.len() - i);
        let item = match load(root, spec) {
            Ok(text) => page(spec, &text, budget)?,
            Err(e) => error_page(spec, e)?,
        };
        if item.len() > budget {
            return Err("File result metadata exceeds budget".into());
        }
        remaining -= item.len();
        if i > 0 {
            output.push(',');
        }
        output.push_str(&item);
    }
    output.push(']');
    debug_assert!(output.len() <= MAX_RESULT_BYTES);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    fn spec(path: &str, start: Option<u32>, end: Option<u32>) -> ReadSpec {
        ReadSpec {
            path: path.into(),
            start_line: start,
            end_line: end,
        }
    }
    fn fixture() -> std::path::PathBuf {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&root).unwrap();
        crate::project_context::canonical_directory(&root).unwrap()
    }
    #[test]
    fn ranges_preserve_bytes_and_boundaries() {
        let root = fixture();
        std::fs::write(root.join("x"), "first\r\nα\r\nlast").unwrap();
        std::fs::write(root.join("empty"), "").unwrap();
        let files = [
            spec("x", Some(2), Some(3)),
            spec("empty", None, None),
            spec("x", Some(4), None),
            spec("missing", None, None),
        ];
        let mut admits = 0;
        let raw = execute(&root, &files, || {
            admits += 1;
            Ok(())
        })
        .unwrap();
        let v: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(admits, 4);
        assert_eq!(v[0]["text"], "α\r\nlast");
        assert_eq!(v[0]["start_line"], 2);
        assert_eq!(v[0]["end_line"], 3);
        assert_eq!(v[0]["total_lines"], 3);
        assert_eq!(v[1]["total_lines"], 0);
        assert!(v[1]["start_line"].is_null());
        assert_eq!(v[2]["status"], "ok");
        assert_eq!(v[2]["text"], "");
        assert_eq!(v[3]["status"], "error");
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn fair_budget_exact_utf8_cursor_and_json_escaping() {
        let root = fixture();
        let text = "\"\\\tα\r\n".repeat(15000);
        std::fs::write(root.join("large"), &text).unwrap();
        std::fs::write(root.join("small"), "ok\n").unwrap();
        let raw = execute(
            &root,
            &[spec("large", None, None), spec("small", None, None)],
            || Ok(()),
        )
        .unwrap();
        assert!(raw.len() <= MAX_RESULT_BYTES);
        let v: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(v[1]["text"], "ok\n");
        assert_eq!(v[0]["truncated"], true);
        let mut restored = v[0]["text"].as_str().unwrap().to_owned();
        let mut next = v[0]["next_start_line"].as_u64();
        while let Some(n) = next {
            let raw = execute(&root, &[spec("large", Some(n as u32), None)], || Ok(())).unwrap();
            assert!(raw.len() <= MAX_RESULT_BYTES);
            let v: Value = serde_json::from_str(&raw).unwrap();
            assert_eq!(v[0]["start_line"], n);
            restored.push_str(v[0]["text"].as_str().unwrap());
            next = v[0]["next_start_line"].as_u64();
            assert!(next.is_none_or(|x| x > n));
        }
        assert_eq!(restored, text);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn rejects_invalid_scope_binary_and_overlong_lines() {
        let root = fixture();
        for p in ["../x", ".git/config", "/etc/passwd"] {
            assert!(validate(&[spec(p, None, None)]).is_err());
        }
        assert!(validate(&[spec("x", Some(0), None)]).is_err());
        assert!(validate(&[spec("x", Some(4), Some(3))]).is_err());
        assert!(validate(&vec![spec("x", None, None); 17]).is_err());
        std::fs::write(root.join("binary"), b"x\0y").unwrap();
        std::fs::write(root.join("long"), "x".repeat(MAX_RESULT_BYTES + 1)).unwrap();
        let raw = execute(
            &root,
            &[spec("binary", None, None), spec("long", None, None)],
            || Ok(()),
        )
        .unwrap();
        let v: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(v[0]["status"], "error");
        assert_eq!(v[1]["status"], "error");
        assert_eq!(v[1]["next_start_line"], 1);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("long"), root.join("link")).unwrap();
            let raw = execute(&root, &[spec("link", None, None)], || Ok(())).unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&raw).unwrap()[0]["status"],
                "error"
            );
        }
        assert!(
            execute(&root, &[spec("long", None, None)], || Err(
                "access revoked".into()
            ))
            .is_err()
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
