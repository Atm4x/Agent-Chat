//! Chat/Worker scoped delegation; never creates owner signatures or platform grants.
use crate::pool;
use serde_json::{json,Value};
use super::{pool_control as control,pool_store::pool_assignment,*};

const TTL:i64=3_600;
impl Store {
    pub(super) fn init_dot_delegation(db:&Connection)->Result<()> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS pool_dot_controller(
            singleton INTEGER PRIMARY KEY CHECK(singleton=1),invitation_hash TEXT,invitation_expires INTEGER,
            token_hash TEXT,token_expires INTEGER);
        CREATE VIEW IF NOT EXISTS pool_dot_controller_credentials AS
            SELECT token_hash,token_expires,1 AS priority FROM pool_dot_controller WHERE token_expires>unixepoch()
            UNION ALL SELECT token_hash,token_expires,0 AS priority FROM pool_control_pair WHERE token_expires>unixepoch();
        CREATE TABLE IF NOT EXISTS pool_dot_grants(
            id TEXT PRIMARY KEY,chat TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
            run TEXT NOT NULL REFERENCES pool_runs(id),pair_hash TEXT NOT NULL,
            granted_at INTEGER NOT NULL, expires_at INTEGER NOT NULL, revoked_at INTEGER,
            restore_id TEXT REFERENCES pool_controls(id));
        CREATE UNIQUE INDEX IF NOT EXISTS pool_dot_grant_active ON pool_dot_grants(chat) WHERE revoked_at IS NULL;
        CREATE TABLE IF NOT EXISTS pool_dot_queue(
            seq INTEGER PRIMARY KEY,grant_id TEXT NOT NULL REFERENCES pool_dot_grants(id) ON DELETE CASCADE,
            request_id TEXT NOT NULL,body TEXT NOT NULL,message_id INTEGER REFERENCES messages(id) ON DELETE CASCADE,
            UNIQUE(grant_id,request_id));
        DROP VIEW IF EXISTS pool_dot_grants_live;
        CREATE VIEW pool_dot_grants_live AS SELECT g.* FROM pool_dot_grants g
          JOIN pool_dot_controller_credentials p ON p.token_hash=g.pair_hash
          JOIN pool_chats c ON c.id=g.chat AND c.archived=0
          WHERE g.revoked_at IS NULL AND g.expires_at>unixepoch() AND p.token_expires>unixepoch();
        CREATE VIEW IF NOT EXISTS pool_dot_suppressed AS SELECT q.message_id FROM pool_dot_queue q
          WHERE q.message_id IS NOT NULL AND NOT EXISTS(SELECT 1 FROM pool_dot_grants_live g WHERE g.id=q.grant_id)
          AND NOT EXISTS(SELECT 1 FROM agent_receipts r WHERE r.message_id=q.message_id);
        CREATE TRIGGER IF NOT EXISTS pool_dot_archive_revoke AFTER UPDATE OF archived ON pool_chats
        WHEN NEW.archived=1 BEGIN UPDATE pool_dot_grants SET revoked_at=unixepoch()
          WHERE chat=NEW.id AND revoked_at IS NULL; END;").map_err(err)
    }
    pub(crate) fn dot_controller_invitation(&self)->Result<Value>{
        self.require_pool_owner()?;self.require_app_running()?;
        let invite=approval::nonce()?;
        let db=self.0.lock().unwrap();
        let expires=(approval::now() as i64)+pool::INVITATION_SECONDS;
        db.execute("INSERT INTO pool_dot_controller(singleton,invitation_hash,invitation_expires) VALUES(1,?1,?2)
            ON CONFLICT(singleton) DO UPDATE SET invitation_hash=excluded.invitation_hash,invitation_expires=excluded.invitation_expires",
            params![control::hash(&invite),expires]).map_err(err)?;
        Ok(json!({"setup_invitation":invite,"expires_at":expires,"authority":"scoped_dot_dispatch_only"}))
    }
    pub(super) fn require_dot_project_task_live(db:&Connection,assignment:&str)->Result<()> {
        // Only a delivered Dot instruction needs a delegation at the tool
        // boundary. Revocation does not alter ordinary owner task policy.
        let live=db.query_row("SELECT CASE WHEN o.source='dot_delegated' THEN EXISTS(
                SELECT 1 FROM pool_dot_queue q JOIN pool_dot_grants_live g ON g.id=q.grant_id
                WHERE q.message_id=m.id AND g.chat=m.agent) OR EXISTS(
                SELECT 1 FROM pool_any_dot_messages q JOIN pool_host_dot_live d ON d.run=q.run AND d.chat=m.agent
                WHERE q.message_id=m.id) ELSE 1 END
            FROM messages m JOIN pool_message_origin o ON o.message_id=m.id
            JOIN agent_receipts r ON r.message_id=m.id
            WHERE o.assignment_id=?1 AND m.role='user' AND o.source IN ('desktop','dot_delegated')
            ORDER BY m.id DESC LIMIT 1",[assignment],|r|r.get::<_,bool>(0)).optional().map_err(err)?;
        if live==Some(false){return Err("The owner's delegation for the active Dot task expired or was revoked".into());}
        Ok(())
    }
    pub(super) fn dot_controller_ready(db:&Connection)->Result<bool>{
        db.query_row("SELECT EXISTS(SELECT 1 FROM pool_dot_controller_credentials WHERE token_hash IS NOT NULL)",
            [],|r|r.get(0)).map_err(err)
    }
    pub(super) fn consume_dot_controller_invite(db:&Connection,invite:&str,token:&str,until:i64)->Result<bool>{
        db.execute("UPDATE pool_dot_controller SET invitation_hash=NULL,invitation_expires=NULL,token_hash=?2,token_expires=?3
          WHERE singleton=1 AND invitation_hash=?1 AND invitation_expires>unixepoch()",
          params![control::hash(invite),control::hash(token),until]).map(|n|n==1).map_err(err)
    }
    pub(crate) fn desktop_grant_dot(&self,chat:&str,run:&str)->Result<()> {
        self.require_pool_owner()?;self.require_app_running()?;
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        Self::grant_dot_in(&tx,chat,run,false)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }

    pub(super) fn grant_dot_in(tx:&Connection,chat:&str,run:&str,preserve_exact:bool)->Result<String>{
        let ok=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_runs r WHERE r.id=?1 AND r.role='worker'
          AND r.phase IN ('connected','reconcile','pending','accepted')
          AND NOT EXISTS(SELECT 1 FROM pool_assignments a WHERE a.run_id=r.id AND a.ended_at IS NULL AND a.chat_id<>?2)
          AND (r.phase='connected' OR r.requested_chat=?2 OR (SELECT a.chat_id FROM pool_assignments a WHERE a.run_id=r.id ORDER BY a.rowid DESC LIMIT 1)=?2))",
          params![run,chat],|r|r.get::<_,bool>(0)).map_err(err)?;
        if !ok||!tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_chats WHERE id=?1 AND archived=0)",[chat],|r|r.get::<_,bool>(0)).map_err(err)?||Self::pool_leader_chat_id(&tx)?.as_deref()==Some(chat){
            return Err("Select an exact Worker in a regular managed chat".into());
        }
        let (hash,expires):(String,i64)=tx.query_row("SELECT token_hash,token_expires FROM pool_dot_controller_credentials
          WHERE token_hash IS NOT NULL ORDER BY priority DESC LIMIT 1",[],|r|Ok((r.get(0)?,r.get(1)?)))
          .optional().map_err(err)?.ok_or("Pair the controlling Dot first")?;
        if preserve_exact {
            if let Some((id,current))=tx.query_row("SELECT id,run FROM pool_dot_grants_live WHERE chat=?1",
                [chat],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional().map_err(err)?{
                if current!=run{return Err("Revoke the existing grant before choosing a different Worker".into());}
                return Ok(id);
            }
        }
        tx.execute("UPDATE pool_dot_grants SET revoked_at=unixepoch() WHERE chat=?1 AND revoked_at IS NULL",[chat]).map_err(err)?;
        let grant=Uuid::new_v4().to_string();
        tx.execute("INSERT INTO pool_dot_grants(id,chat,run,pair_hash,granted_at,expires_at)
          VALUES(?1,?2,?3,?4,unixepoch(),min(?5,unixepoch()+?6))",
          params![grant,chat,run,hash,expires,TTL]).map_err(err)?;
        Ok(grant)
    }
    pub(crate) fn desktop_revoke_dot(&self,chat:&str)->Result<()> {
        self.require_pool_owner()?;self.require_app_running()?;
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        tx.execute("UPDATE pool_dot_grants SET revoked_at=unixepoch()
          WHERE chat=?1 AND revoked_at IS NULL",[chat]).map_err(err)?;
        Self::reclaim_unissued_controller_lifecycle(&tx)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }
    pub(crate) fn desktop_dot_grant(&self,chat:&str)->Result<Option<(String,i64)>> {
        self.require_pool_owner()?;
        self.0.lock().unwrap().query_row("SELECT run,expires_at FROM pool_dot_grants_live WHERE chat=?1",
          [chat],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)
    }
    pub(crate) fn dot_dispatch(&self,controller_token:&str,chat:&str,run:&str,action:&str,request_id:Option<&str>,text:Option<&str>)->Result<Value> {
        self.require_app_running()?;
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        if controller_token.len()>128{return Err("Invalid controller credential".into());}
        let (grant,restore):(String,Option<String>)=tx.query_row("SELECT id,restore_id FROM pool_dot_grants_live
            WHERE chat=?1 AND run=?2 AND pair_hash=?3",
            params![chat,run,control::hash(controller_token)],|r|Ok((r.get(0)?,r.get(1)?)))
            .optional().map_err(err)?.ok_or("No active owner delegation for this exact chat and Worker")?;
        let lifecycle=Self::controller_lifecycle_effective(&tx,&grant)?;
        let effective:String=if let Some(current)=lifecycle.as_ref(){current.clone()}else{tx.query_row("SELECT coalesce((SELECT replacement FROM pool_controls
          WHERE id=?2 AND state='confirmed' AND owner_cancelled=0 AND kind='restore' AND chat_id=?3),?1)",
          params![run,restore,chat],|r|r.get(0)).map_err(err)?};
        let live_assignment=pool_assignment(&tx,&effective)?;
        let elsewhere=live_assignment.as_ref().is_some_and(|a|a.chat_id!=chat);
        let fresh=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_runs WHERE id=?1 AND phase='connected' AND role='worker'
          AND lease_expires_at>unixepoch() AND last_seen>=unixepoch()-?2)",
          params![effective,pool::HEARTBEAT_SECONDS],|r|r.get::<_,bool>(0)).map_err(err)?;
        let response=match action {
            "status"=> {
                if text.is_some(){return Err("Status does not accept message text".into());}
                let state=if let Some(key)=request_id {Some(Self::dot_send_result(&tx,&grant,key)?)}else{None};
                json!({"chat_id":chat,"run_id":run,"effective_run_id":effective,
                    "readiness":if elsewhere{"busy_elsewhere"}else if fresh{"connected"}else{"offline_or_unconfirmed"},
                    "restore_request_id":restore,"message":state})
            }
            "request_restore"=>{
                if lifecycle.is_some(){return Err("Use managed_dot_lifecycle for this explicitly approved Worker lifecycle".into());}
                if text.is_some()||request_id.is_some(){return Err("Restore does not accept message input".into());}
                let restore_id=if let Some(id)=restore {id}else{
                    let id=Self::queue_pool_replacement_in(&tx,run,"restore",Some(chat))?;
                    tx.execute("UPDATE pool_dot_grants SET restore_id=?2 WHERE id=?1",params![grant,id]).map_err(err)?;
                    id
                };
                json!({"restore_request_id":restore_id,"host_started":false,"requires_existing_restore_verification":true})
            }
            "send"=>{
                let key=request_id.filter(|k|!k.is_empty()&&k.len()<=128&&!k.chars().any(char::is_control))
                    .ok_or("Send requires an idempotency request_id of at most 128 bytes")?;
                let body=text.filter(|v|!v.trim().is_empty()&&v.len()<=16_384&&!v.contains('\0')).ok_or("Send requires nonempty text of at most 16 KiB")?;
                let prior=tx.query_row("SELECT body FROM pool_dot_queue WHERE grant_id=?1 AND request_id=?2",
                    params![grant,key],|r|r.get::<_,String>(0)).optional().map_err(err)?;
                if let Some(prior)=prior {
                    if prior!=body{return Err("Request ID conflicts with its existing Dot message".into());}
                    // This is the same invocation, not a second message. It can
                    // release a deferred instruction once the exact route is ready.
                    if fresh&&!elsewhere && tx.query_row("SELECT message_id IS NULL FROM pool_dot_queue WHERE grant_id=?1 AND request_id=?2",params![grant,key],|r|r.get::<_,bool>(0)).map_err(err)? {
                        Self::flush_dot_grant(&tx,&grant,chat,&effective)?;
                    }
                }else {
                    if tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_dot_queue q JOIN pool_dot_grants g ON g.id=q.grant_id
                          WHERE q.request_id=?1 AND g.chat=?2 AND g.run=?3)",params![key,chat,run],|r|r.get::<_,bool>(0)).map_err(err)? {
                        return Err("Request ID belongs to an older delegation; start a new explicit request".into());
                    }
                    if elsewhere{return Err("The exact Worker is busy in another chat".into());}
                    let limit:i64=tx.query_row("SELECT count(*) FROM pool_dot_queue WHERE grant_id=?1",[&grant],|r|r.get(0)).map_err(err)?;
                    if limit>=64{return Err("This delegation has reached its 64-message limit".into());}
                    tx.execute("INSERT INTO pool_dot_queue(grant_id,request_id,body) VALUES(?1,?2,?3)",params![grant,key,body]).map_err(err)?;
                    if fresh {Self::flush_dot_grant(&tx,&grant,chat,&effective)?;}
                }
                Self::dot_send_result(&tx,&grant,key)?
            }
            _=>return Err("Unknown Dot delegation action".into()),
        };
        tx.commit().map_err(err)?;
        if action!="status"{self.2.notify_waiters();}
        Ok(response)
    }
    fn dot_send_result(db:&Connection,grant:&str,key:&str)->Result<Value>{
        db.query_row("SELECT q.message_id,r.message_id IS NOT NULL,coalesce(r.acknowledged,0)
          FROM pool_dot_queue q LEFT JOIN agent_receipts r ON r.message_id=q.message_id
          WHERE q.grant_id=?1 AND q.request_id=?2",
            params![grant,key],|r|Ok((r.get::<_,Option<i64>>(0)?,r.get::<_,bool>(1)?,r.get::<_,bool>(2)?)))
            .optional().map_err(err)?.map(|(mid,delivered,ack)|json!({"message_id":mid,
                "state":if ack{"read"}else if delivered{"delivered"}else{"queued"},
                "author":"Dot","owner_signed":false})).ok_or_else(||"Unknown Dot message request".into())
    }
    fn flush_dot_grant(db:&Connection,grant:&str,chat:&str,run:&str)->Result<()> {
        let queued=db.prepare("SELECT seq,body FROM pool_dot_queue WHERE grant_id=?1 AND message_id IS NULL ORDER BY seq")
          .map_err(err)?.query_map([grant],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?)))
          .map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        if queued.is_empty(){return Ok(());}
        if !db.query_row("SELECT EXISTS(SELECT 1 FROM pool_dot_grants_live WHERE id=?1)",[grant],|r|r.get::<_,bool>(0)).map_err(err)?{
            return Ok(());
        }
        // Failure to obtain the exact route must not lead to delivery to another model/slot.
        let assignment=Self::claim_worker_for_owner_send(db,run,chat)?;
        Self::mark_owner_task_lease(db,&assignment)?;
        for (seq,body) in queued {
            db.execute("INSERT INTO messages(agent,role,text,request_id) VALUES(?1,'user',?2,?3)",
                params![chat,body,Uuid::new_v4().to_string()]).map_err(err)?;
            let mid=db.last_insert_rowid();
            db.execute("UPDATE inbox_entries SET kind='dot_delegated' WHERE message_id=?1",[mid]).map_err(err)?;
            db.execute("INSERT INTO pool_message_origin(message_id,run_id,assignment_id,model,role,source)
              SELECT ?1,r.id,?2,r.model,r.role,'dot_delegated' FROM pool_runs r WHERE r.id=?3",params![mid,assignment,run]).map_err(err)?;
            db.execute("UPDATE pool_dot_queue SET message_id=?2 WHERE seq=?1",params![seq,mid]).map_err(err)?;
            control::record_queued_task(db,&assignment,mid)?;
        }
        Self::invalidate_steered_mutations(db,chat)?;
        Ok(())
    }
    // Called after the existing runtime connection protocol has positively
    // established the exact replacement relation. Errors leave the queue intact.
    pub(super) fn flush_dot_on_connect(db:&Connection,run:&str)->Result<()> {
        let grants=db.prepare("SELECT g.id,g.chat FROM pool_dot_grants_live g WHERE
          (EXISTS(SELECT 1 FROM pool_dot_lifecycle l WHERE l.grant_id=g.id AND l.current_run=?1)
           OR (NOT EXISTS(SELECT 1 FROM pool_dot_lifecycle l WHERE l.grant_id=g.id) AND
             (g.run=?1 OR EXISTS(SELECT 1 FROM pool_controls c WHERE c.id=g.restore_id AND c.replacement=?1
              AND c.state='confirmed' AND c.kind='restore' AND c.owner_cancelled=0 AND c.chat_id=g.chat))))
          AND EXISTS(SELECT 1 FROM pool_dot_queue q WHERE q.grant_id=g.id AND q.message_id IS NULL)
          ORDER BY g.granted_at,g.id LIMIT 1").map_err(err)?
          .query_map([run],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).map_err(err)?
          .collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        for (id,chat) in grants {
            db.execute_batch("SAVEPOINT dot_flush").map_err(err)?;
            if Self::flush_dot_grant(db,&id,&chat,run).is_err(){
                db.execute_batch("ROLLBACK TO dot_flush").map_err(err)?;
            }
            db.execute_batch("RELEASE dot_flush").map_err(err)?;
        }
        Ok(())
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dot_delegation_expiry_and_archive_never_deliver_or_replay(){
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let other=s.create_pool_chat("Dot fixture",false).unwrap();
        let run=Uuid::new_v4().to_string();
        s.queue_pool_launch(&run,Some(&other),None,"gpt-6.2-sol","worker",20).unwrap();
        let handoff=s.pool_handoff(&run).unwrap();
        let inv=handoff["invitation"].as_str().unwrap();
        s.ack_pool_launch(&run,inv,true).unwrap();
        let worker=s.connect_pool_runtime_fixture(&run,inv).unwrap();
        let a=worker.assignment.as_ref().unwrap();
        let offer=s.pool_controller_invitation().unwrap();
        let paired=s.pair_pool_controller(offer["setup_invitation"].as_str().unwrap()).unwrap();
        let token=paired["controller_token"].as_str().unwrap();
        s.desktop_grant_dot(&other,&run).unwrap();
        let q=s.dot_dispatch(token,&other,&run,"send",Some("old-key"),Some("Never delivered")).unwrap();
        assert_eq!(q["state"],"queued");
        s.0.lock().unwrap().execute("UPDATE pool_dot_grants SET expires_at=unixepoch()-1",[]).unwrap();
        assert!(s.dot_dispatch(token,&other,&run,"status",None,None).is_err());
        assert!(s.managed_inbox(&run,&worker.runtime_token,&a.id).unwrap().is_empty());
        assert_eq!(s.history(&other).unwrap().iter().filter(|m|m.kind=="dot_delegated").count(),1);
        s.desktop_grant_dot(&other,&run).unwrap();
        assert!(s.dot_dispatch(token,&other,&run,"send",Some("old-key"),Some("Never delivered")).is_err());
        s.0.lock().unwrap().execute("UPDATE pool_chats SET archived=1 WHERE id=?1",[&other]).unwrap();
        assert!(s.dot_dispatch(token,&other,&run,"send",Some("fresh"),Some("Archived")).is_err());
        s.0.lock().unwrap().execute("UPDATE pool_chats SET archived=0 WHERE id=?1",[&other]).unwrap();
        assert!(s.dot_dispatch(token,&other,&run,"status",None,None).is_err());
    }

    #[test]
    fn dot_delegation_sqlite_restart_keeps_queue_and_auth_scope(){
        let path=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("dot-reopen-{}.sqlite",Uuid::new_v4()));
        let mut cleanup=vec![path.clone()];
        cleanup.push(path.with_file_name(format!("{}-wal",path.file_name().unwrap().to_string_lossy())));
        cleanup.push(path.with_file_name(format!("{}-shm",path.file_name().unwrap().to_string_lossy())));
        struct Fixture(Vec<std::path::PathBuf>);
        impl Drop for Fixture{
            fn drop(&mut self){for p in &self.0{let _=std::fs::remove_file(p);}}
        }
        let _cleanup=Fixture(cleanup);
        let s=Store::open_with_desktop(&path,true).unwrap();
        let chat=s.create_pool_chat("Dot offline persistence",false).unwrap();
        let run=Uuid::new_v4().to_string();
        s.queue_pool_launch(&run,Some(&chat),None,"gpt-6.2-sol","worker",20).unwrap();
        let offer=s.pool_controller_invitation().unwrap();
        let paired=s.pair_pool_controller(offer["setup_invitation"].as_str().unwrap()).unwrap();
        let token=paired["controller_token"].as_str().unwrap();
        s.desktop_grant_dot(&chat,&run).unwrap();
        let q=s.dot_dispatch(token,&chat,&run,"send",Some("persistent"),Some("Queued across restart")).unwrap();
        assert_eq!(q["state"],"queued");assert!(q["message_id"].is_null());
        drop(s);
        let reopened=Store::open_with_desktop(&path,true).unwrap();
        let state=reopened.dot_dispatch(token,&chat,&run,"status",Some("persistent"),None).unwrap();
        assert_eq!(state["message"],q);
        assert!(reopened.history(&chat).unwrap().is_empty(),"offline queue was not delivered to chat");
        reopened.desktop_revoke_dot(&chat).unwrap();
        assert!(reopened.dot_dispatch(token,&chat,&run,"status",None,None).is_err());
    }

}
