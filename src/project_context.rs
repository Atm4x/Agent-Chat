use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ProjectContext {
    pub root: Option<String>,
    pub source: &'static str,
    pub available: bool,
    pub detail: Option<String>,
}

/// Canonical local directory, represented without the Windows extended drive prefix
/// so it remains usable by navigation, Git, PowerShell and WSL.
pub fn canonical_directory(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() { return Err("Choose an absolute local project directory".into()); }
    let path = canonical_existing(path)?;
    if !path.is_dir() { return Err("Project root must be a directory".into()); }
    if crate::navigation::code_target(path.to_str().ok_or("Project path is not UTF-8")?).is_none() {
        return Err("Choose a local directory (network and device paths are unsupported)".into());
    }
    Ok(path)
}

pub fn canonical_existing(path:&Path)->Result<PathBuf,String>{
    portable(path.canonicalize().map_err(|e|format!("Local path unavailable: {e}"))?)
}

fn portable(path: PathBuf) -> Result<PathBuf, String> {
    let s = path.to_str().ok_or("Project path is not UTF-8")?;
    #[cfg(windows)]
    if let Some(p) = s.strip_prefix(r"\\?\") {
        if p.as_bytes().get(1) == Some(&b':') { return Ok(PathBuf::from(p)); }
        return Err("Network and device paths are unsupported".into());
    }
    let _ = s;
    Ok(path)
}

pub fn fallback() -> Option<PathBuf> {
    std::env::var_os("AGENT_CHAT_PROXY_ROOT").map(PathBuf::from)
}

pub fn context(bound: Option<&str>) -> ProjectContext {
    let (path, source) = match bound {
        Some(p) => (Some(PathBuf::from(p)), "chat"),
        None => (fallback(), "launcher"),
    };
    let Some(path) = path else {
        return ProjectContext {root:None,source:"none",available:false,detail:Some("No project selected".into())};
    };
    match canonical_directory(&path) {
        Ok(root) if bound.is_none_or(|p| Path::new(p)==root) => ProjectContext {root:Some(root.to_string_lossy().into_owned()),source,available:true,detail:None},
        Ok(_) => ProjectContext {root:bound.map(str::to_owned),source,available:false,detail:Some("Project directory changed; reselect it locally".into())},
        Err(e) => ProjectContext {root:path.to_str().map(str::to_owned),source,available:false,detail:Some(e)},
    }
}

pub fn execution_context(bound: Option<&str>) -> ProjectContext {
    execution_context_from(context(bound), std::env::current_dir())
}

fn execution_context_from(project: ProjectContext, cwd: std::io::Result<PathBuf>) -> ProjectContext {
    if project.source != "none" { return project; }
    let result = cwd.map_err(|e|format!("Cannot locate application working directory: {e}"))
        .and_then(|path|canonical_directory(&path));
    match result {
        Ok(root) => ProjectContext {root:Some(root.to_string_lossy().into_owned()),source:"application_cwd",available:true,detail:None},
        Err(e) => ProjectContext {root:None,source:"application_cwd",available:false,detail:Some(e)},
    }
}

pub fn effective_execution_root(bound: Option<&str>) -> Result<PathBuf,String> {
    let ctx=execution_context(bound);
    if !ctx.available {return Err(ctx.detail.unwrap_or_else(||"No execution directory available".into()));}
    Ok(PathBuf::from(ctx.root.ok_or("No execution directory available")?))
}

/// Resolve existing project-relative links at click time. No filesystem access occurs in DSL validation.
pub fn resolve_relative(root: &Path, relative: &str) -> Result<PathBuf,String> {
    let relative=crate::navigation::relative_path(relative).ok_or("Invalid project-relative path")?;
    let root=canonical_directory(root)?;
    let target=canonical_existing(&root.join(relative))?;
    if !target.starts_with(&root) {return Err("Path resolves outside the project".into());}
    if !target.is_file() && !target.is_dir() {return Err("Not a regular file or directory".into());}
    Ok(target)
}

/// Explicit project-local import of a Git patch, not a generic file-read tool.
pub fn read_review_patch(root:&Path,relative:&str)->Result<String,String>{
    use std::io::Read;
    let target=resolve_relative(root,relative)?;
    let limit=crate::workspace_model::SNAPSHOT_PATCH_BYTES;
    if !target.is_file(){return Err("Expected a regular Git patch file".into());}
    let file=std::fs::File::open(&target).map_err(|e|format!("Cannot open Git patch: {e}"))?;
    let metadata=file.metadata().map_err(|e|e.to_string())?;
    if !metadata.is_file()||metadata.len()>limit as u64{return Err("Git patch must be a regular file of at most 2 MiB".into());}
    let mut bytes=Vec::new();file.take((limit+1) as u64).read_to_end(&mut bytes).map_err(|e|format!("Cannot read Git patch: {e}"))?;
    if bytes.len()>limit{return Err("Git patch exceeds 2 MiB".into());}
    String::from_utf8(bytes).map_err(|_|"Git patch must be UTF-8".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_project_uses_execution_directory_but_invalid_binding_never_falls_back(){
        let dir=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());std::fs::create_dir(&dir).unwrap();
        let none=ProjectContext{root:None,source:"none",available:false,detail:Some("No project selected".into())};
        let ctx=execution_context_from(none.clone(),Ok(dir.clone()));assert_eq!(ctx.source,"application_cwd");assert!(ctx.available);assert_eq!(ctx.root.as_deref(),canonical_directory(&dir).unwrap().to_str());assert!(!none.available);
        let invalid=context(Some(dir.join("missing").to_str().unwrap()));assert!(!invalid.available);assert_eq!(execution_context_from(invalid.clone(),Ok(dir.clone())),invalid);
        let bound=context(Some(canonical_directory(&dir).unwrap().to_str().unwrap()));assert_eq!(execution_context_from(bound.clone(),Ok(dir.join("elsewhere"))),bound);
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn review_patch_import_is_bounded_and_relative(){
        let parent=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());let root=parent.join("project");std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("review.diff"),"fixture").unwrap();std::fs::write(parent.join("outside.diff"),"outside").unwrap();
        assert_eq!(read_review_patch(&root,"review.diff").unwrap(),"fixture");assert!(read_review_patch(&root,"../outside.diff").is_err());assert!(read_review_patch(&root,parent.join("outside.diff").to_str().unwrap()).is_err());
        #[cfg(unix)] {std::os::unix::fs::symlink(parent.join("outside.diff"),root.join("link.diff")).unwrap();assert!(read_review_patch(&root,"link.diff").is_err());}
        std::fs::File::create(root.join("large.diff")).unwrap().set_len((crate::workspace_model::SNAPSHOT_PATCH_BYTES+1) as u64).unwrap();assert!(read_review_patch(&root,"large.diff").is_err());std::fs::remove_dir_all(parent).unwrap();
    }
    #[test]
    fn relative_reveal_is_scoped() {
        let parent=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let root=parent.join("project");std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/a b.rs"),b"x").unwrap();std::fs::write(parent.join("outside"),b"x").unwrap();
        let canonical=canonical_directory(&root).unwrap();
        assert_eq!(resolve_relative(&root,"src/a b.rs").unwrap(),canonical.join("src/a b.rs"));
        assert_eq!(resolve_relative(&root,r"src\a b.rs").unwrap(),canonical.join("src/a b.rs"));
        for p in ["../outside","src/../a", "C:foo", "//host/share", "src/missing", "src/NUL"] {assert!(resolve_relative(&root,p).is_err(),"{p}");}
        #[cfg(unix)] {std::os::unix::fs::symlink(parent.join("outside"),root.join("link")).unwrap();assert!(resolve_relative(&root,"link").is_err());}
        std::fs::remove_dir_all(parent).unwrap();
    }
}
/// Read-only name discovery inside an explicitly approved local root. This is
/// metadata only; matching a repository never authorizes or changes cwd.
pub(crate) fn discover_repositories(root: &Path, name: &str) -> Result<serde_json::Value, String> {
    use serde_json::json;
    use std::collections::{BTreeSet,VecDeque};
    use std::fs;
    fn linked(m: &fs::Metadata) -> bool {
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if m.file_attributes() & 0x400 != 0 { return true; }
        }
        m.file_type().is_symlink()
    }
    fn hidden(m: &fs::Metadata) -> bool {
        #[cfg(windows)]
        { use std::os::windows::fs::MetadataExt; m.file_attributes() & (0x2 | 0x4) != 0 }
        #[cfg(not(windows))]
        { let _ = m; false }
    }
    let name = name.trim();
    if name.is_empty() || name.len() > 160 || name.starts_with('.') ||
        name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?')) {
        return Err("Provide a repository directory name, not a path or pattern".into());
    }
    if canonical_directory(root)? != root || root.parent().is_none() {
        return Err("The approved workspace root is no longer an exact local directory".into());
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let mut pending = VecDeque::from([(root.to_path_buf(), 0)]);
    let mut matches = Vec::new();
    let mut stop_reasons = BTreeSet::new();
    let mut entries = 0;
    let mut visited = 0;
    let mut excluded = 0;
    let io_reason=|e:&std::io::Error| match e.kind(){
        std::io::ErrorKind::PermissionDenied=>"permission_denied",
        std::io::ErrorKind::NotFound=>"path_changed_or_missing",
        _=>"directory_or_metadata_io_error",
    };
    while let Some((dir, depth)) = pending.pop_front() {
        if std::time::Instant::now() >= deadline { stop_reasons.insert("deadline"); break; }
        if dir.ancestors().take_while(|p| *p != root).chain(std::iter::once(root))
            .any(|p| fs::symlink_metadata(p).map_or(true, |m| linked(&m) || !m.is_dir())) ||
            canonical_directory(&dir).ok().as_deref() != Some(dir.as_path()) {
            stop_reasons.insert("directory_unavailable_or_changed");
            continue;
        }
        let read=match fs::read_dir(&dir) {
            Ok(read)=>read,
            Err(e)=>{stop_reasons.insert(io_reason(&e));continue}
        };
        visited+=1;
        if dir.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case(name)) {
            match fs::symlink_metadata(dir.join(".git")) {
                Ok(m) if !linked(&m) && (m.is_dir() || m.is_file())=>{
                    matches.push(dir.strip_prefix(root).unwrap_or(Path::new(".")).to_str()
                        .filter(|s| !s.is_empty()).unwrap_or(".").replace('\\', "/"));
                    if matches.len() == 16 { stop_reasons.insert("match_limit"); break; }
                },
                Ok(m) if linked(&m)=>{excluded+=1;}
                Ok(_)=>{},
                Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},
                Err(e)=>{stop_reasons.insert(io_reason(&e));},
            }
        }
        for entry in read {
            entries += 1;
            if entries > 4096 || std::time::Instant::now() >= deadline {
                stop_reasons.insert(if entries>4096{"entry_limit"}else{"deadline"});
                break;
            }
            let entry=match entry{Ok(entry)=>entry,Err(e)=>{stop_reasons.insert(io_reason(&e));continue}};
            let file_name = entry.file_name();
            let Some(label) = file_name.to_str() else { stop_reasons.insert("non_utf8_path"); continue };
            if label.starts_with('.') || matches!(label, "target" | "node_modules" | "vendor" | "__pycache__")
                || crate::managed_path::relative_source(label).is_err(){ excluded+=1; continue; }
            let m=match fs::symlink_metadata(entry.path()){Ok(m)=>m,Err(e)=>{stop_reasons.insert(io_reason(&e));continue}};
            if linked(&m) || hidden(&m){excluded+=1;continue;}
            if !m.is_dir(){continue;}
            if depth >= 6 { stop_reasons.insert("depth_limit"); continue; }
            pending.push_back((entry.path(), depth + 1));
        }
        if entries > 4096 { break; }
    }
    matches.sort_unstable();
    let complete=stop_reasons.is_empty();
    let outcome=if !complete{"incomplete"}else if matches.is_empty(){"no_matches_in_approved_workspace"}else{"matches_found"};
    let message=match outcome {
        "incomplete"=>"Repository search is incomplete in the approved workspace; absence of a match is not established.",
        "no_matches_in_approved_workspace"=>"No matches in the approved workspace.",
        _=>"Matching repositories in the approved workspace.",
    };
    Ok(json!({"matches": matches, "complete": complete, "path_kind": "approved_workspace_relative",
        "search_scope":{"root":".","path":".","path_kind":"approved_workspace_relative",
            "workspace_name":root.file_name().and_then(|s|s.to_str()),
            "exclusions":"protected paths, hidden entries, links/redirections, and generated/vendor directories"},
        "searched_roots":["."],"directories_visited":visited,"entries_scanned":entries,
        "excluded_entries":excluded,"stop_reasons":stop_reasons,"outcome":outcome,"message":message}))
}

#[cfg(test)]
#[test]
fn repository_discovery_matches_only_inside_approved_root() {
    let dir = std::env::current_dir().unwrap().join("target").join(format!("discovery-{}", uuid::Uuid::new_v4()));
    let root = dir.join("workspace");
    std::fs::create_dir_all(root.join("projects/Example/.git")).unwrap();
    std::fs::create_dir_all(root.join("second/Example")).unwrap();
    std::fs::create_dir_all(root.join(".private/Example/.git")).unwrap();
    std::fs::create_dir_all(root.join("private/Example/.git")).unwrap();
    std::fs::create_dir_all(dir.join("elsewhere/Example/.git")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.join("elsewhere"),root.join("linked")).unwrap();
    std::fs::write(root.join("second/Example/.git"),b"gitdir: not read").unwrap();
    let root = canonical_directory(&root).unwrap();
    let found = discover_repositories(&root,"example").unwrap();
    assert_eq!(found["matches"], serde_json::json!(["projects/Example","second/Example"]));
    assert_eq!(found["complete"],true);
    assert_eq!(found["search_scope"]["root"],".");
    assert_eq!(found["searched_roots"],serde_json::json!(["."]));
    assert_eq!(found["stop_reasons"],serde_json::json!([]));
    assert!(found["excluded_entries"].as_u64().unwrap() >= 2);
    assert!(!found.to_string().contains(&root.to_string_lossy()[..]));
    assert!(discover_repositories(&root,"../Example").is_err());
    assert!(discover_repositories(&root,"C:/Example").is_err());
    let missing=discover_repositories(&root,"Missing").unwrap();
    assert_eq!(missing["matches"],serde_json::json!([]));
    assert_eq!(missing["complete"],true);
    assert_eq!(missing["outcome"],"no_matches_in_approved_workspace");
    std::fs::create_dir_all(root.join("d1/d2/d3/d4/d5/d6/d7/Deep/.git")).unwrap();
    let deep=discover_repositories(&root,"Deep").unwrap();
    assert_eq!(deep["complete"],false);
    assert_eq!(deep["outcome"],"incomplete");
    assert!(deep["stop_reasons"].as_array().unwrap().iter().any(|r|r=="depth_limit"));
    assert!(discover_repositories(&root.join("missing"),"Example").is_err());
    std::fs::remove_dir_all(dir.join("workspace")).unwrap();
    std::fs::remove_dir_all(dir.join("elsewhere")).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
