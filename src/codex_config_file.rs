//! Own only the exact Agent Chat entry in the local Codex TOML profile.
//! This code never starts Codex, an app-server, or a model.
use super::{Action,Detail,ENDPOINT,Report,Status,TOOLS};
use std::fs::{self,File,OpenOptions};
use std::io::{self,Read,Write};
use std::path::{Component,Path,PathBuf};
use std::sync::Mutex;
use toml_edit::{Array,DocumentMut,Item,Table,TableLike,Value,value};

const NAME:&str="agent_chat";
const MAX_CONFIG:u64=4*1024*1024;
static SERIALIZE:Mutex<()>=Mutex::new(());

#[derive(Debug,Clone,Copy)]
enum Fault{Conflict,Io}
type FResult<T>=std::result::Result<T,Fault>;

fn config_home()->FResult<PathBuf>{
    if let Some(home)=std::env::var_os("CODEX_HOME"){
        if home.is_empty(){return Err(Fault::Conflict);}
        return Ok(home.into());
    }
    let profile=std::env::var_os(if cfg!(windows){"USERPROFILE"}else{"HOME"}).ok_or(Fault::Io)?;
    Ok(PathBuf::from(profile).join(".codex"))
}

fn safe_home(path:&Path,may_not_exist:bool)->FResult<bool>{
    if !path.is_absolute()||path.components().any(|c|matches!(c,Component::ParentDir|Component::CurDir)){
        return Err(Fault::Conflict);
    }
    #[cfg(windows)]
    if !matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_))){
        return Err(Fault::Conflict);
    }
    let mut missing=false;
    for ancestor in path.ancestors(){
        // Do not open the Windows drive prefix ("C:") as a directory; it
        // does not represent a traversed path component.
        if ancestor.as_os_str().is_empty()||!ancestor.is_absolute(){continue;}
        match fs::symlink_metadata(ancestor){
            Ok(m) if m.is_dir()&&!crate::managed_path::is_link(&m)=>{},
            Ok(_)=>return Err(Fault::Conflict),
            Err(e) if e.kind()==io::ErrorKind::NotFound&&ancestor==path&&may_not_exist=>missing=true,
            Err(e) if e.kind()==io::ErrorKind::NotFound=>return Err(Fault::Conflict),
            Err(_)=>return Err(Fault::Io),
        }
    }
    Ok(!missing)
}

#[derive(Clone,Debug,Eq,PartialEq)]
struct Prior{bytes:Vec<u8>,identity:(u64,u64)}
struct ReadState{prior:Option<Prior>,doc:DocumentMut,home_exists:bool}

#[cfg(windows)]
fn identity(file:&File)->FResult<(u64,u64)>{
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION,GetFileInformationByHandle};
    let mut info=BY_HANDLE_FILE_INFORMATION::default();
    unsafe{GetFileInformationByHandle(HANDLE(file.as_raw_handle()),&mut info)}.map_err(|_|Fault::Io)?;
    if info.nNumberOfLinks!=1||info.dwFileAttributes&0x400!=0{return Err(Fault::Conflict);}
    Ok((u64::from(info.dwVolumeSerialNumber),(u64::from(info.nFileIndexHigh)<<32)|u64::from(info.nFileIndexLow)))
}
#[cfg(unix)]
fn identity(file:&File)->FResult<(u64,u64)>{
    use std::os::unix::fs::MetadataExt;
    let m=file.metadata().map_err(|_|Fault::Io)?;
    if m.nlink()!=1{return Err(Fault::Conflict);}
    Ok((m.dev(),m.ino()))
}

fn open_existing(path:&Path)->FResult<Option<File>>{
    match fs::symlink_metadata(path){
        Ok(meta) if meta.is_file()&&!crate::managed_path::is_link(&meta)=>{},
        Ok(_)=>return Err(Fault::Conflict),
        Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(None),
        Err(_)=>return Err(Fault::Io),
    }
    let mut options=OpenOptions::new();
    options.read(true);
    #[cfg(windows)] {
        use std::os::windows::fs::OpenOptionsExt;
        // Never follow a swapped-in leaf link. Exclude concurrent in-place
        // writers while holding the final comparison handle; allow atomic rename.
        options.custom_flags(0x00200000).share_mode(0x1|0x4);
    }
    #[cfg(unix)] {use std::os::unix::fs::OpenOptionsExt; options.custom_flags(libc::O_NOFOLLOW);}
    let file=options.open(path).map_err(|_|Fault::Io)?;
    let meta=file.metadata().map_err(|_|Fault::Io)?;
    if !meta.is_file()||crate::managed_path::is_link(&meta)||meta.len()>MAX_CONFIG{return Err(Fault::Conflict);}
    Ok(Some(file))
}

fn read_prior(file:&mut File)->FResult<Prior>{
    let identity=identity(file)?;
    let mut bytes=Vec::new();
    file.take(MAX_CONFIG+1).read_to_end(&mut bytes).map_err(|_|Fault::Io)?;
    if bytes.len() as u64>MAX_CONFIG{return Err(Fault::Conflict);}
    Ok(Prior{bytes,identity})
}
fn read(home:&Path)->FResult<ReadState>{
    let home_exists=safe_home(home,true)?;
    let prior=if home_exists{open_existing(&home.join("config.toml"))?.as_mut().map(read_prior).transpose()?}else{None};
    let doc=match prior.as_ref(){
        Some(prior)=>std::str::from_utf8(&prior.bytes).map_err(|_|Fault::Conflict)?
            .parse::<DocumentMut>().map_err(|_|Fault::Conflict)?,
        None=>DocumentMut::new(),
    };
    Ok(ReadState{prior,doc,home_exists})
}

const PARALLEL:&str="supports_parallel_tool_calls";
fn exact(table:&dyn TableLike,names:&[&str])->bool{
    let parallel=table.get(PARALLEL);
    table.len()==3+usize::from(parallel.is_some())
        && parallel.is_none_or(|value|value.as_bool().is_some())
        && table.get("url").and_then(Item::as_str)==Some(ENDPOINT)
        && table.get("enabled").and_then(Item::as_bool)==Some(true)
        && table.get("enabled_tools").and_then(Item::as_array).is_some_and(|tools|
            tools.len()==names.len()&&names.iter().all(|name|tools.iter().any(|entry|entry.as_str()==Some(*name))))
}
fn previous_experiment_names(names:impl IntoIterator<Item=&'static str>)->Vec<&'static str>{
    names.into_iter().chain(["diagnostic_ping_readonly","diagnostic_ping_conservative","diagnostic_ping_default"]).collect()
}
// Only recognize the exact previously emitted owned catalog so Configure
// can replace it. The removed route names are never registered on the server.
const LEGACY_SIGNED_DOT_TOOLS:[&str;8]=["managed_dot_access_challenge","managed_dot_access_submit","managed_dot_access_status","managed_dot_access_action","managed_dot_chat_action","managed_dot_slot_action","managed_host_bind_sender","managed_host_send_signed"];
fn previous_receipt_catalog()->Vec<&'static str>{
    TOOLS.iter().copied().filter(|name|*name!="managed_admin_action").chain(LEGACY_SIGNED_DOT_TOOLS).chain(["managed_ack_message","managed_verify_owner_message","managed_verify_dot_message"]).collect()
}
fn previous_document_catalog()->Vec<&'static str>{
    previous_receipt_catalog().into_iter().chain(["managed_read_markdown_attachment"]).collect()
}
fn previous_artifact_catalog()->Vec<&'static str>{
    previous_document_catalog().into_iter().filter(|n|!matches!(*n,
        "managed_list_artifacts"|"managed_read_artifact"|"managed_publish_artifact")).collect()
}
fn previous_history_catalog()->Vec<&'static str>{
    previous_artifact_catalog().into_iter().filter(|name|!matches!(*name,"managed_preview_ui"|"managed_search_files"|"managed_report_signature_check")).map(|name|match name{"managed_read_history"=>"managed_read_conversation","managed_get_operation"=>"managed_project_operation_result",_=>name})
        .chain(["managed_finish_task","managed_read_prior_history","managed_project_read_result","managed_read_project_file","managed_request_patch","managed_read_image"]).collect()
}
fn previous_signature_catalog()->Vec<&'static str>{
    previous_artifact_catalog().into_iter().filter(|n|*n!="managed_report_signature_check").collect()
}
// Exact signature emitted by the retired diagnostic build, not a pattern
// for accepting arbitrary extra tools. Stock builds migrate it without
// exposing the diagnostic tools again.
fn previous_diagnostic_catalog()->Vec<&'static str>{
    previous_history_catalog().into_iter()
        .chain(["diagnostic_ping_readonly","diagnostic_ping_conservative","diagnostic_ping_default"])
        .collect()
}
fn configured_tool_set(table:&dyn TableLike)->bool{exact(table,&TOOLS)}

fn classify(doc:&DocumentMut)->Status{
    // Do not overwrite an exact-looking user entry shadowed by a known
    // profile override in the same TOML. External project/policy layers are
    // intentionally outside this user-file-only operation.
    if doc.get("profiles").and_then(Item::as_table_like).is_some_and(|profiles|
        profiles.iter().any(|(_,profile)|profile.as_table_like().and_then(|p|p.get("mcp_servers"))
            .and_then(Item::as_table_like).is_some_and(|servers|servers.contains_key(NAME)))){
        return Status::Conflict;
    }
    let Some(servers)=doc.get("mcp_servers") else{return Status::NotConnected;};
    let Some(servers)=servers.as_table_like() else{return Status::Conflict;};
    let Some(item)=servers.get(NAME) else{return Status::NotConnected;};
    let Some(table)=item.as_table_like() else{return Status::Conflict;};
    if configured_tool_set(table){
        return if table.get(PARALLEL).and_then(Item::as_bool)==Some(true){Status::Configured}else{Status::UpgradeAvailable};
    }
    if exact(table,&previous_experiment_names(previous_artifact_catalog()))
        ||exact(table,&previous_experiment_names(previous_document_catalog())) {return Status::UpgradeAvailable;}
    if exact(table,&previous_receipt_catalog())||exact(table,&previous_document_catalog())||exact(table,&previous_artifact_catalog())||exact(table,&previous_signature_catalog())||exact(table,&previous_history_catalog())||exact(table,&previous_diagnostic_catalog()){
        return Status::UpgradeAvailable;
    }
    Status::Conflict
}

fn owned_tools()->Value{
    let mut tools=Array::new();
    for tool in &TOOLS{tools.push(*tool);}
    Value::Array(tools)
}
fn update(doc:&mut DocumentMut,status:Status,action:Action)->FResult<()> {
    if action==Action::Connect&&doc.get("mcp_servers").is_none(){
        let mut table=Table::new();table.set_implicit(true);
        doc.insert("mcp_servers",Item::Table(table));
    }
    let servers=doc.get_mut("mcp_servers").and_then(Item::as_table_like_mut).ok_or(Fault::Conflict)?;
    match (action,status){
        (Action::Connect,Status::NotConnected)=>{
            let mut entry=Table::new();
            entry.insert("url",value(ENDPOINT));
            entry.insert("enabled",value(true));
            entry.insert("enabled_tools",Item::Value(owned_tools()));
            entry.insert(PARALLEL,value(true));
            servers.insert(NAME,Item::Table(entry));
        }
        (Action::Connect,Status::UpgradeAvailable)=>{
            let entry=servers.get_mut(NAME).and_then(Item::as_table_like_mut).ok_or(Fault::Conflict)?;
            if !configured_tool_set(entry){
                let tools=entry.get_mut("enabled_tools").and_then(Item::as_value_mut).ok_or(Fault::Conflict)?;
                let mut next=owned_tools();
                *next.decor_mut()=tools.decor().clone();*tools=next;
            }
            if let Some(flag)=entry.get_mut(PARALLEL).and_then(Item::as_value_mut){
                if flag.as_bool()!=Some(true){
                    let mut next=Value::from(true);*next.decor_mut()=flag.decor().clone();*flag=next;
                }
            }else{
                entry.insert(PARALLEL,value(true));
            }
        }
        (Action::Disconnect,Status::Configured|Status::UpgradeAvailable)=>{servers.remove(NAME);}
        _=>return Err(Fault::Conflict)
    }
    Ok(())
}

#[cfg(windows)]
fn atomic_move(from:&Path,to:&Path,replacing:bool)->io::Result<()>{
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{MoveFileExW,ReplaceFileW,MOVEFILE_WRITE_THROUGH,REPLACE_FILE_FLAGS};
    let src=from.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let dst=to.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let result=if replacing {
        // Preserve the original config ACL and don't ignore merge errors.
        // Win32 can otherwise remove the original name on a rare partial
        // replacement error; retain its backup until completion is proven.
        let backup=to.with_file_name(format!(".agent-chat-state-{}.bak",uuid::Uuid::new_v4()));
        let bak=backup.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        let result=unsafe{ReplaceFileW(PCWSTR(dst.as_ptr()),PCWSTR(src.as_ptr()),PCWSTR(bak.as_ptr()),REPLACE_FILE_FLAGS(0),None,None)};
        match result {
            Ok(())=>{fs::remove_file(&backup)?;return Ok(());}
            Err(error)=>{
                if fs::symlink_metadata(to).is_err_and(|e|e.kind()==io::ErrorKind::NotFound)
                    && fs::symlink_metadata(&backup).is_ok_and(|m|m.is_file()&&!crate::managed_path::is_link(&m)){
                    let _=unsafe{MoveFileExW(PCWSTR(bak.as_ptr()),PCWSTR(dst.as_ptr()),MOVEFILE_WRITE_THROUGH)};
                }
                // Do not overwrite any file now at the destination or delete
                // a recovery backup after an uncertain API failure.
                return Err(io::Error::other(error));
            }
        }
    }else{
        // Refuse to overwrite a file created independently after our read.
        unsafe{MoveFileExW(PCWSTR(src.as_ptr()),PCWSTR(dst.as_ptr()),MOVEFILE_WRITE_THROUGH)}
    };
    result.map_err(io::Error::other)
}
#[cfg(unix)]
fn atomic_move(from:&Path,to:&Path,replacing:bool)->io::Result<()>{
    if replacing{fs::rename(from,to)}else{
        // Creating a fresh destination must not replace a competing file.
        fs::hard_link(from,to)?;
        fs::remove_file(from)
    }
}

#[cfg(windows)]
fn private_stage(path:&Path)->FResult<File>{
    use std::os::windows::{ffi::OsStrExt,io::FromRawHandle};
    use windows::core::{PCWSTR,PWSTR};
    use windows::Win32::{
        Foundation::{CloseHandle,HANDLE,HLOCAL,LocalFree},
        Security::{Authorization::{ConvertSidToStringSidW,ConvertStringSecurityDescriptorToSecurityDescriptorW},
            GetTokenInformation,PSECURITY_DESCRIPTOR,SECURITY_ATTRIBUTES,TOKEN_QUERY,TOKEN_USER,TokenUser},
        Storage::FileSystem::{CreateFileW,CREATE_NEW,FILE_ATTRIBUTE_NORMAL,FILE_SHARE_MODE},
        System::Threading::{GetCurrentProcess,OpenProcessToken},
    };
    let mut buffer=[0u64;64];
    let mut token=HANDLE::default();
    let mut size=0u32;
    let filename=path.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    unsafe{
        OpenProcessToken(GetCurrentProcess(),TOKEN_QUERY,&mut token).map_err(|_|Fault::Io)?;
        let queried=GetTokenInformation(token,TokenUser,Some(buffer.as_mut_ptr().cast()),std::mem::size_of_val(&buffer) as u32,&mut size);
        let _=CloseHandle(token);
        queried.map_err(|_|Fault::Io)?;
        let user=&*(buffer.as_ptr().cast::<TOKEN_USER>());
        let mut sid=PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid,&mut sid).map_err(|_|Fault::Io)?;
        let repr=sid.to_string();
        let _=LocalFree(Some(HLOCAL(sid.0.cast())));
        let sid=repr.map_err(|_|Fault::Io)?;
        // Before ReplaceFile preserves the destination ACL, the staged
        // bytes must not inherit broader access from a custom CODEX_HOME.
        let sddl=format!("D:P(A;;FA;;;{sid})").encode_utf16().chain([0]).collect::<Vec<_>>();
        let mut descriptor=PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(sddl.as_ptr()),1,&mut descriptor,None).map_err(|_|Fault::Io)?;
        let attributes=SECURITY_ATTRIBUTES{nLength:std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor:descriptor.0,bInheritHandle:false.into()};
        let result=CreateFileW(PCWSTR(filename.as_ptr()),0x40000000,FILE_SHARE_MODE(0),Some(&attributes),
            CREATE_NEW,FILE_ATTRIBUTE_NORMAL,None);
        let _=LocalFree(Some(HLOCAL(descriptor.0)));
        Ok(File::from_raw_handle(result.map_err(|_|Fault::Io)?.0))
    }
}
#[cfg(unix)]
fn private_stage(path:&Path)->FResult<File>{
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new().create_new(true).write(true).mode(0o600).open(path).map_err(|_|Fault::Io)
}

fn save(home:&Path,read:&ReadState,new:&[u8])->FResult<()>{
    if new.len() as u64>MAX_CONFIG{return Err(Fault::Conflict);}
    if !read.home_exists{
        if safe_home(home,true)?{return Err(Fault::Conflict);}
        fs::create_dir(home).map_err(|_|Fault::Io)?;
    }
    if !safe_home(home,false)?{return Err(Fault::Conflict);}
    let path=home.join("config.toml");
    let temp=home.join(format!(".agent-chat-config-{}.tmp",uuid::Uuid::new_v4()));
    struct DeleteTemp(PathBuf);
    impl Drop for DeleteTemp{fn drop(&mut self){let _=fs::remove_file(&self.0);}}
    let mut staged=private_stage(&temp)?;
    let _delete=DeleteTemp(temp.clone());
    staged.write_all(new).and_then(|_|staged.sync_all()).map_err(|_|Fault::Io)?;
    drop(staged);
    if !safe_home(home,false)?{return Err(Fault::Conflict);}
    let mut current=open_existing(&path)?;
    // Optimistic comparison checks the full original bytes and file identity
    // immediately before replacement. Uncooperative competing pathname
    // renames are not a cross-application filesystem transaction.
    let actual=current.as_mut().map(read_prior).transpose()?;
    if actual!=read.prior{return Err(Fault::Conflict);}
    atomic_move(&temp,&path,current.is_some()).map_err(|_|Fault::Io)?;
    Ok(())
}

fn run_at(home:&Path,action:Action,endpoint_is_ours:bool)->Report{
    use {Detail as D,Status as S};
    let Ok(_lock)=SERIALIZE.lock()else{return Report::new(S::CheckFailed,D::ReadUnconfirmed);};
    let mut snapshot=match read(home){
        Ok(read)=>read,
        Err(Fault::Conflict)=>return Report::new(S::Conflict,D::ReadUnconfirmed),
        Err(Fault::Io)=>return Report::new(S::CheckFailed,D::ReadUnconfirmed),
    };
    let s=classify(&snapshot.doc);
    if action==Action::Connect&&!endpoint_is_ours{return Report::new(s,D::WrongEndpoint);}
    match (action,s){
        (Action::Verify,S::Configured)=>Report::new(s,if endpoint_is_ours{D::ToolsUnverified}else{D::WrongEndpoint}),
        (Action::Connect,S::NotConnected|S::UpgradeAvailable)|(Action::Disconnect,S::Configured|S::UpgradeAvailable)=>{
            if update(&mut snapshot.doc,s,action).is_err(){return Report::new(S::Conflict,D::WriteRejected);}
            let mut next=snapshot.doc.to_string();
            if let Some(prior)=snapshot.prior.as_ref() {
                let crlf=prior.bytes.windows(2).filter(|x|*x==b"\r\n").count();
                let lf=prior.bytes.iter().filter(|x|**x==b'\n').count();
                if crlf>0 && crlf!=lf {
                    // A mixed-ending file cannot be rewritten losslessly by
                    // the formatter. Leave it untouched instead.
                    return Report::new(S::Conflict,D::WriteRejected);
                }
                if crlf>0 {next=next.replace("\r\n","\n").replace('\n',"\r\n");}
            }
            match save(home,&snapshot,next.as_bytes()){
                Err(Fault::Conflict)=>Report::new(S::Conflict,D::WriteRejected),
                Err(Fault::Io)=>Report::new(S::CheckFailed,D::WriteRejected),
                Ok(())=>match read(home){
                    Ok(written) if written.prior.as_ref().is_some_and(|p|p.bytes==next.as_bytes())
                        && classify(&written.doc)==if action==Action::Connect{S::Configured}else{S::NotConnected}=>{
                        let (status,detail)=if action==Action::Connect{(S::Configured,D::Connected)}else{(S::NotConnected,D::Disconnected)};
                        Report::new(status,detail)
                    }
                    _=>Report::new(S::CheckFailed,D::WriteRejected),
                }
            }
        }
        _=>Report::new(s,D::None)
    }
}

pub(super) fn run(action:Action,endpoint_is_ours:bool)->Report{
    match config_home(){
        Ok(home)=>run_at(&home,action,endpoint_is_ours),
        Err(Fault::Conflict)=>Report::new(Status::Conflict,Detail::ReadUnconfirmed),
        Err(Fault::Io)=>Report::new(Status::CheckFailed,Detail::ReadUnconfirmed),
    }
}


#[cfg(test)]
mod tests{
    use super::*;
    struct Fixture(PathBuf);
    impl Fixture{
        fn new()->Self{
            let target=crate::project_context::canonical_existing(Path::new("target")).unwrap();
            Self(target.join(format!("codex-config-direct-{}",uuid::Uuid::new_v4())))
        }
        fn config(&self)->PathBuf{self.0.join("config.toml")}
    }
    impl Drop for Fixture{
        fn drop(&mut self){
            for file in ["config.toml","another.toml"]{let _=fs::remove_file(self.0.join(file));}
            let _=fs::remove_dir(&self.0);
        }
    }

    #[test]
    fn configure_upgrades_only_recognized_catalog_with_optional_experiment_names(){
        let catalogs=[previous_receipt_catalog(),previous_document_catalog(),previous_artifact_catalog(),previous_signature_catalog(),previous_history_catalog(),previous_diagnostic_catalog()];
        let catalogs=catalogs.into_iter().chain([previous_experiment_names(previous_artifact_catalog()),previous_experiment_names(previous_document_catalog())]);
        for names in catalogs {
            let input=format!("[mcp_servers.agent_chat]\nurl = '{ENDPOINT}'\nenabled = true\nenabled_tools = {}\nsupports_parallel_tool_calls = true\n",
                serde_json::to_string(&names).unwrap());
            let mut doc=input.parse::<DocumentMut>().unwrap();
            assert_eq!(classify(&doc),Status::UpgradeAvailable);
            update(&mut doc,Status::UpgradeAvailable,Action::Connect).unwrap();
            assert_eq!(classify(&doc),Status::Configured);
            let actual=doc["mcp_servers"]["agent_chat"]["enabled_tools"].as_array().unwrap().iter()
                .map(|v|v.as_str().unwrap()).collect::<std::collections::BTreeSet<_>>();
            let expected=TOOLS.iter().copied()
                .collect::<std::collections::BTreeSet<_>>();
            assert_eq!(actual,expected);
        }
    }

    #[test]
    fn direct_configure_migrates_exact_retired_diagnostic_catalog_only(){
        let folder=Fixture::new();
        assert_eq!(run_at(&folder.0,Action::Connect,true),Report::new(Status::Configured,Detail::Connected));
        let other="[mcp_servers.other] # untouched\nurl = 'https://example.test/mcp'\n";
        let names=previous_diagnostic_catalog();
        let base=format!("{other}\n[mcp_servers.agent_chat]\nurl = '{ENDPOINT}'\nenabled = true\nenabled_tools = {}\nsupports_parallel_tool_calls = true\n",
            serde_json::to_string(&names).unwrap());
        for custom in [
            base.replace("diagnostic_ping_default","diagnostic_ping_custom"),
            format!("{base}startup_timeout_sec = 10\n"),
        ]{
            fs::write(folder.config(),&custom).unwrap();
            assert_eq!(run_at(&folder.0,Action::Connect,true).status,Status::Conflict);
            assert_eq!(fs::read_to_string(folder.config()).unwrap(),custom);
        }
        fs::write(folder.config(),&base).unwrap();
        assert_eq!(run_at(&folder.0,Action::Inspect,false).status,Status::UpgradeAvailable);
        assert_eq!(run_at(&folder.0,Action::Connect,true),Report::new(Status::Configured,Detail::Connected));
        let changed=fs::read_to_string(folder.config()).unwrap();
        assert!(changed.starts_with(other));
        assert!(changed.contains("managed_read_history"));
        assert!(!changed.contains("managed_read_prior_history"));
        assert!(!changed.contains("diagnostic_ping_default"));
    }

    #[test]
    fn direct_configure_preserves_unrelated_comments_and_upgrades_exact_known_entry(){
        let folder=Fixture::new();
        assert_eq!(run_at(&folder.0,Action::Inspect,false).status,Status::NotConnected);
        assert!(!folder.0.exists(),"inspecting fresh profile must not create it");
        assert_eq!(run_at(&folder.0,Action::Connect,true),Report::new(Status::Configured,Detail::Connected));
        let isolated=folder.config();
        let other="# preserved profile comment\r\nmodel = 'fixture-model'\r\n\r\n[mcp_servers.other] # neighboring server\r\nurl = 'https://example.test/mcp'\r\n# neighboring line stays\r\nenabled = false\r\n";
        let old=format!("{other}\r\n[mcp_servers.agent_chat] # existing Agent Chat entry\r\nurl = '{ENDPOINT}'\r\nenabled = true\r\nenabled_tools = {} # owned allowlist note\r\n",serde_json::to_string(&previous_history_catalog()).unwrap());
        fs::write(&isolated,&old).unwrap();
        assert_eq!(run_at(&folder.0,Action::Inspect,false).status,Status::UpgradeAvailable);
        assert_eq!(run_at(&folder.0,Action::Connect,true),Report::new(Status::Configured,Detail::Connected));
        let upgraded=fs::read_to_string(&isolated).unwrap();
        assert!(upgraded.contains(other));
        assert!(upgraded.contains("# owned allowlist note"));
        assert!(upgraded.contains("# existing Agent Chat entry"));
        assert_eq!(run_at(&folder.0,Action::Verify,true),Report::new(Status::Configured,Detail::ToolsUnverified));
        assert_eq!(fs::read_to_string(&isolated).unwrap(),upgraded);
        assert_eq!(run_at(&folder.0,Action::Disconnect,true),Report::new(Status::NotConnected,Detail::Disconnected));
        let detached=fs::read_to_string(&isolated).unwrap();
        assert!(detached.contains(other));
        assert!(!detached.contains("[mcp_servers.agent_chat]"));
        let stale=format!("{other}\r\n[mcp_servers.agent_chat]\r\nurl = '{ENDPOINT}'\r\nenabled = true\r\nenabled_tools = {}\r\n",
            serde_json::to_string(&previous_history_catalog()).unwrap());
        fs::write(&isolated,&stale).unwrap();
        assert_eq!(run_at(&folder.0,Action::Verify,true).status,Status::UpgradeAvailable);
        assert_eq!(fs::read_to_string(&isolated).unwrap(),stale);
        assert_eq!(run_at(&folder.0,Action::Connect,false).detail,Detail::WrongEndpoint);
        assert_eq!(fs::read_to_string(&isolated).unwrap(),stale);
        assert_eq!(run_at(&folder.0,Action::Connect,true).status,Status::Configured);

    }

    #[test]
    fn configure_parallel_only_updates_known_agent_chat_and_verify_is_read_only(){
        let folder=Fixture::new();
        assert_eq!(run_at(&folder.0,Action::Connect,true).status,Status::Configured);
        let path=folder.config();
        let other="[mcp_servers.neighbor] # retain formatting\nurl = 'https://example.test/mcp'\nsupports_parallel_tool_calls = false # leave unchanged\n\n";
        let new=fs::read_to_string(&path).unwrap();
        assert!(new.contains("supports_parallel_tool_calls = true"));
        for setting in ["","supports_parallel_tool_calls = false # owned flag\n","supports_parallel_tool_calls = true # owned flag\n"]{
            let original=format!("{other}[mcp_servers.agent_chat]\nurl = '{ENDPOINT}'\nenabled = true\nenabled_tools = {} # keep array\n{setting}",
                serde_json::to_string(&TOOLS[..]).unwrap());
            fs::write(&path,&original).unwrap();
            let status=run_at(&folder.0,Action::Verify,true);
            assert_eq!(status.status,if setting.contains("= true"){Status::Configured}else{Status::UpgradeAvailable});
            assert_eq!(fs::read_to_string(&path).unwrap(),original);
            assert_eq!(run_at(&folder.0,Action::Connect,true).status,Status::Configured);
            let actual=fs::read_to_string(&path).unwrap();
            assert!(actual.starts_with(other)&&actual.contains("# keep array"));
            let parsed=actual.parse::<DocumentMut>().unwrap();
            assert_eq!(parsed["mcp_servers"][NAME][PARALLEL].as_bool(),Some(true));
            assert_eq!(parsed["mcp_servers"]["neighbor"][PARALLEL].as_bool(),Some(false));
            if setting.contains("= true"){assert_eq!(actual,original);}
            if setting.contains("= false"){assert_eq!(actual,original.replace("false # owned flag","true # owned flag"));}
            assert_eq!(run_at(&folder.0,Action::Connect,true).status,Status::Configured);
            assert_eq!(fs::read_to_string(&path).unwrap(),actual);
        }
        let custom=format!("{other}[mcp_servers.agent_chat]\nurl = '{ENDPOINT}'\nenabled = true\nenabled_tools = {}\nsupports_parallel_tool_calls = false\nbearer_token_env_var = 'FIXTURE_TOKEN'\n",
            serde_json::to_string(&TOOLS[..]).unwrap());
        for candidate in [custom.clone(),custom.replace(" = false\nbearer_token_env_var = 'FIXTURE_TOKEN'"," = 'false'")]{
            fs::write(&path,&candidate).unwrap();
            assert_eq!(run_at(&folder.0,Action::Connect,true).status,Status::Conflict);
            assert_eq!(fs::read_to_string(&path).unwrap(),candidate);
        }
    }

    #[test]
    fn direct_configure_refuses_custom_entries_links_and_stale_input(){
        let folder=Fixture::new();
        fs::create_dir(&folder.0).unwrap();
        let path=folder.config();
        let outside="[mcp_servers.agent_chat]\nurl = 'https://example.test/mcp'\n# leave alone\n";
        fs::write(&path,outside).unwrap();
        for action in [Action::Connect,Action::Disconnect,Action::Verify]{
            assert_eq!(run_at(&folder.0,action,true).status,Status::Conflict);
            assert_eq!(fs::read_to_string(&path).unwrap(),outside);
        }
        let profile="[profiles.a.mcp_servers.agent_chat]\nurl = 'https://example.test/mcp'\n";
        fs::write(&path,profile).unwrap();
        assert_eq!(run_at(&folder.0,Action::Connect,true).status,Status::Conflict);
        fs::write(&path,b"# first clean snapshot\n").unwrap();
        let state=read(&folder.0).unwrap();
        fs::write(&path,b"# independently updated\n").unwrap();
        assert!(matches!(save(&folder.0,&state,b"# would overwrite unrelated edit\n"),Err(Fault::Conflict)));
        assert_eq!(fs::read(&path).unwrap(),b"# independently updated\n");
        match fs::hard_link(&path,folder.0.join("another.toml")){
            Ok(())=>assert_eq!(run_at(&folder.0,Action::Connect,true).status,Status::Conflict),
            Err(e) if e.kind()==io::ErrorKind::PermissionDenied=>eprintln!("Synthetic hardlink creation denied by host, external link check not run"),
            Err(e)=>panic!("Cannot create synthetic hardlink: {e}"),
        }
        assert_eq!(fs::read(&path).unwrap(),b"# independently updated\n");
    }
}
