use super::*;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct AgentIdentity {
    pub agent_ref: String,
    pub model: String,
    pub role: String,
    pub last_slot: Option<i64>,
    pub last_chat: Option<String>,
    pub active_run: Option<String>,
    pub enrolled: bool,
    pub previous_run_id:Option<String>,
    #[serde(rename="agent_name")]
    pub host_session_ref:Option<String>,
}

impl Store {
    pub(in crate::store) fn enroll_agent_identity_in(db:&Connection,grant:&str,id:&str,digest:&str,role:&str,model:&str,rotate:bool)->Result<Value>{
        if Uuid::parse_str(id).is_err() || !good_text(model,128)
            || !matches!(role,pool::WORKER|pool::LEADER) || approval::decode(digest)?.len()!=32 {
            return Err("Invalid agent enrollment metadata".into());
        }
        if db.query_row("SELECT EXISTS(SELECT 1 FROM pool_agent_pending_addresses WHERE agent_ref=?1)",[id],|r|r.get::<_,bool>(0)).map_err(err)? {
            return Err("This historical address requires exact adoption, not ordinary enrollment".into());
        }
        let count=db.execute(if rotate {
            "UPDATE pool_agent_identities SET credential_hash=?2,grant_id=?5
             WHERE agent_ref=?1 AND role=?3 AND model=?4 AND grant_id IS NOT NULL AND NOT EXISTS(
                 SELECT 1 FROM pool_agent_runs ar JOIN pool_runs r ON r.id=ar.run_id
                 WHERE ar.agent_ref=?1 AND r.phase IN ('connected','pending','accepted','reconcile'))"
        } else {
            "INSERT INTO pool_agent_identities(agent_ref,credential_hash,role,model,grant_id) VALUES(?1,?2,?3,?4,?5)"
        },params![id,digest,role,model,grant]).map_err(err)?;
        if count!=1{return Err("Existing live identity cannot be replaced".into());}
        Ok(serde_json::json!({"agent_ref":id,"role":role,"model":model,"enrolled":true}))
    }

    pub(crate) fn agent_ref_for_run(&self,run:&str)->Result<Option<String>>{
        let db=self.0.lock().unwrap();
        db.query_row("SELECT agent_ref FROM pool_agent_runs WHERE run_id=?1 UNION ALL SELECT agent_ref FROM pool_agent_pending_addresses WHERE previous_run_id=?1 OR queue_run_id=?1",[run],|r|r.get(0)).optional().map_err(err)
    }

    pub(crate) fn pending_historical_agent_ref(&self,run:&str)->Result<Option<String>>{
        let db=self.0.lock().unwrap();
        db.query_row("SELECT agent_ref FROM pool_agent_pending_addresses WHERE previous_run_id=?1",[run],|r|r.get(0)).optional().map_err(err)
    }
    pub(in crate::store) fn adopt_pending_agent_in(db:&Connection,grant:&str,id:&str,previous_run:&str,previous:&str,digest:&str)->Result<Value>{
        if !matches!(previous,"completed"|"stopped"|"absent")||approval::decode(digest)?.len()!=32{
            return Err("Exact verified terminal previous host disposition and credential digest required".into());
        }
        let (role,model,queue)=db.query_row("SELECT r.role,r.model,p.queue_run_id FROM pool_agent_pending_addresses p
            JOIN pool_runs r ON r.id=p.previous_run_id
            WHERE p.agent_ref=?1 AND p.previous_run_id=?2 AND r.role='worker'
            AND (r.phase IN ('reconcile','disconnected') OR (r.phase='connected' AND (r.last_seen IS NULL OR r.last_seen<unixepoch()-?3)))
            AND NOT EXISTS(SELECT 1 FROM pool_assignments a WHERE a.run_id=r.id AND a.ended_at IS NULL
                AND NOT EXISTS(SELECT 1 FROM pool_historical_escrows e WHERE e.run_id=r.id AND e.assignment_id=a.id
                    AND e.consumed_at IS NULL AND p.queue_run_id=r.id))
            AND NOT EXISTS(SELECT 1 FROM pool_stop_requests t WHERE t.run_id=r.id AND t.phase IN ('pending','accepted'))
            AND NOT EXISTS(SELECT 1 FROM pool_controls x WHERE x.run_id=r.id AND x.state IN ('pending','accepted'))
            AND NOT EXISTS(SELECT 1 FROM pool_agent_runs a WHERE a.run_id=r.id)",
            params![id,previous_run,pool::HEARTBEAT_SECONDS],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<String>>(2)?)))
            .optional().map_err(err)?.ok_or("Pending identity or exact settled previous route changed")?;
        db.execute("INSERT INTO pool_agent_identities(agent_ref,credential_hash,role,model,grant_id) VALUES(?1,?2,?3,?4,?5)",
            params![id,digest,role,model,grant]).map_err(err)?;
        db.execute("UPDATE pool_runs SET phase='disconnected',runtime_hash=NULL,invitation_hash=NULL WHERE id=?1",[previous_run]).map_err(err)?;
        db.execute("UPDATE pool_native_dot_runs SET host_state=?2 WHERE run=?1 AND host_state IN ('not_reported','launch_reported','stop_requested')",
            params![previous_run,previous]).map_err(err)?;
        db.execute("INSERT INTO pool_agent_runs(run_id,agent_ref) VALUES(?1,?2)",params![previous_run,id]).map_err(err)?;
        if let Some(run)=queue {
            if run!=previous_run {db.execute("INSERT INTO pool_agent_runs(run_id,agent_ref) VALUES(?1,?2)",params![run,id]).map_err(err)?;}
            else {
                // A resumed exact escrow keeps message provenance, never old
                // launch/sender capabilities. Old signature records are retained.
                db.execute("UPDATE pool_launch_host_offers SET expires_at=0 WHERE run=?1",[previous_run]).map_err(err)?;
                db.execute("UPDATE pool_launch_host_claims SET expires_at=0 WHERE run=?1",[previous_run]).map_err(err)?;
                db.execute("UPDATE pool_host_dot_senders SET expires_at=0 WHERE run=?1",[previous_run]).map_err(err)?;
                db.execute("DELETE FROM pool_admin_dot_senders WHERE run=?1",[previous_run]).map_err(err)?;
            }
        }
        db.execute("DELETE FROM pool_agent_pending_addresses WHERE agent_ref=?1",[id]).map_err(err)?;
        event(db,previous_run,"runtime.adopted","dot_signed",None,"Exact historical sender address adopted; host disposition reported, not attested")?;
        Ok(serde_json::json!({"agent_ref":id,"role":role,"model":model,"enrolled":true,"host_report_independently_verified":false}))
    }

    pub(crate) fn list_agent_identities(&self)->Result<Vec<AgentIdentity>>{
        let db=self.0.lock().unwrap();
        Self::list_agent_identities_in(&db)
    }

    pub(in crate::store) fn list_agent_identities_in(db:&Connection)->Result<Vec<AgentIdentity>>{
        let mut st=db.prepare("SELECT i.agent_ref,i.model,i.role,
            (SELECT r.slot FROM pool_agent_runs ar JOIN pool_runs r ON r.id=ar.run_id WHERE ar.agent_ref=i.agent_ref AND r.connected_at IS NOT NULL ORDER BY r.connected_at DESC,r.rowid DESC LIMIT 1),
            (SELECT a.chat_id FROM pool_agent_runs ar JOIN pool_assignments a ON a.run_id=ar.run_id WHERE ar.agent_ref=i.agent_ref ORDER BY a.started_at DESC,a.rowid DESC LIMIT 1),
            (SELECT r.id FROM pool_agent_runs ar JOIN pool_runs r ON r.id=ar.run_id WHERE ar.agent_ref=i.agent_ref AND r.phase IN ('connected','reconcile') LIMIT 1),
            (i.grant_id IS NULL OR coalesce(g.revoked_at IS NULL AND g.expires_at>unixepoch(),0)),NULL,h.host_session_ref
            FROM pool_agent_identities i LEFT JOIN pool_dot_access_grants g ON g.id=i.grant_id
            LEFT JOIN pool_host_session_refs h ON h.agent_ref=i.agent_ref
            UNION ALL SELECT p.agent_ref,r.model,r.role,r.slot,
            (SELECT a.chat_id FROM pool_assignments a WHERE a.run_id=coalesce(p.queue_run_id,p.previous_run_id) ORDER BY a.started_at DESC LIMIT 1),
            CASE WHEN r.phase IN ('connected','reconcile') THEN p.previous_run_id END,0,p.previous_run_id,NULL FROM pool_agent_pending_addresses p JOIN pool_runs r ON r.id=p.previous_run_id").map_err(err)?;
        let rows=st.query_map([],|r|Ok(AgentIdentity{agent_ref:r.get(0)?,model:r.get(1)?,role:r.get(2)?,last_slot:r.get(3)?,last_chat:r.get(4)?,active_run:r.get(5)?,enrolled:r.get(6)?,previous_run_id:r.get(7)?,host_session_ref:r.get(8)?})).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        Ok(rows)
    }

    fn identity_meta(db:&Connection,id:&str)->Result<(String,String,String)>{
        db.query_row("SELECT i.credential_hash,i.role,i.model FROM pool_agent_identities i LEFT JOIN pool_dot_access_grants g ON g.id=i.grant_id
            WHERE i.agent_ref=?1 AND (i.grant_id IS NULL OR (g.revoked_at IS NULL AND g.expires_at>unixepoch()))",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))
            .optional().map_err(err)?.ok_or("Unknown or expired agent enrollment".into())
    }

    fn identity_live_or_dormant(db:&Connection,id:&str)->Result<Option<(String,String)>> {
        db.query_row("SELECT r.id,r.phase FROM pool_agent_runs ar JOIN pool_runs r ON r.id=ar.run_id
            WHERE ar.agent_ref=?1 AND (r.phase IN ('pending','accepted','connected','reconcile') OR
            (r.phase='disconnected' AND EXISTS(SELECT 1 FROM pool_assignments a WHERE a.run_id=r.id AND a.ended_at IS NULL)))
            ORDER BY r.rowid DESC LIMIT 1",[id],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)
    }

    pub(in crate::store) fn prepare_offline_identity_run_in(db:&Connection,id:&str,chat:&str)->Result<String>{
        let pending=db.query_row("SELECT r.role,r.model,r.slot,p.queue_run_id FROM pool_agent_pending_addresses p JOIN pool_runs r ON r.id=p.previous_run_id WHERE p.agent_ref=?1",[id],
            |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?,r.get::<_,Option<String>>(3)?))).optional().map_err(err)?;
        let (role,model)=if let Some((role,model,_,_))=&pending {(role.clone(),model.clone())}else{
            db.query_row("SELECT role,model FROM pool_agent_identities WHERE agent_ref=?1",[id],|r|Ok((r.get(0)?,r.get(1)?)))
                .optional().map_err(err)?.ok_or("Unknown agent address")?
        };
        if role!=pool::WORKER{return Err("Choose a Worker for this conversation".into());}
        let route=if let Some((_,_,_,run))=&pending {run.clone().map(|r|(r,"disconnected".to_owned()))}else{Self::identity_live_or_dormant(db,id)?};
        if let Some((run,phase))=route{
            let live=phase=="connected" && db.query_row("SELECT EXISTS(SELECT 1 FROM pool_runs WHERE id=?1 AND lease_expires_at>unixepoch() AND last_seen>=unixepoch()-?2)",
                params![run,pool::HEARTBEAT_SECONDS],|r|r.get::<_,bool>(0)).map_err(err)?;
            if live {
                if let Some(a)=pool_assignment(db,&run)? {
                    if a.chat_id!=chat{return Err("Agent is already assigned to a different conversation".into());}
                    return Self::continue_worker_for_owner_send(db,&run,chat,&a.id);
                }
                return Self::claim_worker_for_owner_send(db,&run,chat);
            }
            if phase=="disconnected" {
                if let Some(a)=pool_assignment(db,&run)? {
                    if a.chat_id==chat {
                        let eligible=db.query_row("SELECT EXISTS(SELECT 1 FROM pool_chats c WHERE c.id=?1 AND c.archived=0
                            AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats d WHERE d.id=c.id)
                            AND NOT EXISTS(SELECT 1 FROM pool_stop_requests t WHERE t.run_id=?2 AND t.phase IN ('pending','accepted'))
                            AND NOT EXISTS(SELECT 1 FROM pool_controls x WHERE x.run_id=?2 AND x.kind IN ('restore','reset') AND x.state IN ('pending','accepted')))",
                            params![chat,run],|r|r.get::<_,bool>(0)).map_err(err)?;
                        if !eligible{return Err("Offline assignment is no longer available".into());}
                        db.execute("UPDATE agents SET session=?2 WHERE id=?1 AND session IS NULL",params![chat,secret()]).map_err(err)?;
                        return Ok(a.id);
                    }
                }
            }
            if !matches!(phase.as_str(),"connected"|"reconcile") || pool_assignment(db,&run)?.is_some() {
                return Err("Agent has another assignment or needs lifecycle reconciliation".into());
            }
            // An inactive prior route does not authorize another connection;
            // it remains fenced until exact Restore settles it independently.
        }
        if Self::pool_leader_chat_id(db)?.as_deref()==Some(chat){return Err("Use the designated Leader".into());}
        Self::available_chat(db,chat,None)?;
        let run=Uuid::new_v4().to_string();
        let assignment=Uuid::new_v4().to_string();
        let slot=if let Some((_,_,slot,_))=&pending{*slot}else{db.query_row("SELECT r.slot FROM pool_agent_runs ar JOIN pool_runs r ON r.id=ar.run_id
            WHERE ar.agent_ref=?1 ORDER BY r.rowid DESC LIMIT 1",[id],|r|r.get::<_,i64>(0)).optional().map_err(err)?.unwrap_or(1)};
        // Disconnected phase is excluded from active-slot uniqueness. The physical
        // slot here is only a preference, not admission or a reservation.
        db.execute("INSERT INTO pool_runs(id,slot,model,role,minutes,phase,requested_chat,requested_at)
          VALUES(?1,?2,?3,?4,1440,'disconnected',?5,?6)",params![run,slot,model,role,chat,now()]).map_err(err)?;
        if pending.is_some(){db.execute("UPDATE pool_agent_pending_addresses SET queue_run_id=?2 WHERE agent_ref=?1",params![id,run]).map_err(err)?;}
        else{db.execute("INSERT INTO pool_agent_runs(run_id,agent_ref) VALUES(?1,?2)",params![run,id]).map_err(err)?;}
        let after=db.query_row("SELECT coalesce(max(id),0) FROM messages WHERE agent=?1",[chat],|r|r.get::<_,i64>(0)).map_err(err)?;
        db.execute("INSERT INTO pool_assignments(id,run_id,chat_id,after_id,started_at) VALUES(?1,?2,?3,?4,?5)",params![assignment,run,chat,after,now()]).map_err(err)?;
        db.execute("UPDATE agents SET session=?2 WHERE id=?1",params![chat,secret()]).map_err(err)?;
        Ok(assignment)
    }

    pub(crate) fn connect_agent_identity(&self,id:&str,credential:&str,slot_hint:Option<i64>)->Result<RuntimeCredentials>{
        self.connect_agent_identity_with_host_ref(id,credential,slot_hint,None)
    }

    pub(crate) fn connect_agent_identity_with_host_ref(&self,id:&str,credential:&str,slot_hint:Option<i64>,host_ref:Option<&str>)->Result<RuntimeCredentials>{
        self.connect_identity(id,credential,slot_hint,None,host_ref)
    }

    pub(crate) fn connect_new_worker(&self,model:&str,slot_hint:Option<i64>,host_session_ref:Option<&str>)->Result<(String,String,RuntimeCredentials)>{
        if !pool::MODELS.iter().any(|(id,_)|*id==model){return Err("Choose a supported Worker model label".into());}
        let id=Uuid::new_v4().to_string();
        let credential=approval::nonce()?;
        if host_session_ref.is_some_and(|s|s.is_empty()||s.len()>192
            || !s.bytes().all(|c|c.is_ascii_alphanumeric()||matches!(c,b'-'|b'_'|b'.'|b':'|b'/'))) {
            return Err("Invalid agent_name; use a bounded public host label, never a secret".into());
        }
        let runtime=self.connect_identity(&id,&credential,slot_hint,Some((model,host_session_ref)),None)?;
        Ok((id,credential,runtime))
    }

    pub(crate) fn rekey_mcp_runtime(&self,id:&str,credential:&str,run:&str,old_token:&str,expected_host_ref:Option<&str>)->Result<Option<RuntimeCredentials>>{
        self.require_app_running()?;
        if approval::decode(credential)?.len()!=32{return Err("Invalid agent credential".into());}
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let (digest,role,_)=Self::identity_meta(&tx,id)?;
        if digest!=hashed(credential){return Err("Invalid agent credential".into());}
        Self::assert_host_session_ref(&tx,id,expected_host_ref)?;
        if !tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_agent_runs WHERE run_id=?1 AND agent_ref=?2)",
                         params![run,id],|row|row.get::<_,bool>(0)).map_err(err)?{
            return Err("Runtime identity binding changed".into());
        }
        let old_hash=hashed(old_token);
        let Some((slot,expires))=tx.query_row(
            "SELECT slot,lease_expires_at FROM pool_runs WHERE id=?1 AND phase='connected' AND runtime_hash=?2 AND lease_expires_at>?3",
            params![run,old_hash,now()],|row|Ok((row.get::<_,i64>(0)?,row.get::<_,i64>(1)?)))
            .optional().map_err(err)? else{return Ok(None)};
        let token=approval::nonce()?;
        let assignment=pool_assignment(&tx,run)?;
        if tx.execute("UPDATE pool_runs SET runtime_hash=?2,last_seen=?3 WHERE id=?1 AND runtime_hash=?4",
                      params![run,hashed(&token),now(),old_hash]).map_err(err)?!=1{
            return Err("Runtime credential changed; no re-entry occurred".into());
        }
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(Some(RuntimeCredentials{run_id:run.into(),role,slot,runtime_token:token,lease_expires_at:expires,assignment}))
    }

    pub(crate) fn mcp_runtime_present(&self,run:&str,token:&str)->bool{
        // Registry housekeeping must not prolong idle leases or mark a
        // runtime alive as though it had itself contacted the application.
        self.0.lock().unwrap().query_row("SELECT EXISTS(SELECT 1 FROM pool_runs
            WHERE id=?1 AND runtime_hash=?2 AND phase='connected' AND lease_expires_at>?3)",
            params![run,hashed(token),now()],|row|row.get(0)).unwrap_or(true)
    }

    fn connect_identity(&self,id:&str,credential:&str,slot_hint:Option<i64>,new_model:Option<(&str,Option<&str>)>,expected_host_ref:Option<&str>)->Result<RuntimeCredentials>{
        if approval::decode(credential)?.len()!=32{return Err("Invalid agent credential".into());}
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        if let Some((model,host_ref))=new_model{
            tx.execute("INSERT INTO pool_agent_identities(agent_ref,credential_hash,role,model,grant_id)
                        VALUES(?1,?2,'worker',?3,NULL)",params![id,hashed(credential),model]).map_err(err)?;
            if let Some(host_ref)=host_ref{
                tx.execute("INSERT INTO pool_host_session_refs(agent_ref,host_session_ref) VALUES(?1,?2)",
                    params![id,host_ref]).map_err(err)?;
            }
        }
        let (digest,role,model)=Self::identity_meta(&tx,id)?;
        if digest!=hashed(credential){return Err("Invalid agent credential".into());}
        Self::assert_host_session_ref(&tx,id,expected_host_ref)?;
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_agent_runs ar JOIN pool_runs r ON r.id=ar.run_id
            WHERE ar.agent_ref=?1 AND r.phase IN ('pending','accepted','connected','reconcile'))",[id],|r|r.get::<_,bool>(0)).map_err(err)?{
            return Err("Agent already has a live or unreconciled runtime".into());
        }
        let current=Self::identity_live_or_dormant(&tx,id)?;
        if current.as_ref().is_some_and(|(_,p)|p!="disconnected") {return Err("Agent already has a live or unreconciled runtime".into());}
        if role==pool::LEADER {
            if control::orchestrator_preference(&tx)?==Some(false){return Err("The owner disabled new orchestration requests".into());}
            if has_active_leader(&tx)?{return Err("A Leader is already active".into());}
        }
        if let Some((run,_))=&current {
            let eligible=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_assignments a
                JOIN pool_chats c ON c.id=a.chat_id AND c.archived=0
                WHERE a.run_id=?1 AND a.ended_at IS NULL
                AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats d WHERE d.id=c.id)
                AND NOT EXISTS(SELECT 1 FROM pool_controls x WHERE x.run_id=a.run_id AND x.kind IN ('restore','reset') AND x.state IN ('pending','accepted'))
                AND NOT EXISTS(SELECT 1 FROM pool_stop_requests t WHERE t.run_id=a.run_id AND t.phase IN ('pending','accepted')))",[run],|r|r.get::<_,bool>(0)).map_err(err)?;
            if !eligible{return Err("Offline assignment is no longer available".into());}
        }
        let open=if role==pool::LEADER {free_slots(&tx)?}else{free_worker_slots(&tx)?};
        if slot_hint.is_some_and(|s|!(1..=pool::SLOT_COUNT).contains(&s)){return Err("Invalid slot preference".into());}
        let is_open=|s:i64|(1..=pool::SLOT_COUNT).contains(&s)&&open[(s-1) as usize];
        let previous=if slot_hint.is_some(){None}else if let Some((_,Some(host_ref)))=new_model{
            // Metadata nominates a seat only. All identity, credentials and
            // assignment creation below are independent of this lookup.
            let mut stmt=tx.prepare(
                "SELECT r.slot FROM pool_host_session_refs h
                 JOIN pool_agent_runs ar ON ar.agent_ref=h.agent_ref JOIN pool_runs r ON r.id=ar.run_id
                 WHERE h.host_session_ref=?1 AND r.connected_at IS NOT NULL
                 ORDER BY (SELECT max(e.id) FROM pool_events e WHERE e.run_id=r.id AND e.event='runtime.connected') DESC,
                          r.connected_at DESC,r.rowid DESC").map_err(err)?;
            let mut rows=stmt.query([host_ref]).map_err(err)?;
            let mut preferred=None;
            while let Some(row)=rows.next().map_err(err)?{
                let seat=row.get::<_,i64>(0).map_err(err)?;
                if is_open(seat){preferred=Some(seat);break;}
            }
            preferred
        }else{
            tx.query_row("SELECT r.slot FROM pool_agent_runs ar JOIN pool_runs r ON r.id=ar.run_id
                WHERE ar.agent_ref=?1 AND r.connected_at IS NOT NULL
                ORDER BY (SELECT max(e.id) FROM pool_events e WHERE e.run_id=r.id AND e.event='runtime.connected') DESC,
                         r.connected_at DESC,r.rowid DESC LIMIT 1",[id],|r|r.get::<_,i64>(0)).optional().map_err(err)?
        };
        let slot=slot_hint.or(previous).filter(|s|is_open(*s))
            .or_else(||open.iter().position(|v|*v).map(|p|p as i64+1)).ok_or("No free agent slot")?;
        let token=approval::nonce()?;
        let at=now();let expires=at+pool::SESSION_SECONDS;
        let run=if let Some((run,_))=current {
            if let Some(a)=pool_assignment(&tx,&run)?{
                tx.execute("UPDATE agents SET session=?2 WHERE id=?1 AND session IS NULL",params![a.chat_id,secret()]).map_err(err)?;
            }
            tx.execute("UPDATE pool_runs SET phase='connected',slot=?2,runtime_hash=?3,connected_at=?4,last_seen=?4,lease_expires_at=?5
              WHERE id=?1 AND phase='disconnected'",params![run,slot,hashed(&token),at,expires]).map_err(err)?;
            run
        }else{
            let run=Uuid::new_v4().to_string();
            tx.execute("INSERT INTO pool_runs(id,slot,model,role,minutes,phase,requested_at,runtime_hash,connected_at,last_seen,lease_expires_at)
             VALUES(?1,?2,?3,?4,1440,'connected',?5,?6,?5,?5,?7)",params![run,slot,model,role,at,hashed(&token),expires]).map_err(err)?;
            tx.execute("INSERT INTO pool_agent_runs(run_id,agent_ref) VALUES(?1,?2)",params![run,id]).map_err(err)?;
            run
        };
        tx.execute("INSERT INTO pool_slot_last_identity(slot,run_id) VALUES(?1,?2)
            ON CONFLICT(slot) DO UPDATE SET run_id=excluded.run_id",params![slot,run]).map_err(err)?;
        // A self-connected Worker has no Dot attribution or admin grant.
        tx.execute("INSERT OR IGNORE INTO pool_native_dot_runs(run,grant_id,claim_id)
            SELECT ?1,grant_id,?2 FROM pool_agent_identities WHERE agent_ref=?3 AND grant_id IS NOT NULL",
            params![run,Uuid::new_v4().to_string(),id]).map_err(err)?;
        if tx.execute("UPDATE pool_historical_escrows SET consumed_at=unixepoch() WHERE run_id=?1 AND consumed_at IS NULL",[&run]).map_err(err)?==1 {
            tx.execute("DELETE FROM pool_worker_idle WHERE run_id=?1",[&run]).map_err(err)?;
            // New local host metadata, not authority to restore an old host.
            tx.execute("UPDATE pool_native_dot_runs SET grant_id=(SELECT grant_id FROM pool_agent_identities WHERE agent_ref=?2),
                claim_id=?3,host_hash=NULL,host_state='not_reported' WHERE run=?1",
                params![run,id,Uuid::new_v4().to_string()]).map_err(err)?;
        }
        control::connected(&tx,&run,&role)?;
        let pending={
            let mut q=tx.prepare("SELECT c.id FROM pool_agent_restore_requests e JOIN pool_controls c ON c.id=e.request_id
               WHERE e.agent_ref=?1 AND c.state='accepted' AND c.owner_cancelled=0").map_err(err)?;
            let rows=q.query_map([id],|r|r.get::<_,String>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
            rows
        };
        for request in pending {
            control::transition(&tx,&request,"confirmed","managed_mcp","Exact enrolled agent authenticated; external host context not attested")?;
        }
        if role==pool::WORKER {
            tx.execute("UPDATE pool_worker_idle SET latest_message=(SELECT max(m.id) FROM pool_assignments a
                JOIN messages m ON m.agent=a.chat_id AND m.id>a.after_id AND m.role='user'
                WHERE a.run_id=?1 AND a.ended_at IS NULL) WHERE run_id=?1",[&run]).map_err(err)?;
        }
        let assignment=if role==pool::LEADER{
            let chat=Self::ensure_pool_leader_chat(&tx)?;
            Some(Self::assign_pool_db(&tx,&run,&chat,pool::LEADER)?)
        }else{pool_assignment(&tx,&run)?};
        event(&tx,&run,"runtime.connected","managed_mcp",assignment.as_ref().map(|a|a.chat_id.as_str()),"App-local identity connected; host identity is not attested")?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(RuntimeCredentials{run_id:run,role,slot,runtime_token:token,lease_expires_at:expires,assignment})
    }

    pub(crate) fn host_session_ref(&self,id:&str)->Result<Option<String>>{
        Self::host_session_ref_in(&self.0.lock().unwrap(),id)
    }

    pub(in crate::store) fn host_session_ref_in(db:&Connection,id:&str)->Result<Option<String>>{
        db.query_row("SELECT host_session_ref FROM pool_host_session_refs WHERE agent_ref=?1",
            [id],|r|r.get(0)).optional().map_err(err)
    }

    fn assert_host_session_ref(db:&Connection,id:&str,expected:Option<&str>)->Result<()> {
        if let Some(expected)=expected
            && Self::host_session_ref_in(db,id)?.as_deref()!=Some(expected) {
            return Err("The supplied agent_name does not match this authenticated identity".into());
        }
        Ok(())
    }
}

#[cfg(test)]
impl Store {
    pub(crate) fn fixture_enroll_identity(&self,model:&str,role:&str)->Result<(String,String)> {
        let id=Uuid::new_v4().to_string();
        let credential=approval::nonce()?;
        let grant=Uuid::new_v4().to_string();
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction().map_err(err)?;
        tx.execute("INSERT INTO pool_dot_access_grants(id,public_key,fingerprint,issued_at,expires_at)
            VALUES(?1,'synthetic-fixture-key',?1,?2,?3)",params![grant,now(),now()+3600]).map_err(err)?;
        tx.execute("INSERT INTO pool_dot_app_admin(id) VALUES(?1)",[&grant]).map_err(err)?;
        Self::enroll_agent_identity_in(&tx,&grant,&id,&hashed(&credential),role,model,false)?;
        tx.commit().map_err(err)?;
        Ok((id,credential))
    }
}

#[cfg(test)]
mod historical_address_tests {
    use super::*;
    #[test]
    fn never_connected_historical_queue_survives_database_reopen_without_reviving_old_proof(){
        let path=std::env::current_dir().unwrap().join("target").join(format!("historical-queue-{}.sqlite3",Uuid::new_v4()));
        let store=Store::open_with_desktop(&path,true).unwrap();
        store.authorize_synthetic_owner_for_acceptance();
        let chat=store.create_pool_chat("Synthetic durable queue",true).unwrap();
        let prior=store.queue_pool_launch(&Uuid::new_v4().to_string(),None,None,"gpt-6.2-sol","worker",20).unwrap();
        let handoff=store.pool_handoff(&prior).unwrap();
        let old=store.connect_pool_runtime_with_consent(&prior,handoff["invitation"].as_str().unwrap(),"worker").unwrap();
        store.fixture_rewind_offline_migration().unwrap();
        drop(store);
        let store=Store::open_with_desktop(&path,true).unwrap();
        store.authorize_synthetic_owner_for_acceptance();
        let id=store.agent_ref_for_run(&prior).unwrap().unwrap();
        store.select_chat_recipient(&chat,&id).unwrap();
        let mid=store.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Identity(&id)),"Synthetic durable offline hello",&[],None).unwrap();
        drop(store);
        let store=Store::open_with_desktop(&path,true).unwrap();
        assert_eq!(store.pending_historical_agent_ref(&prior).unwrap(),Some(id.clone()));
        assert!(!store.history(&chat).unwrap()[0].delivered);
        assert!(store.pool_runtime_state(&prior,&old.runtime_token).is_err());
        let (other,_)=store.fixture_enroll_identity("gpt-6.2-sol","worker").unwrap();
        let credential=approval::nonce().unwrap();
        {
            let mut db=store.0.lock().unwrap();
            let tx=db.transaction().unwrap();
            let grant=tx.query_row("SELECT grant_id FROM pool_agent_identities WHERE agent_ref=?1",[&other],|r|r.get::<_,String>(0)).unwrap();
            Store::adopt_pending_agent_in(&tx,&grant,&id,&prior,"completed",&hashed(&credential)).unwrap();
            tx.commit().unwrap();
        }
        let actual=store.connect_agent_identity(&id,&credential,None).unwrap();
        let assignment=actual.assignment.unwrap();
        let rows=store.managed_inbox(&actual.run_id,&actual.runtime_token,&assignment.id).unwrap();
        assert_eq!(rows.len(),1);assert_eq!(rows[0].id,mid);
        assert_eq!(rows[0].signature_present,Some(true));
        assert!(!rows[0].owner_receipt_available,"restart cannot silently resurrect the previous app-process signing lease");
        drop(store);
        let _=std::fs::remove_file(path);
    }

    #[test]
    fn exact_historical_address_adoption_preserves_signed_offline_queue_and_fences_prior_runtime(){
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        store.authorize_synthetic_owner_for_acceptance();
        let chat=store.create_pool_chat("Synthetic queue",true).unwrap();
        let prior=store.queue_pool_launch(&Uuid::new_v4().to_string(),None,None,"gpt-6.2-sol","worker",20).unwrap();
        let ticket=store.pool_handoff(&prior).unwrap();
        let old=store.connect_pool_runtime_with_consent(&prior,ticket["invitation"].as_str().unwrap(),"worker").unwrap();
        store.age_demo_pool_contact(&prior).unwrap();
        store.fixture_rewind_offline_migration().unwrap();
        store.fixture_apply_offline_migration().unwrap();
        let id=store.agent_ref_for_run(&prior).unwrap().unwrap();
        store.select_chat_recipient(&chat,&id).unwrap();
        assert_eq!(store.agent_ref_for_run(&prior).unwrap().as_deref(),Some(id.as_str()));
        store.select_chat_recipient(&chat,&id).unwrap();
        let mid=store.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Identity(&id)),"Synthetic offline hello",&[],None).unwrap();
        assert!(!store.history(&chat).unwrap()[0].delivered);
        let (other,other_credential)=store.fixture_enroll_identity("gpt-6.2-sol","worker").unwrap();
        assert!(store.connect_agent_identity(&other,&other_credential,None).unwrap().assignment.is_none());
        let credential=approval::nonce().unwrap();
        assert!(store.connect_agent_identity(&id,&credential,None).is_err());
        {
            let mut db=store.0.lock().unwrap();
            let tx=db.transaction().unwrap();
            let grant=tx.query_row("SELECT grant_id FROM pool_agent_identities WHERE agent_ref=?1",[&other],|r|r.get::<_,String>(0)).unwrap();
            assert!(Store::enroll_agent_identity_in(&tx,&grant,&id,&hashed(&credential),"worker","gpt-6.2-sol",false).is_err());
            assert!(Store::adopt_pending_agent_in(&tx,&grant,&id,"wrong-run","completed",&hashed(&credential)).is_err());
            assert!(Store::adopt_pending_agent_in(&tx,&grant,&id,&prior,"unknown",&hashed(&credential)).is_err());
            Store::adopt_pending_agent_in(&tx,&grant,&id,&prior,"completed",&hashed(&credential)).unwrap();
            tx.commit().unwrap();
        }
        assert!(store.pool_runtime_state(&prior,&old.runtime_token).is_err());
        let actual=store.connect_agent_identity(&id,&credential,None).unwrap();
        let assignment=actual.assignment.unwrap();
        let rows=store.managed_inbox(&actual.run_id,&actual.runtime_token,&assignment.id).unwrap();
        assert_eq!(rows.len(),1);
        assert_eq!(rows[0].id,mid);
        assert!(rows[0].owner_receipt_available);
        assert_eq!(rows[0].signature_present,Some(true));
    }
}
