use super::*;
use crate::identity::{self, Evidence, Kind, Record};
impl Store {
    pub(super) fn expire_identity(db:&Connection)->Result<()> {
        db.execute("UPDATE owner_identity SET status='expired',evidence=NULL WHERE status IN ('pending','proof_ready','close_reserved') AND expires<=unixepoch()",[]).map_err(err)?;Ok(())
    }
    pub(super) fn identity_row(db:&Connection,id:&str)->Result<Record>{
        let (r,status,evidence,message):(String,String,Option<String>,Option<String>)=db.query_row("SELECT request,status,evidence,message FROM owner_identity WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional().map_err(err)?.ok_or("Unknown identity request")?;
        Ok(Record{request:from_json(&r)?,status,evidence:evidence.map(|x|from_json(&x)).transpose()?,message})
    }
    pub fn request_identity(&self,id:&str,t:&str,audience:&str,challenge:&str,message_id:Option<i64>)->Result<Record>{
        self.request_bound_identity(id,t,audience,challenge,message_id,None,None,None)
    }
    pub fn request_action_identity(&self,id:&str,t:&str,audience:&str,challenge:&str,message_id:i64,action:identity::LocalAction)->Result<Record>{
        self.request_bound_identity(id,t,audience,challenge,Some(message_id),Some(action),None,None)
    }
    pub fn request_proposal_identity(&self,id:&str,t:&str,audience:&str,challenge:&str,message_id:i64,proposal:identity::Proposal)->Result<Record>{
        self.request_bound_identity(id,t,audience,challenge,Some(message_id),None,Some(proposal),None)
    }
    pub fn request_message_signing(&self,id:&str,t:&str,audience:&str,challenge:&str)->Result<Record>{
        if !self.owner_available(){return Err("Windows Hello desktop unavailable".into())}
        self.request_bound_identity(id,t,audience,challenge,None,None,None,Some(crate::message_signing::PendingKey::new()?))
    }
    pub(super) fn request_bound_identity(&self,id:&str,t:&str,audience:&str,challenge:&str,message_id:Option<i64>,action:Option<identity::LocalAction>,proposal:Option<identity::Proposal>,delegate:Option<crate::message_signing::PendingKey>)->Result<Record>{
        let mut db=self.0.lock().unwrap();let tx=db.transaction().map_err(err)?;Self::auth(&tx,id,t)?;Self::expire_identity(&tx)?;
        let message=if let Some(mid)=message_id {Some(tx.query_row("SELECT text FROM messages WHERE agent=?1 AND role='user' AND id=?2 AND NOT EXISTS(SELECT 1 FROM inbox_entries WHERE message_id=?2 AND kind IN ('workspace_change','permission_decision'))",params![id,mid],|r|r.get::<_,String>(0)).optional().map_err(err)?.ok_or("Unknown user message in this chat")?)}else{None};
        if (message_id.is_some()||delegate.is_some()) && Self::read_pin(&tx)?.is_none(){return Err("Pair the local credential before confirming messages".into())}
        let kind=match (message_id,&message,action,proposal,&delegate){
            (None,None,None,None,Some(key))=>Kind::DelegateMessages{public_key:key.public_key()},
            (Some(message_id),Some(text),None,Some(proposal),None)=>{
                let args_sha256=proposal.args_hash()?;
                Kind::ApproveProposal { message_id, text_sha256:approval::b64(&approval::hash(text.as_bytes())), proposal, args_sha256 }
            },
            (Some(message_id),Some(text),Some(action),None,None)=>Kind::ApproveAction{message_id,text_sha256:approval::b64(&approval::hash(text.as_bytes())),action},
            (Some(message_id),Some(text),None,None,None)=>Kind::ConfirmMessage{message_id,text_sha256:approval::b64(&approval::hash(text.as_bytes()))},
            (None,None,None,None,None)=>Kind::Register,
            _=>return Err("Invalid message/action binding".into()),
        };
        let req=identity::Request::new(audience,challenge,self.device_id(),self.instance_id(),id,t,kind)?;
        let existing:Option<String>=tx.query_row("SELECT id FROM owner_identity WHERE audience=?1 AND challenge=?2",params![audience,challenge],|r|r.get(0)).optional().map_err(err)?;
        if let Some(prior)=existing {let row=Self::identity_row(&tx,&prior)?;if row.request.agent_id!=id||row.request.agent_session_id!=req.agent_session_id||row.request.kind!=req.kind{return Err("Verifier challenge already used".into())}tx.commit().map_err(err)?;return Ok(row)}
        let pending:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM owner_identity WHERE agent=?1 AND status='pending')",[id],|r|r.get(0)).map_err(err)?;if pending{return Err("An identity request is already pending for this chat".into())}
        tx.execute("INSERT INTO owner_identity(id,agent,session_id,audience,challenge,request,expires,status,message) VALUES(?1,?2,?3,?4,?5,?6,?7,'pending',?8)",params![req.request_id,id,req.agent_session_id,audience,challenge,json(&req)?,req.expires_at as i64,message]).map_err(err)?;
        if let Some(key)=delegate {
            let mut s=self.3.signing.lock().unwrap();
            s.stage(&req,key,approval::now())?;
            if let Err(e)=tx.commit().map_err(err){s.cancel(&req.request_id);return Err(e);}
        }else{tx.commit().map_err(err)?;}
        self.2.notify_waiters();
        Ok(Record{request:req,status:"pending".into(),evidence:None,message})
    }
    pub fn reserve_message_close(&self,id:&str,t:&str,rid:&str,receipt:&Evidence)->Result<Record>{
        if !self.owner_available(){return Err("Windows Hello desktop unavailable".into())}
        self.reserve_message_close_inner(id,t,rid,receipt)
    }
    fn reserve_message_close_inner(&self,id:&str,t:&str,rid:&str,receipt:&Evidence)->Result<Record>{
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction().map_err(err)?;
        Self::auth(&tx,id,t)?;
        Self::expire_identity(&tx)?;
        let mut row=Self::identity_row(&tx,rid)?;
        let close=matches!(&row.request.kind,Kind::ApproveAction{action:identity::LocalAction::CloseGracefully{app_instance_id},..} if app_instance_id==self.instance_id());
        if !close||row.status!="proof_ready"||row.request.agent_id!=id||row.request.agent_session_id!=approval::session_id(t)
            ||row.evidence.as_ref()!=Some(receipt){return Err("No unconsumed signed close receipt for this session".into())}
        let pin=Self::read_pin(&tx)?.ok_or("No trusted owner binding")?;
        identity::verify(&row.request,receipt,Some(&pin),approval::now())?;
        let revision=Self::require_steering_clear(&tx,id)?;
        tx.execute("INSERT INTO close_steering(request_id,agent,revision) VALUES(?1,?2,?3)",params![rid,id,revision]).map_err(err)?;
        let n=tx.execute("UPDATE owner_identity SET status='close_reserved' WHERE id=?1 AND status='proof_ready'",[rid]).map_err(err)?;
        if n!=1{return Err("Close already reserved".into())}
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        row.status="close_reserved".into(); row.evidence=None; Ok(row)
    }
    pub fn identity_status(&self,id:&str,t:&str,rid:&str)->Result<Record>{
        let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;Self::expire_identity(&db)?;let mut row=Self::identity_row(&db,rid)?;if row.request.agent_id!=id||row.request.agent_session_id!=approval::session_id(t){return Err("Unknown identity request for this session".into())}if row.status!="proof_ready"{row.evidence=None;}Ok(row)
    }
    pub fn latest_identity(&self,id:&str)->Result<Option<Record>>{
        let db=self.0.lock().unwrap();Self::expire_identity(&db)?;let rid:Option<String>=db.query_row("SELECT id FROM owner_identity WHERE agent=?1 ORDER BY rowid DESC LIMIT 1",[id],|r|r.get(0)).optional().map_err(err)?;
        rid.map(|r|{let mut row=Self::identity_row(&db,&r)?;row.evidence=None;Ok(row)}).transpose()
    }
    pub fn deny_identity(&self,agent:&str,rid:&str)->Result<()> {
        let db=self.0.lock().unwrap();Self::expire_identity(&db)?;let n=db.execute("UPDATE owner_identity SET status='denied',evidence=NULL WHERE id=?1 AND agent=?2 AND status IN ('pending','proof_ready','close_reserved')",params![rid,agent]).map_err(err)?;if n!=1{return Err("Identity request no longer cancellable".into())}self.3.signing.lock().unwrap().cancel(rid);self.2.notify_waiters();Ok(())
    }
    pub fn complete_identity(&self,agent:&str,rid:&str,evidence:&Evidence)->Result<()> {
        if !self.owner_available(){return Err("Windows Hello desktop unavailable".into())}self.complete_identity_inner(agent,rid,evidence)
    }
    pub(super) fn complete_identity_inner(&self,agent:&str,rid:&str,evidence:&Evidence)->Result<()> {
        let mut db=self.0.lock().unwrap();let tx=db.transaction().map_err(err)?;Self::expire_identity(&tx)?;let row=Self::identity_row(&tx,rid)?;
        let token:Option<String>=tx.query_row("SELECT session FROM agents WHERE id=?1",[agent],|r|r.get(0)).optional().map_err(err)?.flatten();
        if row.status!="pending"||row.request.agent_id!=agent||token.as_ref().is_none_or(|t|approval::session_id(t)!=row.request.agent_session_id)||row.request.app_instance_id!=self.instance_id(){return Err("Identity request no longer pending in this session".into())}
        let pin=Self::read_pin(&tx)?;identity::verify(&row.request,evidence,pin.as_ref(),approval::now())?;
        if pin.is_none(){tx.execute("UPDATE owner_config SET pin=?1 WHERE singleton=1",[json(&evidence.pin)?]).map_err(err)?;tx.execute("UPDATE owner_approvals SET status='revoked',proof=NULL,detail='Owner binding changed',updated=unixepoch() WHERE status IN ('pending','authorized','running')",[]).map_err(err)?;}
        let n=tx.execute("UPDATE owner_identity SET status='proof_ready',evidence=?2 WHERE id=?1 AND status='pending'",params![rid,json(evidence)?]).map_err(err)?;if n!=1{return Err("Identity request already completed".into())}
        if matches!(&row.request.kind,Kind::DelegateMessages{..}){
            let mut s=self.3.signing.lock().unwrap();
            s.authorize(evidence,approval::now())?;
            if let Err(e)=tx.commit().map_err(err){s.stop_agent(agent);return Err(e);}
        }else{tx.commit().map_err(err)?;}
        self.2.notify_waiters();Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn typed_action_is_distinct_bound_and_cancellable() {
        let s=Store::open(Path::new(":memory:")).unwrap();
        let a=s.connect("agent","Agent",None).unwrap();
        let (pin,key)=approval::tests::test_key(s.device_id());
        let registration=s.request_identity("agent",&a.session_token,"test",&approval::nonce().unwrap(),None).unwrap();
        s.complete_identity_inner("agent",&registration.request.request_id,&identity::fixture(&registration.request,&pin,&key)).unwrap();
        let close_source=s.send_user("agent","close the app").unwrap();
        s.pull("agent",&a.session_token,0).unwrap();s.acknowledge("agent",&a.session_token,close_source).unwrap();
        let mismatched=identity::LocalAction::CloseGracefully{app_instance_id:uuid::Uuid::new_v4().to_string()};
        assert!(s.request_action_identity("agent",&a.session_token,"test",&approval::nonce().unwrap(),close_source,mismatched).is_err());
        let close=identity::LocalAction::CloseGracefully{app_instance_id:s.instance_id().into()};
        let r=s.request_action_identity("agent",&a.session_token,"test",&approval::nonce().unwrap(),close_source,close).unwrap();
        let ev=identity::fixture(&r.request,&pin,&key);
        s.complete_identity_inner("agent",&r.request.request_id,&ev).unwrap();
        assert_eq!(s.identity_status("agent",&a.session_token,&r.request.request_id).unwrap().evidence,Some(ev));
        assert!(!s.take_close_inner(false).unwrap());
        let signed=s.identity_status("agent",&a.session_token,&r.request.request_id).unwrap().evidence.unwrap();
        assert!(s.reserve_message_close_inner("agent",&a.session_token,&r.request.request_id,&signed).is_ok());
        assert!(s.reserve_message_close_inner("agent",&a.session_token,&r.request.request_id,&signed).is_err());
        assert!(!s.take_close_inner(true).unwrap());
        assert_eq!(s.latest_identity("agent").unwrap().unwrap().status,"close_blocked_by_draft");
        let mid=s.send_user("agent","read status").unwrap();
        let nonce=approval::nonce().unwrap();
        let action=identity::LocalAction::ReadConnectionStatus{scope:identity::StatusScope::ThisAgentSession};
        let r=s.request_action_identity("agent",&a.session_token,"test",&nonce,mid,action.clone()).unwrap();
        assert_eq!(r.request,s.request_action_identity("agent",&a.session_token,"test",&nonce,mid,action).unwrap().request);
        assert!(s.request_identity("agent",&a.session_token,"test",&nonce,Some(mid)).is_err());
        let ev=identity::fixture(&r.request,&pin,&key);
        let mut tampered=ev.clone();
        tampered.request.kind=Kind::ConfirmMessage{message_id:mid,text_sha256:approval::b64(&approval::hash(b"read status"))};
        assert!(s.complete_identity_inner("agent",&r.request.request_id,&tampered).is_err());
        s.deny_identity("agent",&r.request.request_id).unwrap();
        assert!(s.complete_identity_inner("agent",&r.request.request_id,&ev).is_err());
    }
    #[test] fn signed_graceful_close_dispatches_once_in_the_existing_desktop_gate() {
        let s=Store::open(Path::new(":memory:")).unwrap();
        let a=s.connect("agent","Agent",None).unwrap();
        let (pin,key)=approval::tests::test_key(s.device_id());
        let registration=s.request_identity("agent",&a.session_token,"test",&approval::nonce().unwrap(),None).unwrap();
        s.complete_identity_inner("agent",&registration.request.request_id,&identity::fixture(&registration.request,&pin,&key)).unwrap();
        let mid=s.send_user("agent","close the app").unwrap();
        s.pull("agent",&a.session_token,0).unwrap();s.acknowledge("agent",&a.session_token,mid).unwrap();
        let action=identity::LocalAction::CloseGracefully{app_instance_id:s.instance_id().into()};
        let r=s.request_action_identity("agent",&a.session_token,"test",&approval::nonce().unwrap(),mid,action).unwrap();
        let ev=identity::fixture(&r.request,&pin,&key);
        s.complete_identity_inner("agent",&r.request.request_id,&ev).unwrap();
        assert!(!s.take_close_inner(false).unwrap());
        let another=s.connect("other","Other",None).unwrap();
        assert!(s.reserve_message_close_inner("other",&another.session_token,&r.request.request_id,&ev).is_err());
        let mut tampered=ev.clone();tampered.assertion.signature=approval::b64(b"bad");
        assert!(s.reserve_message_close_inner("agent",&a.session_token,&r.request.request_id,&tampered).is_err());
        s.reserve_message_close_inner("agent",&a.session_token,&r.request.request_id,&ev).unwrap();
        assert!(s.identity_status("agent",&a.session_token,&r.request.request_id).unwrap().evidence.is_none());
        assert!(s.take_close_inner(false).unwrap());
        assert!(!s.take_close_inner(false).unwrap());
        assert_eq!(s.latest_identity("agent").unwrap().unwrap().status,"close_dispatched");
        assert!(s.reserve_message_close_inner("agent",&a.session_token,&r.request.request_id,&ev).is_err());
    }
    #[test] fn proposal_is_message_bound_and_never_accepted_by_the_close_executor() {
        let s=Store::open(Path::new(":memory:")).unwrap();
        let a=s.connect("agent","Agent",None).unwrap();
        let (pin,key)=approval::tests::test_key(s.device_id());
        let registration=s.request_identity("agent",&a.session_token,"test",&approval::nonce().unwrap(),None).unwrap();
        s.complete_identity_inner("agent",&registration.request.request_id,&identity::fixture(&registration.request,&pin,&key)).unwrap();
        let text="show the file names";
        let mid=s.send_user("agent",text).unwrap();
        let proposal=identity::Proposal{tool:"library.list".into(),target:"project folder".into(),effect:"Read names only".into(),
            args:[("limit".into(),identity::ProposalArg::Integer(3)),("include_archived".into(),identity::ProposalArg::Flag(false))].into()};
        let mut malformed=proposal.clone();malformed.effect="bad\u{202e}text".into();
        assert!(s.request_proposal_identity("agent",&a.session_token,"test",&approval::nonce().unwrap(),mid,malformed).is_err());
        let r=s.request_proposal_identity("agent",&a.session_token,"test",&approval::nonce().unwrap(),mid,proposal.clone()).unwrap();
        let evidence=identity::fixture(&r.request,&pin,&key);
        let mut changed=evidence.clone();
        if let Kind::ApproveProposal{proposal,..}=&mut changed.request.kind { proposal.target="other folder".into(); }
        assert!(s.complete_identity_inner("agent",&r.request.request_id,&changed).is_err());
        s.complete_identity_inner("agent",&r.request.request_id,&evidence).unwrap();
        assert!(s.reserve_message_close_inner("agent",&a.session_token,&r.request.request_id,&evidence).is_err());
        assert!(!s.take_close_inner(false).unwrap());
        if let Some(path)=std::env::var_os("AGENT_CHAT_TEST_PROPOSAL_FIXTURE") {
            std::fs::write(path,serde_json::to_vec(&serde_json::json!({"evidence":evidence,"fingerprint":pin.fingerprint(),"message":text,"proposal":proposal,"now":approval::now()})).unwrap()).unwrap();
        }
        let resumed=s.connect("agent","Agent",Some(&a.resume_token)).unwrap();
        assert!(s.identity_status("agent",&resumed.session_token,&r.request.request_id).is_err());
        assert_eq!(s.latest_identity("agent").unwrap().unwrap().status,"revoked");
    }
    #[test] fn temporary_message_signatures_follow_native_send_and_fail_closed_on_rotation() {
        let s=Store::open(Path::new(":memory:")).unwrap();
        let a=s.connect("agent","Agent",None).unwrap();
        let b=s.connect("other","Other",None).unwrap();
        let (pin,key)=approval::tests::test_key(s.device_id());
        let registration=s.request_identity("agent",&a.session_token,"test",&approval::nonce().unwrap(),None).unwrap();
        s.complete_identity_inner("agent",&registration.request.request_id,&identity::fixture(&registration.request,&pin,&key)).unwrap();
        let r=s.request_bound_identity("agent",&a.session_token,"test",&approval::nonce().unwrap(),None,None,None,Some(crate::message_signing::PendingKey::new().unwrap())).unwrap();
        let unsigned=s.send_user("agent","before native approval").unwrap();
        assert!(s.owner_message_receipt("agent",&a.session_token,unsigned).unwrap().is_none());
        let evidence=identity::fixture(&r.request,&pin,&key);
        let mut tampered=evidence.clone();tampered.assertion.signature=approval::b64(b"bad");
        assert!(s.complete_identity_inner("agent",&r.request.request_id,&tampered).is_err());
        s.complete_identity_inner("agent",&r.request.request_id,&evidence).unwrap();
        assert!(s.complete_identity_inner("agent",&r.request.request_id,&evidence).is_err());
        assert_eq!(s.message_signing_grant("agent",&a.session_token).unwrap(),Some(evidence.clone()));
        let first="exact text: P·Σ";
        let second="follow-up";
        let m1=s.send_user("agent",first).unwrap();
        let m2=s.send_user("agent",second).unwrap();
        let p1=s.owner_message_receipt("agent",&a.session_token,m1).unwrap().unwrap();
        let p2=s.owner_message_receipt("agent",&a.session_token,m2).unwrap().unwrap();
        assert_eq!((p1.body.sequence,p2.body.sequence),(1,2));
        assert!(s.owner_message_receipt("other",&b.session_token,m1).unwrap().is_none());
        let path_ref=std::env::temp_dir().join("Signed path Σ.zip").to_str().unwrap().to_owned();
        let m3=s.send_user_attachments("agent","",&[path_ref.clone()]).unwrap();
        let q=s.ask_question("agent",&a.session_token,"signed-q","Choose a strategy",vec!["A".into(),"B".into()]).unwrap();
        let m4=s.answer_question("agent",&q.question_id,Some(1),"").unwrap();
        let receipt3=s.owner_message_receipt("agent",&a.session_token,m3).unwrap().unwrap();
        let receipt4=s.owner_message_receipt("agent",&a.session_token,m4).unwrap().unwrap();
        assert_eq!((receipt3.body.sequence,receipt4.body.sequence),(3,4));
        let history=s.history("agent").unwrap();
        let question=history.iter().find(|m|m.id==m4).unwrap().question_answer.clone().unwrap();
        assert_eq!(question.answer,"B");
        let image_path=std::env::temp_dir().join(format!("ac-sign-image-{}.png",Uuid::new_v4()));
        image::RgbImage::from_pixel(2,2,image::Rgb([20,40,60])).save(&image_path).unwrap();
        let m5=s.send_user_image("agent",&s.image_target("agent").unwrap(),&image_path).unwrap();std::fs::remove_file(&image_path).unwrap();
        let image=s.history("agent").unwrap().into_iter().find(|m|m.id==m5).unwrap();
        let receipt5=s.owner_message_receipt("agent",&a.session_token,m5).unwrap().unwrap();assert_eq!(receipt5.body.sequence,5);
        let outgoing=s.send_agent("agent",&a.session_token,"An agent message","agent-test").unwrap();assert!(s.owner_message_receipt("agent",&a.session_token,outgoing).unwrap().is_none());
        // Independent verifier consumes the exact user-visible message fields,
        // not a payload copied from the receipt itself.
        if let Some(path)=std::env::var_os("AGENT_CHAT_TEST_MESSAGE_SIGNING_FIXTURE") {
            std::fs::write(path,serde_json::to_vec(&serde_json::json!({"evidence":evidence,"fingerprint":pin.fingerprint(),
              "messages":[{"id":m1,"text":first,"receipt":p1},{"id":m2,"text":second,"receipt":p2},{"id":m3,"text":"","attachments":[path_ref],"receipt":receipt3},{"id":m4,"text":"B","question_answer":question,"receipt":receipt4},{"id":m5,"text":image.text,"image":image.image,"receipt":receipt5}],"now":approval::now()})).unwrap()).unwrap();
        }
        let resumed=s.connect("agent","Agent",Some(&a.resume_token)).unwrap();
        assert!(s.owner_message_receipt("agent",&a.session_token,m1).is_err());
        assert!(s.owner_message_receipt("agent",&resumed.session_token,m1).unwrap().is_none());
        let r2=s.request_bound_identity("agent",&resumed.session_token,"test",&approval::nonce().unwrap(),None,None,None,Some(crate::message_signing::PendingKey::new().unwrap())).unwrap();
        let e2=identity::fixture(&r2.request,&pin,&key);
        s.complete_identity_inner("agent",&r2.request.request_id,&e2).unwrap();
        s.local_stop_message_signing("agent");
        assert!(s.message_signing_grant("agent",&resumed.session_token).unwrap().is_none());
        let after=s.send_user("agent","after revoke").unwrap();
        assert!(s.owner_message_receipt("agent",&resumed.session_token,after).unwrap().is_none());
    }
    #[test] fn independent_verifier_fixture(){
        let s=Store::open(Path::new(":memory:")).unwrap();let a=s.connect("agent","Agent",None).unwrap();let (pin,key)=approval::tests::test_key(s.device_id());
        let r=s.request_identity("agent",&a.session_token,"controller-test",&approval::nonce().unwrap(),None).unwrap();let ev=identity::fixture(&r.request,&pin,&key);
        s.complete_identity_inner("agent",&r.request.request_id,&ev).unwrap();
        let mid=s.send_user("agent","exact owner text").unwrap();let m=s.request_identity("agent",&a.session_token,"controller-test",&approval::nonce().unwrap(),Some(mid)).unwrap();let mev=identity::fixture(&m.request,&pin,&key);
        if let Some(path)=std::env::var_os("AGENT_CHAT_TEST_IDENTITY_FIXTURE"){std::fs::write(path,serde_json::to_vec(&serde_json::json!({"registration":ev,"confirmation":mev,"fingerprint":pin.fingerprint(),"now":approval::now()})).unwrap()).unwrap();}
    }
    #[test] fn registration_and_message_proofs_are_bound_and_revoked(){
        let s=Store::open(Path::new(":memory:")).unwrap();let a=s.connect("agent","Agent",None).unwrap();let b=s.connect("other","Other",None).unwrap();let (pin,key)=approval::tests::test_key(s.device_id());let challenge=approval::nonce().unwrap();
        let r=s.request_identity("agent",&a.session_token,"controller-1",&challenge,None).unwrap();assert_eq!(r.status,"pending");assert!(r.evidence.is_none());assert!(s.identity_status("other",&b.session_token,&r.request.request_id).is_err());
        let ev=identity::fixture(&r.request,&pin,&key);assert!(identity::verify(&r.request,&ev,None,approval::now()).is_ok());let mut changed=ev.clone();changed.request.audience="controller-2".into();assert!(identity::verify(&changed.request,&changed,None,approval::now()).is_err());
        s.complete_identity_inner("agent",&r.request.request_id,&ev).unwrap();assert_eq!(s.pin().unwrap(),Some(pin.clone()));assert!(s.complete_identity_inner("agent",&r.request.request_id,&ev).is_err());assert_eq!(s.identity_status("agent",&a.session_token,&r.request.request_id).unwrap().evidence,Some(ev));assert!(s.latest_identity("agent").unwrap().unwrap().evidence.is_none());
        let mid=s.send_user("agent","owner text").unwrap();let r=s.request_identity("agent",&a.session_token,"controller-1",&approval::nonce().unwrap(),Some(mid)).unwrap();let ev=identity::fixture(&r.request,&pin,&key);assert!(identity::verify(&r.request,&ev,None,approval::now()).is_err());assert!(identity::verify(&r.request,&ev,Some(&pin),approval::now()).is_ok());let (other,_)=approval::tests::test_key(s.device_id());assert!(identity::verify(&r.request,&ev,Some(&other),approval::now()).is_err());assert!(identity::verify(&r.request,&ev,Some(&pin),r.request.expires_at).is_err());s.disconnect("agent",&a.session_token).unwrap();assert!(s.complete_identity_inner("agent",&r.request.request_id,&ev).is_err());assert_eq!(s.latest_identity("agent").unwrap().unwrap().status,"revoked");
    }
}
