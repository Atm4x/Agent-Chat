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
