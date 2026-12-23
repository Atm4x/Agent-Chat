//! Durable managed file effects; never infer a successful write from a planned image.
use super::*;
use crate::{local_tool::{Call,Operation},patch::{self,Image,Step}};
use serde_json::{json,Value};
const MAX_BYTES:i64=64*1024*1024;
const MAX_STEPS:i64=4096;

fn digest(bytes:&[u8])->String{ring::digest::digest(&ring::digest::SHA256,bytes).as_ref().iter().map(|b|format!("{b:02x}")).collect()}
fn image_summary(im:&Option<Image>)->Value{im.as_ref().map_or(Value::Null,|i|json!({"bytes":i.bytes.len(),"sha256":digest(&i.bytes),"mode":i.mode}))}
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
        let mut q=db.prepare("SELECT path,before_bytes,before_mode,after_bytes,after_mode,state FROM file_checkpoint_steps WHERE operation_id=?1 ORDER BY ordinal").map_err(err)?;
        let rows=q.query_map([mid],|r|{let before:Option<Vec<u8>>=r.get(1)?;let after:Option<Vec<u8>>=r.get(3)?;let bm:Option<u32>=r.get(2)?;let am:Option<u32>=r.get(4)?;Ok((Step{path:r.get(0)?,before:before.zip(bm).map(|(bytes,mode)|Image{bytes,mode}),after:after.zip(am).map(|(bytes,mode)|Image{bytes,mode})},r.get::<_,String>(5)?))}).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        if rows.is_empty(){return Err("No managed checkpoint recorded for this operation".into())}Ok((call,rows))
    }
    fn restorable(call:&Call,rows:&[(Step,String)])->bool{!matches!(call.status.as_str(),"running"|"pending"|"queued")&&rows.iter().any(|(_,s)|s=="applied")&&!rows.iter().any(|(_,s)|s=="attempting")}
    fn checkpoint_manifest(db:&Connection,id:&str,mid:i64)->Result<Value>{let(call,rows)=Self::checkpoint_rows(db,id,mid)?;Ok(json!({"checkpoint_id":mid,"root":call.root,"operation_status":call.status,"restorable":Self::restorable(&call,&rows),"coverage":"managed_file_bytes_and_mode","restore_checks_current_files_at_execution":true,"effects":rows.iter().map(|(s,state)|json!({"path":s.path,"state":state,"before":image_summary(&s.before),"after":image_summary(&s.after)})).collect::<Vec<_>>()}))}
    pub(crate) fn get_file_checkpoint(&self,id:&str,t:&str,mid:i64)->Result<Value>{let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;Self::checkpoint_manifest(&db,id,mid)}
    #[cfg(feature="desktop")]
    pub(crate) fn local_checkpoint_summary(&self,id:&str,mid:i64)->Result<Vec<(String,String,bool,bool)>>{
        let db=self.0.lock().unwrap();let mut q=db.prepare("SELECT s.path,s.state,s.before_bytes IS NOT NULL,s.after_bytes IS NOT NULL FROM file_checkpoint_steps s JOIN messages m ON m.id=s.operation_id WHERE m.agent=?1 AND s.operation_id=?2 ORDER BY s.ordinal").map_err(err)?;
        q.query_map(params![id,mid],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)
    }
    pub(super) fn validate_restore(db:&Connection,id:&str,mid:i64,root:&Path)->Result<Vec<Step>>{
        let(call,rows)=Self::checkpoint_rows(db,id,mid)?;
        if Path::new(&call.root)!=root||!Self::restorable(&call,&rows){return Err("Checkpoint unavailable, uncertain, still running, or belongs to a different project".into())}
        Ok(rows.into_iter().rev().filter(|(_,s)|s=="applied").map(|(s,_)|Step{path:s.path,before:s.after,after:s.before}).collect())
    }
    fn persist_plan(&self,mid:i64,steps:&[Step])->Result<()> {
        let mut conn=self.0.lock().unwrap();let db=conn.transaction().map_err(err)?;
        let agent:String=db.query_row("SELECT m.agent FROM messages m JOIN proxy_calls p ON p.message_id=m.id WHERE m.id=?1 AND p.status='running'",[mid],|r|r.get(0)).map_err(err)?;
        let (bytes,count):(i64,i64)=db.query_row("SELECT coalesce(sum(coalesce(length(s.before_bytes),0)+coalesce(length(s.after_bytes),0)),0),count(*) FROM file_checkpoint_steps s JOIN messages m ON m.id=s.operation_id WHERE m.agent=?1",[&agent],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;
        let size=steps.iter().map(|s|s.before.as_ref().map_or(0,|i|i.bytes.len())+s.after.as_ref().map_or(0,|i|i.bytes.len())).sum::<usize>() as i64;
        if bytes+size>MAX_BYTES||count+steps.len() as i64>MAX_STEPS{return Err("Checkpoint quota exceeded; no file changes made".into())}
        for(i,s)in steps.iter().enumerate(){db.execute("INSERT INTO file_checkpoint_steps VALUES(?1,?2,?3,?4,?5,?6,?7,'planned')",params![mid,i as i64,s.path,s.before.as_ref().map(|v|v.bytes.as_slice()),s.before.as_ref().map(|v|v.mode),s.after.as_ref().map(|v|v.bytes.as_slice()),s.after.as_ref().map(|v|v.mode)]).map_err(err)?;}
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
    #[test] fn quota_refuses_before_mutation_and_root_is_bound(){
        let(s,a,root)=setup();std::fs::write(root.join("x"),b"x").unwrap();let(mid,r)=run(&s,&a,"delete",Operation::DeleteFile{path:"x".into()});assert_eq!(r.status,"succeeded");
        let other=root.join("other");std::fs::create_dir(&other).unwrap();s.set_project_root("a",Some(&other)).unwrap();assert!(s.fixture_local_tool("a",&a.session_token,"wrongroot",Operation::RestoreCheckpoint{checkpoint_id:mid}).is_err());s.set_project_root("a",Some(&root)).unwrap();
        {let db=s.0.lock().unwrap();db.execute("UPDATE file_checkpoint_steps SET before_bytes=zeroblob(?2) WHERE operation_id=?1",params![mid,MAX_BYTES]).unwrap();}
        std::fs::write(root.join("new"),b"untouched").unwrap();let(_,r)=run(&s,&a,"overquota",Operation::DeleteFile{path:"new".into()});assert_eq!(r.status,"failed");assert!(r.stderr.contains("Checkpoint quota"));assert_eq!(std::fs::read(root.join("new")).unwrap(),b"untouched");std::fs::remove_dir_all(root).unwrap();
    }

}
