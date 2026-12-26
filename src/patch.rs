//! Strict, bounded Codex-style patch subset; stage every change before any write.
use std::{collections::HashSet,fs::{self,OpenOptions},io::{Read,Write},sync::Arc,path::{Path,PathBuf}};
use crate::store::Result;

pub const MAX_PATCH_BYTES:usize=4*1024*1024; // actual MCP envelope ceiling; no smaller patch-specific cap
#[derive(Debug)]
enum Edit<'a>{Add{path:&'a str,lines:Vec<&'a str>},Delete{path:&'a str},Update{path:&'a str,dest:Option<&'a str>,hunks:Vec<Hunk<'a>>}}
#[derive(Debug)]
struct Hunk<'a>{anchor:Option<&'a str>,old:Vec<&'a str>,new:Vec<&'a str>,eof:bool}
fn path_ok(p:&str)->Result<()> {
    crate::local_tool::relative(p).map(|_|())
}
fn parse(raw:&str)->Result<Vec<Edit<'_>>>{
    if raw.len()>MAX_PATCH_BYTES||raw.contains('\0'){return Err("Patch exceeds the 4 MiB request budget or contains NUL".into());}
    let mut lines=raw.lines().peekable();if lines.next()!=Some("*** Begin Patch"){return Err("Expected *** Begin Patch".into());}
    let mut edits=Vec::new();let mut paths=HashSet::new();
    let mut claim=|p:&str|->Result<()>{path_ok(p)?;if !paths.insert(p.to_lowercase()){return Err(format!("Duplicate or case-alias patch path: {p}"));}Ok(())};
    loop {
        let line=lines.next().ok_or("Missing *** End Patch")?;
        if line=="*** End Patch" {if lines.next().is_some()||edits.is_empty(){return Err("Empty patch or trailing content".into())}break;}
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
                lines.next();let anchor=header.strip_prefix("@@ ");let(mut old,mut new)=(Vec::new(),Vec::new());let mut changed=false;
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
    let validate_path=|path:&str|->Result<()>{
        crate::managed_path::relative_source(path)?;
        if path.split('/').any(|p|p.starts_with('.')){
            return Err("Managed patch refuses dot-prefixed path components".into());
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
    if steps.is_empty() {
        return Err("Managed patch needs nonempty path effects".into());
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
                digest.update(&image.mode.to_le_bytes());
                digest.update(&image.len.to_le_bytes());
                let mut utf8=crate::file_io::Utf8::default();
                image.stream(|bytes|{utf8.push(bytes).map_err(|e|format!("Cannot apply text patch to {path}: {e}"))?;digest.update(bytes);Ok(())})?;utf8.finish().map_err(|e|format!("Cannot apply text patch to {path}: {e}"))?;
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
/// Independent immutable images. Staged data lives in a temporary file,
/// durable checkpoint data in a content-addressed object; legacy BLOBs remain readable.
#[derive(Clone,Debug)]
enum Data { Inline(Arc<[u8]>), Staged(Arc<Temp>), Object(PathBuf) }
#[derive(Clone,Debug)]
pub(crate) struct Image { data:Data, pub mode:u32, pub len:u64, pub sha256:String }
impl PartialEq for Image {fn eq(&self,other:&Self)->bool{self.mode==other.mode&&self.len==other.len&&self.sha256==other.sha256}}
impl Eq for Image{}
#[derive(Clone,Debug,PartialEq,Eq)]
pub(crate) struct Step { pub path:String, pub before:Option<Image>, pub after:Option<Image> }
#[cfg(unix)] fn mode(m:&fs::Metadata)->u32 {use std::os::unix::fs::PermissionsExt;m.permissions().mode()&0o7777}
#[cfg(not(unix))] fn mode(m:&fs::Metadata)->u32 {u32::from(m.permissions().readonly())}
#[cfg(unix)] fn new_mode()->u32 {0o600}
#[cfg(not(unix))] fn new_mode()->u32 {0}
#[cfg(unix)] fn set_mode(f:&fs::File,mode:u32)->std::io::Result<()> {use std::os::unix::fs::PermissionsExt;f.set_permissions(fs::Permissions::from_mode(mode))}
#[cfg(not(unix))] fn set_mode(f:&fs::File,mode:u32)->std::io::Result<()> {let mut p=f.metadata()?.permissions();p.set_readonly(mode!=0);f.set_permissions(p)}
fn check_mode(m:&fs::Metadata)->Result<u32>{
    let mode=mode(m);
    #[cfg(unix)] if mode&0o7000!=0{return Err("Special permission bits are not supported by managed checkpoints".into());}
    Ok(mode)
}
fn hex(bytes:&[u8])->String{bytes.iter().map(|b|format!("{b:02x}")).collect()}
fn hash_file(mut f:fs::File)->Result<(u64,String)> {
    let meta=f.metadata().map_err(|e|e.to_string())?;let expected=meta.len();let stamp=crate::file_io::stamp(&meta)?;
    let mut h=ring::digest::Context::new(&ring::digest::SHA256);let mut len=0u64;let mut buf=vec![0;crate::file_io::BUFFER];
    loop{let n=f.read(&mut buf).map_err(|e|e.to_string())?;if n==0{break;}len+=n as u64;if len>expected{return Err("File changed during streaming hash".into());}h.update(&buf[..n]);}
    if len!=expected||crate::file_io::stamp(&f.metadata().map_err(|e|e.to_string())?)?!=stamp{return Err("File changed during streaming hash".into());}
    Ok((len,hex(h.finish().as_ref())))
}
#[derive(Debug)]
struct Temp{path:PathBuf,owned:bool}
impl Drop for Temp{fn drop(&mut self){if self.owned{let _=fs::remove_file(&self.path);}}}
impl Temp {
    fn open(root:&Path,expected:u64)->Result<(Self,fs::File)>{
        crate::file_io::require_space(root,expected)?;
        let path=root.join(format!(".agent-chat-patch-{}",uuid::Uuid::new_v4()));
        let mut options=OpenOptions::new();options.write(true).create_new(true);
        #[cfg(unix)] {use std::os::unix::fs::OpenOptionsExt;options.mode(0o600);}
        let f=options.open(&path).map_err(|e|e.to_string())?;
        Ok((Self{path,owned:true},f))
    }
    fn staging(expected:u64)->Result<(Self,fs::File)>{
        let root=crate::project_context::canonical_directory(&std::env::temp_dir())?;
        Self::open(&root,expected)
    }
}
impl Image {
    pub(crate) fn from_bytes(bytes:Vec<u8>,mode:u32)->Self{
        Self{len:bytes.len() as u64,sha256:hex(ring::digest::digest(&ring::digest::SHA256,&bytes).as_ref()),data:Data::Inline(bytes.into()),mode}
    }
    pub(crate) fn from_object(path:PathBuf,len:u64,sha256:String,mode:u32)->Self{Self{data:Data::Object(path),len,sha256,mode}}
    fn from_stage(t:Temp,mode:u32)->Result<Self>{
        let(len,sha256)=hash_file(crate::managed_path::checked_open(&t.path)?)?;
        Ok(Self{data:Data::Staged(Arc::new(t)),len,sha256,mode})
    }
    fn reader(&self)->Result<Box<dyn Read>>{
        Ok(match &self.data{
            Data::Inline(b)=>Box::new(std::io::Cursor::new(b.clone())),
            Data::Staged(t)=>Box::new(crate::managed_path::checked_open(&t.path)?),
            Data::Object(p)=>Box::new(crate::managed_path::checked_open(p)?),
        })
    }
    fn file(&self)->Result<fs::File>{
        match &self.data{Data::Staged(t)=>crate::managed_path::checked_open(&t.path),Data::Object(p)=>crate::managed_path::checked_open(p),Data::Inline(_)=>Err("Patch source requires a staged file".into())}
    }
    pub(crate) fn stream(&self,mut visit:impl FnMut(&[u8])->Result<()>)->Result<()> {
        let mut f=self.reader()?;let mut h=ring::digest::Context::new(&ring::digest::SHA256);let mut len=0u64;
        let mut buf=vec![0;crate::file_io::BUFFER];loop{let n=f.read(&mut buf).map_err(|e|e.to_string())?;if n==0{break;}len+=n as u64;if len>self.len{return Err("Checkpoint image changed size".into());}h.update(&buf[..n]);visit(&buf[..n])?;}
        if len!=self.len||hex(h.finish().as_ref())!=self.sha256{return Err("Checkpoint image changed or failed integrity verification".into());}Ok(())
    }
    pub(crate) fn write_to(&self,mut out:impl Write)->Result<()>{self.stream(|bytes|out.write_all(bytes).map_err(|e|e.to_string()))}
    pub(crate) fn bounded_bytes(&self,max:u64)->Result<Option<Vec<u8>>>{
        if self.len>max{return Ok(None);}let mut b=Vec::with_capacity(self.len as usize);self.write_to(&mut b)?;Ok(Some(b))
    }
}
fn snapshot(root:&Path,rel:&str)->Result<Option<Image>>{
    let p=target(root,rel)?;
    match fs::symlink_metadata(&p){
        Ok(_)=>{
            let mut f=crate::managed_path::checked_open(&p)?;let m=f.metadata().map_err(|e|e.to_string())?;
            let stamp=crate::file_io::stamp(&m)?;let mode=check_mode(&m)?;
            let(t,mut out)=Temp::staging(m.len())?;
            let n=std::io::copy(&mut Read::by_ref(&mut f).take(m.len().saturating_add(1)),&mut out).map_err(|e|e.to_string())?;
            if n!=m.len()||crate::file_io::stamp(&f.metadata().map_err(|e|e.to_string())?)?!=stamp{return Err("Patch source changed during staging".into());}
            out.sync_all().map_err(|e|e.to_string())?;drop(out);Image::from_stage(t,mode).map(Some)
        }
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(None),Err(e)=>Err(e.to_string())
    }
}
struct TextInfo{lines:u64,crlf:bool,trailing:bool}
fn inspect_text(image:&Image)->Result<TextInfo>{
    let mut reader=crate::file_io::Lines::new(image.file()?);let mut lines=0;let mut eol=None;let mut trailing=false;
    while let Some(line)=reader.next(0,0,&mut||Ok(()))?{
        if line.bare_cr{return Err("Mixed or unsupported line endings".into());}
        if line.eol!=0{if eol.is_some_and(|e|e!=line.eol){return Err("Mixed or unsupported line endings".into());}eol=Some(line.eol);}
        trailing=line.eol!=0;lines+=1;
    }
    Ok(TextInfo{lines,crlf:eol==Some(2),trailing})
}
fn anchor_line(image:&Image,anchor:&str,cursor:u64)->Result<u64>{
    let mut r=crate::file_io::Lines::new(image.file()?);let mut line=0;let mut found=None;
    while let Some(v)=r.next(0,anchor.len()+2,&mut||Ok(()))?{
        if line>=cursor&&v.content()==Some(anchor){if found.is_some(){return Err(format!("Anchor missing or ambiguous: {anchor}"));}found=Some(line+1);}line+=1;
    }
    found.ok_or_else(||format!("Anchor missing or ambiguous: {anchor}"))
}
struct Match { line:u64,start:u64,end:u64 }
fn match_hunk(image:&Image,h:&Hunk<'_>,cursor:u64,total:u64)->Result<Match>{
    use std::collections::VecDeque;
    if h.old.is_empty(){
        if !h.eof&&cursor!=total{return Err("Patch context missing or ambiguous".into());}
        return Ok(Match{line:total,start:image.len,end:image.len});
    }
    let mut prefix=vec![0usize;h.old.len()];let mut k=0;
    for i in 1..h.old.len(){while k>0&&h.old[i]!=h.old[k]{k=prefix[k-1];}if h.old[i]==h.old[k]{k+=1;}prefix[i]=k;}
    let cap=h.old.iter().map(|s|s.len()).max().unwrap_or(0)+2;
    let mut r=crate::file_io::Lines::new(image.file()?);let mut at=0u64;let mut offsets=VecDeque::new();let mut k=0;let mut found=None;
    while let Some(v)=r.next(0,cap,&mut||Ok(()))?{
        if at>=cursor{
            offsets.push_back(v.start);if offsets.len()>h.old.len(){offsets.pop_front();}
            let content=v.content();
            while k>0&&content!=Some(h.old[k]){k=prefix[k-1];}
            if content==Some(h.old[k]){k+=1;}
            if k==h.old.len(){
                if !h.eof||at+1==total{
                    if found.is_some(){return Err("Patch context missing or ambiguous".into());}
                    found=Some(Match{line:at+1-h.old.len() as u64,start:*offsets.front().unwrap(),end:v.start+v.len});
                }
                k=prefix[k-1];
            }
        }
        at+=1;
    }
    found.ok_or("Patch context missing or ambiguous".into())
}
fn update(mut before:Image,hunks:&[Hunk<'_>])->Result<Image>{
    let initial=inspect_text(&before)?;let crlf=initial.crlf;let trailing=initial.trailing||initial.lines==0;
    let eol=if crlf{b"\r\n" as &[u8]}else{b"\n" as &[u8]};let mut cursor=0u64;let mut lines=initial.lines;
    for h in hunks{
        if let Some(anchor)=h.anchor{cursor=anchor_line(&before,anchor,cursor)?;}
        let hit=match_hunk(&before,h,cursor,lines)?;
        let suffix=hit.line+(h.old.len() as u64)<lines;
        let mut prefix=hit.start;
        if !suffix&&h.new.is_empty()&&!trailing&&hit.line>0&&hit.start<before.len{prefix=prefix.checked_sub(eol.len()as u64).ok_or("Invalid patch line boundary")?;}
        let expected=before.len.saturating_add(h.new.iter().map(|line|line.len() as u64+eol.len() as u64).sum::<u64>()).saturating_add(2);
        let(t,mut out)=Temp::staging(expected)?;let mut f=before.file()?;
        crate::file_io::copy_range(&mut f,&mut out,0,prefix)?;
        if !h.new.is_empty(){
            if hit.line==lines&&lines>0&&!inspect_text(&before)?.trailing{out.write_all(eol).map_err(|e|e.to_string())?;}
            for(i,new)in h.new.iter().enumerate(){if i>0{out.write_all(eol).map_err(|e|e.to_string())?;}out.write_all(new.as_bytes()).map_err(|e|e.to_string())?;}
            if suffix||trailing{out.write_all(eol).map_err(|e|e.to_string())?;}
        }
        crate::file_io::copy_range(&mut f,&mut out,hit.end,before.len-hit.end)?;
        out.sync_all().map_err(|e|e.to_string())?;drop(out);
        lines=lines-h.old.len() as u64+h.new.len() as u64;cursor=hit.line+h.new.len() as u64;
        before=Image::from_stage(t,before.mode)?;
    }
    Ok(before)
}
pub(crate) fn patch_plan(root:&Path,raw:&str)->Result<Vec<Step>>{
    let mut steps=Vec::new();
    for edit in parse(raw)?{
        match edit{
            Edit::Add{path,lines}=>{if target(root,path)?.exists(){return Err(format!("Add target exists: {path}"));}let text=if lines.is_empty(){String::new()}else{lines.join("\n")+"\n"};steps.push(Step{path:path.into(),before:None,after:Some(Image::from_bytes(text.into_bytes(),new_mode()))});},
            Edit::Delete{path}=>steps.push(Step{path:path.into(),before:Some(snapshot(root,path)?.ok_or("Delete target does not exist")?),after:None}),
            Edit::Update{path,dest,hunks}=>{
                let before=snapshot(root,path)?.ok_or("Patch source does not exist")?;let after=update(before.clone(),&hunks).map_err(|e|format!("Cannot apply text patch to {path}: {e}"))?;
                if let Some(dest)=dest{if target(root,dest)?.exists(){return Err(format!("Move target exists: {dest}"));}steps.push(Step{path:dest.into(),before:None,after:Some(after)});steps.push(Step{path:path.into(),before:Some(before),after:None});}
                else{steps.push(Step{path:path.into(),before:Some(before),after:Some(after)});}
            }
        }
    }
    steps.retain(|s|s.before!=s.after);verify_plan(root,&steps)?;Ok(steps)
}
pub(crate) fn delete_plan(root:&Path,path:&str)->Result<Vec<Step>>{Ok(vec![Step{path:path.into(),before:Some(snapshot(root,path)?.ok_or("Delete target does not exist")?),after:None}])}
fn verify_image(root:&Path,rel:&str,expected:&Option<Image>)->Result<()>{
    let p=target(root,rel)?;
    match fs::symlink_metadata(&p){
        Ok(_)=>{let f=crate::managed_path::checked_open(&p)?;let m=f.metadata().map_err(|e|e.to_string())?;
            if let Some(i)=expected{if check_mode(&m)?==i.mode&&m.len()==i.len&&hash_file(f)?==(i.len,i.sha256.clone()){return Ok(());}}}
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{if expected.is_none(){return Ok(());}},
        Err(e)=>return Err(e.to_string())
    }Err(format!("CHECKPOINT_CONFLICT: {rel} differs from expected content or permissions"))
}
fn verify(root:&Path,s:&Step)->Result<()>{verify_image(root,&s.path,&s.before)}
pub(crate) fn verify_plan(root:&Path,steps:&[Step])->Result<()> {for s in steps{verify(root,s)?;}Ok(())}
/// Publish the staged file without replacing an independently created destination.
/// Windows supports a same-volume no-replace move even on filesystems without hardlinks.
#[cfg(windows)]
pub(crate) fn install_new_file(from:&Path,to:&Path)->std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{MoveFileExW,MOVEFILE_WRITE_THROUGH};
    let source=from.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let dest=to.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    unsafe{MoveFileExW(PCWSTR(source.as_ptr()),PCWSTR(dest.as_ptr()),MOVEFILE_WRITE_THROUGH)}.map_err(std::io::Error::other)
}
#[cfg(not(windows))]
pub(crate) fn install_new_file(from:&Path,to:&Path)->std::io::Result<()> {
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
                    crate::file_io::require_space(path.parent().ok_or("Missing parent")?,image.len)?;image.write_to(&mut f)?;set_mode(&f,image.mode).map_err(|e|e.to_string())?;f.sync_all().map_err(|e|e.to_string())?;drop(f);
                    verify(root,s)?;attempted=true;
                    if s.before.is_some(){fs::rename(&temp.path,&path).map_err(|e|e.to_string())?;temp.owned=false;}
                    else{install_new_file(&temp.path,&path).map_err(|e|e.to_string())?;temp.owned=false;}
                }else{
                    attempted=true;fs::remove_file(&path).map_err(|e|e.to_string())?;
                }
                Ok(())
            })?;
            verify_image(root,&s.path,&s.after).map_err(|e|format!("Postimage verification failed: {e}"))?;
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
