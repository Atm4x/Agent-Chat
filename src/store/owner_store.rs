//! The local broker owns pending records, the trust pin and atomic state transitions.
use super::*;
impl Store {
    pub fn device_id(&self)->&str{&self.3.device}
    pub fn instance_id(&self)->&str{&self.3.instance}
    pub fn owner_available(&self)->bool{cfg!(windows)&&self.3.desktop}
    pub fn pin(&self)->Result<Option<Pin>>{Self::read_pin(&self.0.lock().unwrap())}
    pub(super) fn read_pin(db:&Connection)->Result<Option<Pin>>{
        let p:Option<String>=db.query_row("SELECT pin FROM owner_config WHERE singleton=1",[],|r|r.get(0)).map_err(err)?;
        p.map(|x|from_json(&x)).transpose()
    }
    /// Local GUI only. Initial registration must first prove possession in the native platform adapter.
    pub fn install_pin(&self,pin:&Pin)->Result<()> {
        if !self.owner_available(){return Err("Windows Hello desktop unavailable".into())}
        self.install_pin_inner(pin)
    }
    fn install_pin_inner(&self,pin:&Pin)->Result<()> {
        pin.validate()?;if pin.device_id!=self.device_id(){return Err("Wrong device".into())}
        let mut db=self.0.lock().unwrap();let tx=db.transaction().map_err(err)?;
        if Self::read_pin(&tx)?.is_some(){return Err("Revoke the existing binding first".into())}
        tx.execute("UPDATE owner_config SET pin=?1 WHERE singleton=1",[json(pin)?]).map_err(err)?;
        tx.execute("UPDATE owner_approvals SET status='revoked',proof=NULL,detail='Owner binding changed',updated=unixepoch() WHERE status IN ('pending','authorized','running')",[]).map_err(err)?;
        tx.commit().map_err(err)?;self.3.signing.lock().unwrap().clear();self.2.notify_waiters();Ok(())
    }
    pub fn revoke_pin(&self,pin:&Pin,challenge:&str,assertion:&approval::Assertion)->Result<()> {
        if !self.owner_available(){return Err("Windows Hello desktop unavailable".into())}
        let mut db=self.0.lock().unwrap();let tx=db.transaction().map_err(err)?;
        if Self::read_pin(&tx)?.as_ref()!=Some(pin){return Err("Owner binding changed".into())}
        approval::verify_assertion(pin,challenge,assertion)?;
        tx.execute("UPDATE owner_config SET pin=NULL WHERE singleton=1",[]).map_err(err)?;
        tx.execute("DELETE FROM pool_device_lease",[]).map_err(err)?;
        Self::cancel_managed_writes(&tx,None,"Windows Hello credential revoked")?;
        tx.execute("UPDATE owner_identity SET status='revoked',evidence=NULL WHERE status IN ('pending','proof_ready','close_reserved')",[]).map_err(err)?;
        tx.execute("UPDATE owner_approvals SET status='revoked',proof=NULL,detail='Owner binding revoked',updated=unixepoch() WHERE status IN ('pending','authorized','running')",[]).map_err(err)?;
        tx.commit().map_err(err)?;self.3.signing.lock().unwrap().clear();self.2.notify_waiters();Ok(())
    }
    pub(super) fn revoke_agent(db:&Connection,id:&str,detail:&str)->Result<()> {
        db.execute("UPDATE owner_identity SET status='revoked',evidence=NULL WHERE agent=?1 AND status IN ('pending','proof_ready','close_reserved')",[id]).map_err(err)?;
        db.execute("UPDATE owner_approvals SET status='revoked',proof=NULL,detail=?2,updated=unixepoch() WHERE agent=?1 AND status IN ('pending','authorized','running')",params![id,detail]).map_err(err)?;Ok(())
    }
    fn expire(db:&Connection)->Result<()> {
        db.execute("UPDATE owner_approvals SET status='expired',proof=NULL,detail='Approval deadline passed',updated=unixepoch() WHERE status IN ('pending','authorized','running') AND expires<=unixepoch()",[]).map_err(err)?;Ok(())
    }
    fn read_row(db:&Connection,id:&str)->Result<Approval>{
        let (req,status,proof,detail):(String,String,Option<String>,String)=db.query_row("SELECT request,status,proof,detail FROM owner_approvals WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional().map_err(err)?.ok_or("Unknown approval")?;
        Ok(Approval{request:from_json(&req)?,status,proof:proof.map(|p|from_json(&p)).transpose()?,detail})
    }
    fn require_request(db:&Connection,agent:&str,token:&str,id:&str)->Result<Approval>{
        Self::auth(db,agent,token)?;
        let matches:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM owner_approvals WHERE id=?1 AND agent=?2 AND session_id=?3)",params![id,agent,approval::session_id(token)],|r|r.get(0)).map_err(err)?;
        if !matches{return Err("Unknown approval for this session".into())}Self::read_row(db,id)
    }
    pub fn approval_capabilities(&self,id:&str,t:&str)->Result<serde_json::Value>{
        let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;
        Ok(serde_json::json!({"device_id":self.device_id(),"app_instance_id":self.instance_id(),"native_available":self.owner_available(),"paired":Self::read_pin(&db)?.is_some(),"supported_actions":["agent_chat.close_gracefully"],"external_identity_protocol":"agent-chat/external-owner/v1","external_registration":"verifier must pin independently; no platform authorization","scope":"Agent Chat local broker only; no Dot/platform authorization"}))
    }
    pub fn request_approval(&self,id:&str,t:&str,action:Action)->Result<Approval>{
        if action.instance()!=self.instance_id(){return Err("Action must target the current Agent Chat instance".into())}
        let mut db=self.0.lock().unwrap();let tx=db.transaction().map_err(err)?;Self::auth(&tx,id,t)?;Self::expire(&tx)?;
        let prior:Option<String>=tx.query_row("SELECT id FROM owner_approvals WHERE agent=?1 AND session_id=?2 AND status IN ('pending','authorized','running','dispatched') ORDER BY updated DESC LIMIT 1",params![id,approval::session_id(t)],|r|r.get(0)).optional().map_err(err)?;
        if let Some(prior)=prior {let row=Self::read_row(&tx,&prior)?;tx.commit().map_err(err)?;return Ok(row)}
        let req=Request::new(self.device_id(),t,action)?;
        tx.execute("INSERT INTO owner_approvals(id,agent,session_id,request,expires,status,detail,updated) VALUES(?1,?2,?3,?4,?5,'pending','Waiting for explicit owner approval',unixepoch())",params![req.request_id,id,req.agent_session_id,json(&req)?,i64::try_from(req.expires_at).map_err(|_|"Expiry out of range")?]).map_err(err)?;
        tx.commit().map_err(err)?;self.2.notify_waiters();Ok(Approval{request:req,status:"pending".into(),proof:None,detail:"Waiting for explicit owner approval".into()})
    }
    pub fn approval_status(&self,id:&str,t:&str,request_id:&str)->Result<Approval>{let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;Self::expire(&db)?;Self::require_request(&db,id,t,request_id)}
    pub fn latest_approval(&self,id:&str)->Result<Option<Approval>>{
        let db=self.0.lock().unwrap();Self::expire(&db)?;
        let aid:Option<String>=db.query_row("SELECT id FROM owner_approvals WHERE agent=?1 ORDER BY rowid DESC LIMIT 1",[id],|r|r.get(0)).optional().map_err(err)?;
        aid.map(|a|Self::read_row(&db,&a)).transpose()
    }
    pub fn deny_approval(&self,agent:&str,request_id:&str)->Result<()> {
        let db=self.0.lock().unwrap();Self::expire(&db)?;
        let n=db.execute("UPDATE owner_approvals SET status=CASE WHEN status='pending' THEN 'denied' ELSE 'revoked' END,proof=NULL,detail='Cancelled by owner',updated=unixepoch() WHERE id=?1 AND agent=?2 AND status IN ('pending','authorized','running')",params![request_id,agent]).map_err(err)?;
        if n!=1{return Err("Request is no longer cancellable".into())}self.2.notify_waiters();Ok(())
    }
    pub fn approve(&self,agent:&str,request_id:&str,proof:&Proof)->Result<Approval>{
        if !self.owner_available(){return Err("Windows Hello desktop unavailable".into())}
        self.approve_inner(agent,request_id,proof)
    }
    fn approve_inner(&self,agent:&str,request_id:&str,proof:&Proof)->Result<Approval>{
        let mut db=self.0.lock().unwrap();let tx=db.transaction().map_err(err)?;Self::expire(&tx)?;
        let pin=Self::read_pin(&tx)?.ok_or("No trusted owner binding")?;
        let row=Self::read_row(&tx,request_id)?;
        if row.status!="pending"||row.request.action.instance()!=self.instance_id(){return Err("Approval is not pending for this instance".into())}
        let session:Option<String>=tx.query_row("SELECT session FROM agents WHERE id=?1",[agent],|r|r.get(0)).optional().map_err(err)?.flatten();
        let token=session.ok_or("Agent disconnected")?;
        Self::require_request(&tx,agent,&token,request_id)?;
        approval::verify(&pin,&row.request,proof,approval::now())?;
        let n=tx.execute("UPDATE owner_approvals SET status='authorized',proof=?2,detail='Verified owner assertion',updated=unixepoch() WHERE id=?1 AND status='pending'",params![request_id,json(proof)?]).map_err(err)?;
        if n!=1{return Err("Approval already consumed or revoked".into())}
        let out=Self::read_row(&tx,request_id)?;tx.commit().map_err(err)?;self.2.notify_waiters();Ok(out)
    }
    /// Authenticated agent may reserve the one exact approved action. No assertion or key input is accepted here.
    pub fn reserve_close(&self,id:&str,t:&str,request_id:&str)->Result<Approval>{
        if !self.owner_available(){return Err("Windows Hello desktop unavailable".into())}
        self.reserve_inner(id,t,request_id)
    }
    fn reserve_inner(&self,id:&str,t:&str,request_id:&str)->Result<Approval>{
        let mut db=self.0.lock().unwrap();let tx=db.transaction().map_err(err)?;Self::expire(&tx)?;
        let row=Self::require_request(&tx,id,t,request_id)?;
        if row.status!="authorized"||row.request.action.instance()!=self.instance_id(){return Err("No unconsumed owner authorization".into())}
        let pin=Self::read_pin(&tx)?.ok_or("No trusted owner binding")?;
        approval::verify(&pin,&row.request,row.proof.as_ref().ok_or("Missing proof")?,approval::now())?;
        let revision=Self::require_steering_clear(&tx,id)?;
        tx.execute("INSERT INTO close_steering(request_id,agent,revision) VALUES(?1,?2,?3)",params![request_id,id,revision]).map_err(err)?;
        let n=tx.execute("UPDATE owner_approvals SET status='running',detail='Reserved once; awaiting local desktop',updated=unixepoch() WHERE id=?1 AND status='authorized'",[request_id]).map_err(err)?;
        if n!=1{return Err("Approval already reserved".into())}
        let out=Self::read_row(&tx,request_id)?;tx.commit().map_err(err)?;self.2.notify_waiters();Ok(out)
    }
    /// GUI alone consumes a reserved action, checking current session and exact proof again.
    pub fn take_close(&self,has_unsaved_drafts:bool)->Result<bool>{
        if !self.owner_available(){return Ok(false)}
        self.take_close_inner(has_unsaved_drafts)
    }
    pub(super) fn take_close_inner(&self,has_unsaved_drafts:bool)->Result<bool>{
        let mut db=self.0.lock().unwrap();let tx=db.transaction().map_err(err)?;Self::expire(&tx)?;
        let candidate:Option<(String,String)>=tx.query_row("SELECT id,agent FROM owner_approvals WHERE status='running' ORDER BY rowid LIMIT 1",[],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)?;
        let external:Option<(String,String)>=if candidate.is_none(){
            Self::expire_identity(&tx)?;
            tx.query_row("SELECT id,agent FROM owner_identity WHERE status='close_reserved' ORDER BY rowid LIMIT 1",[],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)?
        }else{None};
        let signed=external.is_some();
        let Some((request_id,agent))=candidate.or(external) else {tx.commit().map_err(err)?;return Ok(false)};
        let current:Option<String>=tx.query_row("SELECT session FROM agents WHERE id=?1",[&agent],|r|r.get(0)).optional().map_err(err)?.flatten();
        let pin=Self::read_pin(&tx)?;
        let valid=if signed {
            let row=Self::identity_row(&tx,&request_id)?;
            matches!(&row.request.kind,crate::identity::Kind::ApproveAction{action:crate::identity::LocalAction::CloseGracefully{app_instance_id},..} if app_instance_id==self.instance_id())
                &&current.as_ref().is_some_and(|s|approval::session_id(s)==row.request.agent_session_id)
                &&pin.as_ref().is_some_and(|pin|row.evidence.as_ref().is_some_and(|receipt|crate::identity::verify(&row.request,receipt,Some(pin),approval::now()).is_ok()))
        }else{
            let row=Self::read_row(&tx,&request_id)?;
            current.as_ref().is_some_and(|s|approval::session_id(s)==row.request.agent_session_id)&&row.request.action.instance()==self.instance_id()&&pin.as_ref().is_some_and(|pin|row.proof.as_ref().is_some_and(|proof|approval::verify(pin,&row.request,proof,approval::now()).is_ok()))
        };
        let steering=Self::inbox_state(&tx,&agent)?;
        let reserved:Option<i64>=tx.query_row("SELECT revision FROM close_steering WHERE request_id=?1 AND agent=?2",params![request_id,agent],|r|r.get(0)).optional().map_err(err)?;
        let stale=steering.gate_blocked()||reserved!=Some(steering.inbox_revision);
        if !valid||has_unsaved_drafts||stale{
            if signed {
                tx.execute("UPDATE owner_identity SET status=?2,evidence=NULL WHERE id=?1 AND status='close_reserved'",params![request_id,if has_unsaved_drafts{"close_blocked_by_draft"}else{"revoked"}]).map_err(err)?;
            }else{
                tx.execute("UPDATE owner_approvals SET status='failed',proof=NULL,detail=?2,updated=unixepoch() WHERE id=?1",params![request_id,if has_unsaved_drafts{"Unsaved drafts; no close"}else if stale{"Steering changed; no close"}else{"Authorization/session invalid; no close"}]).map_err(err)?;
            }
            tx.commit().map_err(err)?;self.2.notify_waiters();return Ok(false)
        }
        // Record dispatch before requesting close. A crash here is unknown, never automatically repeated.
        if signed {
            tx.execute("UPDATE owner_identity SET status='close_dispatched',evidence=NULL WHERE id=?1 AND status='close_reserved'",[&request_id]).map_err(err)?;
        }else{
            tx.execute("UPDATE owner_approvals SET status='dispatched',proof=NULL,detail='Graceful close requested; external exit not verified',updated=unixepoch() WHERE id=?1 AND status='running'",[&request_id]).map_err(err)?;
        }
        tx.execute("UPDATE owner_identity SET status='revoked',evidence=NULL WHERE status IN ('pending','proof_ready','close_reserved')",[]).map_err(err)?;
        Self::audit(&tx,&agent,"app.shutdown_authorized",None,None,"No host stop verified")?;
        tx.execute("UPDATE owner_approvals SET status='revoked',proof=NULL,detail='Application closing',updated=unixepoch() WHERE status IN ('pending','authorized','running')",[]).map_err(err)?;
        tx.commit().map_err(err)?;self.begin_app_shutdown();Ok(true)
    }
    pub fn finish_exit(&self)->Result<()> {
        // Do not wait indefinitely for an in-flight local job during shutdown.
        // On restart init invalidates previous credentials and pending approvals.
        let Ok(mut db)=self.0.try_lock() else{return Ok(());};
        let tx=db.transaction().map_err(err)?;
        Self::disconnect_all_agent_passes(&tx)?;
        tx.execute("UPDATE agents SET session=NULL",[]).map_err(err)?;
        tx.execute("UPDATE owner_approvals SET status='unknown',proof=NULL,detail='Native window loop returned; external process exit not verified',updated=unixepoch() WHERE status='dispatched'",[]).map_err(err)?;
        tx.commit().map_err(err)?;Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn setup_at(path:&Path)->(Store,Credentials,Request,Proof){
        let s=Store::open(path).unwrap();let a=s.connect("test","Test",None).unwrap();
        let(pin,key)=approval::tests::test_key(s.device_id());s.install_pin_inner(&pin).unwrap();
        let row=s.request_approval("test",&a.session_token,Action::CloseGracefully{app_instance_id:s.instance_id().into()}).unwrap();
        let proof=approval::tests::sign_fixture(&row.request,&pin,&key);(s,a,row.request,proof)
    }
    fn setup()->(Store,Credentials,Request,Proof){setup_at(Path::new(":memory:"))}
    #[test]
    #[cfg(windows)]
    fn synthetic_owner_binding_revoke_requires_valid_exact_assertion(){
        let store=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let (pin,key)=approval::tests::test_key(store.device_id());
        store.install_pin(&pin).unwrap();
        let challenge=approval::nonce().unwrap();
        let client=approval::client_data("webauthn.get",&challenge);
        let mut data=approval::hash(approval::RP_ID.as_bytes()).to_vec();data.extend([5,0,0,0,0]);
        let mut signed=data.clone();signed.extend(approval::hash(&client));
        let sig=key.sign(&ring::rand::SystemRandom::new(),&signed).unwrap();
        let proof=approval::Assertion{credential_id:pin.credential_id.clone(),authenticator_data:approval::b64(&data),client_data_json:approval::b64(&client),signature:approval::b64(sig.as_ref())};
        assert!(store.revoke_pin(&pin,&approval::nonce().unwrap(),&proof).is_err());
        assert_eq!(store.pin().unwrap(),Some(pin.clone()));
        store.revoke_pin(&pin,&challenge,&proof).unwrap();
        assert_eq!(store.pin().unwrap(),None);
        assert!(store.revoke_pin(&pin,&challenge,&proof).is_err());
    }
    #[test] fn concurrent_reservation_and_restart_fail_closed(){
        let dir=std::env::temp_dir().join(format!("agent-v5-test-{}",Uuid::new_v4()));std::fs::create_dir(&dir).unwrap();let path=dir.join("state.sqlite3");
        let(s,a,r,p)=setup_at(&path);s.approve_inner("test",&r.request_id,&p).unwrap();
        let wins=std::thread::scope(|scope|{let a1=scope.spawn(||s.reserve_inner("test",&a.session_token,&r.request_id).is_ok());let a2=scope.spawn(||s.reserve_inner("test",&a.session_token,&r.request_id).is_ok());a1.join().unwrap() as u8+a2.join().unwrap() as u8});assert_eq!(wins,1);
        drop(s);let s=Store::open(&path).unwrap();assert_eq!(s.latest_approval("test").unwrap().unwrap().status,"unknown");assert!(!s.take_close_inner(false).unwrap());let a=s.connect("test","Test",Some(&a.resume_token)).unwrap();assert!(s.reserve_inner("test",&a.session_token,&r.request_id).is_err());drop(s);std::fs::remove_dir_all(dir).unwrap();
    }
    #[test] fn old_database_is_backed_up_before_migration(){
        let dir=std::env::temp_dir().join(format!("agent-v5-migration-{}",Uuid::new_v4()));std::fs::create_dir(&dir).unwrap();let path=dir.join("state.sqlite3");
        let db=Connection::open(&path).unwrap();db.execute_batch("CREATE TABLE agents(id TEXT PRIMARY KEY,name TEXT NOT NULL,resume TEXT NOT NULL,session TEXT,seen INTEGER NOT NULL DEFAULT 0); CREATE TABLE messages(id INTEGER PRIMARY KEY AUTOINCREMENT,agent TEXT NOT NULL REFERENCES agents(id),role TEXT NOT NULL,text TEXT NOT NULL,request_id TEXT NOT NULL,UNIQUE(agent,role,request_id)); INSERT INTO agents VALUES('old','Old','resume',NULL,0); INSERT INTO messages(agent,role,text,request_id) VALUES('old','agent','saved message','old-msg');").unwrap();drop(db);
        let s=Store::open(&path).unwrap();assert_eq!(s.history("old").unwrap()[0].text,"saved message");assert!(s.pin().unwrap().is_none());assert!(s.latest_approval("old").unwrap().is_none());let backup=std::fs::read_dir(&dir).unwrap().filter_map(|x|x.ok()).map(|x|x.path()).find(|x|x.to_string_lossy().contains("pre-v05")).unwrap();let db=Connection::open(backup).unwrap();assert_eq!(db.query_row("SELECT text FROM messages",[],|r|r.get::<_,String>(0)).unwrap(),"saved message");drop(db);drop(s);std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]fn no_text_authority_and_once(){let(s,a,r,p)=setup();s.send_agent("test",&a.session_token,"approved=true","fake").unwrap();assert!(s.reserve_inner("test",&a.session_token,&r.request_id).is_err());assert!(s.approve_inner("test",&r.request_id,&p).is_ok());assert!(s.approve_inner("test",&r.request_id,&p).is_err());let b=s.connect("other","Other",None).unwrap();assert!(s.reserve_inner("other",&b.session_token,&r.request_id).is_err());assert!(s.reserve_inner("test",&a.session_token,&r.request_id).is_ok());assert!(s.reserve_inner("test",&a.session_token,&r.request_id).is_err());assert!(s.take_close_inner(false).unwrap());assert!(!s.take_close_inner(false).unwrap());assert_eq!(s.latest_approval("test").unwrap().unwrap().status,"dispatched");}
    #[test]fn disconnect_and_draft_revoke(){let(s,a,r,p)=setup();s.approve_inner("test",&r.request_id,&p).unwrap();s.reserve_inner("test",&a.session_token,&r.request_id).unwrap();assert!(!s.take_close_inner(true).unwrap());assert_eq!(s.latest_approval("test").unwrap().unwrap().status,"failed");let row=s.request_approval("test",&a.session_token,Action::CloseGracefully{app_instance_id:s.instance_id().into()}).unwrap();s.disconnect("test",&a.session_token).unwrap();assert_eq!(s.latest_approval("test").unwrap().unwrap().status,"revoked");assert!(s.approval_status("test",&a.session_token,&row.request.request_id).is_err());assert_eq!(s.agents().unwrap().len(),1);s.delete_chat("test").unwrap();assert!(s.agents().unwrap().is_empty());}
}
