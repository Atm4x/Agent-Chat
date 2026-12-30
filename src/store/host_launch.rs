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
}
