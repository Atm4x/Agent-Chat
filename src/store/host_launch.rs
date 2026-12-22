//! Exact owner-exported handoff coordination, not ambient host or owner identity.
use super::{pool_control as control,pool_store,*};
use serde_json::{json,Value};

impl Store {
    pub(super) fn init_host_launch(db:&Connection)->Result<()> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS pool_launch_host_offers(
          run TEXT PRIMARY KEY REFERENCES pool_runs(id),token_hash TEXT NOT NULL,worker_invitation_hash TEXT NOT NULL,expires_at INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS pool_launch_host_claims(
          run TEXT PRIMARY KEY REFERENCES pool_runs(id),invitation_hash TEXT NOT NULL,claim_id TEXT NOT NULL,
          expires_at INTEGER NOT NULL,host_ref_hash TEXT,claimed_at INTEGER NOT NULL);").map_err(err)
    }
    pub(super) fn prevent_host_claim_reissue(db:&Connection,run:&str)->Result<()> {
        let issued=db.query_row("SELECT EXISTS(SELECT 1 FROM pool_launch_host_claims WHERE run=?1)",[run],|r|r.get::<_,bool>(0)).map_err(err)?;
        if issued{return Err("This exact handoff has a possible host launch. Reconcile it before issuing another invitation".into());}
        Ok(())
    }
    pub(super) fn mint_host_launch_offer_in(db:&Connection,run:&str,worker_invite:&str,expires:i64)->Result<Value>{
        Self::prevent_host_claim_reissue(db,run)?;
        let token=approval::nonce()?;
        db.execute("INSERT INTO pool_launch_host_offers(run,token_hash,worker_invitation_hash,expires_at) VALUES(?1,?2,?3,?4)
            ON CONFLICT(run) DO UPDATE SET token_hash=excluded.token_hash,worker_invitation_hash=excluded.worker_invitation_hash,expires_at=excluded.expires_at",
            params![run,control::hash(&token),control::hash(worker_invite),expires]).map_err(err)?;
        Ok(json!({"host_launch_token":token,"run_id":run,"expires_at":expires,"scope":"exact_host_launch_coordination"}))
    }
    // Applicable only to computer-local authority intentionally exported by an
    // owner action: the launch secret does not carry any project/read authority.
    pub(crate) fn host_launch_handoff(&self,run:&str,token:&str,action:&str,claim:Option<&str>,reference:Option<&str>)->Result<Value>{
        self.require_app_running()?;
        if token.is_empty()||token.len()>128{return Err("Invalid exact launch handoff".into());}
        let hash=control::hash(token);
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let prior=tx.query_row("SELECT claim_id,expires_at,host_ref_hash FROM pool_launch_host_claims
             WHERE run=?1 AND invitation_hash=?2 AND expires_at>unixepoch()",
            params![run,hash],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,Option<String>>(2)?)))
            .optional().map_err(err)?;
        let (phase,model,role,slot,expires,chat)=tx.query_row("SELECT p.phase,p.model,p.role,p.slot,h.expires_at,p.requested_chat FROM pool_runs p
            JOIN pool_launch_host_offers h ON h.run=p.id AND h.token_hash=?2 AND h.expires_at>unixepoch()
            WHERE p.id=?1 AND ((p.invitation_hash=h.worker_invitation_hash AND p.invitation_expires_at>unixepoch()) OR ?3)",
            params![run,hash,prior.is_some()],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,
                r.get::<_,i64>(3)?,r.get::<_,Option<i64>>(4)?,r.get::<_,Option<String>>(5)?))).optional().map_err(err)?.ok_or("Invalid, expired or consumed exact launch handoff")?;
        let valid_claim=claim.filter(|c|Uuid::parse_str(c).is_ok());
        let mut can_start=false;
        let mut recorded=prior.as_ref().is_some_and(|p|p.2.is_some());
        match action {
            "status" if claim.is_none()&&reference.is_none()=>{}
            "claim" if valid_claim.is_some()&&reference.is_none()=>{
                let id=valid_claim.unwrap();
                if let Some((existing,_,_))=prior.as_ref() {
                    if existing!=id{return Err("This exact launch handoff has already been claimed; do not start a second host".into());}
                }else{
                    if !matches!(phase.as_str(),"pending"|"accepted"){return Err("The exact local reservation is no longer waiting for an agent".into());}
                    tx.execute("INSERT INTO pool_launch_host_claims(run,invitation_hash,claim_id,expires_at,claimed_at)
                        VALUES(?1,?2,?3,?4,unixepoch())",params![run,hash,id,expires.ok_or("Invalid handoff expiry")?]).map_err(err)?;
                    pool_store::event(&tx,run,"host_launch.claimed","owner_handoff",None,"Exact launch claimed; no platform effect observed")?;
                    can_start=true;
                }
            }
            "report" if valid_claim.is_some()=>{
                let (existing,_,old)=prior.as_ref().ok_or("This exact handoff has not been claimed")?;
                if Some(existing.as_str())!=valid_claim{return Err("The host report does not match the exact claim".into());}
                let reference=reference.filter(|s|!s.is_empty()&&s.len()<=192&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b"._-:/".contains(&b)))
                    .ok_or("Report only the exact opaque host route, never credentials")?;
                let fingerprint=control::hash(reference);
                if old.as_deref().is_some_and(|prior|prior!=fingerprint){return Err("The host reference conflicts with the exact existing claim".into());}
                if old.is_none() {
                    tx.execute("UPDATE pool_launch_host_claims SET host_ref_hash=?2 WHERE run=?1",params![run,fingerprint]).map_err(err)?;
                    pool_store::event(&tx,run,"host_launch.reported","owner_handoff",None,"Exact host report recorded; not independently verified")?;
                }
                recorded=true;
            }
            _=>return Err("Invalid launch handoff action or fields".into()),
        }
        let next_revision:Option<i64>=chat.as_deref().map(|chat|tx.query_row(
            "SELECT coalesce(max(revision),0)+1 FROM inbox_entries WHERE agent=?1",[chat],|r|r.get(0)))
            .transpose().map_err(err)?;
        let response=json!({"run_id":run,"model":model,"role":role,"slot":slot,"chat_id":chat,
            "device_id":self.device_id(),"next_revision":next_revision,
            "local_phase":phase,"local_mcp_connected":phase=="connected",
            "host_launch_permitted_once":can_start,"host_launch_claimed":can_start||prior.is_some(),
            "host_launch_reported":recorded,"host_report_independently_verified":false});
        tx.commit().map_err(err)?;
        Ok(response)
    }

}
