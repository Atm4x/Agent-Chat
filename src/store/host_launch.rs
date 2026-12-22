//! Exact owner-exported handoff coordination, not ambient host or owner identity.
use super::{pool_control as control,pool_store,*};
use serde_json::{json,Value};

impl Store {
    pub(super) fn init_host_launch(db:&Connection)->Result<()> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS pool_launch_host_offers(
          run TEXT PRIMARY KEY REFERENCES pool_runs(id),token_hash TEXT NOT NULL,worker_invitation_hash TEXT NOT NULL,expires_at INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS pool_launch_host_claims(
          run TEXT PRIMARY KEY REFERENCES pool_runs(id),invitation_hash TEXT NOT NULL,claim_id TEXT NOT NULL,
          expires_at INTEGER NOT NULL,host_ref_hash TEXT,claimed_at INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS pool_host_dot_senders(
          run TEXT PRIMARY KEY REFERENCES pool_launch_host_claims(run),chat TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
          claim_id TEXT NOT NULL,public_key TEXT NOT NULL,expires_at INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS pool_host_dot_messages(
          message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,run TEXT NOT NULL REFERENCES pool_host_dot_senders(run),
          request_id TEXT NOT NULL,nonce TEXT NOT NULL,public_key TEXT NOT NULL,envelope TEXT NOT NULL,signature TEXT NOT NULL,
          UNIQUE(run,request_id),UNIQUE(run,nonce));
        CREATE TABLE IF NOT EXISTS pool_dot_task_scope(
          message_id INTEGER PRIMARY KEY REFERENCES pool_host_dot_messages(message_id) ON DELETE CASCADE,
          grant_id TEXT NOT NULL REFERENCES pool_dot_access_grants(id), assignment TEXT NOT NULL REFERENCES pool_assignments(id),
          root TEXT NOT NULL, execution_epoch INTEGER NOT NULL, write_epoch INTEGER NOT NULL, revision INTEGER NOT NULL,
          accepted_at INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS pool_app_dot_messages(
          message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
          run TEXT NOT NULL REFERENCES pool_runs(id),request_id TEXT NOT NULL,nonce TEXT NOT NULL,
          public_key TEXT NOT NULL,envelope TEXT NOT NULL,signature TEXT NOT NULL,
          UNIQUE(run,request_id),UNIQUE(run,nonce));
        CREATE TABLE IF NOT EXISTS pool_app_dot_task_scope(
          message_id INTEGER PRIMARY KEY REFERENCES pool_app_dot_messages(message_id) ON DELETE CASCADE,
          grant_id TEXT NOT NULL REFERENCES pool_dot_access_grants(id), assignment TEXT NOT NULL REFERENCES pool_assignments(id),
          root TEXT NOT NULL, execution_epoch INTEGER NOT NULL, write_epoch INTEGER NOT NULL, revision INTEGER NOT NULL,
          accepted_at INTEGER NOT NULL);
        DROP VIEW IF EXISTS pool_any_dot_messages;
        CREATE VIEW pool_any_dot_messages AS SELECT * FROM pool_host_dot_messages UNION ALL SELECT * FROM pool_app_dot_messages;
        DROP VIEW IF EXISTS pool_any_dot_task_scope;
        CREATE VIEW pool_any_dot_task_scope AS SELECT * FROM pool_dot_task_scope UNION ALL SELECT * FROM pool_app_dot_task_scope;
        DROP VIEW IF EXISTS pool_host_dot_live;
        CREATE VIEW pool_host_dot_live AS SELECT s.* FROM pool_host_dot_senders s JOIN pool_chats c ON c.id=s.chat
          WHERE c.archived=0 AND s.expires_at>unixepoch() AND NOT EXISTS(SELECT 1 FROM pool_historical_escrows e WHERE e.run_id=s.run) AND NOT EXISTS(SELECT 1 FROM pool_native_dot_runs n WHERE n.run=s.run
            AND NOT EXISTS(SELECT 1 FROM pool_dot_access_grants_live g WHERE g.id=n.grant_id AND (EXISTS(SELECT 1 FROM pool_dot_app_admin a WHERE a.id=g.id) OR g.chat=s.chat
              OR EXISTS(SELECT 1 FROM pool_native_dot_chats d LEFT JOIN chat_projects cp ON cp.agent=d.chat
                        WHERE d.chat=s.chat AND d.grant_id=g.id AND cp.root IS g.workspace_root))))
          AND NOT EXISTS(SELECT 1 FROM pool_admin_dot_senders a JOIN pool_dot_access_grants_live g ON g.id=a.grant_id
                    WHERE a.run=s.run)
          UNION ALL
          SELECT a.run,a.chat,a.claim_id,g.public_key,g.expires_at FROM pool_admin_dot_senders a
          JOIN pool_dot_app_admin d ON d.id=a.grant_id JOIN pool_dot_access_grants_live g ON g.id=d.id
          JOIN pool_chats c ON c.id=a.chat AND c.archived=0 WHERE NOT EXISTS(SELECT 1 FROM pool_historical_escrows e WHERE e.run_id=a.run AND e.consumed_at IS NULL);
        DROP VIEW IF EXISTS pool_active_dot_task_grants;
        CREATE VIEW pool_active_dot_task_grants AS
          SELECT s.run,s.claim_id,n.grant_id FROM pool_host_dot_live s JOIN pool_native_dot_runs n ON n.run=s.run AND n.claim_id=s.claim_id
          UNION ALL SELECT s.run,s.claim_id,a.grant_id FROM pool_host_dot_live s JOIN pool_admin_dot_senders a ON a.run=s.run AND a.claim_id=s.claim_id;
        DROP VIEW IF EXISTS pool_dot_suppressed;
        CREATE VIEW pool_dot_suppressed AS
          SELECT q.message_id FROM pool_dot_queue q WHERE q.message_id IS NOT NULL
          AND NOT EXISTS(SELECT 1 FROM pool_dot_grants_live g WHERE g.id=q.grant_id)
          AND NOT EXISTS(SELECT 1 FROM agent_receipts r WHERE r.message_id=q.message_id)
          UNION ALL SELECT q.message_id FROM pool_any_dot_messages q WHERE
          (NOT EXISTS(SELECT 1 FROM pool_host_dot_live s WHERE s.run=q.run AND s.claim_id=json_extract(q.envelope,'$.claim_id'))
             OR coalesce(json_extract(q.envelope,'$.expires_at'),0)<=unixepoch())
          AND NOT EXISTS(SELECT 1 FROM agent_receipts r WHERE r.message_id=q.message_id);").map_err(err)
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
                    // This route must not weaken grandfathered lifecycle
                    // reservations, even if somebody hands it their token.
                    Self::prevent_duplicate_lifecycle_launch(&tx,run)?;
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

    pub(crate) fn bind_host_dot_sender(&self,run:&str,token:&str,claim:&str,key:&str)->Result<Value>{
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD,Engine as _};
        self.require_app_running()?;
        let decoded=URL_SAFE_NO_PAD.decode(key).map_err(|_|"Invalid Ed25519 public key")?;
        if decoded.len()!=32||URL_SAFE_NO_PAD.encode(&decoded)!=key||token.len()>128||Uuid::parse_str(claim).is_err(){
            return Err("Invalid exact claim or Ed25519 public key".into());
        }
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let (chat,expires):(String,i64)=tx.query_row("SELECT p.requested_chat,c.expires_at FROM pool_launch_host_claims c
             JOIN pool_runs p ON p.id=c.run AND p.phase='connected' AND p.role='worker'
             JOIN pool_chats h ON h.id=p.requested_chat AND h.archived=0
             WHERE c.run=?1 AND c.invitation_hash=?2 AND c.claim_id=?3 AND c.expires_at>unixepoch()",
            params![run,control::hash(token),claim],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)?
            .ok_or("Bind a Dot public key only after the exact approved Worker connects")?;
        if pool_store::pool_assignment(&tx,run)?.as_ref().is_some_and(|a|a.chat_id!=chat) {
            return Err("The approved Worker is assigned to another chat".into());
        }
        if let Some(old)=tx.query_row("SELECT public_key FROM pool_host_dot_senders WHERE run=?1",[run],|r|r.get::<_,String>(0)).optional().map_err(err)? {
            if old!=key{return Err("This exact owner-approved handoff already bound a different public key".into());}
        }else{
            tx.execute("INSERT INTO pool_host_dot_senders(run,chat,claim_id,public_key,expires_at) VALUES(?1,?2,?3,?4,?5)",
                params![run,chat,claim,key,expires]).map_err(err)?;
            pool_store::event(&tx,run,"dot_sender.bound","owner_handoff",Some(&chat),"Public key pinned to exact owner-exported handoff")?;
        }
        let revision:i64=tx.query_row("SELECT coalesce(max(revision),0)+1 FROM inbox_entries WHERE agent=?1",[&chat],|r|r.get(0)).map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(json!({"chat_id":chat,"run_id":run,"device_id":self.device_id(),"claim_id":claim,
                  "next_revision":revision,"expires_at":expires,"owner_signed":false}))
    }
    pub(crate) fn send_host_dot_signed(&self,e:&crate::dot_signature::Envelope,signature:&str,text:&str)->Result<Value>{
        self.require_app_running()?;
        if e.device_id!=self.device_id()||text.trim().is_empty()||text.len()>16_384||text.contains('\0'){
            return Err("Invalid Dot instruction or destination instance".into());
        }
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let (key,expires):(String,i64)=tx.query_row("SELECT public_key,expires_at FROM pool_host_dot_live
             WHERE run=?1 AND chat=?2 AND claim_id=?3",params![e.run_id,e.chat_id,e.claim_id],|r|Ok((r.get(0)?,r.get(1)?)))
             .optional().map_err(err)?.ok_or("No active owner-exported public-key binding for this exact route")?;
        let now=approval::now() as i64;
        if e.expires_at<=now||e.expires_at>expires.min(now+300){
            return Err("The signed Dot instruction is expired or extends beyond the handoff".into());
        }
        crate::dot_signature::verify(&key,signature,e,text)?;
        let encoded=json(e)?;
        if let Some((mid,prior,prior_sig))=tx.query_row("SELECT message_id,envelope,signature FROM pool_any_dot_messages
            WHERE run=?1 AND request_id=?2",params![e.run_id,e.request_id],
            |r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).optional().map_err(err)? {
            if prior!=encoded||prior_sig!=signature{return Err("This signed Dot request ID is bound to another instruction".into());}
            return Ok(json!({"message_id":mid,"author":"Dot","owner_signed":false,"idempotent":true}));
        }
        let rev:i64=tx.query_row("SELECT coalesce(max(revision),0)+1 FROM inbox_entries WHERE agent=?1",
            [&e.chat_id],|r|r.get(0)).map_err(err)?;
        if rev!=e.revision{return Err("STEERING_REQUIRED: the signed Dot revision is not current".into());}
        let application_route=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_admin_dot_senders WHERE run=?1 AND claim_id=?2)",
            params![e.run_id,e.claim_id],|r|r.get::<_,bool>(0)).map_err(err)?;
        let assignment=if application_route && Self::pool_leader_chat_id(&tx)?.as_deref()==Some(e.chat_id.as_str()){
            let assignment=pool_store::pool_assignment(&tx,&e.run_id)?
                .filter(|a|a.chat_id==e.chat_id).ok_or("The exact Leader no longer owns its chat")?;
            Self::check_pool_outbound(&tx,&e.chat_id,Some(&assignment.id))?;
            assignment.id
        }else{
            Self::claim_worker_for_owner_send(&tx,&e.run_id,&e.chat_id)?
        };
        Self::mark_owner_task_lease(&tx,&assignment)?;
        tx.execute("INSERT INTO messages(agent,role,text,request_id) VALUES(?1,'user',?2,?3)",
            params![e.chat_id,text,Uuid::new_v4().to_string()]).map_err(err)?;
        let mid=tx.last_insert_rowid();
        tx.execute("UPDATE inbox_entries SET kind='dot_delegated' WHERE message_id=?1",[mid]).map_err(err)?;
        tx.execute("INSERT INTO pool_message_origin(message_id,run_id,assignment_id,model,role,source)
            SELECT ?1,r.id,?2,r.model,r.role,'dot_delegated' FROM pool_runs r WHERE r.id=?3",params![mid,assignment,e.run_id]).map_err(err)?;
        let sq=if application_route{"INSERT INTO pool_app_dot_messages"}else{"INSERT INTO pool_host_dot_messages"};
        tx.execute(&format!("{sq}(message_id,run,request_id,nonce,public_key,envelope,signature)
            VALUES(?1,?2,?3,?4,?5,?6,?7)"),params![mid,e.run_id,e.request_id,e.nonce,key,encoded,signature]).map_err(err)?;
        Self::record_live_dot_task_scope(&tx,e,&assignment,mid,application_route)?;
        control::record_queued_task(&tx,&assignment,mid)?;
        Self::invalidate_steered_mutations(&tx,&e.chat_id)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(json!({"message_id":mid,"author":"Dot","owner_signed":false,"state":"queued"}))
    }
    pub(crate) fn managed_dot_message_proof(&self,run:&str,token:&str,assignment:&str,mid:i64)->Result<Value>{
        let db=self.0.lock().unwrap();
        let runtime=pool_store::check_runtime(&db,run,token)?;
        let _route=pool_store::check_assignment(&db,&runtime,assignment)?;
        let (key,envelope,signature):(String,String,String)=db.query_row("SELECT q.public_key,q.envelope,q.signature
            FROM pool_any_dot_messages q JOIN pool_message_origin o ON o.message_id=q.message_id
            JOIN agent_receipts r ON r.message_id=q.message_id WHERE o.assignment_id=?1 AND o.run_id=?2 AND q.message_id=?3",
            params![assignment,run,mid],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(err)?
            .ok_or("No Dot signature for the exact delivered message")?;
        let envelope:Value=from_json(&envelope)?;
        Ok(json!({"public_key":key,"envelope":envelope,"signature":signature,"owner_signed":false,
                  "trust_anchor_required_out_of_band":true}))
    }

}
