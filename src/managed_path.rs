//! File-only boundary for the managed bridge. It is not a process sandbox.
use std::{fs::{self, File, Metadata, OpenOptions}, path::{Path, PathBuf}};
use crate::store::Result;

fn sensitive_component(part: &str) -> bool {
    let n=part.to_ascii_lowercase();
    let stem=n.split('.').next().unwrap_or(&n);
    matches!(stem,"con"|"prn"|"aux"|"nul"|"conin$"|"conout$")
        || ["com","lpt"].iter().any(|p|n.strip_prefix(p).is_some_and(|s|
            s.split('.').next().is_some_and(|i|matches!(i,"0"|"1"|"2"|"3"|"4"|"5"|"6"|"7"|"8"|"9"|"¹"|"²"|"³"))))
        || n.starts_with(".env") || n.starts_with("id_rsa") || n.starts_with("id_ed25519")
        || matches!(n.as_str(),".git"|".hg"|".svn"|".ssh"|".aws"|".gnupg"|".kube"|".azure"|".config"|".codex"|".agents"|".openai"|".docker"|".npmrc"|".pypirc"|".netrc"|".git-credentials"|".gitconfig"|"appdata"|"credentials"|"secrets"|"secret"|"private"|"node_modules"|"target")
        || matches!(n.rsplit('.').next(),Some("pem"|"key"|"pfx"|"p12"|"kdbx"|"keystore"))
        || n.starts_with("credentials.") || n.starts_with("secret.") || n.starts_with("secrets.")
        || n.starts_with("agent-chat.sqlite") || n.starts_with("agent-chat-verifier.")
        || n.ends_with(".handoff.json") || n.ends_with(".private.json")
        || n.ends_with(".secrets.json") || n.ends_with(".credentials.json") || n.contains('~')
}

pub(crate) fn relative_source(path: &str) -> Result<()> {
    crate::local_tool::relative(path)?;
    if path.split('/').any(sensitive_component) {
        return Err("Managed bridge does not expose protected project paths".into());
    }
    Ok(())
}

pub(crate) fn check_root(root: &Path) -> Result<()> {
    if crate::project_context::canonical_directory(root)?!=root {
        return Err("Managed project root changed; select it again".into());
    }
    if root.parent().is_none() {
        return Err("Select a project directory, not an entire drive".into());
    }
    for home in ["USERPROFILE","HOME"].iter().filter_map(std::env::var_os) {
        if let Ok(home)=crate::project_context::canonical_directory(Path::new(&home))
            && home==root {
            return Err("Select a project directory, not your home".into());
        }
    }
    // A project may live in the app's own scratch/target fixture; that is a
    // valid explicitly selected directory, unlike requesting target as a child.
    for p in root.components().filter_map(|p| match p {
        std::path::Component::Normal(p)=>p.to_str(), _=>None,
    }) {
        let n=p.to_ascii_lowercase();
        if matches!(n.as_str(),".ssh"|".aws"|".gnupg"|".kube"|".azure"|".codex"|".agents"|".openai"|".git"|".hg"|".svn"|"secrets"|"credentials") {
            return Err("Choose a project directory outside protected locations".into());
        }
    }
    Ok(())
}

/// No implicit cwd and no broad platform/account roots for a detached scope.
pub(crate) fn check_workspace_root(root:&Path)->Result<()> {
    check_root(root)?;
    for var in ["USERPROFILE","HOME"] {
        if let Some(home)=std::env::var_os(var)
            && let Ok(home)=crate::project_context::canonical_directory(Path::new(&home))
            && path_contains(root,&home) {
            return Err("Supply a bounded working folder, not a profile or its parent".into());
        }
    }
    #[cfg(windows)]
    for var in ["SystemRoot","ProgramFiles","ProgramFiles(x86)","ProgramData","LOCALAPPDATA","APPDATA"] {
        if let Some(path)=std::env::var_os(var)
            && let Ok(path)=crate::project_context::canonical_directory(Path::new(&path))
            && (path_contains(root,&path)||path_contains(&path,root)) {
            return Err("Supply a bounded working folder outside protected system locations".into());
        }
    }
    Ok(())
}

pub(crate) fn validate_default_workspace(root:&Path)->Result<()> {
    check_workspace_root(root)?;
    let parent=root.parent().ok_or("Default workspace lacks its app folder")?;
    if root.file_name()!=Some(std::ffi::OsStr::new("workspace"))
        || parent.file_name()!=Some(std::ffi::OsStr::new(".chatagent")) {
        return Err("The default workspace must be the dedicated .chatagent/workspace folder".into());
    }
    for p in [parent,root] {
        let m=fs::symlink_metadata(p).map_err(|e|format!("Working folder unavailable: {e}"))?;
        if !m.is_dir()||is_link(&m)||crate::project_context::canonical_directory(p)?!=p {
            return Err("The default workspace may not be a link or redirected directory".into());
        }
    }
    Ok(())
}

#[cfg(any(feature="desktop",test))]
pub(crate) fn prepare_default_workspace(profile:&Path)->Result<PathBuf>{
    let home=crate::project_context::canonical_directory(profile)?;
    if home!=profile || is_link(&fs::symlink_metadata(profile).map_err(|e|e.to_string())?) {
        return Err("Cannot use a redirected home for the default workspace".into());
    }
    let dir=secure_workspace_child(&home,".chatagent")?;
    let root=secure_workspace_child(&dir,"workspace")?;
    validate_default_workspace(&root)?;
    Ok(root)
}

#[cfg(all(windows,any(feature="desktop",test)))]
fn secure_workspace_child(parent:&Path,name:&str)->Result<PathBuf>{
    use std::os::windows::fs::OpenOptionsExt;
    // Keep the exact parent object open without delete sharing across create;
    // a replaced name or a junction cannot redirect the child creation.
    let open_dir=|p:&Path|->Result<File>{
        let file=OpenOptions::new().read(true).share_mode(0x3)
            .custom_flags(0x02200000) // BACKUP_SEMANTICS | OPEN_REPARSE_POINT
            .open(p).map_err(|e|e.to_string())?;
        let m=file.metadata().map_err(|e|e.to_string())?;
        if !m.is_dir()||is_link(&m){return Err("Working folder may not be a link or redirection".into());}
        verify_windows_handle_path(&file,p,false)?;
        Ok(file)
    };
    let _parent=open_dir(parent)?;
    let child=parent.join(name);
    match fs::create_dir(&child) {
        Ok(())=>{},
        Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>{},
        Err(e)=>return Err(format!("Cannot create the default workspace: {e}")),
    }
    let _child=open_dir(&child)?;
    Ok(child)
}

#[cfg(all(unix,any(feature="desktop",test)))]
fn secure_workspace_child(parent:&Path,name:&str)->Result<PathBuf>{
    use std::os::{fd::AsRawFd,unix::fs::OpenOptionsExt};
    let dir=OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY|libc::O_NOFOLLOW)
        .open(parent).map_err(|e|e.to_string())?;
    if crate::project_context::canonical_directory(parent)?!=parent {
        return Err("Working folder parent may not be a link or redirection".into());
    }
    let name=std::ffi::CString::new(name).map_err(|_|"Invalid working folder name")?;
    if unsafe{libc::mkdirat(dir.as_raw_fd(),name.as_ptr(),0o700)}!=0 {
        let e=std::io::Error::last_os_error();
        if e.kind()!=std::io::ErrorKind::AlreadyExists {return Err(format!("Cannot create the default workspace: {e}"));}
    }
    let child=parent.join(name.to_str().map_err(|_|"Invalid working folder name")?);
    let meta=fs::symlink_metadata(&child).map_err(|e|e.to_string())?;
    if !meta.is_dir()||is_link(&meta)||crate::project_context::canonical_directory(&child)?!=child {
        return Err("Working folder may not be a link or redirection".into());
    }
    Ok(child)
}

#[cfg(all(not(any(windows,unix)),any(feature="desktop",test)))]
fn secure_workspace_child(_: &Path,_: &str)->Result<PathBuf>{Err("Safe default workspace creation is unavailable on this host".into())}

#[cfg(feature="desktop")]
pub(crate) fn ensure_state_outside_workspace(db:&Path,workspace:&Path)->Result<()> {
    if db==Path::new(":memory:"){return Ok(());}
    let absolute=std::path::absolute(db).map_err(|e|e.to_string())?;
    let parent=absolute.parent().ok_or("Agent Chat database requires a directory")?;
    let name=absolute.file_name().ok_or("Agent Chat database requires a filename")?;
    let inside=path_contains(workspace,&absolute)
        || crate::project_context::canonical_directory(parent).is_ok_and(|p|path_contains(workspace,&p.join(name)))
        || crate::project_context::canonical_existing(&absolute).is_ok_and(|p|path_contains(workspace,&p));
    if inside {return Err("Agent Chat state must stay outside the writable default workspace".into());}
    Ok(())
}

pub(crate) fn path_contains(root:&Path,path:&Path)->bool{
    #[cfg(windows)]
    { path.ancestors().any(|a|a.to_string_lossy().to_lowercase()==root.to_string_lossy().to_lowercase()) }
    #[cfg(not(windows))]
    { path.starts_with(root) }
}

pub(crate) fn is_link(m:&Metadata)->bool {
    #[cfg(windows)] {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT:u32=0x400;
        m.file_type().is_symlink() || m.file_attributes()&FILE_ATTRIBUTE_REPARSE_POINT!=0
    }
    #[cfg(not(windows))] {m.file_type().is_symlink()}
}

pub(crate) fn target_file(root:&Path,path:&str)->Result<PathBuf>{
    relative_source(path)?;
    check_root(root)?;
    let mut target=root.to_path_buf();
    for piece in path.split('/') {
        target.push(piece);
        let m=fs::symlink_metadata(&target).map_err(|e|e.to_string())?;
        if is_link(&m) || crate::project_context::canonical_existing(&target)?!=target {
            return Err("Links, junctions and noncanonical aliases are outside the managed file boundary".into());
        }
    }
    if !target.starts_with(root) || !fs::metadata(&target).map_err(|e|e.to_string())?.is_file(){
        return Err("Expected a regular file inside the selected project".into());
    }
    Ok(target)
}

pub(crate) const DIRECTORY_NOT_FOUND: &str = "WORKSPACE_DIRECTORY_NOT_FOUND:";

pub(crate) fn directory_io_error(error:std::io::Error)->String{
    if error.kind()==std::io::ErrorKind::NotFound{
        format!("{DIRECTORY_NOT_FOUND} No such folder inside this working folder. Do not retry the same path or widen the scope. ({error})")
    }else{error.to_string()}
}

pub(crate) fn target_dir(root:&Path,path:&str)->Result<PathBuf>{
    check_root(root)?;
    if path=="." {return Ok(root.to_path_buf());}
    relative_source(path)?;
    let mut target=root.to_path_buf();
    for piece in path.split('/') {
        target.push(piece);
        let m=fs::symlink_metadata(&target).map_err(directory_io_error)?;
        if is_link(&m) || !m.is_dir() || crate::project_context::canonical_existing(&target)?!=target {
            return Err("Expected a regular directory inside the authorized workspace".into());
        }
    }
    Ok(target)
}

pub(crate) fn checked_open(path:&Path)->Result<File>{
    let mut options=OpenOptions::new();
    options.read(true);
    #[cfg(windows)] {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT: never follow leaf.
    }
    #[cfg(unix)] {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW|libc::O_NONBLOCK);
    }
    let file=options.open(path).map_err(|e|e.to_string())?;
    let meta=file.metadata().map_err(|e|e.to_string())?;
    if !meta.is_file() || is_link(&meta) {return Err("Expected a regular file, not a link or device".into());}
    #[cfg(windows)] verify_windows_handle(&file,path)?;
    #[cfg(unix)] {
        use std::os::unix::fs::MetadataExt;
        let outside=meta.nlink()!=1;
        let now=fs::symlink_metadata(path).map_err(|e|e.to_string())?;
        if outside || now.dev()!=meta.dev() || now.ino()!=meta.ino()
            || crate::project_context::canonical_existing(path)?!=path {
            return Err("Opened file changed or has additional hard links".into());
        }
    }
    Ok(file)
}

#[cfg(windows)]
fn verify_windows_handle(file:&File,path:&Path)->Result<()> {
    verify_windows_handle_path(file,path,true)
}

#[cfg(windows)]
fn verify_windows_handle_path(file:&File,path:&Path,check_hardlinks:bool)->Result<()> {
    use std::{os::windows::{ffi::OsStringExt, io::AsRawHandle}, ffi::OsString};
    use windows::Win32::{Foundation::HANDLE, Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle, GetFinalPathNameByHandleW, VOLUME_NAME_DOS,
    }};
    let handle=HANDLE(file.as_raw_handle());
    let mut info=BY_HANDLE_FILE_INFORMATION::default();
    let mut buf=vec![0u16;32768];
    unsafe {
        GetFileInformationByHandle(handle,&mut info).map_err(|e|e.to_string())?;
        if check_hardlinks&&info.nNumberOfLinks!=1 { return Err("Managed file must not have additional hard links".into()); }
        let n=GetFinalPathNameByHandleW(handle,&mut buf,VOLUME_NAME_DOS) as usize;
        if n==0||n>=buf.len(){return Err("Cannot verify the opened file's actual path".into());}
        let resolved=OsString::from_wide(&buf[..n]).to_string_lossy().into_owned();
        if !resolved.strip_prefix("\\\\?\\").is_some_and(|actual|Path::new(actual)==path) {
            return Err("Opened file is outside the exact managed project path".into());
        }
    }
    Ok(())
}
