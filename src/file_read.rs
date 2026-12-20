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
    /// UTF-8 byte offset within start_line, as returned by the previous page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_byte: Option<u32>,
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
        if spec.start_byte.is_some_and(|byte| byte as usize >= MAX_SCAN_BYTES) {
            return Err("File line cursor exceeds the scan limit".into());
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
    #[serde(skip_serializing_if = "Option::is_none")]
    next_start_byte: Option<usize>,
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
        next_start_byte: None,
        error: Some(error.chars().take(256).collect()),
    })
}
fn load(root: &Path, spec: &ReadSpec, scoped:bool, admit:&mut impl FnMut()->Result<(),String>) -> Result<String, String> {
    let f=if scoped {
        let target=crate::managed_path::target_file(root,&spec.path)?;
        admit()?;
        crate::managed_path::checked_open(&target)?
    } else {
        let target=crate::local_tool::file_target(root,&spec.path)?;
        std::fs::File::open(target).map_err(|e| e.to_string())?
    };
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
    if let Some(byte) = spec.start_byte.filter(|&byte| byte != 0) {
        return match first {
            Some(line) if (byte as usize) < line.len() && line.is_char_boundary(byte as usize) =>
                line_fragment(spec, line, byte as usize, start, end, total, budget),
            _ => error_page(spec, "File line cursor is not a valid UTF-8 boundary on the requested line".into()),
        };
    }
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
        next_start_byte: None,
        error: (n == 0 && requested > 0).then(|| "Next whole line does not fit the result budget; retry with fewer files or a different range".into()),
    })
    };
    let full = render(ends.len() - 1)?;
    if ends.len() == 1 && first.is_some() {
        return line_fragment(spec, first.unwrap(), 0, start, end, total, budget);
    }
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
    if lo == 1 && first.is_some() {
        return line_fragment(spec, first.unwrap(), 0, start, end, total, budget);
    }
    if best.len() > budget {
        return Err("File result metadata exceeds budget".into());
    }
    Ok(best)
}
fn line_fragment(spec: &ReadSpec, line: &str, from: usize, start: usize, end: usize, total: usize, budget: usize) -> Result<String, String> {
    let remaining = &line[from..];
    let mut consumed = 0;
    let mut encoded = 0;
    let mut best = None;
    // Account for escaped controls before rendering the bounded candidate.
    for ch in remaining.chars() {
        encoded += match ch {
            '"' | '\\' | '\u{8}' | '\t' | '\n' | '\u{c}' | '\r' => 2,
            c if c < '\u{20}' => 6,
            c => c.len_utf8(),
        };
        if encoded > budget { break; }
        consumed += ch.len_utf8();
    }
    let mut candidate = consumed;
    while candidate > 0 {
        let next_byte = (from + candidate < line.len()).then_some(from + candidate);
        let next_line = if next_byte.is_some() { Some(start) } else { (start < end).then_some(start + 1) };
        let raw = encode(&FilePage {
            path: &spec.path, status: "ok", start_line: Some(start), end_line: Some(start), total_lines: Some(total),
            text: &remaining[..candidate], truncated: next_line.is_some(),
            next_start_line: next_line, next_start_byte: next_byte, error: None,
        })?;
        if raw.len() <= budget { best = Some(raw); break; }
        candidate = candidate.saturating_sub(raw.len() - budget);
        while !remaining.is_char_boundary(candidate) { candidate -= 1; }
    }
    best.map(Ok).unwrap_or_else(|| error_page(spec, "No UTF-8 text fits this file's result budget; retry with fewer files".into()))
}
pub(crate) fn execute(
    root: &Path,
    files: &[ReadSpec],
    admit: impl FnMut() -> Result<(), String>,
) -> Result<String, String> {
    execute_inner(root,files,false,admit)
}
pub(crate) fn execute_scoped(root:&Path,files:&[ReadSpec],admit:impl FnMut()->Result<(),String>)->Result<String,String>{
    validate(files)?;
    for item in files{crate::managed_path::relative_source(&item.path)?;}
    execute_inner(root,files,true,admit)
}
fn execute_inner(root:&Path,files:&[ReadSpec],scoped:bool,mut admit:impl FnMut()->Result<(),String>)->Result<String,String>{
    validate(files)?;
    let mut output = String::from("[");
    // Reserve delimiters and allocate a fair share of the remaining budget.
    let max_result_bytes=if scoped{32*1024}else{MAX_RESULT_BYTES};
    let mut remaining = max_result_bytes - files.len() - 1;
    for (i, spec) in files.iter().enumerate() {
        admit()?;
        let budget = remaining / (files.len() - i);
        let item = match load(root, spec,scoped,&mut admit) {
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
            start_byte: None,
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
    fn rejects_invalid_scope_and_binary_and_resumes_overlong_lines() {
        let root = fixture();
        for p in ["../x", ".git/config", "/etc/passwd"] {
            assert!(validate(&[spec(p, None, None)]).is_err());
        }
        assert!(validate(&[spec("x", Some(0), None)]).is_err());
        assert!(validate(&[spec("x", Some(4), Some(3))]).is_err());
        assert!(validate(&vec![spec("x", None, None); 17]).is_err());
        std::fs::write(root.join("binary"), b"x\0y").unwrap();
        let exact = "ц\t\"".repeat(MAX_RESULT_BYTES);
        std::fs::write(root.join("long"), &exact).unwrap();
        let raw = execute(
            &root,
            &[spec("binary", None, None), spec("long", None, None)],
            || Ok(()),
        )
        .unwrap();
        let v: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(v[0]["status"], "error");
        assert_eq!(v[1]["status"], "ok");
        assert_eq!(v[1]["next_start_line"], 1);
        let mut data = v[1]["text"].as_str().unwrap().to_owned();
        let mut next = v[1]["next_start_byte"].as_u64();
        while let Some(cursor) = next {
            assert_eq!(data.len(), cursor as usize);
            let mut item = spec("long", Some(1), Some(1));
            item.start_byte = Some(cursor as u32);
            let raw = execute(&root, &[item], || Ok(())).unwrap();
            let page: Value = serde_json::from_str(&raw).unwrap();
            assert_eq!(page[0]["status"], "ok");
            data.push_str(page[0]["text"].as_str().unwrap());
            next = page[0]["next_start_byte"].as_u64();
            assert!(next.is_none_or(|value| value > cursor));
        }
        assert_eq!(data, exact);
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
