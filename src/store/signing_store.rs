use super::*;
use crate::{identity::Evidence,message_signing::Receipt};
impl Store {
    pub fn prune_message_signing(&self){self.3.signing.lock().unwrap().prune(approval::now());}
    pub fn message_signing_grant(&self,id:&str,t:&str)->Result<Option<Evidence>>{
        let db=self.0.lock().unwrap();
        Self::auth(&db,id,t)?;
        Ok(self.3.signing.lock().unwrap().evidence(id,&approval::session_id(t),approval::now()))
    }
    pub fn owner_message_receipt(&self,id:&str,t:&str,message_id:i64)->Result<Option<Receipt>>{
        let db=self.0.lock().unwrap();
        Self::auth(&db,id,t)?;
        Ok(self.3.signing.lock().unwrap().receipt(id,&approval::session_id(t),message_id,approval::now()))
    }
    pub fn local_message_signing_remaining(&self,id:&str)->u64{
        let db=self.0.lock().unwrap();
        let token=db.query_row("SELECT session FROM agents WHERE id=?1",[id],|r|r.get::<_,Option<String>>(0)).ok().flatten();
        token.map(|t|self.3.signing.lock().unwrap().remaining(id,&approval::session_id(&t),approval::now())).unwrap_or(0)
    }
    /// The native owner can stop signing; there is no remote start/stop shortcut.
    pub fn local_stop_message_signing(&self,id:&str){
        let _db=self.0.lock().unwrap();
        self.3.signing.lock().unwrap().stop_agent(id);
        self.2.notify_waiters();
    }
}
