use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const MAX_PATHS: usize = 1024;
const MAX_ENTRIES: usize = 4096;
const MAX_FILE: usize = 96 * 1024;
const MAX_SCAN_BYTES: usize = 12 * 1024 * 1024;
const MAX_DIFF_BYTES: usize = 1024 * 1024;
const MAX_DIFF_FILES: usize = 64;

#[derive(Clone, Debug)]
pub(crate) struct FileChange {
    pub path: String,
    pub before_present: bool,
    pub after_present: bool,
    pub before: Option<Vec<u8>>,
    pub after: Option<Vec<u8>>,
}
pub(crate) struct ObservedChanges {
    pub coverage: &'static str,
    pub files: Vec<FileChange>,
    pub incomplete: bool,
}
struct Image {
    hash: ring::digest::Digest,
    text: Option<Vec<u8>>,
}
pub(crate) struct Snapshot {
    scope: Option<PathBuf>,
    coverage: &'static str,
    all_paths: bool,
    entries: BTreeMap<String, Option<Image>>,
}
fn hidden_or_generated(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with('.')
        || matches!(
            n.as_str(),
            "target" | "node_modules" | "vendor" | "dist" | "build" | "obj" | "bin" | "__pycache__"
        )
        || [
            "secret",
            "credential",
            "private_key",
            "private-key",
            "apikey",
            "api_key",
            "password",
            "token",
        ]
        .iter()
        .any(|marker| n.contains(marker))
}
// Preview only validated text, with the existing credential-marker, path,
// generated-directory and resource guards. A filename is not a content type.
pub(crate) fn safe_text(bytes: &[u8]) -> bool {
    if bytes.contains(&0) {
        return false;
    }
    let Ok(s) = std::str::from_utf8(bytes) else {
        return false;
    };
    if crate::file_io::opaque_text_header(bytes)||s.chars().any(|c|c.is_control()&&!matches!(c,'\t'|'\n'|'\r')){return false;}
    let folded = s.to_ascii_lowercase();
    ![
        "private key-----",
        "authorization: bearer ",
        "github_pat_",
        "ghp_",
        "sk-proj-",
    ]
    .iter()
    .any(|marker| folded.contains(marker))
        && !folded.lines().any(|l| {
            let Some((key, value)) = l.split_once(['=', ':']) else {
                return false;
            };
            let key = key.trim_matches(|c: char| c.is_whitespace() || c == '"' || c == '\'');
            !value
                .trim_matches(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',')
                .is_empty()
                && [
                    "password",
                    "api_key",
                    "api-key",
                    "apikey",
                    "secret",
                    "access_token",
                    "private_key",
                ]
                .iter()
                .any(|suffix| key.ends_with(suffix))
        })
}
fn image(scope: &Path, path: &str, budget: &mut usize) -> Option<Image> {
    let target = crate::managed_path::target_file(scope, path).ok()?;
    let file = crate::managed_path::checked_open(&target).ok()?;
    let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
    if len > MAX_FILE || MAX_FILE.min(len + 1) > *budget {
        return None;
    }
    let mut bytes = Vec::with_capacity(len);
    file.take((len + 1) as u64).read_to_end(&mut bytes).ok()?;
    *budget = budget.saturating_sub(bytes.len());
    if bytes.len() != len {
        return None;
    }
    let hash = ring::digest::digest(&ring::digest::SHA256, &bytes);
    Some(Image {
        hash,
        text: safe_text(&bytes).then_some(bytes),
    })
}

impl Snapshot {
    pub(crate) fn initial(root: &Path, workdir: &str) -> Self {
        let missing = |coverage| Self {
            scope: None,
            coverage,
            all_paths: false,
            entries: BTreeMap::new(),
        };
        let Ok(scope) = crate::managed_path::target_dir(root, workdir) else {
            return missing("invalid_workspace");
        };
        // Do not inspect generic roots absent an enclosing repository boundary.
        let mut cursor = Some(scope.as_path());
        let mut repo = false;
        while let Some(p) = cursor {
            if !crate::managed_path::path_contains(root, p) {
                break;
            }
            if fs::symlink_metadata(p.join(".git"))
                .is_ok_and(|m| !crate::managed_path::is_link(&m) && (m.is_dir() || m.is_file()))
            {
                repo = true;
                break;
            }
            cursor = p.parent();
        }
        if !repo {
            return missing("not_a_repository");
        }
        Self::scan(scope)
    }

    fn scan(scope: PathBuf) -> Self {
        let mut result = Self {
            scope: Some(scope.clone()),
            coverage: "working_directory",
            all_paths: true,
            entries: BTreeMap::new(),
        };
        let mut stack = vec![(scope.clone(), String::new(), 0u8)];
        let mut budget = MAX_SCAN_BYTES;
        let mut entered = 0;
        let deadline = Instant::now() + Duration::from_millis(220);
        'scan: while let Some((path, prefix, depth)) = stack.pop() {
            if Instant::now() >= deadline {
                result.all_paths = false;
                break;
            }
            let Ok(entries) = fs::read_dir(&path) else {
                result.all_paths = false;
                continue;
            };
            let mut here = Vec::new();
            for entry in entries {
                entered += 1;
                if entered > MAX_ENTRIES || Instant::now() >= deadline {
                    result.all_paths = false;
                    break 'scan;
                }
                if let Ok(entry) = entry {
                    here.push(entry);
                } else {
                    result.all_paths = false;
                }
            }
            here.sort_unstable_by_key(|e| e.file_name());
            for e in here {
                if Instant::now() >= deadline || result.entries.len() >= MAX_PATHS {
                    result.all_paths = false;
                    break 'scan;
                }
                let name = e.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                if hidden_or_generated(name) {
                    continue;
                }
                let relative = format!("{prefix}{name}");
                if crate::managed_path::relative_source(&relative).is_err() {
                    continue;
                }
                let Ok(meta) = fs::symlink_metadata(e.path()) else {
                    result.all_paths = false;
                    continue;
                };
                if crate::managed_path::is_link(&meta) {
                    continue;
                }
                if meta.is_dir() {
                    if depth < 8
                        && !e.path().join(".git").exists()
                        && crate::project_context::canonical_existing(&e.path())
                            .is_ok_and(|p| p == e.path())
                    {
                        stack.push((e.path(), format!("{relative}/"), depth + 1));
                    } else {
                        result.all_paths = false;
                    }
                } else if meta.is_file() {
                    result
                        .entries
                        .insert(relative.clone(), image(&scope, &relative, &mut budget));
                }
            }
        }
        result
    }

    pub(crate) fn finish(self) -> ObservedChanges {
        let Some(scope) = self.scope.as_ref() else {
            return ObservedChanges {
                coverage: self.coverage,
                files: vec![],
                incomplete: true,
            };
        };
        if !crate::project_context::canonical_existing(scope).is_ok_and(|p| &p == scope) {
            return ObservedChanges {
                coverage: "workspace_changed",
                files: vec![],
                incomplete: true,
            };
        }
        let after = Self::scan(scope.clone());
        let paths = self
            .entries
            .keys()
            .chain(after.entries.keys())
            .collect::<BTreeSet<_>>();
        let mut incomplete = !self.all_paths || !after.all_paths;
        let mut files = Vec::new();
        let mut budget = MAX_DIFF_BYTES;
        for path in paths {
            let before = self.entries.get(path);
            let now = after.entries.get(path);
            if before.is_none() && !self.all_paths
                || now.is_none() && !after.all_paths
                || matches!(before, Some(None))
                || matches!(now, Some(None))
            {
                incomplete = true;
                continue;
            }
            let (before, now) = (
                before.and_then(Option::as_ref),
                now.and_then(Option::as_ref),
            );
            if before.map(|i| i.hash.as_ref()) == now.map(|i| i.hash.as_ref()) {
                continue;
            }
            if files.len() == MAX_DIFF_FILES {
                incomplete = true;
                break;
            }
            let both_safe =
                before.is_none_or(|i| i.text.is_some()) && now.is_none_or(|i| i.text.is_some());
            let bytes = |i: Option<&Image>| i.and_then(|i| i.text.as_ref()).map_or(0, Vec::len);
            let size = bytes(before) + bytes(now);
            let retain = both_safe && size <= budget;
            if both_safe && !retain {
                incomplete = true;
            }
            if retain {
                budget -= size;
            }
            files.push(FileChange {
                path: path.clone(),
                before_present: before.is_some(),
                after_present: now.is_some(),
                before: before.filter(|_| retain).and_then(|i| i.text.clone()),
                after: now.filter(|_| retain).and_then(|i| i.text.clone()),
            });
        }
        ObservedChanges {
            coverage: self.coverage,
            files,
            incomplete,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn change_capture_uses_contents_for_all_regular_names(){
        let dir=std::env::current_dir().unwrap().join("target").join(format!("change-suffix-{}",uuid::Uuid::new_v4()));fs::create_dir_all(dir.join(".git")).unwrap();let root=crate::project_context::canonical_directory(&dir).unwrap();
        let names=["Architecture.lean","README","source.unusual","text.bin"];
        for name in names{fs::write(root.join(name),b"before").unwrap();}fs::write(root.join("binary.lean"),[0,255]).unwrap();let capture=Snapshot::initial(&root,".");
        for name in names{fs::write(root.join(name),b"after").unwrap();}fs::write(root.join("binary.lean"),[0,254]).unwrap();fs::write(root.join("protected.key"),b"private").unwrap();fs::write(root.join("ordinary.foo"),b"access_token = 'xxx'").unwrap();
        let changes=capture.finish();assert!(!changes.incomplete);assert_eq!(changes.files.len(),6);
        for name in names{let f=changes.files.iter().find(|f|f.path==name).unwrap();assert_eq!(f.before.as_deref(),Some(b"before".as_slice()));assert_eq!(f.after.as_deref(),Some(b"after".as_slice()));}
        assert!(changes.files.iter().filter(|f|matches!(f.path.as_str(),"binary.lean"|"ordinary.foo")).all(|f|f.after.is_none()));assert!(!changes.files.iter().any(|f|f.path=="protected.key"));fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn change_audit_bounded_delta_excludes_preexisting_and_withholds_binary_and_private() {
        let dir = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!("change-capture-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join(".git")).unwrap();
        let root = crate::project_context::canonical_directory(&dir).unwrap();
        fs::write(root.join("dirty.rs"), "existing changes").unwrap();
        fs::write(root.join("edit.rs"), "before").unwrap();
        fs::write(root.join("gone.rs"), "gone").unwrap();
        fs::write(root.join("payload.bin"), [0, 1]).unwrap();
        let capture = Snapshot::initial(&root, ".");
        fs::write(root.join("edit.rs"), "after").unwrap();
        fs::remove_file(root.join("gone.rs")).unwrap();
        fs::write(root.join("add.rs"), "new").unwrap();
        fs::write(root.join("keys.txt"), "access_token = 'xxx'").unwrap();
        fs::write(root.join("payload.bin"), [0, 2]).unwrap();
        let out = capture.finish();
        assert_eq!(out.coverage, "working_directory");
        assert!(!out.incomplete);
        assert_eq!(
            out.files
                .iter()
                .map(|f| f.path.as_str())
                .collect::<Vec<_>>(),
            ["add.rs", "edit.rs", "gone.rs", "keys.txt", "payload.bin"]
        );
        assert_eq!(out.files[1].before.as_deref(), Some(b"before".as_slice()));
        assert_eq!(out.files[1].after.as_deref(), Some(b"after".as_slice()));
        assert!(out.files[3].after.is_none() && out.files[4].after.is_none());
        for path in ["dirty.rs", "edit.rs", "payload.bin", "add.rs", "keys.txt"] {
            fs::remove_file(root.join(path)).unwrap();
        }
        fs::remove_dir(root.join(".git")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
