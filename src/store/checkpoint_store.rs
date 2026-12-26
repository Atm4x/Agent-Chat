//! Durable managed file effects; never infer a successful write from a planned image.
use super::*;
use crate::{local_tool::{Call,Operation},patch::{self,Image,Step}};
use serde_json::{json,Value};

fn digest(bytes:&[u8])->String{ring::digest::digest(&ring::digest::SHA256,bytes).as_ref().iter().map(|b|format!("{b:02x}")).collect()}
fn image_summary(im:&Option<Image>)->Value{im.as_ref().map_or(Value::Null,|i|json!({"bytes":i.len,"sha256":i.sha256,"mode":i.mode}))}
fn checkpoint_object_path(db:&Connection,digest:&str)->Result<std::path::PathBuf>{
    if digest.len()!=64||!digest.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'a'..=b'f')){return Err("Invalid checkpoint object digest".into());}
    Ok(super::artifact_store::object_root(db)?.join(format!("{digest}.checkpoint")))
}
struct ObjectPart(std::path::PathBuf);
impl Drop for ObjectPart{fn drop(&mut self){let _=std::fs::remove_file(&self.0);}}
fn persist_object(db:&Connection,image:&Image)->Result<()>{
    let path=checkpoint_object_path(db,&image.sha256)?;
    let parent=path.parent().ok_or("Checkpoint object directory unavailable")?;
    if path.exists(){return Image::from_object(path,image.len,image.sha256.clone(),image.mode).stream(|_|Ok(()));}
    crate::file_io::require_space(parent,image.len)?;
    let part=ObjectPart(parent.join(format!("{}.checkpoint.part",Uuid::new_v4())));
    let mut opts=std::fs::OpenOptions::new();opts.write(true).create_new(true);
    #[cfg(unix)] {use std::os::unix::fs::OpenOptionsExt;opts.mode(0o600);}
    let mut out=opts.open(&part.0).map_err(|e|e.to_string())?;image.write_to(&mut out)?;out.sync_all().map_err(|e|e.to_string())?;drop(out);
    if let Err(e)=patch::install_new_file(&part.0,&path){
        if path.exists(){Image::from_object(path.clone(),image.len,image.sha256.clone(),image.mode).stream(|_|Ok(()))?;}else{return Err(e.to_string());}
    }
    #[cfg(unix)] std::fs::File::open(parent).and_then(|f|f.sync_all()).map_err(|e|e.to_string())?;
    Ok(())
}
fn decode_image(db:&Connection,bytes:Option<Vec<u8>>,mode:Option<u32>,digest:Option<String>,size:Option<i64>)->Result<Option<Image>>{
    match (bytes,mode,digest,size){
        (Some(bytes),Some(mode),None,None)=>Ok(Some(Image::from_bytes(bytes,mode))),
        (None,Some(mode),Some(digest),Some(size))=>Ok(Some(Image::from_object(checkpoint_object_path(db,&digest)?,u64::try_from(size).map_err(|_|"Invalid checkpoint size")?,digest,mode))),
        (None,None,None,None)=>Ok(None),
        _=>Err("Invalid checkpoint image metadata".into()),
    }
}
impl Store {
    pub(super) fn init_checkpoints(db:&Connection)->Result<()> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS file_checkpoint_steps(operation_id INTEGER NOT NULL REFERENCES proxy_calls(message_id) ON DELETE CASCADE,ordinal INTEGER NOT NULL,path TEXT NOT NULL,before_bytes BLOB,before_mode INTEGER,after_bytes BLOB,after_mode INTEGER,state TEXT NOT NULL CHECK(state IN ('planned','attempting','applied')),PRIMARY KEY(operation_id,ordinal));").map_err(err)?;
        let tx=db.unchecked_transaction().map_err(err)?;
        let ids={let mut q=tx.prepare("SELECT DISTINCT s.operation_id FROM file_checkpoint_steps s JOIN proxy_calls p ON p.message_id=s.operation_id WHERE p.status='unknown' AND s.state IN ('attempting','applied')").map_err(err)?;q.query_map([],|r|r.get::<_,i64>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?};
        for mid in ids{Self::checkpoint_notice(&tx,mid)?;}
        tx.commit().map_err(err)?;Ok(())
    }
    fn checkpoint_rows(db:&Connection,id:&str,mid:i64)->Result<(Call,Vec<(Step,String)>)>{
        let raw:String=db.query_row("SELECT m.text FROM messages m JOIN proxy_calls p ON p.message_id=m.id WHERE m.id=?1 AND m.agent=?2",params![mid,id],|r|r.get(0)).optional().map_err(err)?.ok_or("Unknown checkpoint")?;
        let call:Call=from_json(&raw)?;
        let mut q=db.prepare("SELECT path,before_bytes,before_mode,after_bytes,after_mode,state,before_digest,before_size,after_digest,after_size FROM file_checkpoint_steps WHERE operation_id=?1 ORDER BY ordinal").map_err(err)?;
        let raw=q.query_map([mid],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<Vec<u8>>>(1)?,r.get::<_,Option<u32>>(2)?,r.get::<_,Option<Vec<u8>>>(3)?,r.get::<_,Option<u32>>(4)?,r.get::<_,String>(5)?,r.get::<_,Option<String>>(6)?,r.get::<_,Option<i64>>(7)?,r.get::<_,Option<String>>(8)?,r.get::<_,Option<i64>>(9)?))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        let mut rows=Vec::new();
        for (path,b,bm,a,am,state,bd,bs,ad,asize) in raw{rows.push((Step{path,before:decode_image(db,b,bm,bd,bs)?,after:decode_image(db,a,am,ad,asize)?},state));}
        if rows.is_empty(){return Err("No managed checkpoint recorded for this operation".into())}Ok((call,rows))
    }
    fn restorable(call:&Call,rows:&[(Step,String)])->bool{!matches!(call.status.as_str(),"running"|"pending"|"queued")&&rows.iter().any(|(_,s)|s=="applied")&&!rows.iter().any(|(_,s)|s=="attempting")}
    fn checkpoint_manifest(db:&Connection,id:&str,mid:i64)->Result<Value>{let(call,rows)=Self::checkpoint_rows(db,id,mid)?;Ok(json!({"checkpoint_id":mid,"root":call.root,"operation_status":call.status,"restorable":Self::restorable(&call,&rows),"coverage":"managed_file_bytes_and_mode","restore_checks_current_files_at_execution":true,"effects":rows.iter().map(|(s,state)|json!({"path":s.path,"state":state,"before":image_summary(&s.before),"after":image_summary(&s.after)})).collect::<Vec<_>>()}))}
    pub(crate) fn get_file_checkpoint(&self,id:&str,t:&str,mid:i64)->Result<Value>{let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;Self::checkpoint_manifest(&db,id,mid)}
    #[cfg(feature="desktop")]
    pub(crate) fn local_checkpoint_summary(&self,id:&str,mid:i64)->Result<Vec<(String,String,bool,bool)>>{
        let db=self.0.lock().unwrap();let mut q=db.prepare("SELECT s.path,s.state,(s.before_bytes IS NOT NULL OR s.before_digest IS NOT NULL),(s.after_bytes IS NOT NULL OR s.after_digest IS NOT NULL) FROM file_checkpoint_steps s JOIN messages m ON m.id=s.operation_id WHERE m.agent=?1 AND s.operation_id=?2 ORDER BY s.ordinal").map_err(err)?;
        q.query_map(params![id,mid],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)
    }
    pub(super) fn checkpoint_preview_image(db:&Connection,bytes:Option<Vec<u8>>,mode:Option<u32>,digest:Option<String>,size:Option<i64>)->Result<Option<Vec<u8>>>{
        if size.is_some_and(|n|n>131072){return Ok(None);}
        match decode_image(db,bytes,mode,digest,size)?{Some(im)=>im.bounded_bytes(131072),None=>Ok(None)}
    }
    pub(super) fn validate_restore(db:&Connection,id:&str,mid:i64,root:&Path)->Result<Vec<Step>>{
        let(call,rows)=Self::checkpoint_rows(db,id,mid)?;
        if Path::new(&call.root)!=root||!Self::restorable(&call,&rows){return Err("Checkpoint unavailable, uncertain, still running, or belongs to a different project".into())}
        Ok(rows.into_iter().rev().filter(|(_,s)|s=="applied").map(|(s,_)|Step{path:s.path,before:s.after,after:s.before}).collect())
    }
    fn persist_plan(&self,mid:i64,steps:&[Step])->Result<()> {
        let mut conn=self.0.lock().unwrap();let db=conn.transaction().map_err(err)?;
        let agent:String=db.query_row("SELECT m.agent FROM messages m JOIN proxy_calls p ON p.message_id=m.id WHERE m.id=?1 AND p.status='running'",[mid],|r|r.get(0)).map_err(err)?;
        // The metadata must fit actual storage, not a lifetime count of edits.
        // SQLite transaction errors remain pre-effect failures; reserve disk
        // headroom for the row/index/WAL overhead in addition to object bytes.
        let metadata_budget=steps.iter().map(|step|step.path.len() as u64+1024).sum::<u64>();
        crate::file_io::require_space(&super::artifact_store::object_root(&db)?,metadata_budget)?;
        // Every referenced object is durably published and verified before the
        // SQLite intent commits. A crash before commit leaves only unreferenced
        // immutable objects, reclaimed by the existing startup collector.
        for(i,s)in steps.iter().enumerate(){
            for im in [s.before.as_ref(),s.after.as_ref()].into_iter().flatten(){if im.len>i64::MAX as u64{return Err("Checkpoint exceeds platform integer range".into());}persist_object(&db,im)?;}
            db.execute("INSERT INTO file_checkpoint_steps(operation_id,ordinal,path,before_mode,after_mode,before_digest,before_size,after_digest,after_size,state)
                VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,'planned')",
                params![mid,i as i64,s.path,s.before.as_ref().map(|v|v.mode),s.after.as_ref().map(|v|v.mode),s.before.as_ref().map(|v|v.sha256.as_str()),s.before.as_ref().map(|v|v.len as i64),s.after.as_ref().map(|v|v.sha256.as_str()),s.after.as_ref().map(|v|v.len as i64)]).map_err(err)?;
        }
        Self::audit(&db,&agent,"checkpoint.planned",Some(mid),None,"")?;db.commit().map_err(err)
    }
    fn checkpoint_transition(&self,mid:i64,i:usize,from:&str,to:&str)->Result<()> {
        let mut conn=self.0.lock().unwrap();let db=conn.transaction().map_err(err)?;
        if to=="attempting"{self.admit_proxy_worker_db(&db,mid)?;}
        let agent:String=db.query_row("SELECT agent FROM messages WHERE id=?1",[mid],|r|r.get(0)).map_err(err)?;
        if db.execute("UPDATE file_checkpoint_steps SET state=?4 WHERE operation_id=?1 AND ordinal=?2 AND state=?3",params![mid,i as i64,from,to]).map_err(err)?!=1{return Err("Invalid checkpoint transition".into())}
        Self::audit(&db,&agent,&format!("checkpoint.{to}"),Some(mid),None,&i.to_string())?;db.commit().map_err(err)
    }
    fn checkpoint_effect_fenced(&self,mid:i64,i:usize,effect:&mut dyn FnMut()->Result<()>)->Result<()> {
        // Keep the Store lock until the already staged effect settles its syscall.
        // Another owner message, revocation or assignment cannot slip between this final
        // authority check and replacement. Persist the attempt before touching the target.
        let mut conn=self.0.lock().unwrap();let db=conn.transaction().map_err(err)?;
        self.admit_proxy_worker_db(&db,mid)?;
        let chat:String=db.query_row("SELECT agent FROM messages WHERE id=?1",[mid],|r|r.get(0)).map_err(err)?;
        if db.execute("UPDATE file_checkpoint_steps SET state='attempting'
                       WHERE operation_id=?1 AND ordinal=?2 AND state='planned'",params![mid,i as i64]).map_err(err)?!=1 {
            return Err("Invalid patch checkpoint transition".into())
        }
        Self::audit(&db,&chat,"checkpoint.attempting",Some(mid),None,&i.to_string())?;
        db.commit().map_err(err)?;
        let result=effect();
        drop(conn);
        result
    }
    pub(super) fn execute_managed(&self,mid:i64,root:&Path,op:&Operation)->Result<String>{
        let steps=match op{Operation::ApplyPatch{patch:raw}=>patch::patch_plan(root,raw)?,Operation::DeleteFile{path}=>patch::delete_plan(root,path)?,Operation::RestoreCheckpoint{checkpoint_id}=>{let db=self.0.lock().unwrap();let agent:String=db.query_row("SELECT agent FROM messages WHERE id=?1",[mid],|r|r.get(0)).map_err(err)?;Self::validate_restore(&db,&agent,*checkpoint_id,root)?},_=>return Err("Not a managed operation".into())};
        patch::verify_plan(root,&steps)?;self.admit_proxy_worker(mid)?;
        for step in &steps{for im in [step.before.as_ref(),step.after.as_ref()].into_iter().flatten(){im.stream(|_|Ok(()))?;}}
        let signed_plan=Self::pool_signed_patch_hash(&self.0.lock().unwrap(),mid)?;
        if let Some(expected)=signed_plan {
            if patch::managed_plan_hash(&steps)? != expected {
                return Err("Patch preimage changed after the signed work was queued; re-read and submit a fresh patch".into());
            }
            self.persist_plan(mid,&steps)?;
            return patch::run_plan_fenced(root,&steps,||self.admit_proxy_worker(mid),
                |i,effect|self.checkpoint_effect_fenced(mid,i,effect),
                |i|self.checkpoint_transition(mid,i,"attempting","applied"))
                .map(|s|format!("{s}\nCheckpoint #{mid}"));
        }
        self.persist_plan(mid,&steps)?;
        patch::run_plan(root,&steps,||self.admit_proxy_worker(mid),|i|self.checkpoint_transition(mid,i,"planned","attempting"),|i|self.checkpoint_transition(mid,i,"attempting","applied")).map(|s|format!("{s}\nCheckpoint #{mid}"))
    }
    pub(super) fn checkpoint_notice(db:&Connection,mid:i64)->Result<()> {
        let (agent,raw):(String,String)=db.query_row("SELECT agent,text FROM messages WHERE id=?1",[mid],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;let call:Call=from_json(&raw)?;
        let affected:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM file_checkpoint_steps WHERE operation_id=?1 AND state IN ('attempting','applied'))",[mid],|r|r.get(0)).map_err(err)?;
        if !affected||!(call.status=="unknown"||matches!(call.operation,Operation::RestoreCheckpoint{..})){return Ok(())}
        let key=format!("runtime-checkpoint-{mid}");let text=format!("[Agent Chat runtime notice] Managed operation #{mid} changed or may have changed the workspace. Inspect its checkpoint and current files before further mutations. This is not a user approval.");
        let msg=Self::append(db,&agent,"user",&text,&key)?;db.execute("UPDATE inbox_entries SET kind='workspace_change' WHERE message_id=?1",[msg]).map_err(err)?;Self::invalidate_steered_mutations(db,&agent)?;Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup()->(Store,Credentials,std::path::PathBuf){let root=std::env::temp_dir().join(Uuid::new_v4().to_string());std::fs::create_dir(&root).unwrap();let root=crate::project_context::canonical_directory(&root).unwrap();let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();let a=s.connect("a","A",None).unwrap();s.set_project_root("a",Some(&root)).unwrap();(s,a,root)}
    fn run(s:&Store,a:&Credentials,key:&str,op:Operation)->(i64,Call){let(mid,_)=s.fixture_local_tool("a",&a.session_token,key,op).unwrap();s.decide_local_tool(mid,true).unwrap();let start=Instant::now();loop{let r=s.local_tool_result("a",&a.session_token,mid).unwrap();if r.status!="running"{return(mid,r)}assert!(start.elapsed()<Duration::from_secs(5));std::thread::sleep(Duration::from_millis(10));}}
    #[test] fn exact_restore_of_move_add_delete_and_binary_with_runtime_ack(){
        let(s,a,root)=setup();std::fs::write(root.join("x"),b"old\r\n").unwrap();std::fs::write(root.join("z"),[0,255,42]).unwrap();
        #[cfg(unix)] {use std::os::unix::fs::PermissionsExt;std::fs::set_permissions(root.join("x"),std::fs::Permissions::from_mode(0o751)).unwrap();}
        let(mid,r)=run(&s,&a,"patch",Operation::ApplyPatch{patch:"*** Begin Patch\n*** Update File: x\n*** Move to: y\n@@\n-old\n+new\n*** Add File: a\n+added\n*** Delete File: z\n*** End Patch".into()});assert_eq!(r.status,"succeeded","{r:?}");
        let m=s.get_file_checkpoint("a",&a.session_token,mid).unwrap();assert_eq!(m["effects"].as_array().unwrap().len(),4);assert_eq!(m["restorable"],true);assert_eq!(m["effects"][0]["after"]["sha256"],digest(b"new\r\n"));
        let b=s.connect("b","B",None).unwrap();assert!(s.get_file_checkpoint("b",&b.session_token,mid).is_err());s.set_project_root("b",Some(&root)).unwrap();assert!(s.fixture_local_tool("b",&b.session_token,"foreign",Operation::RestoreCheckpoint{checkpoint_id:mid}).is_err());
        let (undo,r)=run(&s,&a,"undo",Operation::RestoreCheckpoint{checkpoint_id:mid});assert_eq!(r.status,"succeeded","{r:?}");assert_eq!(std::fs::read(root.join("x")).unwrap(),b"old\r\n");assert_eq!(std::fs::read(root.join("z")).unwrap(),[0,255,42]);assert!(!root.join("a").exists()&&!root.join("y").exists());
        #[cfg(unix)] {use std::os::unix::fs::PermissionsExt;assert_eq!(std::fs::metadata(root.join("x")).unwrap().permissions().mode()&0o777,0o751);}
        let p=s.inbox_page("a",&a.session_token,None,32,None,true).unwrap();assert_eq!(p["messages"][0]["sender"]["kind"],"runtime");assert_eq!(p["messages"][0]["kind"],"workspace_change");assert!(s.fixture_local_tool("a",&a.session_token,"new",Operation::RestoreCheckpoint{checkpoint_id:undo}).unwrap_err().starts_with("STEERING_REQUIRED"));s.ack_inbox("a",&a.session_token,p["inbox_revision"].as_i64().unwrap()).unwrap();let(_,r)=run(&s,&a,"redo",Operation::RestoreCheckpoint{checkpoint_id:undo});assert_eq!(r.status,"succeeded");assert_eq!(std::fs::read(root.join("y")).unwrap(),b"new\r\n");std::fs::remove_dir_all(root).unwrap();
    }
    #[test] fn streamed_checkpoint_large_images_restore(){
        let(s,a,root)=setup();
        let mut bytes=vec![b'a';35*1024*1024];bytes.extend_from_slice(b"\nold\n");
        std::fs::write(root.join("x"),&bytes).unwrap();
        let(mid,r)=run(&s,&a,"large",Operation::ApplyPatch{patch:"*** Begin Patch\n*** Update File: x\n@@\n-old\n+new\n*** End Patch".into()});
        assert_eq!(r.status,"succeeded","{r:?}");
        let (original,after)={let db=s.0.lock().unwrap();let (_,rows)=Store::checkpoint_rows(&db,"a",mid).unwrap();let step=&rows[0].0;
            let original=step.before.as_ref().unwrap();let after=step.after.as_ref().unwrap();
            let n:i64=db.query_row("SELECT COALESCE(SUM(COALESCE(length(before_bytes),0)+COALESCE(length(after_bytes),0)),0) FROM file_checkpoint_steps",[],|r|r.get(0)).unwrap();
            assert_eq!(n,0);assert!(original.len+after.len>64*1024*1024);
            (checkpoint_object_path(&db,&original.sha256).unwrap(),checkpoint_object_path(&db,&after.sha256).unwrap())};
        assert!(original.exists()&&after.exists());
        let(_,r)=run(&s,&a,"restore-large",Operation::RestoreCheckpoint{checkpoint_id:mid});assert_eq!(r.status,"succeeded","{r:?}");assert_eq!(std::fs::read(root.join("x")).unwrap(),bytes);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test] fn streamed_checkpoint_legacy_corruption_and_orphan_collection(){
        let(s,a,root)=setup();std::fs::write(root.join("x"),b"old\n").unwrap();
        let(mid,r)=run(&s,&a,"patch",Operation::ApplyPatch{patch:"*** Begin Patch\n*** Update File: x\n@@\n-old\n+new\n*** End Patch".into()});assert_eq!(r.status,"succeeded");
        let original={let db=s.0.lock().unwrap();let (_,rows)=Store::checkpoint_rows(&db,"a",mid).unwrap();let im=rows[0].0.before.as_ref().unwrap();let path=checkpoint_object_path(&db,&im.sha256).unwrap();
            let object_root=super::super::artifact_store::object_root(&db).unwrap();let part=object_root.join(format!("{}.checkpoint.part",Uuid::new_v4()));let orphan=object_root.join(format!("{}.checkpoint",digest(b"orphan")));
            std::fs::write(&part,b"partial").unwrap();std::fs::write(&orphan,b"orphan").unwrap();Store::collect_artifact_objects_in(&db).unwrap();assert!(!part.exists()&&!orphan.exists()&&path.exists());path};
        std::fs::write(&original,b"bad\n").unwrap();let(_,r)=run(&s,&a,"bad-undo",Operation::RestoreCheckpoint{checkpoint_id:mid});assert_eq!(r.status,"failed");assert_eq!(std::fs::read(root.join("x")).unwrap(),b"new\n");
        // Simulate the legacy v19 row representation; it remains readable, no
        // migration overwrites or discards the original bytes.
        {let db=s.0.lock().unwrap();db.execute("UPDATE file_checkpoint_steps SET before_bytes=?1,before_digest=NULL,before_size=NULL,after_bytes=?2,after_digest=NULL,after_size=NULL WHERE operation_id=?3",params![b"old\n".as_slice(),b"new\n".as_slice(),mid]).unwrap();Store::collect_artifact_objects_in(&db).unwrap();assert!(!original.exists());}
        let(_,r)=run(&s,&a,"legacy-undo",Operation::RestoreCheckpoint{checkpoint_id:mid});assert_eq!(r.status,"succeeded","{r:?}");assert_eq!(std::fs::read(root.join("x")).unwrap(),b"old\n");std::fs::remove_dir_all(root).unwrap();
    }
    #[test] fn conflict_is_all_files_preflight_and_no_overwrite(){let(s,a,root)=setup();std::fs::write(root.join("x"),b"old\n").unwrap();let(mid,r)=run(&s,&a,"patch",Operation::ApplyPatch{patch:"*** Begin Patch\n*** Update File: x\n@@\n-old\n+new\n*** Add File: a\n+added\n*** End Patch".into()});assert_eq!(r.status,"succeeded");std::fs::write(root.join("x"),b"user work\n").unwrap();let(undo,r)=run(&s,&a,"undo",Operation::RestoreCheckpoint{checkpoint_id:mid});assert_eq!(r.status,"failed");assert!(r.stderr.contains("CHECKPOINT_CONFLICT"));assert_eq!(std::fs::read(root.join("x")).unwrap(),b"user work\n");assert_eq!(std::fs::read(root.join("a")).unwrap(),b"added\n");assert!(s.get_file_checkpoint("a",&a.session_token,undo).is_err());std::fs::remove_dir_all(root).unwrap();}
    #[test] fn interrupted_effect_never_auto_restored_and_restart_notice_once(){
        let dir=std::env::temp_dir().join(Uuid::new_v4().to_string());std::fs::create_dir(&dir).unwrap();let root=crate::project_context::canonical_directory(&dir).unwrap();let db=root.join("test.sqlite");let s=Store::open_with_desktop(&db,true).unwrap();let a=s.connect("a","A",None).unwrap();s.set_project_root("a",Some(&root)).unwrap();std::fs::write(root.join("x"),b"old\n").unwrap();let(mid,mut call)=s.fixture_local_tool("a",&a.session_token,"del",Operation::DeleteFile{path:"x".into()}).unwrap();call.status="running".into();{let db=s.0.lock().unwrap();db.execute("UPDATE proxy_calls SET status='running' WHERE message_id=?1",[mid]).unwrap();db.execute("UPDATE messages SET text=?2 WHERE id=?1",params![mid,super::super::json(&call).unwrap()]).unwrap();}s.persist_plan(mid,&patch::delete_plan(&root,"x").unwrap()).unwrap();s.checkpoint_transition(mid,0,"planned","attempting").unwrap();drop(s);
        for _ in 0..2 {
            let s=Store::open_with_desktop(&db,true).unwrap();
            assert!(s.connect("a","A",Some(&a.resume_token)).is_err(),"reopen must not revive the fixed-chat route");
            let m=Store::checkpoint_manifest(&s.0.lock().unwrap(),"a",mid).unwrap();
            assert_eq!(m["restorable"],false);
            assert_eq!(m["effects"][0]["state"],"attempting");
            assert_eq!(s.history("a").unwrap().iter().filter(|m|m.kind=="workspace_change").count(),1);
            assert!(std::fs::read(root.join("x")).is_ok());
        }
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test] fn barrier_between_independent_effects_preserves_known_prefix(){let(s,a,root)=setup();let steps=patch::patch_plan(&root,"*** Begin Patch\n*** Add File: x\n+x\n*** Add File: y\n+y\n*** End Patch").unwrap();let(mid,mut call)=s.fixture_local_tool("a",&a.session_token,"patch",Operation::ApplyPatch{patch:"*** Begin Patch\n*** Add File: x\n+x\n*** Add File: y\n+y\n*** End Patch".into()}).unwrap();call.status="running".into();{let db=s.0.lock().unwrap();db.execute("UPDATE proxy_calls SET status='running' WHERE message_id=?1",[mid]).unwrap();db.execute("UPDATE messages SET text=?2 WHERE id=?1",params![mid,super::super::json(&call).unwrap()]).unwrap();}s.persist_plan(mid,&steps).unwrap();let r=patch::run_plan(&root,&steps,||s.admit_proxy_worker(mid),|i|s.checkpoint_transition(mid,i,"planned","attempting"),|i|{s.checkpoint_transition(mid,i,"attempting","applied")?;s.send_user("a","stop")?;Ok(())});assert!(r.is_err());assert!(root.join("x").exists());assert!(!root.join("y").exists());let m=s.get_file_checkpoint("a",&a.session_token,mid).unwrap();assert_eq!(m["effects"][0]["state"],"applied");assert_eq!(m["effects"][1]["state"],"planned");std::fs::remove_dir_all(root).unwrap();}
    #[test] fn checkpoint_metadata_not_lifetime_count_and_root_is_bound(){
        let(s,a,root)=setup();std::fs::write(root.join("x"),b"x").unwrap();let(mid,r)=run(&s,&a,"delete",Operation::DeleteFile{path:"x".into()});assert_eq!(r.status,"succeeded");
        let other=root.join("other");std::fs::create_dir(&other).unwrap();s.set_project_root("a",Some(&other)).unwrap();assert!(s.fixture_local_tool("a",&a.session_token,"wrongroot",Operation::RestoreCheckpoint{checkpoint_id:mid}).is_err());s.set_project_root("a",Some(&root)).unwrap();
        {let db=s.0.lock().unwrap();db.execute("WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n<?2) INSERT INTO file_checkpoint_steps(operation_id,ordinal,path,state) SELECT ?1,n,'fixture-metadata','planned' FROM seq",params![mid,4095]).unwrap();}
        std::fs::write(root.join("new"),b"untouched").unwrap();let(_,r)=run(&s,&a,"overquota",Operation::DeleteFile{path:"new".into()});assert_eq!(r.status,"succeeded","{r:?}");assert!(!root.join("new").exists());std::fs::remove_dir_all(root).unwrap();
    }

}
