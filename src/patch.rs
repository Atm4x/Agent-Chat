//! Strict, bounded Codex-style patch subset; stage every change before any write.
use std::{collections::HashSet,fs::{self,OpenOptions},io::{Read,Write},path::{Path,PathBuf}};
use crate::store::Result;

pub const MAX_PATCH_BYTES:usize=24*1024;
const MAX_FILE_BYTES:usize=2*1024*1024;
const MAX_TOTAL_BYTES:usize=8*1024*1024;
const MAX_FILES:usize=32;
const MAX_HUNKS:usize=128;
#[derive(Debug)]
enum Edit<'a>{Add{path:&'a str,lines:Vec<&'a str>},Delete{path:&'a str},Update{path:&'a str,dest:Option<&'a str>,hunks:Vec<Hunk<'a>>}}
#[derive(Debug)]
struct Hunk<'a>{anchor:Option<&'a str>,old:Vec<&'a str>,new:Vec<&'a str>,eof:bool}
fn path_ok(p:&str)->Result<()> {
    crate::local_tool::relative(p).map(|_|())
}
fn parse(raw:&str)->Result<Vec<Edit<'_>>>{
    if raw.len()>MAX_PATCH_BYTES||raw.contains('\0'){return Err("Patch exceeds 24 KiB or contains NUL".into());}
    let mut lines=raw.lines().peekable();if lines.next()!=Some("*** Begin Patch"){return Err("Expected *** Begin Patch".into());}
    let mut edits=Vec::new();let mut paths=HashSet::new();
    let mut claim=|p:&str|->Result<()>{path_ok(p)?;if !paths.insert(p.to_lowercase()){return Err(format!("Duplicate or case-alias patch path: {p}"));}Ok(())};
    loop {
        let line=lines.next().ok_or("Missing *** End Patch")?;
        if line=="*** End Patch" {if lines.next().is_some()||edits.is_empty(){return Err("Empty patch or trailing content".into())}break;}
        if edits.len()>=MAX_FILES{return Err("Too many patched files".into());}
        if let Some(path)=line.strip_prefix("*** Add File: "){
            claim(path)?;let mut added=Vec::new();while let Some(line)=lines.peek().and_then(|l|l.strip_prefix('+')){lines.next();added.push(line);}
            edits.push(Edit::Add{path,lines:added});
        }else if let Some(path)=line.strip_prefix("*** Delete File: "){
            claim(path)?;edits.push(Edit::Delete{path});
        }else if let Some(path)=line.strip_prefix("*** Update File: "){
            claim(path)?;let dest=lines.peek().and_then(|l|l.strip_prefix("*** Move to: "));
            if let Some(dest)=dest{lines.next();claim(dest)?;}
            let mut hunks=Vec::new();
            while let Some(header)=lines.peek().copied().filter(|l|*l=="@@"||l.starts_with("@@ ")) {
                if hunks.len()>=MAX_HUNKS{return Err("Too many patch hunks".into());}lines.next();let anchor=header.strip_prefix("@@ ");let(mut old,mut new)=(Vec::new(),Vec::new());let mut changed=false;
                while let Some(l)=lines.peek().copied(){match l.as_bytes().first(){Some(b' ')=>{old.push(&l[1..]);new.push(&l[1..]);},Some(b'-')=>{old.push(&l[1..]);changed=true;},Some(b'+')=>{new.push(&l[1..]);changed=true;},_=>break}lines.next();}
                let eof=lines.peek()==Some(&"*** End of File");if eof{lines.next();}
                if !changed||old.is_empty()&&anchor.is_none()&&!eof{return Err(format!("Hunk has no change or insertion has no anchor: {path}"));}
                hunks.push(Hunk{anchor,old,new,eof});
            }
            if hunks.is_empty()&&dest.is_none(){return Err(format!("Update has no hunks: {path}"));}
            edits.push(Edit::Update{path,dest,hunks});
        }else{return Err(format!("Unexpected patch directive: {line}"));}
    }Ok(edits)
}
pub fn validate(raw:&str)->Result<()>{parse(raw).map(|_|())}
/// Managed work uses the bounded native patch parser. Both sides of moves
/// must meet the same path rules; signed intent is checked separately.
pub(crate) fn validate_managed_update(raw:&str)->Result<()> {
    let edits=parse(raw)?;
    if edits.len()>12 { return Err("Managed patches support at most 12 files".into()); }
    const ALLOWED:&[&str]=&["rs","md","txt","toml","json","yaml","yml","py","cs","c","h","cpp","hpp","js","ts","tsx","html","css","sql","go","java","kt","swift","vue","svelte","sh","ps1"];
    let validate_path=|path:&str|->Result<()>{
        crate::managed_path::relative_source(path)?;
        if path.split('/').any(|p|p.starts_with('.')) ||
            !Path::new(path).extension().and_then(|e|e.to_str())
                .is_some_and(|e|ALLOWED.contains(&e.to_ascii_lowercase().as_str())){
            return Err("Managed patch requires a supported regular source or document filename".into());
        }
        Ok(())
    };
    for edit in edits {
        match edit {
            Edit::Update{path,dest,..}=>{
                validate_path(path)?;
                if let Some(dest)=dest{validate_path(dest)?;}
            }
            Edit::Add{path,..}|Edit::Delete{path}=>validate_path(path)?,
        }
    }
    Ok(())
}

pub(crate) enum RemovedPath<'a>{Delete(&'a str),Move(&'a str,&'a str)}
pub(crate) fn managed_removed_paths(raw:&str)->Result<Vec<RemovedPath<'_>>>{
    Ok(parse(raw)?.into_iter().filter_map(|edit|match edit{
        Edit::Delete{path}=>Some(RemovedPath::Delete(path)),
        Edit::Update{path,dest:Some(dest),..}=>Some(RemovedPath::Move(path,dest)),
        _=>None,
    }).collect())
}

pub(crate) fn managed_plan_hash(steps:&[Step])->Result<String>{
    if steps.is_empty() || steps.len()>12 {
        return Err("Managed patch needs 1–12 bounded path effects".into());
    }
    let mut digest=ring::digest::Context::new(&ring::digest::SHA256);
    digest.update(b"agent-chat-managed-patch-v2\0");
    digest.update(&(steps.len() as u64).to_le_bytes());
    for Step{path,before,after} in steps {
        digest.update(&(path.len() as u64).to_le_bytes());
        digest.update(path.as_bytes());
        for image in [before,after] {
            digest.update(&[u8::from(image.is_some())]);
            if let Some(image)=image {
                if image.bytes.len()>512*1024 || std::str::from_utf8(&image.bytes).is_err() || image.bytes.contains(&0) {
                    return Err("Managed patch only handles bounded UTF-8 files of at most 512 KiB each".into());
                }
                digest.update(&image.mode.to_le_bytes());
                digest.update(&(image.bytes.len() as u64).to_le_bytes());
                digest.update(&image.bytes);
            }
        }
    }
    Ok(digest.finish().as_ref().iter().map(|b|format!("{b:02x}")).collect())
}


/// Refuse symlinks, non-regular leaves, directory creation, and non-canonical parents.
fn target(root:&Path,rel:&str)->Result<PathBuf>{
    path_ok(rel)?;let mut p=root.to_owned();let parts:Vec<_>=rel.split('/').collect();
    for (i,c) in parts.iter().enumerate(){p.push(c);match fs::symlink_metadata(&p){Ok(m)=>{if crate::managed_path::is_link(&m)||if i+1==parts.len(){!m.is_file()}else{!m.is_dir()}{return Err(format!("Not a regular patch path: {rel}"));}if crate::project_context::canonical_existing(&p)?!=p{return Err(format!("Noncanonical patch path: {rel}"));}},Err(e) if e.kind()==std::io::ErrorKind::NotFound&&i+1==parts.len()=>{},Err(e)=>return Err(format!("Patch path unavailable: {rel}: {e}"))}}
    Ok(p)
}
fn read(path:&Path)->Result<Vec<u8>>{
    let f=crate::managed_path::checked_open(path)?;let m=f.metadata().map_err(|e|e.to_string())?;
    if !m.is_file()||m.len()>MAX_FILE_BYTES as u64{return Err("Patch source is not a bounded regular file".into());}
    let mut b=Vec::new();f.take((MAX_FILE_BYTES+1) as u64).read_to_end(&mut b).map_err(|e|e.to_string())?;if b.len()>MAX_FILE_BYTES{return Err("Patch source exceeds 2 MiB".into());}Ok(b)
}
fn update(before:&[u8],hunks:&[Hunk<'_>])->Result<Vec<u8>>{
    let text=std::str::from_utf8(before).map_err(|_|"Patch source must be UTF-8")?;
    let crlf=text.contains("\r\n");let normalized=text.replace("\r\n","\n");
    if normalized.contains('\r')||crlf&&text.bytes().filter(|b|*b==b'\n').count()!=text.matches("\r\n").count(){return Err("Mixed or unsupported line endings".into());}
    let trailing=text.ends_with('\n');let mut lines:Vec<&str>=normalized.lines().collect();let mut cursor=0;
    for h in hunks{
        if let Some(anchor)=h.anchor{let hits:Vec<_>=(cursor..lines.len()).filter(|&i|lines[i]==anchor).take(2).collect();if hits.len()!=1{return Err(format!("Anchor missing or ambiguous: {anchor}"));}cursor=hits[0]+1;}
        let len=h.old.len();if len>lines.len(){return Err("Patch context not found".into());}
        let hits:Vec<_>=(cursor..=lines.len()-len).filter(|&i|(!h.eof||i+len==lines.len())&&lines[i..i+len]==h.old[..]).take(2).collect();
        if hits.len()!=1{return Err("Patch context missing or ambiguous".into());}let at=hits[0];lines.splice(at..at+len,h.new.iter().copied());cursor=at+h.new.len();
    }
    let eol=if crlf{"\r\n"}else{"\n"};let mut out=lines.join(eol);if !lines.is_empty()&&(trailing||before.is_empty()){out.push_str(eol);}if out.len()>MAX_FILE_BYTES{return Err("Patched file exceeds 2 MiB".into());}Ok(out.into_bytes())
}
struct Change{source:Option<(String,Vec<u8>)>,dest:Option<(String,Vec<u8>)>}
fn stage(root:&Path,raw:&str)->Result<Vec<Change>>{
    let mut changes=Vec::new();let mut total=0;
    for edit in parse(raw)?{
        let change=match edit {
            Edit::Add{path,lines}=>{let p=target(root,path)?;if p.exists(){return Err(format!("Add target exists: {path}"));}let text=if lines.is_empty(){String::new()}else{lines.join("\n")+"\n"};Change{source:None,dest:Some((path.into(),text.into_bytes()))}},
            Edit::Delete{path}=>Change{source:Some((path.into(),read(&target(root,path)?)?)),dest:None},
            Edit::Update{path,dest,hunks}=>{let before=read(&target(root,path)?)?;let after=update(&before,&hunks)?;if let Some(dest)=dest{if target(root,dest)?.exists(){return Err(format!("Move target exists: {dest}"));}}Change{source:Some((path.into(),before)),dest:Some((dest.unwrap_or(path).into(),after))}}
        };
        total+=change.source.as_ref().map_or(0,|x|x.1.len())+change.dest.as_ref().map_or(0,|x|x.1.len());if total>MAX_TOTAL_BYTES{return Err("Patch staging exceeds 8 MiB".into());}changes.push(change);
    }Ok(changes)
}
/// A checkpoint tracks independent path effects, including the two halves of a move.
#[derive(Clone,Debug,PartialEq,Eq)]
pub(crate) struct Image { pub bytes:Vec<u8>, pub mode:u32 }
#[derive(Clone,Debug,PartialEq,Eq)]
pub(crate) struct Step { pub path:String, pub before:Option<Image>, pub after:Option<Image> }
#[cfg(unix)] fn mode(m:&fs::Metadata)->u32 { use std::os::unix::fs::PermissionsExt; m.permissions().mode() & 0o7777 }
#[cfg(not(unix))] fn mode(m:&fs::Metadata)->u32 { u32::from(m.permissions().readonly()) }
#[cfg(unix)] fn new_mode()->u32 { 0o600 }
#[cfg(not(unix))] fn new_mode()->u32 { 0 }
#[cfg(unix)] fn set_mode(f:&fs::File,mode:u32)->std::io::Result<()> { use std::os::unix::fs::PermissionsExt; f.set_permissions(fs::Permissions::from_mode(mode)) }
#[cfg(not(unix))] fn set_mode(f:&fs::File,mode:u32)->std::io::Result<()> { let mut p=f.metadata()?.permissions();p.set_readonly(mode!=0);f.set_permissions(p) }
fn snapshot(root:&Path,rel:&str)->Result<Option<Image>> {
    let p=target(root,rel)?;
    match fs::symlink_metadata(&p) {
        Ok(m)=>{let mode=mode(&m); #[cfg(unix)] if mode&0o7000!=0{return Err("Special permission bits are not supported by managed checkpoints".into())} Ok(Some(Image{bytes:read(&p)?,mode}))},
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(None),Err(e)=>Err(e.to_string())
    }
}
pub(crate) fn patch_plan(root:&Path,raw:&str)->Result<Vec<Step>> {
    let mut steps=Vec::new();
    for c in stage(root,raw)? {
        let before=if let Some((path,expected))=&c.source {let im=snapshot(root,path)?.ok_or("Patch source disappeared")?;if im.bytes!=*expected{return Err(format!("Source changed during staging: {path}"))}Some(im)}else{None};
        let same=c.source.as_ref().zip(c.dest.as_ref()).is_some_and(|(a,b)|a.0==b.0);
        if let Some((path,bytes))=c.dest {let after=Some(Image{bytes,mode:before.as_ref().map_or_else(new_mode,|i|i.mode)});steps.push(Step{path,before:if same{before.clone()}else{None},after});}
        if !same && let Some((path,_))=c.source {steps.push(Step{path,before,after:None});}
    }
    steps.retain(|s|s.before!=s.after);verify_plan(root,&steps)?;Ok(steps)
}
pub(crate) fn delete_plan(root:&Path,path:&str)->Result<Vec<Step>> {let before=snapshot(root,path)?.ok_or("Delete target does not exist")?;Ok(vec![Step{path:path.into(),before:Some(before),after:None}])}
fn verify(root:&Path,s:&Step)->Result<()> {if snapshot(root,&s.path)?!=s.before{return Err(format!("CHECKPOINT_CONFLICT: {} differs from expected content or permissions",s.path))}Ok(())}
pub(crate) fn verify_plan(root:&Path,steps:&[Step])->Result<()> {for s in steps{verify(root,s)?;}Ok(())}
struct Temp {path:PathBuf,owned:bool}
impl Drop for Temp{fn drop(&mut self){if self.owned{let _=fs::remove_file(&self.path);}}}
/// Publish the staged file without replacing an independently created destination.
/// Windows supports a same-volume no-replace move even on filesystems without hardlinks.
#[cfg(windows)]
fn install_new_file(from:&Path,to:&Path)->std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{MoveFileExW,MOVEFILE_WRITE_THROUGH};
    let source=from.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let dest=to.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    unsafe{MoveFileExW(PCWSTR(source.as_ptr()),PCWSTR(dest.as_ptr()),MOVEFILE_WRITE_THROUGH)}.map_err(std::io::Error::other)
}
#[cfg(not(windows))]
fn install_new_file(from:&Path,to:&Path)->std::io::Result<()> {
    fs::hard_link(from,to)?;
    fs::remove_file(from)
}
/// Persist intent immediately before each effect; acknowledge only after the actual syscall and postimage check.
pub(crate) fn run_plan(root:&Path,steps:&[Step],check:impl FnMut()->Result<()>,mut before:impl FnMut(usize)->Result<()>,after:impl FnMut(usize)->Result<()>)->Result<String>{
    run_plan_fenced(root,steps,check,|i,effect|{before(i)?;effect()},after)
}
pub(crate) fn run_plan_fenced(
    root:&Path,steps:&[Step],mut check:impl FnMut()->Result<()>,
    mut effect:impl FnMut(usize,&mut dyn FnMut()->Result<()>)->Result<()>,
    mut after:impl FnMut(usize)->Result<()>,
)->Result<String>{
    verify_plan(root,steps)?;let mut applied=Vec::<String>::new();
    for (i,s) in steps.iter().enumerate(){
        let mut attempted=false;
        let result=(||->Result<()> {
            verify(root,s)?;check()?;let path=target(root,&s.path)?;
            effect(i,&mut ||{
                verify(root,s)?;
                if let Some(image)=&s.after {
                    let mut temp=Temp{path:path.parent().ok_or("Missing parent")?.join(format!(".agent-chat-patch-{}",uuid::Uuid::new_v4())),owned:false};
                    let mut options=OpenOptions::new();options.write(true).create_new(true);
                    #[cfg(unix)] {use std::os::unix::fs::OpenOptionsExt;options.mode(0o600);}
                    let mut f=options.open(&temp.path).map_err(|e|e.to_string())?;temp.owned=true;
                    f.write_all(&image.bytes).map_err(|e|e.to_string())?;set_mode(&f,image.mode).map_err(|e|e.to_string())?;f.sync_all().map_err(|e|e.to_string())?;drop(f);
                    verify(root,s)?;attempted=true;
                    if s.before.is_some(){fs::rename(&temp.path,&path).map_err(|e|e.to_string())?;temp.owned=false;}
                    else{install_new_file(&temp.path,&path).map_err(|e|e.to_string())?;temp.owned=false;}
                }else{
                    attempted=true;fs::remove_file(&path).map_err(|e|e.to_string())?;
                }
                Ok(())
            })?;
            if snapshot(root,&s.path)?!=s.after{return Err(format!("Postimage verification failed: {}",s.path));}
            after(i)?;applied.push(format!("{} {}",if s.after.is_none(){"Deleted"}else if s.before.is_none(){"Added"}else{"Updated"},s.path));Ok(())
        })();
        if let Err(e)=result {return if applied.is_empty()&&!attempted{Err(e)}else{Err(format!("Partial managed operation; effects may be unknown. Confirmed effects:\n{}\nStopped: {e}",applied.join("\n")))};}
    }Ok(if applied.is_empty(){"No file changes".into()}else{applied.join("\n")})
}
#[cfg(test)]
pub fn apply(root:&Path,raw:&str,mut admit:impl FnMut()->Result<()>)->Result<String>{let steps=patch_plan(root,raw)?;let admit=std::cell::RefCell::new(&mut admit);run_plan(root,&steps,||admit.borrow_mut()(),|_|admit.borrow_mut()(),|_|Ok(()))}

#[cfg(test)]mod tests{
    use super::*;
    fn root()->PathBuf{let p=std::env::temp_dir().join(format!("acpatch-{}",uuid::Uuid::new_v4()));fs::create_dir(&p).unwrap();crate::project_context::canonical_directory(&p).unwrap()}
    #[test]fn add_update_move_delete_and_strict_context(){let p=root();fs::write(p.join("x"),b"a\r\nb\r\n").unwrap();fs::write(p.join("z"),b"delete\n").unwrap();
        let patch="*** Begin Patch\n*** Update File: x\n*** Move to: y\n@@\n a\n-b\n+c\n*** End of File\n*** Add File: new\n+hello\n*** Delete File: z\n*** End Patch";
        apply(&p,patch,||Ok(())).unwrap();assert_eq!(fs::read(p.join("y")).unwrap(),b"a\r\nc\r\n");assert_eq!(fs::read(p.join("new")).unwrap(),b"hello\n");assert!(!p.join("x").exists()&&!p.join("z").exists());fs::remove_dir_all(p).unwrap();}
    #[test]fn staged_new_file_never_overwrites_a_competing_destination(){let p=root();let from=p.join("stage");let to=p.join("dest");fs::write(&from,b"staged").unwrap();fs::write(&to,b"competing").unwrap();assert!(install_new_file(&from,&to).is_err());assert_eq!(fs::read(&to).unwrap(),b"competing");assert_eq!(fs::read(&from).unwrap(),b"staged");fs::remove_file(&to).unwrap();install_new_file(&from,&to).unwrap();assert!(!from.exists());assert_eq!(fs::read(&to).unwrap(),b"staged");fs::remove_file(&to).unwrap();fs::remove_dir(p).unwrap();}
    #[test]fn validation_stages_every_file_before_effects(){let p=root();fs::write(p.join("x"),b"same\nsame\n").unwrap();let patch="*** Begin Patch\n*** Add File: new\n+hello\n*** Update File: x\n@@\n-same\n+other\n*** End Patch";let mut calls=0;assert!(apply(&p,patch,||{calls+=1;Ok(())}).is_err());assert_eq!(calls,0);assert!(!p.join("new").exists());assert!(validate("*** Begin Patch\n*** Add File: ../outside\n+x\n*** End Patch").is_err());fs::remove_dir_all(p).unwrap();}
    #[test]fn stage_commit_checks_steering(){let p=root();fs::write(p.join("x"),b"a\n").unwrap();let patch="*** Begin Patch\n*** Update File: x\n@@\n-a\n+b\n*** End Patch";let mut checks=0;assert!(apply(&p,patch,||{checks+=1;if checks==2{Err("STEERING_REQUIRED".into())}else{Ok(())}}).is_err());assert_eq!(fs::read(p.join("x")).unwrap(),b"a\n");assert_eq!(fs::read_dir(&p).unwrap().count(),1);fs::remove_dir_all(p).unwrap();}
}
