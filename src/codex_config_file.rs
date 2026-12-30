//! Own only the exact Agent Chat entry in the local Codex TOML profile.
//! This code never starts Codex, an app-server, or a model.
use super::{Action,ConfiguredTools,Detail,ENDPOINT,Inspection,Report,Status,TOOLS};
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
    // The local Agent Chat key at our endpoint is ours. Any difference is
    // repaired only by an explicit Configure click, not a legacy catalog migration.
    if table.get("url").and_then(Item::as_str)!=Some(ENDPOINT){return Status::Conflict;}
    if configured_tool_set(table)&&table.get(PARALLEL).and_then(Item::as_bool)==Some(true){
        Status::Configured
    }else{Status::UpgradeAvailable}
}

fn configured_names(doc:&DocumentMut)->Option<ConfiguredTools>{
    // Only the explicit list in our own local entry. Never expose URLs,
    // command arguments, provider settings, tokens or other servers' data.
    let table=doc.get("mcp_servers")?.as_table_like()?.get(NAME)?.as_table_like()?;
    if table.get("url")?.as_str()!=Some(ENDPOINT){return None;}
    let names=table.get("enabled_tools")?.as_array()?;
    let mut list=ConfiguredTools::default();
    for entry in names{
        if list.names.len()>=512 {list.invalid_or_omitted+=1;continue;}
        let Some(name)=entry.as_str().filter(|s|!s.is_empty()&&s.len()<=128&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'|b'.'))) else {
            list.invalid_or_omitted+=1;continue;
        };
        list.names.push(name.to_owned());
    }
    Some(list)
}
fn inspection(doc:&DocumentMut,report:Report)->Inspection{
    let tools=if matches!(report.status,Status::NotConnected|Status::Conflict|Status::CheckFailed|Status::Unknown){None}else{configured_names(doc)};
    Inspection{report,tools}
}
#[cfg(test)]
pub(super) fn inspect_fixture_toml(raw:&str)->Inspection{
    match raw.parse::<DocumentMut>(){
        Ok(doc)=>inspection(&doc,Report::new(classify(&doc),Detail::None)),
        Err(_)=>Report::new(Status::Conflict,Detail::ReadUnconfirmed).into(),
    }
}

fn owned_tools()->Value{
    let mut tools=Array::new();
    for tool in &TOOLS{tools.push(*tool);}
    Value::Array(tools)
}
fn canonical_entry()->Table{
    let mut entry=Table::new();
    entry.insert("url",value(ENDPOINT));
    entry.insert("enabled",value(true));
    entry.insert("enabled_tools",Item::Value(owned_tools()));
    entry.insert(PARALLEL,value(true));
    entry
}
fn update(doc:&mut DocumentMut,status:Status,action:Action)->FResult<()> {
    if action==Action::Connect&&doc.get("mcp_servers").is_none(){
        let mut table=Table::new();table.set_implicit(true);
        doc.insert("mcp_servers",Item::Table(table));
    }
    let servers=doc.get_mut("mcp_servers").and_then(Item::as_table_like_mut).ok_or(Fault::Conflict)?;
    match (action,status){
        (Action::Connect,Status::NotConnected)=>{servers.insert(NAME,Item::Table(canonical_entry()));}
        (Action::Connect,Status::UpgradeAvailable)=>{
            let item=servers.get_mut(NAME).ok_or(Fault::Conflict)?;
            let mut entry=canonical_entry();
            // Preserve header placement/decor, including comments preceding
            // our block; the owned block's settings are wholly replaced.
            if let Some(old)=item.as_table(){
                entry.set_position(old.position());*entry.decor_mut()=old.decor().clone();
                *item=Item::Table(entry);
            }else if let Some(old)=item.as_inline_table(){
                let mut inline=entry.into_inline_table();*inline.decor_mut()=old.decor().clone();
                *item=Item::Value(Value::InlineTable(inline));
            }else{return Err(Fault::Conflict);}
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

fn run_at_inspection(home:&Path,action:Action,endpoint_is_ours:bool)->Inspection{
    use {Detail as D,Status as S};
    let Ok(_lock)=SERIALIZE.lock()else{return Report::new(S::CheckFailed,D::ReadUnconfirmed).into();};
    let mut snapshot=match read(home){
        Ok(read)=>read,
        Err(Fault::Conflict)=>return Report::new(S::Conflict,D::ReadUnconfirmed).into(),
        Err(Fault::Io)=>return Report::new(S::CheckFailed,D::ReadUnconfirmed).into(),
    };
    let s=classify(&snapshot.doc);
    if action==Action::Connect&&!endpoint_is_ours{return inspection(&snapshot.doc,Report::new(s,D::WrongEndpoint));}
    match (action,s){
        (Action::Verify,S::Configured)=>inspection(&snapshot.doc,Report::new(s,if endpoint_is_ours{D::ToolsUnverified}else{D::WrongEndpoint})),
        (Action::Connect,S::NotConnected|S::UpgradeAvailable)|(Action::Disconnect,S::Configured|S::UpgradeAvailable)=>{
            if update(&mut snapshot.doc,s,action).is_err(){return Report::new(S::Conflict,D::WriteRejected).into();}
            let mut next=snapshot.doc.to_string();
            if let Some(prior)=snapshot.prior.as_ref() {
                let crlf=prior.bytes.windows(2).filter(|x|*x==b"\r\n").count();
                let lf=prior.bytes.iter().filter(|x|**x==b'\n').count();
                if crlf>0 && crlf!=lf {
                    // A mixed-ending file cannot be rewritten losslessly by
                    // the formatter. Leave it untouched instead.
                    return Report::new(S::Conflict,D::WriteRejected).into();
                }
                if crlf>0 {next=next.replace("\r\n","\n").replace('\n',"\r\n");}
            }
            match save(home,&snapshot,next.as_bytes()){
                Err(Fault::Conflict)=>Report::new(S::Conflict,D::WriteRejected).into(),
                Err(Fault::Io)=>Report::new(S::CheckFailed,D::WriteRejected).into(),
                Ok(())=>match read(home){
                    Ok(written) if written.prior.as_ref().is_some_and(|p|p.bytes==next.as_bytes())
                        && classify(&written.doc)==if action==Action::Connect{S::Configured}else{S::NotConnected}=>{
                        let (status,detail)=if action==Action::Connect{(S::Configured,D::Connected)}else{(S::NotConnected,D::Disconnected)};
                        inspection(&written.doc,Report::new(status,detail))
                    }
                    _=>Report::new(S::CheckFailed,D::WriteRejected).into(),
                }
            }
        }
        _=>inspection(&snapshot.doc,Report::new(s,D::None))
    }
}

#[cfg(test)]
fn run_at(home:&Path,action:Action,endpoint_is_ours:bool)->Report{run_at_inspection(home,action,endpoint_is_ours).report}

pub(super) fn run(action:Action,endpoint_is_ours:bool)->Inspection{
    match config_home(){
        Ok(home)=>run_at_inspection(&home,action,endpoint_is_ours),
        Err(Fault::Conflict)=>Report::new(Status::Conflict,Detail::ReadUnconfirmed).into(),
        Err(Fault::Io)=>Report::new(Status::CheckFailed,Detail::ReadUnconfirmed).into(),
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
    fn inspect_reports_only_actual_safe_configured_tool_names(){
        let folder=Fixture::new();fs::create_dir(&folder.0).unwrap();
        let data=format!("[mcp_servers.other]\nurl='https://example.test/secret'\nenabled_tools=['never_show']\n[mcp_servers.agent_chat]\nurl='{ENDPOINT}'\nenabled=true\nenabled_tools=['managed_status','retired_tool',42,'bad tool name']\n");
        fs::write(folder.config(),&data).unwrap();
        let inspected=run_at_inspection(&folder.0,Action::Inspect,true);
        assert_eq!(inspected.report.status,Status::UpgradeAvailable);
        let list=inspected.tools.unwrap();
        assert_eq!(list.names,vec!["managed_status","retired_tool"]);
        assert_eq!(list.invalid_or_omitted,2);
        assert_eq!(fs::read_to_string(folder.config()).unwrap(),data);
        assert!(super::super::configured_tool_description("managed_status").is_some());
        assert!(super::super::configured_tool_description("retired_tool").is_none());
        let configured=run_at_inspection(&folder.0,Action::Connect,true);
        assert_eq!(configured.report,Report::new(Status::Configured,Detail::Connected));
        assert_eq!(configured.tools.unwrap().names,TOOLS.iter().map(|s|s.to_string()).collect::<Vec<_>>());
        let removed=run_at_inspection(&folder.0,Action::Disconnect,true);
        assert_eq!(removed.report,Report::new(Status::NotConnected,Detail::Disconnected));
        assert!(removed.tools.is_none());
    }
    #[test]
    fn configure_replaces_actual_older_catalogs_and_arbitrary_local_mismatch(){
        let folder=Fixture::new();fs::create_dir(&folder.0).unwrap();
        let other="[mcp_servers.other] # untouched\nurl = 'https://example.test/mcp'\n";
        let tail="\n# neighboring comment\n[mcp_servers.next]\ncommand = 'fixture'\n";
        let added=["managed_start_work","managed_goal_create","managed_goal_edit","managed_goal_status","managed_goal_current_task","managed_goal_control"];
        let registration_47=TOOLS.iter().copied().filter(|n|!added.contains(n)).collect::<Vec<_>>();assert_eq!(registration_47.len(),47);
        assert!(added.iter().all(|name|TOOLS.contains(name)));
        // Exact previous owned registration (enabled, canonical parallel
        // option) is stale solely because its 47-name allowlist omits Goal.
        let canonical_old=format!("{other}\n[mcp_servers.agent_chat]\nurl = '{ENDPOINT}'\nenabled = true\nenabled_tools = {}\nsupports_parallel_tool_calls = true\n{tail}",serde_json::to_string(&registration_47).unwrap());
        fs::write(folder.config(),&canonical_old).unwrap();
        assert_eq!(run_at(&folder.0,Action::Inspect,false).status,Status::UpgradeAvailable);
        assert_eq!(fs::read_to_string(folder.config()).unwrap(),canonical_old);
        assert_eq!(run_at(&folder.0,Action::Connect,true),Report::new(Status::Configured,Detail::Connected));
        let upgraded=fs::read_to_string(folder.config()).unwrap();assert!(upgraded.starts_with(other)&&upgraded.ends_with(tail));
        assert_eq!(classify(&upgraded.parse::<DocumentMut>().unwrap()),Status::Configured);
        let mut names=registration_47.iter().copied().filter(|n|!matches!(*n,"managed_admin_action"|"managed_lsp"|"managed_set_chat_title"|"managed_dap"|"managed_list_operations")).collect::<Vec<_>>();
        names.extend(["managed_host_bind_sender","managed_host_send_signed","managed_dot_access_challenge","managed_dot_access_submit","managed_dot_access_status","managed_dot_access_action","managed_dot_chat_action","managed_dot_slot_action"]);
        assert_eq!(names.len(),50);
        let prior=registration_47.iter().copied().filter(|n|!matches!(*n,"managed_set_chat_title"|"managed_dap"|"managed_list_operations")).collect::<Vec<_>>();assert_eq!(prior.len(),44);
        let immediately_previous=registration_47.iter().copied().filter(|n|*n!="managed_list_operations").collect::<Vec<_>>();assert_eq!(immediately_previous.len(),46);
        for names in [names,prior,immediately_previous,registration_47,vec!["arbitrary_old_tool","managed_status"]]{
            let base=format!("{other}\n[mcp_servers.agent_chat]\nurl = '{ENDPOINT}'\nenabled = false\nenabled_tools = {}\nstartup_timeout_sec = 10\n{tail}",serde_json::to_string(&names).unwrap());
            fs::write(folder.config(),&base).unwrap();
            assert_eq!(run_at(&folder.0,Action::Inspect,false).status,Status::UpgradeAvailable);
            assert_eq!(fs::read_to_string(folder.config()).unwrap(),base);
            assert_eq!(run_at(&folder.0,Action::Connect,true),Report::new(Status::Configured,Detail::Connected));
            let changed=fs::read_to_string(folder.config()).unwrap();assert!(changed.starts_with(other)&&changed.ends_with(tail));
            let doc=changed.parse::<DocumentMut>().unwrap();assert_eq!(classify(&doc),Status::Configured);
            let actual=doc["mcp_servers"][NAME]["enabled_tools"].as_array().unwrap().iter().map(|v|v.as_str().unwrap()).collect::<Vec<_>>();
            assert_eq!(actual,TOOLS);assert!(!changed.contains("startup_timeout_sec"));
        }
    }

    #[test]
    fn direct_configure_preserves_unrelated_comments_and_replaces_mismatch(){
        let folder=Fixture::new();
        assert_eq!(run_at(&folder.0,Action::Inspect,false).status,Status::NotConnected);
        assert!(!folder.0.exists(),"inspecting fresh profile must not create it");
        assert_eq!(run_at(&folder.0,Action::Connect,true),Report::new(Status::Configured,Detail::Connected));
        let isolated=folder.config();
        let other="# preserved profile comment\r\nmodel = 'fixture-model'\r\n\r\n[mcp_servers.other] # neighboring server\r\nurl = 'https://example.test/mcp'\r\n# neighboring line stays\r\nenabled = false\r\n";
        let old=format!("{other}\r\n[mcp_servers.agent_chat] # existing Agent Chat entry\r\nurl = '{ENDPOINT}'\r\nenabled = true\r\nenabled_tools = {} # owned allowlist note\r\n",serde_json::to_string(&["old_local_tool"]).unwrap());
        fs::write(&isolated,&old).unwrap();
        assert_eq!(run_at(&folder.0,Action::Inspect,false).status,Status::UpgradeAvailable);
        assert_eq!(run_at(&folder.0,Action::Connect,true),Report::new(Status::Configured,Detail::Connected));
        let upgraded=fs::read_to_string(&isolated).unwrap();
        assert!(upgraded.contains(other));
        assert!(!upgraded.contains("# owned allowlist note"));
        assert!(upgraded.contains("# existing Agent Chat entry"));
        assert_eq!(run_at(&folder.0,Action::Verify,true),Report::new(Status::Configured,Detail::ToolsUnverified));
        assert_eq!(fs::read_to_string(&isolated).unwrap(),upgraded);
        assert_eq!(run_at(&folder.0,Action::Disconnect,true),Report::new(Status::NotConnected,Detail::Disconnected));
        let detached=fs::read_to_string(&isolated).unwrap();
        assert!(detached.contains(other));
        assert!(!detached.contains("[mcp_servers.agent_chat]"));
        let stale=format!("{other}\r\n[mcp_servers.agent_chat]\r\nurl = '{ENDPOINT}'\r\nenabled = true\r\nenabled_tools = {}\r\n",
            serde_json::to_string(&["old_local_tool"]).unwrap());
        fs::write(&isolated,&stale).unwrap();
        assert_eq!(run_at(&folder.0,Action::Verify,true).status,Status::UpgradeAvailable);
        assert_eq!(fs::read_to_string(&isolated).unwrap(),stale);
        assert_eq!(run_at(&folder.0,Action::Connect,false).detail,Detail::WrongEndpoint);
        assert_eq!(fs::read_to_string(&isolated).unwrap(),stale);
        assert_eq!(run_at(&folder.0,Action::Connect,true).status,Status::Configured);

    }

    #[test]
    fn configure_parallel_and_local_mismatch_verify_is_read_only(){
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
            assert!(actual.starts_with(other));
            let parsed=actual.parse::<DocumentMut>().unwrap();
            assert_eq!(parsed["mcp_servers"][NAME][PARALLEL].as_bool(),Some(true));
            assert_eq!(parsed["mcp_servers"]["neighbor"][PARALLEL].as_bool(),Some(false));
            if setting.contains("= true"){assert_eq!(actual,original);}
            assert_eq!(run_at(&folder.0,Action::Connect,true).status,Status::Configured);
            assert_eq!(fs::read_to_string(&path).unwrap(),actual);
        }
        let custom=format!("{other}[mcp_servers.agent_chat]\nurl = '{ENDPOINT}'\nenabled = true\nenabled_tools = {}\nsupports_parallel_tool_calls = false\nbearer_token_env_var = 'FIXTURE_TOKEN'\n",
            serde_json::to_string(&TOOLS[..]).unwrap());
        for candidate in [custom.clone(),custom.replace(" = false\nbearer_token_env_var = 'FIXTURE_TOKEN'"," = 'false'")]{
            fs::write(&path,&candidate).unwrap();
            assert_eq!(run_at(&folder.0,Action::Inspect,true).status,Status::UpgradeAvailable);
            assert_eq!(run_at(&folder.0,Action::Connect,true).status,Status::Configured);
            assert!(!fs::read_to_string(&path).unwrap().contains("bearer_token_env_var"));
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
