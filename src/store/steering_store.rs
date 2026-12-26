//! Durable inbox built on the existing user-message and receipt authority.
use super::*;
use serde_json::{Value,json};

pub(crate) const REQUIRED:&str="STEERING_REQUIRED: process the inbox before requesting another mutation";
const PAGE_BYTES:usize=512*1024;

#[derive(Debug,Clone,Copy,Serialize,PartialEq,Eq)]
pub(crate) struct InboxState {
    pub inbox_revision:i64,
    pub delivered_revision:i64,
    pub acknowledged_revision:i64,
    pub message_count:i64,
    pub paused:bool,
}
impl InboxState { pub fn pending(self)->bool{self.message_count>0} pub fn gate_blocked(self)->bool{self.paused||self.pending()} }

impl Store {
    pub(super) fn init_steering(db:&Connection)->Result<()> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS inbox_entries(message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,agent TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,revision INTEGER NOT NULL,created_at INTEGER,kind TEXT NOT NULL DEFAULT 'message',UNIQUE(agent,revision));
        INSERT OR IGNORE INTO inbox_entries(message_id,agent,revision) SELECT id,agent,row_number() OVER(PARTITION BY agent ORDER BY id) FROM messages WHERE role='user';
        CREATE TRIGGER IF NOT EXISTS inbox_enqueue AFTER INSERT ON messages WHEN NEW.role='user' BEGIN INSERT INTO inbox_entries(message_id,agent,revision,created_at) VALUES(NEW.id,NEW.agent,(SELECT coalesce(max(revision),0)+1 FROM inbox_entries WHERE agent=NEW.agent),unixepoch()); END;
        CREATE TABLE IF NOT EXISTS inbox_settings(agent TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,mode TEXT NOT NULL CHECK(mode IN ('inline','notification')));
        CREATE TABLE IF NOT EXISTS proxy_steering(message_id INTEGER PRIMARY KEY REFERENCES proxy_calls(message_id) ON DELETE CASCADE,revision INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS inbox_pauses(agent TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE);
        CREATE TABLE IF NOT EXISTS close_steering(request_id TEXT PRIMARY KEY,agent TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,revision INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS steering_audit(event_id INTEGER PRIMARY KEY AUTOINCREMENT,agent TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,event TEXT NOT NULL,message_id INTEGER,revision INTEGER,detail TEXT NOT NULL DEFAULT '',created_at_ms INTEGER NOT NULL DEFAULT (CAST(unixepoch('subsec')*1000 AS INTEGER)));
        CREATE INDEX IF NOT EXISTS steering_audit_agent ON steering_audit(agent,event_id);
        CREATE TRIGGER IF NOT EXISTS steering_audit_enqueue AFTER INSERT ON inbox_entries WHEN NEW.created_at IS NOT NULL BEGIN INSERT INTO steering_audit(agent,event,message_id,revision) VALUES(NEW.agent,'inbox.enqueued',NEW.message_id,NEW.revision); END;
        CREATE TRIGGER IF NOT EXISTS steering_audit_delivery AFTER INSERT ON agent_receipts BEGIN INSERT INTO steering_audit(agent,event,message_id,revision) SELECT agent,'inbox.delivered',message_id,revision FROM inbox_entries WHERE message_id=NEW.message_id; END;
        CREATE TRIGGER IF NOT EXISTS steering_audit_ack AFTER UPDATE OF acknowledged ON agent_receipts WHEN OLD.acknowledged=0 AND NEW.acknowledged=1 BEGIN INSERT INTO steering_audit(agent,event,message_id,revision) SELECT agent,'inbox.acknowledged',message_id,revision FROM inbox_entries WHERE message_id=NEW.message_id; END;
        CREATE TRIGGER IF NOT EXISTS steering_audit_tool_finish AFTER UPDATE OF status ON proxy_calls WHEN OLD.status<>NEW.status AND NEW.status NOT IN ('running','pending','queued') BEGIN INSERT INTO steering_audit(agent,event,message_id,revision,detail) SELECT m.agent,'tool.finished',NEW.message_id,p.revision,NEW.status FROM messages m LEFT JOIN proxy_steering p ON p.message_id=m.id WHERE m.id=NEW.message_id; END;").map_err(err)?;
        let has_kind:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('inbox_entries') WHERE name='kind')",[],|r|r.get(0)).map_err(err)?;if !has_kind{db.execute_batch("ALTER TABLE inbox_entries ADD COLUMN kind TEXT NOT NULL DEFAULT 'message';").map_err(err)?;}
        Ok(())
    }
    pub(super) fn audit(db:&Connection,id:&str,event:&str,mid:Option<i64>,revision:Option<i64>,detail:&str)->Result<()> {db.execute("INSERT INTO steering_audit(agent,event,message_id,revision,detail) VALUES(?1,?2,?3,?4,?5)",params![id,event,mid,revision,detail]).map_err(err)?;Ok(())}
    pub(crate) fn audit_inbox(&self,id:&str,t:&str,event:&str,detail:&str)->Result<()> {let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;let revision=Self::inbox_state(&db,id)?.inbox_revision;Self::audit(&db,id,event,None,Some(revision),detail)}
    pub(super) fn inbox_state(db:&Connection,id:&str)->Result<InboxState>{
        db.query_row("SELECT coalesce(max(e.revision),0),coalesce(min(CASE WHEN r.message_id IS NULL THEN e.revision END)-1,max(e.revision),0),coalesce(min(CASE WHEN coalesce(r.acknowledged,0)=0 THEN e.revision END)-1,max(e.revision),0),count(CASE WHEN (coalesce(r.acknowledged,0)=0 AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=e.message_id AND d.superseded_by IS NOT NULL)) THEN 1 END),EXISTS(SELECT 1 FROM inbox_pauses WHERE agent=?1) FROM inbox_entries e LEFT JOIN agent_receipts r ON r.message_id=e.message_id WHERE e.agent=?1",[id],|r|Ok(InboxState{inbox_revision:r.get(0)?,delivered_revision:r.get(1)?,acknowledged_revision:r.get(2)?,message_count:r.get(3)?,paused:r.get(4)?})).map_err(err)
    }
    pub(super) fn require_steering_clear(db:&Connection,id:&str)->Result<i64>{let s=Self::inbox_state(db,id)?;if s.paused{Err("STEERING_REQUIRED: owner paused mutations; wait for explicit resume".into())}else if s.pending(){Err(REQUIRED.into())}else{Ok(s.inbox_revision)}}
    pub(crate) fn authenticated_inbox(&self,id:&str,t:&str)->Result<InboxState>{let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;Self::inbox_state(&db,id)}
    pub(crate) fn inbox_status(&self,id:&str,t:&str)->Result<Value>{let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;let s=Self::inbox_state(&db,id)?;Ok(json!({"mode":Self::inbox_mode(&db,id)?,"inbox_revision":s.inbox_revision,"delivered_revision":s.delivered_revision,"acknowledged_revision":s.acknowledged_revision,"message_count":s.message_count,"pending":s.pending(),"paused":s.paused,"mutation_gate":if s.gate_blocked(){"blocked"}else{"open"}}))}
    pub(super) fn inbox_mode(db:&Connection,id:&str)->Result<String>{db.query_row("SELECT mode FROM inbox_settings WHERE agent=?1",[id],|r|r.get(0)).optional().map_err(err).map(|s|s.unwrap_or_else(||"inline".into()))}
    #[cfg(feature="desktop")]
    pub(crate) fn set_inbox_mode(&self,id:&str,mode:&str)->Result<()>{let db=self.0.lock().unwrap();db.execute("INSERT INTO inbox_settings(agent,mode) VALUES(?1,?2) ON CONFLICT(agent) DO UPDATE SET mode=excluded.mode",params![id,mode]).map_err(err)?;self.2.notify_waiters();Ok(())}
    fn acknowledge_through(db:&Connection,id:&str,through:i64)->Result<()> {
        let s=Self::inbox_state(db,id)?;
        if through<0||through>s.delivered_revision{return Err("Cannot acknowledge an undelivered revision".into())}
        db.execute("UPDATE agent_receipts SET acknowledged=1 WHERE acknowledged=0 AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=agent_receipts.message_id AND d.superseded_by IS NOT NULL) AND message_id IN (SELECT message_id FROM inbox_entries WHERE agent=?1 AND revision<=?2)",params![id,through]).map_err(err)?;Ok(())
    }
    pub(crate) fn ack_inbox(&self,id:&str,t:&str,through:i64)->Result<Value>{
        let mut conn=self.0.lock().unwrap();let db=conn.transaction().map_err(err)?;Self::auth(&db,id,t)?;Self::acknowledge_through(&db,id,through)?;let s=Self::inbox_state(&db,id)?;db.commit().map_err(err)?;self.2.notify_waiters();Ok(json!({"status":"success","inbox_revision":s.inbox_revision,"acknowledged_revision":s.acknowledged_revision,"pending":s.pending(),"paused":s.paused,"mutation_gate":if s.gate_blocked(){"blocked"}else{"open"}}))
    }
    /// A page is marked delivered only in the same transaction that constructs its payload.
    /// Explicit reads always include the payload, irrespective of GUI delivery mode.
    pub(crate) fn inbox_page(&self,id:&str,t:&str,after:Option<i64>,limit:usize,ack:Option<i64>,explicit:bool)->Result<Value>{
        if !(1..=32).contains(&limit){return Err("Invalid inbox limit (1..32)".into())}
        let mut conn=self.0.lock().unwrap();let db=conn.transaction().map_err(err)?;Self::auth(&db,id,t)?;
        if let Some(ack)=ack{Self::acknowledge_through(&db,id,ack)?;}
        let s=Self::inbox_state(&db,id)?;let mode=Self::inbox_mode(&db,id)?;
        let cursor=after.unwrap_or(s.acknowledged_revision);
        if cursor<0||cursor>s.delivered_revision{return Err("Cursor exceeds continuously delivered revision".into())}
        let mut messages=Vec::new();let mut end=cursor;let mut has_more=false;
        if explicit||mode=="inline"{
            let mut size=0;
            let rows={let mut q=db.prepare("SELECT m.id,m.role,m.text,coalesce(r.acknowledged,0),'final',(SELECT info FROM message_images WHERE message_id=m.id),r.message_id IS NOT NULL,(SELECT attachments FROM message_composer WHERE message_id=m.id),(SELECT question_answer FROM message_composer WHERE message_id=m.id),(SELECT strftime('%Y-%m-%d %H:%M',sent_at,'unixepoch','localtime') FROM message_times WHERE message_id=m.id),e.revision,e.created_at,e.kind FROM inbox_entries e JOIN messages m ON m.id=e.message_id LEFT JOIN agent_receipts r ON r.message_id=m.id WHERE e.agent=?1 AND e.revision>?2 AND (coalesce(r.acknowledged,0)=0 AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=e.message_id AND d.superseded_by IS NOT NULL)) ORDER BY e.revision LIMIT ?3").map_err(err)?;
                q.query_map(params![id,cursor,(limit+1) as i64],|r|Ok((r.get::<_,i64>(10)?,Self::message(r)?,r.get::<_,Option<i64>>(11)?,r.get::<_,String>(12)?))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?};
            for (revision,m,created,kind) in rows {
                let item=json!({"revision":revision,"message_id":m.id,"agent_id":id,"sender":if matches!(kind.as_str(),"workspace_change"|"permission_decision"){json!({"kind":"runtime","id":"agent_chat"})}else{json!({"kind":"user","id":"local_user"})},"kind":kind,"created_at_unix":created,"content":[{"type":"text","text":m.text}],"image":m.image,"attachments":m.attachments,"question_answer":m.question_answer});
                let bytes=item.to_string().len();
                if messages.len()>=limit || (!messages.is_empty()&&size+bytes>PAGE_BYTES){has_more=true;break;}
                db.execute("INSERT OR IGNORE INTO agent_receipts(message_id) VALUES(?1)",[m.id]).map_err(err)?;size+=bytes;end=revision;messages.push(item);
            }
        }else{has_more=s.pending();}
        let latest=Self::inbox_state(&db,id)?;
        let result=json!({"status":"success","mode":mode,"pending":latest.pending(),"paused":latest.paused,"mutation_gate":if latest.gate_blocked(){"blocked"}else{"open"},"inbox_revision":latest.inbox_revision,"acknowledged_revision":latest.acknowledged_revision,"delivered_through":latest.delivered_revision,"message_count":latest.message_count,"messages":messages,"has_more":has_more,"next_after_revision":end,"next_action":if !latest.pending(){if latest.paused{"await_user_resume"}else{"none"}}else if explicit||mode=="inline"{"process_and_ack"}else{"read_inbox"}});
        db.commit().map_err(err)?;if ack.is_some(){self.2.notify_waiters();}Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup()->(Store,Credentials,Credentials){let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();let a=s.connect("a","A",None).unwrap();let b=s.connect("b","B",None).unwrap();(s,a,b)}
    #[test]
    fn ordered_delivery_ack_and_legacy_gap(){
        let(s,a,b)=setup();let t=&a.session_token;
        let m1=s.send_user("a","first").unwrap();s.send_user("b","other chat").unwrap();let m2=s.send_user("a","second").unwrap();
        assert_eq!(s.authenticated_inbox("a",t).unwrap().inbox_revision,2);
        assert!(s.ack_inbox("a",t,2).is_err());assert!(s.inbox_page("a",&b.session_token,None,32,None,true).is_err());
        assert_eq!(s.pull("a",t,0).unwrap().unwrap().id,m2);s.acknowledge("a",t,m2).unwrap();
        assert_eq!(s.authenticated_inbox("a",t).unwrap().acknowledged_revision,0);
        assert!(s.ack_inbox("a",t,2).is_err());assert!(s.inbox_page("a",t,Some(2),32,None,true).is_err());
        let page=s.inbox_page("a",t,None,1,None,true).unwrap();assert_eq!(page["messages"][0]["message_id"],m1);assert_eq!(page["delivered_through"],2);
        let old=s.send_user("a","third").unwrap();assert!(s.ack_inbox("a",t,2).unwrap()["pending"]==true);
        let page=s.inbox_page("a",t,None,32,None,true).unwrap();assert_eq!(page["messages"][0]["message_id"],old);
        assert_eq!(s.ack_inbox("a",t,3).unwrap()["mutation_gate"],"open");assert_eq!(s.ack_inbox("a",t,3).unwrap()["mutation_gate"],"open");
    }
    #[test]
    fn notification_and_inline_share_queue(){
        let(s,a,_)=setup();let t=&a.session_token;
        s.0.lock().unwrap().execute("INSERT INTO inbox_settings(agent,mode) VALUES('a','notification')",[]).unwrap();
        s.send_user("a","a" ).unwrap();s.send_user("a","b").unwrap();
        let signal=s.inbox_page("a",t,None,32,None,false).unwrap();assert_eq!(signal["next_action"],"read_inbox");assert_eq!(signal["messages"].as_array().unwrap().len(),0);assert_eq!(signal["delivered_through"],0);
        s.0.lock().unwrap().execute("UPDATE inbox_settings SET mode='inline' WHERE agent='a'",[]).unwrap();
        let page=s.inbox_page("a",t,None,1,None,false).unwrap();assert_eq!(page["messages"][0]["revision"],1);assert_eq!(page["has_more"],true);assert_eq!(page["delivered_through"],1);
        let page=s.inbox_page("a",t,None,1,Some(1),true).unwrap();assert_eq!(page["messages"][0]["revision"],2);assert_eq!(page["acknowledged_revision"],1);
        assert_eq!(s.ack_inbox("a",t,2).unwrap()["pending"],false);
        assert!(s.history("a").unwrap().iter().all(|m|m.read&&m.delivered));
    }
    #[test]
    fn persistent_requeue_and_delete(){
        let path=std::env::temp_dir().join(format!("steering-{}.sqlite",Uuid::new_v4()));
        let s=Store::open(&path).unwrap();let a=s.connect("a","A",None).unwrap();let t=&a.session_token;
        s.send_user("a","first").unwrap();s.send_user("a","second").unwrap();s.inbox_page("a",t,None,32,None,true).unwrap();s.ack_inbox("a",t,1).unwrap();drop(s);
        let s=Store::open(&path).unwrap();let a=s.connect("a","A",Some(&a.resume_token)).unwrap();let t=&a.session_token;
        let state=s.authenticated_inbox("a",t).unwrap();assert_eq!((state.acknowledged_revision,state.delivered_revision,state.inbox_revision),(1,1,2));
        assert!(s.ack_inbox("a",t,2).is_err());assert_eq!(s.inbox_page("a",t,None,32,None,true).unwrap()["messages"][0]["revision"],2);
        s.delete_chat("a").unwrap();assert_eq!(s.0.lock().unwrap().query_row("SELECT count(*) FROM inbox_entries",[],|r|r.get::<_,i64>(0)).unwrap(),0);drop(s);let _=std::fs::remove_file(path);
    }
    #[test]
    fn mutation_never_starts_with_pending_or_stale_revision(){
        let(s,a,_)=setup();let t=&a.session_token;let root=std::env::temp_dir().join(format!("steering-project-{}",Uuid::new_v4()));std::fs::create_dir(&root).unwrap();let file=root.join("fixture.txt");std::fs::write(&file,b"original").unwrap();s.set_project_root("a",Some(&root)).unwrap();
        let op=crate::local_tool::Operation::DeleteFile{path:"fixture.txt".into()};
        let (old,_)=s.fixture_local_tool("a",t,"before",op.clone()).unwrap();s.send_user("a","do not delete").unwrap();
        assert!(s.fixture_local_tool("a",t,"blocked",op.clone()).unwrap_err().starts_with("STEERING_REQUIRED"));assert!(file.exists());
        s.inbox_page("a",t,None,32,None,true).unwrap();s.ack_inbox("a",t,1).unwrap();assert!(s.decide_local_tool(old,true).is_err());assert_eq!(s.local_tool_result("a",t,old).unwrap().status,"expired");assert_eq!(std::fs::read(&file).unwrap(),b"original");
        let (new,_)=s.fixture_local_tool("a",t,"new",op).unwrap();s.decide_local_tool(new,true).unwrap();let start=Instant::now();loop{let r=s.local_tool_result("a",t,new).unwrap();if r.status!="running"{assert_eq!(r.status,"succeeded");break;}assert!(start.elapsed()<Duration::from_secs(3));std::thread::sleep(Duration::from_millis(10));}assert!(!file.exists());std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn owner_pause_survives_ack_and_read_only_still_runs(){
        let(s,a,_)=setup();let t=&a.session_token;let root=std::env::temp_dir().join(format!("steering-pause-{}",Uuid::new_v4()));std::fs::create_dir(&root).unwrap();std::fs::write(root.join("x"),"fixture").unwrap();s.set_project_root("a",Some(&root)).unwrap();
        s.set_mutations_paused("a",true).unwrap();let page=s.inbox_page("a",t,None,32,None,true).unwrap();assert_eq!(page["messages"][0]["kind"],"cancel");let ack=s.ack_inbox("a",t,1).unwrap();assert_eq!(ack["pending"],false);assert_eq!(ack["mutation_gate"],"blocked");
        let op=crate::local_tool::Operation::DeleteFile{path:"x".into()};assert!(s.fixture_local_tool("a",t,"blocked",op.clone()).is_err());
        s.send_user("a","research anyway").unwrap();let (mid,_)=s.fixture_local_tool("a",t,"read",crate::local_tool::Operation::ReadFile{path:"x".into()}).unwrap();s.decide_local_tool(mid,true).unwrap();let start=Instant::now();loop{let r=s.local_tool_result("a",t,mid).unwrap();if r.status!="running"{assert_eq!(r.status,"succeeded");assert_eq!(r.stdout,"fixture");break;}assert!(start.elapsed()<Duration::from_secs(3));std::thread::sleep(Duration::from_millis(10));}
        s.set_mutations_paused("a",false).unwrap();assert!(s.fixture_local_tool("a",t,"still-pending",op.clone()).is_err());s.inbox_page("a",t,None,32,None,true).unwrap();s.ack_inbox("a",t,3).unwrap();assert_eq!(s.inbox_status("a",t).unwrap()["mutation_gate"],"open");assert!(s.fixture_local_tool("a",t,"allowed",op).is_ok());std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn notification_is_event_driven_and_isolated(){
        let(s,a,_)=setup();let t=a.session_token;
        let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {let n=s.notifier();let wake=n.notified();tokio::pin!(wake);wake.as_mut().enable();assert!(!s.authenticated_inbox("a",&t).unwrap().pending());s.send_user("a","wake").unwrap();tokio::time::timeout(Duration::from_millis(100),wake).await.unwrap();assert!(s.authenticated_inbox("a",&t).unwrap().pending());});
    }
}
