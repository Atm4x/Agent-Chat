//! Owner-controlled execution trust and explicit sensitive-action decisions. Neither is an identity proof.
use super::*;
use crate::local_tool::Operation;

#[derive(Clone,Debug,Serialize,PartialEq,Eq)]
pub struct ExecutionAccess { pub mode:String, pub root:Option<String>, pub epoch:i64, pub native_shell:bool }
#[derive(Clone,Debug,Serialize,PartialEq,Eq)]
pub struct PermissionRequest { pub request_id:String,pub root:String,pub mode:String,pub title:String,pub reason:String,pub status:String,pub lifetime:Option<String>,pub created_at:i64,pub expires_at:i64 }
fn rank(mode:&str)->u8{match mode{"read"=>1,"project"=>2,"host"=>3,"host_parallel"=>4,_=>0}}
impl Store {
    pub(super) fn init_execution_access(db:&Connection)->Result<()> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS execution_access(agent TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,root TEXT NOT NULL,mode TEXT NOT NULL CHECK(mode IN ('disabled','read','project','host','host_parallel')),epoch INTEGER NOT NULL,native_shell INTEGER NOT NULL DEFAULT 0 CHECK(native_shell IN (0,1))); CREATE TABLE IF NOT EXISTS pool_owner_policy_epoch(chat TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,epoch INTEGER NOT NULL); CREATE TABLE IF NOT EXISTS proxy_access_epoch(message_id INTEGER PRIMARY KEY REFERENCES proxy_calls(message_id) ON DELETE CASCADE,epoch INTEGER NOT NULL);").map_err(err)?;
        let has_native_shell:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('execution_access') WHERE name='native_shell')",[],|r|r.get(0)).map_err(err)?;
        if !has_native_shell {db.execute_batch("ALTER TABLE execution_access ADD COLUMN native_shell INTEGER NOT NULL DEFAULT 0 CHECK(native_shell IN (0,1));").map_err(err)?;}
        let ddl="CREATE TABLE IF NOT EXISTS operation_permissions(agent TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,request_id TEXT NOT NULL,session_id TEXT NOT NULL,root TEXT NOT NULL,mode TEXT NOT NULL CHECK(mode IN ('read','project','host','sensitive')),title TEXT NOT NULL,reason TEXT NOT NULL,status TEXT NOT NULL CHECK(status IN ('pending','active','declined','revoked','expired')),lifetime TEXT CHECK(lifetime IN ('connection','persistent')),created_at INTEGER NOT NULL,expires_at INTEGER NOT NULL,PRIMARY KEY(agent,request_id));";
        let old:Option<String>=db.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='operation_permissions'",[],|r|r.get(0)).optional().map_err(err)?;
        if old.as_ref().is_some_and(|sql| !sql.contains("'sensitive'")) {
            let tx=db.unchecked_transaction().map_err(err)?;
            tx.execute_batch("ALTER TABLE operation_permissions RENAME TO operation_permissions_v31;").map_err(err)?;
            tx.execute_batch(ddl).map_err(err)?;
            tx.execute_batch("INSERT INTO operation_permissions SELECT * FROM operation_permissions_v31; DROP TABLE operation_permissions_v31;").map_err(err)?;
            tx.commit().map_err(err)?;
        }else{db.execute_batch(ddl).map_err(err)?;}
        db.execute_batch("UPDATE operation_permissions SET status='expired' WHERE status='pending' OR (status='active' AND lifetime='connection');").map_err(err)
    }

    pub(super) fn execution_access_db(db:&Connection,id:&str)->Result<ExecutionAccess>{
        Ok(db.query_row("SELECT mode,root,epoch,native_shell FROM execution_access WHERE agent=?1",[id],|r|Ok(ExecutionAccess{mode:r.get(0)?,root:r.get(1)?,epoch:r.get(2)?,native_shell:r.get(3)?})).optional().map_err(err)?.unwrap_or(ExecutionAccess{mode:"disabled".into(),root:None,epoch:0,native_shell:false}))
    }
    pub(super) fn effective_access_db(db:&Connection,id:&str,root:&str)->Result<ExecutionAccess>{
        let mut a=Self::execution_access_db(db,id)?;
        if a.root.as_deref()!=Some(root){a.mode="disabled".into();a.native_shell=false;}
        let token:Option<String>=db.query_row("SELECT session FROM agents WHERE id=?1",[id],|r|r.get(0)).map_err(err)?;
        let session=token.as_ref().map(|t|approval::session_id(t));
        let mut q=db.prepare("SELECT mode FROM operation_permissions WHERE agent=?1 AND root=?2 AND mode IN ('read','project','host') AND status='active' AND (lifetime='persistent' OR (lifetime='connection' AND session_id=?3))").map_err(err)?;
        for mode in q.query_map(params![id,root,session],|r|r.get::<_,String>(0)).map_err(err)?{let mode=mode.map_err(err)?;if rank(&mode)>rank(&a.mode){a.mode=mode;}}
        a.root=Some(root.into());Ok(a)
    }
    pub(super) fn check_execution_access(db:&Connection,id:&str,root:&str,op:&Operation)->Result<i64>{
        let a=Self::effective_access_db(db,id,root)?;
        let required=match op {Operation::ReadFile{..}|Operation::ReadFiles{..}=>1,Operation::ApplyPatch{..}|Operation::DeleteFile{..}|Operation::RestoreCheckpoint{..}=>2,_=>3};
        if rank(&a.mode)<required{return Err("ACCESS_DENIED: local execution is not enabled for this connection or the owner restriction excludes this operation. Project selection is optional. Do not bypass this denial with another tool; ask the owner to enable Access if needed.".into());}
        if let Operation::Terminal{backend,..}=op {if crate::terminal::Backend::configured(a.native_shell)?!=*backend{return Err("Terminal backend changed".into());}}
        Ok(a.epoch)
    }
    fn permission_row(r:&rusqlite::Row<'_>)->rusqlite::Result<PermissionRequest>{Ok(PermissionRequest{request_id:r.get(0)?,root:r.get(1)?,mode:r.get(2)?,title:r.get(3)?,reason:r.get(4)?,status:r.get(5)?,lifetime:r.get(6)?,created_at:r.get(7)?,expires_at:r.get(8)?})}
    fn permission_rows(db:&Connection,id:&str)->Result<Vec<PermissionRequest>>{
        let mut q=db.prepare("SELECT request_id,root,mode,title,reason,CASE WHEN status='pending' AND expires_at<=unixepoch() THEN 'expired' ELSE status END,lifetime,created_at,expires_at FROM operation_permissions WHERE agent=?1 ORDER BY CASE status WHEN 'pending' THEN 0 WHEN 'active' THEN 1 ELSE 2 END,created_at DESC,request_id LIMIT 512").map_err(err)?;
        q.query_map([id],Self::permission_row).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)
    }
    pub fn terminal_operation(&self,id:&str,t:&str,key:&str,command:String,timeout_seconds:u64)->Result<Operation>{
        let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;
        // Exact retry must reconstruct the recorded operation, not require a new grant.
        let previous:Option<String>=db.query_row("SELECT m.text FROM messages m JOIN proxy_calls p ON p.message_id=m.id WHERE m.agent=?1 AND m.role='tool' AND m.request_id=?2",params![id,key],|r|r.get(0)).optional().map_err(err)?;
        if let Some(raw)=previous {
            let old:crate::local_tool::Call=from_json(&raw)?;
            if matches!(&old.operation,Operation::Terminal{command:prior,timeout_seconds:seconds,..} if prior==&command&&*seconds==timeout_seconds){return Ok(old.operation);}
            return Err("Local tool request_id collision".into());
        }
        if !self.3.desktop{return Err("ACCESS_DENIED: local execution requires the desktop owner interface".into());}
        let root=Self::effective_execution_root(&db,id)?;
        let access=Self::effective_access_db(&db,id,root.to_str().ok_or("Invalid execution path")?)?;
        if rank(&access.mode)<3{return Err("ACCESS_DENIED: owner has not enabled host execution. A project is optional. Do not bypass this denial.".into());}
        let backend=crate::terminal::Backend::configured(access.native_shell)?;
        Ok(Operation::Terminal{backend,command,timeout_seconds})
    }
    #[cfg(feature="desktop")]
    pub fn local_effective_access(&self,id:&str)->Result<Option<ExecutionAccess>>{
        let db=self.0.lock().unwrap();let ctx=Self::execution_context_db(&db,id)?;
        if !ctx.available{return Ok(None);}
        ctx.root.as_deref().map(|root|Self::effective_access_db(&db,id,root)).transpose()
    }
    pub fn operation_access(&self,id:&str,t:&str)->Result<serde_json::Value>{let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;let base=Self::execution_access_db(&db,id)?;let effective=Self::effective_execution_root(&db,id).ok().and_then(|r|r.to_str().map(str::to_owned)).map(|r|Self::effective_access_db(&db,id,&r)).transpose()?;Ok(serde_json::json!({"baseline":base,"effective":effective,"requests":Self::permission_rows(&db,id)?}))}
    pub fn request_operation_permission(&self,id:&str,t:&str,key:&str,title:&str,reason:&str)->Result<PermissionRequest>{
        let mode="sensitive";
        if !self.3.desktop{return Err("Local owner interface required".into());}
        if key.is_empty()||key.len()>128||!key.chars().all(|c|c.is_ascii_alphanumeric()||"-_.:".contains(c))||title.trim().is_empty()||title.len()>160||reason.trim().is_empty()||reason.len()>1200{return Err("Invalid sensitive-action request; provide the specific action and reason".into());}
        let mut conn=self.0.lock().unwrap();let db=conn.transaction().map_err(err)?;Self::auth(&db,id,t)?;
        if let Some(old)=db.query_row("SELECT request_id,root,mode,title,reason,CASE WHEN status='pending' AND expires_at<=unixepoch() THEN 'expired' ELSE status END,lifetime,created_at,expires_at FROM operation_permissions WHERE agent=?1 AND request_id=?2",params![id,key],Self::permission_row).optional().map_err(err)?{if old.mode!=mode||old.title!=title||old.reason!=reason{return Err("Permission request_id collision".into());}return Ok(old);}
        db.execute("UPDATE operation_permissions SET status='expired' WHERE agent=?1 AND status='pending' AND expires_at<=unixepoch()",[id]).map_err(err)?;
        let root=Self::permission_root(&db,id);
        let n:i64=db.query_row("SELECT count(*) FROM operation_permissions WHERE agent=?1 AND status='pending'",[id],|r|r.get(0)).map_err(err)?;if n>=8{return Err("Too many pending confirmation requests".into());}
        let total:i64=db.query_row("SELECT count(*) FROM operation_permissions WHERE agent=?1",[id],|r|r.get(0)).map_err(err)?;if total>=512{return Err("Permission history limit reached; owner must review access".into());}
        let now=approval::now() as i64;let expires_at=now+600;
        db.execute("INSERT INTO operation_permissions(agent,request_id,session_id,root,mode,title,reason,status,created_at,expires_at) VALUES(?1,?2,?3,?4,?5,?6,?7,'pending',?8,?9)",params![id,key,approval::session_id(t),root,mode,title,reason,now,expires_at]).map_err(err)?;
        Self::audit(&db,id,"permission.requested",None,None,key)?;db.commit().map_err(err)?;drop(conn);self.2.notify_waiters();Ok(PermissionRequest{request_id:key.into(),root,mode:mode.into(),title:title.into(),reason:reason.into(),status:"pending".into(),lifetime:None,created_at:now,expires_at})
    }
    fn permission_root(db:&Connection,id:&str)->String{Self::effective_execution_root(db,id).ok().and_then(|p|p.to_str().map(str::to_owned)).unwrap_or_default()}
    pub fn authorize_patch_read(&self,id:&str,t:&str,root:&str)->Result<i64>{let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;if Self::effective_execution_root(&db,id).ok().as_deref()!=Some(Path::new(root)){return Err("ACCESS_DENIED: project changed".into());}Self::check_execution_access(&db,id,root,&Operation::ReadFile{path:"unused".into()})}
    fn advance_access(db:&Connection,id:&str)->Result<()>{Self::revoke_proxy(db,id)?;db.execute("INSERT INTO execution_access(agent,root,mode,epoch) VALUES(?1,'','disabled',1) ON CONFLICT(agent) DO UPDATE SET epoch=execution_access.epoch+1",[id]).map_err(err)?;Ok(())}
    #[cfg(any(feature="desktop",test))]
    pub fn local_permissions(&self,id:&str)->Result<Vec<PermissionRequest>>{Self::permission_rows(&self.0.lock().unwrap(),id)}
    #[cfg(any(feature="desktop",test))]
    pub fn decide_operation_permission(&self,id:&str,key:&str,decision:&str)->Result<()> {
        if !self.3.desktop{return Err("Local owner interface required".into());}
        if !matches!(decision,"connection"|"persistent"|"declined"|"revoked"){return Err("Invalid permission decision".into());}
        let mut conn=self.0.lock().unwrap();let db=conn.transaction().map_err(err)?;
        let (root,mode,status,session,expires):(String,String,String,String,i64)=db.query_row("SELECT root,mode,status,session_id,expires_at FROM operation_permissions WHERE agent=?1 AND request_id=?2",params![id,key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional().map_err(err)?.ok_or("Unknown permission request")?;
        if mode=="sensitive" && decision=="persistent"{return Err("Sensitive-action decisions are session-bound, not persistent grants".into());}
        if decision=="revoked" {if status!="active"{return Err("Permission is not active".into());}} else {
            let token:Option<String>=db.query_row("SELECT session FROM agents WHERE id=?1",[id],|r|r.get(0)).map_err(err)?;
            if status!="pending"||expires<=approval::now() as i64||token.as_ref().is_none_or(|t|approval::session_id(t)!=session)||Self::permission_root(&db,id)!=root{return Err("Permission request expired or scope changed".into());}
        }
        let (state,lifetime)=match decision{"connection"|"persistent"=>("active",Some(decision)),x=>(x,None)};
        db.execute("UPDATE operation_permissions SET status=?3,lifetime=coalesce(?4,lifetime) WHERE agent=?1 AND request_id=?2",params![id,key,state,lifetime]).map_err(err)?;
        if mode!="sensitive"&&state!="declined"{Self::advance_access(&db,id)?;}
        let text=if mode=="sensitive"{
            let (title,reason):(String,String)=db.query_row("SELECT title,reason FROM operation_permissions WHERE agent=?1 AND request_id=?2",params![id,key],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;
            let outcome=if state=="active"{"approved"}else{state};
            format!("[Agent Chat runtime permission decision] Request {key}: {outcome}. Action: {title}. Reason: {reason}. Use fresh requests only if appropriate after considering this decision. This confirms only the stated action; no new local access, platform authorization or identity proof is granted.")
        }else{format!("[Agent Chat runtime permission decision] Request {key}: {state} ({mode}, {decision}). Use fresh requests only if appropriate within the granted scope. This notice is not an owner identity proof.")};
        let mid=Self::append(&db,id,"user",&text,&Uuid::new_v4().to_string())?;db.execute("UPDATE inbox_entries SET kind='permission_decision' WHERE message_id=?1",[mid]).map_err(err)?;Self::invalidate_steered_mutations(&db,id)?;
        Self::audit(&db,id,"permission.decided",Some(mid),None,state)?;db.commit().map_err(err)?;drop(conn);self.2.notify_waiters();Ok(())
    }
    #[cfg(any(feature="desktop",test))]
    pub fn set_execution_access(&self,id:&str,mode:&str)->Result<()> {
        #[cfg(not(test))]
        if mode!="disabled"{return Err("Existing legacy access can only be revoked".into());}
        if !self.3.desktop{return Err("Local owner interface required".into());}
        if !matches!(mode,"disabled"|"read"|"project"|"host"|"host_parallel"){return Err("Invalid access scope".into());}
        let mut conn=self.0.lock().unwrap();let db=conn.transaction().map_err(err)?;
        if Self::is_pool_chat(&db,id)? {return Err("Use Host execution in the current Worker assignment".into());}
        let root=if mode=="disabled"{String::new()}else{Self::effective_execution_root(&db,id)?.to_str().ok_or("Invalid project path")?.to_owned()};
        let previous=Self::execution_access_db(&db,id)?;
        // Changing a scheduling preference on an existing legacy host grant is
        // not an explicit enable of the formerly disabled native shell.
        let native_shell=matches!(mode,"host"|"host_parallel")&&(!matches!(previous.mode.as_str(),"host"|"host_parallel")||previous.root.as_deref()!=Some(root.as_str())||previous.native_shell);
        Self::revoke_proxy(&db,id)?;
        db.execute("UPDATE operation_permissions SET status='revoked' WHERE agent=?1 AND status IN ('pending','active') AND (mode<>'sensitive' OR ?2='disabled')",params![id,mode]).map_err(err)?;
        db.execute("INSERT INTO execution_access(agent,root,mode,epoch,native_shell) VALUES(?1,?2,?3,1,?4) ON CONFLICT(agent) DO UPDATE SET root=excluded.root,mode=excluded.mode,epoch=execution_access.epoch+1,native_shell=excluded.native_shell",params![id,root,mode,native_shell]).map_err(err)?;
        Self::audit(&db,id,"access.changed",None,None,mode)?;db.commit().map_err(err)?;drop(conn);self.2.notify_waiters();Ok(())
    }
    pub(super) fn advance_managed_execution_epoch(db:&Connection,id:&str)->Result<()> {
        db.execute("INSERT INTO pool_owner_policy_epoch(chat,epoch) VALUES(?1,1) ON CONFLICT(chat) DO UPDATE SET epoch=epoch+1",[id]).map_err(err)?;
        Self::advance_generation_execution_epoch(db,id)
    }
    fn advance_generation_execution_epoch(db:&Connection,id:&str)->Result<()> {
        // This baseline is only a revision fence for managed chats. Actual
        // native command authority is the separate explicit chat profile.
        db.execute("INSERT INTO execution_access(agent,root,mode,epoch,native_shell) VALUES(?1,'','disabled',1,0)
           ON CONFLICT(agent) DO UPDATE SET mode='disabled',root='',native_shell=0,epoch=execution_access.epoch+1",
           [id]).map_err(err)?;
        Ok(())
    }
    pub(super) fn revoke_managed_assignment_execution(db:&Connection,id:&str)->Result<()> {
        Self::advance_generation_execution_epoch(db,id)?;
        db.execute("UPDATE operation_permissions SET status='revoked' WHERE agent=?1 AND status IN ('pending','active')",[id]).map_err(err)?;
        Ok(())
    }
    pub(super) fn revoke_execution_for_project(db:&Connection,id:&str)->Result<()> {
        if Self::is_pool_chat(db,id)? {
            db.execute("DELETE FROM pool_host_profiles WHERE chat=?1",[id]).map_err(err)?;
            Self::advance_managed_execution_epoch(db,id)?;
        } else {
            db.execute("UPDATE execution_access SET mode='disabled',root='',native_shell=0,epoch=epoch+1 WHERE agent=?1",[id]).map_err(err)?;
        }
        db.execute("UPDATE operation_permissions SET status='revoked' WHERE agent=?1 AND status IN ('pending','active')",[id]).map_err(err)?;
        Ok(())
    }
    pub(super) fn expire_connection_permissions(db:&Connection,id:&str)->Result<()>{if db.execute("UPDATE operation_permissions SET status='expired' WHERE agent=?1 AND (status='pending' OR (status='active' AND lifetime='connection'))",[id]).map_err(err)?>0{Self::advance_access(db,id)?;}Ok(())}
    pub(super) fn check_proxy_epoch(db:&Connection,mid:i64,epoch:i64)->Result<()> {
        let saved:Option<i64>=db.query_row("SELECT epoch FROM proxy_access_epoch WHERE message_id=?1",[mid],|r|r.get(0)).optional().map_err(err)?;
        if saved!=Some(epoch){return Err("ACCESS_DENIED: authorization epoch changed; submit a new request".into());}Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup()->(Store,Credentials,std::path::PathBuf){let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();let a=s.connect("a","A",None).unwrap();let root=std::env::temp_dir().join(Uuid::new_v4().to_string());std::fs::create_dir(&root).unwrap();let root=crate::project_context::canonical_directory(&root).unwrap();std::fs::write(root.join("x"),b"old\n").unwrap();s.set_project_root("a",Some(&root)).unwrap();(s,a,root)}
    fn wait(s:&Store,a:&Credentials,mid:i64)->crate::local_tool::Call{let start=Instant::now();loop{let r=s.local_tool_result(&a.agent_id,&a.session_token,mid).unwrap();if !matches!(r.status.as_str(),"queued"|"running"){return r;}assert!(start.elapsed()<Duration::from_secs(5));std::thread::sleep(Duration::from_millis(5));}}
    fn read()->Operation{Operation::ReadFile{path:"x".into()}}
    fn patch()->Operation{Operation::ApplyPatch{patch:"*** Begin Patch\n*** Update File: x\n@@\n-old\n+new\n*** End Patch".into()}}
    #[test]fn no_project_owner_trust_routes_reads_writes_and_steering(){
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();let a=s.connect("optional","Optional project",None).unwrap();let t=&a.session_token;
        let ctx=s.execution_context("optional",t).unwrap();assert!(ctx.available);
        if std::env::var_os("AGENT_CHAT_PROXY_ROOT").is_none(){assert_eq!(ctx.source,"application_cwd");assert!(s.project_context("optional",t).unwrap().root.is_none());}
        let root=std::path::PathBuf::from(ctx.root.unwrap());let name=format!("ac75-fixture-{}",Uuid::new_v4());let file=root.join(&name);std::fs::write(&file,"old\n").unwrap();
        struct Cleanup(std::path::PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=std::fs::remove_file(&self.0);}}let _cleanup=Cleanup(file.clone());
        let read=||Operation::ReadFile{path:name.clone()};
        assert_eq!(s.terminal_environment("optional",t).unwrap()["project_required"],false);assert!(s.request_local_tool("optional",t,"deny",read()).unwrap_err().starts_with("ACCESS_DENIED"));
        s.set_execution_access("optional","host").unwrap();let env=s.terminal_environment("optional",t).unwrap();assert_eq!(env["typed_read_enabled"],true);assert_eq!(env["typed_write_enabled"],true);assert_eq!(env["execution_access"]["native_shell"],true);
        let(mid,_)=s.request_local_tool("optional",t,"read",read()).unwrap();assert_eq!(wait(&s,&a,mid).stdout,"old\n");
        let op=Operation::ApplyPatch{patch:format!("*** Begin Patch\n*** Update File: {name}\n@@\n-old\n+new\n*** End Patch")};
        s.send_user("optional","Read first, reconsider changes").unwrap();assert!(s.request_local_tool("optional",t,"blocked",op.clone()).unwrap_err().starts_with("STEERING_REQUIRED"));
        let(mid,_)=s.request_local_tool("optional",t,"read-pending",read()).unwrap();assert_eq!(wait(&s,&a,mid).stdout,"old\n");let page=s.inbox_page("optional",t,None,32,None,true).unwrap();assert!(page["pending"].as_bool().unwrap());s.ack_inbox("optional",t,1).unwrap();
        let(mid,_)=s.request_local_tool("optional",t,"patch",op.clone()).unwrap();assert_eq!(wait(&s,&a,mid).status,"succeeded");assert_eq!(std::fs::read_to_string(&file).unwrap(),"new\n");
        assert!(s.request_local_tool("optional",t,"outside",Operation::ReadFile{path:"../outside".into()}).is_err());
        s.set_execution_access("optional","disabled").unwrap();assert!(s.request_local_tool("optional",t,"after-revoke",read()).unwrap_err().starts_with("ACCESS_DENIED"));assert_eq!(s.request_local_tool("optional",t,"patch",op).unwrap().0,mid);
    }
    #[test]fn legacy_host_native_shell_default_is_not_silently_granted(){
        let(s,a,root)=setup();let t=&a.session_token;
        s.set_execution_access("a","host").unwrap();{let db=s.0.lock().unwrap();db.execute("UPDATE execution_access SET native_shell=0 WHERE agent='a'",[]).unwrap();}
        s.set_execution_access("a","host_parallel").unwrap();assert_eq!(s.operation_access("a",t).unwrap()["effective"]["native_shell"],false);
        s.set_execution_access("a","disabled").unwrap();s.set_execution_access("a","host").unwrap();assert_eq!(s.operation_access("a",t).unwrap()["effective"]["native_shell"],true);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]fn opt_in_scopes_direct_execution_idempotency_and_rebinding(){
        let(s,a,root)=setup();let t=&a.session_token;
        assert!(s.request_local_tool("a",t,"deny",read()).unwrap_err().starts_with("ACCESS_DENIED"));
        s.set_execution_access("a","read").unwrap();let(mid,_)=s.request_local_tool("a",t,"read",read()).unwrap();assert_eq!(wait(&s,&a,mid).stdout,"old\n");
        assert!(s.request_local_tool("a",t,"patch",patch()).is_err());assert!(s.request_local_tool("a",t,"git",Operation::GitStatus).is_err());
        s.set_execution_access("a","project").unwrap();let(mid,_)=s.request_local_tool("a",t,"patch",patch()).unwrap();assert_eq!(wait(&s,&a,mid).status,"succeeded");assert_eq!(std::fs::read(root.join("x")).unwrap(),b"new\n");
        s.set_execution_access("a","disabled").unwrap();assert_eq!(s.request_local_tool("a",t,"patch",patch()).unwrap().0,mid);assert!(s.request_local_tool("a",t,"patch",read()).is_err());
        let other=root.join("other");std::fs::create_dir(&other).unwrap();s.set_execution_access("a","project").unwrap();s.set_project_root("a",Some(&other)).unwrap();assert_eq!(s.operation_access("a",t).unwrap()["effective"]["mode"],"disabled");assert!(s.request_local_tool("a",t,"fresh",read()).is_err());std::fs::remove_dir_all(root).unwrap();
    }
    #[test]fn sensitive_decisions_are_session_bound_and_never_grant_execution(){
        let(s,a,root)=setup();let t=&a.session_token;let b=s.connect("b","B",None).unwrap();
        let req=s.request_operation_permission("a",t,"update","Update critical service","Requires restart").unwrap();assert_eq!(req.status,"pending");assert_eq!(req.mode,"sensitive");
        assert_eq!(s.request_operation_permission("a",t,"update","Update critical service","Requires restart").unwrap(),req);
        assert!(s.request_operation_permission("a",t,"update","Different operation","Requires restart").is_err());
        assert!(s.decide_operation_permission("b","update","connection").is_err());assert!(s.decide_operation_permission("a","update","persistent").is_err());
        s.decide_operation_permission("a","update","connection").unwrap();assert_eq!(s.operation_access("a",t).unwrap()["effective"]["mode"],"disabled");assert!(s.request_local_tool("a",t,"before",read()).is_err());
        let page=s.inbox_page("a",t,None,32,None,true).unwrap();assert_eq!(page["messages"][0]["kind"],"permission_decision");assert_eq!(page["messages"][0]["sender"]["kind"],"runtime");assert_eq!(s.history("a").unwrap()[0].kind,"permission_decision");assert!(s.inbox_page("b",&b.session_token,None,32,None,true).unwrap()["messages"].as_array().unwrap().is_empty());s.ack_inbox("a",t,1).unwrap();
        s.set_execution_access("a","host").unwrap();let(mid,_)=s.request_local_tool("a",t,"ordinary-edit",patch()).unwrap();assert_eq!(wait(&s,&a,mid).status,"succeeded");
        s.decide_operation_permission("a","update","revoked").unwrap();assert_eq!(s.operation_access("a",t).unwrap()["effective"]["mode"],"host");assert!(s.request_local_tool("a",t,"stale",patch()).unwrap_err().starts_with("STEERING_REQUIRED"));
        let req=s.request_operation_permission("a",t,"second","Restart critical service","Needed for deployment").unwrap();assert_eq!(req.status,"pending");s.decide_operation_permission("a","second","declined").unwrap();assert_eq!(s.local_permissions("a").unwrap().iter().find(|r|r.request_id=="second").unwrap().status,"declined");
        s.request_operation_permission("a",t,"third","Restart later","Sensitive decision").unwrap();s.decide_operation_permission("a","third","connection").unwrap();let a=s.connect("a","A",Some(&a.resume_token)).unwrap();assert_eq!(s.local_permissions("a").unwrap().iter().find(|r|r.request_id=="third").unwrap().status,"expired");assert_eq!(s.operation_access("a",&a.session_token).unwrap()["effective"]["mode"],"host");std::fs::remove_dir_all(root).unwrap();
    }
    #[test]fn old_scope_table_migrates_without_expanding_access(){
        let db=Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA foreign_keys=ON; CREATE TABLE agents(id TEXT PRIMARY KEY,session TEXT); INSERT INTO agents VALUES('a','s'); CREATE TABLE proxy_calls(message_id INTEGER PRIMARY KEY); CREATE TABLE operation_permissions(agent TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,request_id TEXT NOT NULL,session_id TEXT NOT NULL,root TEXT NOT NULL,mode TEXT NOT NULL CHECK(mode IN ('read','project','host')),title TEXT NOT NULL,reason TEXT NOT NULL,status TEXT NOT NULL CHECK(status IN ('pending','active','declined','revoked','expired')),lifetime TEXT CHECK(lifetime IN ('connection','persistent')),created_at INTEGER NOT NULL,expires_at INTEGER NOT NULL,PRIMARY KEY(agent,request_id)); INSERT INTO operation_permissions VALUES('a','legacy','s','/old','read','Legacy read','Original approval','active','persistent',1,2); INSERT INTO operation_permissions VALUES('a','pending','s','/old','host','Legacy host','Not approved','pending',NULL,1,2);").unwrap();
        Store::init_execution_access(&db).unwrap();let rows=Store::permission_rows(&db,"a").unwrap();assert_eq!(rows.len(),2);assert_eq!(rows.iter().find(|r|r.request_id=="pending").unwrap().status,"expired");assert_eq!(Store::effective_access_db(&db,"a","/old").unwrap().mode,"read");assert_eq!(Store::effective_access_db(&db,"a","/different").unwrap().mode,"disabled");
        db.execute("INSERT INTO operation_permissions VALUES('a','decision','s','/old','sensitive','Restart','Required','active','connection',1,2)",[]).unwrap();assert_eq!(Store::effective_access_db(&db,"a","/old").unwrap().mode,"read");
        Store::init_execution_access(&db).unwrap();assert_eq!(Store::permission_rows(&db,"a").unwrap().len(),3);
    }
    #[test]fn queued_stale_mutations_do_not_start_and_reads_have_separate_lane(){
        let(s,a,root)=setup();let t=&a.session_token;s.set_execution_access("a","project").unwrap();
        // A held reservation represents an unrelated long effect; the actual read runs through the production scheduler.
        let(block,mut c)=s.fixture_local_tool("a",t,"hold",Operation::DeleteFile{path:"x".into()}).unwrap();c.status="running".into();{let db=s.0.lock().unwrap();db.execute("UPDATE proxy_calls SET status='running' WHERE message_id=?1",[block]).unwrap();db.execute("UPDATE messages SET text=?2 WHERE id=?1",params![block,json(&c).unwrap()]).unwrap();}
        let(mid,c)=s.request_local_tool("a",t,"stale",patch()).unwrap();assert_eq!(c.status,"queued");let(read_id,_)=s.request_local_tool("a",t,"parallel-read",read()).unwrap();assert_eq!(wait(&s,&a,read_id).stdout,"old\n");assert_eq!(s.local_tool_result("a",t,block).unwrap().status,"running");
        s.send_user("a","Stop old patch").unwrap();s.inbox_page("a",t,None,32,None,true).unwrap();s.ack_inbox("a",t,1).unwrap();assert_eq!(s.local_tool_result("a",t,mid).unwrap().status,"expired");let(revoked,c)=s.request_local_tool("a",t,"revoke",patch()).unwrap();assert_eq!(c.status,"queued");s.set_execution_access("a","disabled").unwrap();s.set_execution_access("a","project").unwrap();assert_eq!(s.local_tool_result("a",t,revoked).unwrap().status,"expired");
        let(cancelled,c)=s.request_local_tool("a",t,"cancel",patch()).unwrap();assert_eq!(c.status,"queued");s.cancel_local_tool_owner(cancelled).unwrap();assert_eq!(s.local_tool_result("a",t,cancelled).unwrap().status,"cancelled");assert_eq!(std::fs::read(root.join("x")).unwrap(),b"old\n");std::fs::remove_dir_all(root).unwrap();
    }
}
