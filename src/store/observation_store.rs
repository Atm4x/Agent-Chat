//! Observable local facts, independent of the cloud inference lifecycle.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Observation {
    pub last_contact_unix_ms: Option<i64>,
    pub last_tool: Option<String>,
    pub active_rpcs: usize,
    pub active_local_operations: i64,
    pub pending_local_approvals: i64,
    pub queued_local_operations: i64,
}

pub(crate) struct ContactGuard {
    calls: Arc<Mutex<HashMap<String,usize>>>,
    token: String,
    revision: Arc<std::sync::atomic::AtomicU64>,
}
impl Drop for ContactGuard {
    fn drop(&mut self) {
        let mut calls=self.calls.lock().unwrap();
        if let Some(n)=calls.get_mut(&self.token) {
            *n-=1;
            if *n==0 {calls.remove(&self.token);}
            drop(calls);
            self.revision.fetch_add(1,std::sync::atomic::Ordering::AcqRel);
        }
    }
}
impl Store {
    pub(super) fn init_observation(db:&Connection)->Result<()> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS agent_contact(agent TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE, at_ms INTEGER NOT NULL, tool TEXT NOT NULL); CREATE INDEX IF NOT EXISTS proxy_status_message ON proxy_calls(status,message_id);").map_err(err)
    }
    pub(super) fn record_contact(db:&Connection,id:&str,name:&str)->Result<()> {
        db.execute("INSERT INTO agent_contact(agent,at_ms,tool) VALUES(?1,CAST(unixepoch('subsec')*1000 AS INTEGER),?2) ON CONFLICT(agent) DO UPDATE SET at_ms=excluded.at_ms,tool=excluded.tool",params![id,name]).map_err(err)?;Ok(())
    }
    pub(crate) fn begin_observed_call(&self,id:&str,t:&str,name:&str)->Result<ContactGuard> {
        let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;
        Self::record_contact(&db,id,name)?;
        let mut calls=self.5.lock().unwrap();*calls.entry(t.to_owned()).or_default()+=1;
        drop(calls);
        self.bump_ui_runtime();
        Ok(ContactGuard{calls:self.5.clone(),token:t.to_owned(),revision:self.6.clone()})
    }
    pub(crate) fn observation(&self,id:&str,t:&str)->Result<Observation> {
        let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;
        let contact:Option<(i64,String)>=db.query_row("SELECT at_ms,tool FROM agent_contact WHERE agent=?1",[id],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)?;
        let (running,pending,queued)=db.query_row("SELECT count(CASE WHEN p.status='running' THEN 1 END),count(CASE WHEN p.status='pending' AND p.expires>unixepoch() THEN 1 END),count(CASE WHEN p.status='queued' AND p.expires>unixepoch() THEN 1 END) FROM proxy_calls p JOIN messages m ON m.id=p.message_id WHERE m.agent=?1 AND p.status IN ('running','pending','queued')",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(err)?;
        let calls=self.5.lock().unwrap();
        Ok(Observation{last_contact_unix_ms:contact.as_ref().map(|c|c.0),last_tool:contact.map(|c|c.1),active_rpcs:calls.get(t).copied().unwrap_or(0),active_local_operations:running,pending_local_approvals:pending,queued_local_operations:queued})
    }
}

#[cfg(test)]mod tests {
    use super::*;
    #[test]fn contact_is_authenticated_and_scope_rotation_cannot_inherit_old_rpcs(){
        let path=std::env::temp_dir().join(format!("ac-observe-{}.sqlite3",Uuid::new_v4()));
        let s=Store::open(&path).unwrap();let a=s.connect("a","A",None).unwrap();let b=s.connect("b","B",None).unwrap();
        let before=s.observation("a",&a.session_token).unwrap();assert_eq!(before.last_tool.as_deref(),Some("connect_agent"));
        assert!(s.begin_observed_call("a",&b.session_token,"foreign").is_err());assert_eq!(s.observation("a",&a.session_token).unwrap(),before);
        let one=s.begin_observed_call("a",&a.session_token,"read_inbox").unwrap();let two=s.begin_observed_call("a",&a.session_token,"agent_status").unwrap();
        assert_eq!(s.observation("a",&a.session_token).unwrap().active_rpcs,2);assert_eq!(s.agents().unwrap()[0].observation.active_rpcs,2);assert_eq!(s.observation("b",&b.session_token).unwrap().active_rpcs,0);
        drop(two);assert_eq!(s.observation("a",&a.session_token).unwrap().active_rpcs,1);
        s.set_activity("a",&a.session_token,"thinking","public report",30000).unwrap();assert_eq!(s.activity("a",&a.session_token).unwrap().unwrap().source,"agent_report");
        let resumed=s.connect("a","A",Some(&a.resume_token)).unwrap();assert_eq!(s.observation("a",&resumed.session_token).unwrap().active_rpcs,0);
        let fresh=s.begin_observed_call("a",&resumed.session_token,"get_project_context").unwrap();drop(one);assert_eq!(s.observation("a",&resumed.session_token).unwrap().active_rpcs,1);drop(fresh);
        let last=s.observation("a",&resumed.session_token).unwrap();assert_eq!(last.last_tool.as_deref(),Some("get_project_context"));drop(s);
        let s=Store::open(&path).unwrap();let agent=s.agents().unwrap().remove(0);assert!(!agent.online);assert_eq!(agent.observation,last);assert!(agent.activity.is_none());s.delete_chat("a").unwrap();assert_eq!(s.0.lock().unwrap().query_row("SELECT count(*) FROM agent_contact WHERE agent='a'",[],|r|r.get::<_,i64>(0)).unwrap(),0);drop(s);let _=std::fs::remove_file(path);
    }
}
