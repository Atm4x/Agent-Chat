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
    pub(in crate::store) fn create_agent_identity_in(db:&Connection,id:&str,role:&str,model:&str)->Result<Value>{
        if Uuid::parse_str(id).is_err() || !good_text(model,128) || !matches!(role,pool::WORKER|pool::LEADER) {
            return Err("Invalid agent metadata".into());
        }
        if db.query_row("SELECT EXISTS(SELECT 1 FROM pool_agent_pending_addresses WHERE agent_ref=?1)",[id],|r|r.get::<_,bool>(0)).map_err(err)? {
            return Err("This historical address requires exact adoption, not ordinary enrollment".into());
        }
        db.execute("INSERT INTO pool_agent_identities(agent_ref,role,model) VALUES(?1,?2,?3)",params![id,role,model]).map_err(err)?;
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
    pub(in crate::store) fn adopt_pending_agent_metadata_in(db:&Connection,id:&str,previous_run:&str,previous:&str)->Result<Value>{
        if !matches!(previous,"completed"|"stopped"|"absent"){
            return Err("Exact verified terminal previous host disposition required".into());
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
        db.execute("INSERT INTO pool_agent_identities(agent_ref,role,model) VALUES(?1,?2,?3)",
            params![id,role,model]).map_err(err)?;
        db.execute("UPDATE pool_runs SET phase='disconnected',runtime_hash=NULL,invitation_hash=NULL WHERE id=?1",[previous_run]).map_err(err)?;
        db.execute("INSERT INTO pool_agent_runs(run_id,agent_ref) VALUES(?1,?2)",params![previous_run,id]).map_err(err)?;
        if let Some(run)=queue {
            if run!=previous_run {db.execute("INSERT INTO pool_agent_runs(run_id,agent_ref) VALUES(?1,?2)",params![run,id]).map_err(err)?;}
            else {
                // A resumed exact escrow keeps message provenance, never old
                // launch capabilities.
                db.execute("UPDATE pool_launch_host_offers SET expires_at=0 WHERE run=?1",[previous_run]).map_err(err)?;
                db.execute("UPDATE pool_launch_host_claims SET expires_at=0 WHERE run=?1",[previous_run]).map_err(err)?;
            }
        }
        db.execute("DELETE FROM pool_agent_pending_addresses WHERE agent_ref=?1",[id]).map_err(err)?;
        event(db,previous_run,"runtime.adopted","admin_action",None,"Exact historical sender address adopted; host disposition reported, not attested")?;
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
            1,NULL,h.host_session_ref
            FROM pool_agent_identities i
            LEFT JOIN pool_host_session_refs h ON h.agent_ref=i.agent_ref
            UNION ALL SELECT p.agent_ref,r.model,r.role,r.slot,
            (SELECT a.chat_id FROM pool_assignments a WHERE a.run_id=coalesce(p.queue_run_id,p.previous_run_id) ORDER BY a.started_at DESC LIMIT 1),
            CASE WHEN r.phase IN ('connected','reconcile') THEN p.previous_run_id END,0,p.previous_run_id,NULL FROM pool_agent_pending_addresses p JOIN pool_runs r ON r.id=p.previous_run_id").map_err(err)?;
        let rows=st.query_map([],|r|Ok(AgentIdentity{agent_ref:r.get(0)?,model:r.get(1)?,role:r.get(2)?,last_slot:r.get(3)?,last_chat:r.get(4)?,active_run:r.get(5)?,enrolled:r.get(6)?,previous_run_id:r.get(7)?,host_session_ref:r.get(8)?})).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        Ok(rows)
    }

    pub(super) fn identity_meta(db:&Connection,id:&str)->Result<(String,String)>{
        db.query_row("SELECT i.role,i.model FROM pool_agent_identities i
            WHERE i.agent_ref=?1",[id],|r|Ok((r.get(0)?,r.get(1)?)))
            .optional().map_err(err)?.ok_or("Unknown agent enrollment".into())
    }

    pub(super) fn identity_live_or_dormant(db:&Connection,id:&str)->Result<Option<(String,String)>> {
        db.query_row("SELECT r.id,r.phase FROM pool_agent_runs ar JOIN pool_runs r ON r.id=ar.run_id
            WHERE ar.agent_ref=?1 AND (r.phase IN ('pending','accepted','connected','reconcile') OR
            (r.phase='disconnected' AND EXISTS(SELECT 1 FROM pool_assignments a WHERE a.run_id=r.id AND a.ended_at IS NULL)))
            ORDER BY r.rowid DESC LIMIT 1",[id],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)
    }

    pub(in crate::store) fn prepare_offline_identity_run_in(db:&Connection,id:&str,chat:&str)->Result<Option<String>>{
        let slot:Option<i64>=db.query_row("SELECT r.slot FROM pool_agent_runs ar JOIN pool_runs r ON r.id=ar.run_id WHERE ar.agent_ref=?1 AND r.role='worker' ORDER BY r.rowid DESC LIMIT 1",[id],|r|r.get(0)).optional().map_err(err)?;
        let slot=if let Some(slot)=slot{slot}else if let Some(slot)=db.query_row("SELECT r.slot FROM pool_agent_pending_addresses p JOIN pool_runs r ON r.id=p.previous_run_id WHERE p.agent_ref=?1 AND r.role='worker'",[id],|r|r.get(0)).optional().map_err(err)?{slot}else{
            if Self::identity_meta(db,id)?.0!=pool::WORKER{return Err("Unknown Worker slot address".into());}
            if let Some(slot)=db.query_row("SELECT slot FROM pool_slot_reservations WHERE anchor_agent_ref=?1 OR chat_id=?2 ORDER BY anchor_agent_ref=?1 DESC LIMIT 1",params![id,chat],|r|r.get(0)).optional().map_err(err)?{slot}else{
                let open=free_worker_slots(db)?;let mut selected=None;for (i,free) in open.iter().enumerate(){if *free && !db.query_row("SELECT EXISTS(SELECT 1 FROM pool_slot_reservations WHERE slot=?1)",[i as i64+1],|r|r.get::<_,bool>(0)).map_err(err)?{selected=Some(i as i64+1);break;}}
                selected.ok_or("No unreserved Worker slot")?
            }
        };
        if Self::pool_leader_chat_id(db)?.as_deref()==Some(chat){return Err("Use the designated Leader".into());}
        Self::reserve_worker_slot(db,slot,chat)?;
        db.execute("UPDATE pool_slot_reservations SET anchor_agent_ref=coalesce(anchor_agent_ref,?2) WHERE chat_id=?1",params![chat,id]).map_err(err)?;
        let current:Option<(String,String,bool)>=db.query_row("SELECT id,phase,coalesce(phase='connected' AND lease_expires_at>unixepoch() AND last_seen>=unixepoch()-?2,0) FROM pool_runs WHERE slot=?1 AND role='worker' AND phase IN ('connected','reconcile','pending','accepted')",params![slot,pool::HEARTBEAT_SECONDS],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(err)?;
        if let Some((run,phase,live))=current{
            if live{
                let a=if let Some(a)=pool_assignment(db,&run)?{a}else{Self::bind_reserved_slot(db,&run,slot)?.ok_or("Slot reservation changed")?};
                if a.chat_id!=chat{return Err("Worker slot is already assigned to another conversation".into());}
                return Self::continue_worker_for_owner_send(db,&run,chat,&a.id).map(Some);
            }
            // An existing exact generation can still receive a signed message
            // for authenticated same-generation recovery. Never fabricate one.
            if matches!(phase.as_str(),"connected"|"reconcile") && let Some(a)=pool_assignment(db,&run)?{
                if a.chat_id!=chat{return Err("Worker slot is reserved by another conversation".into());}
                let blocked:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pool_stop_requests WHERE run_id=?1 AND phase IN ('pending','accepted')) OR EXISTS(SELECT 1 FROM pool_controls WHERE run_id=?1 AND kind IN ('restore','reset') AND state IN ('pending','accepted'))",[&run],|r|r.get(0)).map_err(err)?;
                if blocked{return Err("Worker session change is pending".into());}
                db.execute("UPDATE agents SET session=?2 WHERE id=?1 AND session IS NULL",params![chat,secret()]).map_err(err)?;
                return Ok(Some(a.id));
            }
        }
        if let Some(old)=db.query_row("SELECT a.run_id FROM pool_assignments a JOIN pool_runs r ON r.id=a.run_id WHERE a.chat_id=?1 AND a.ended_at IS NULL AND r.phase='disconnected' AND r.slot=?2",params![chat,slot],|r|r.get::<_,String>(0)).optional().map_err(err)?{if let Some(a)=pool_assignment(db,&old)?{Self::retire_slot_assignment(db,&old,&a)?;}}
        // Offline context lives in the chat reservation, not in a synthetic
        // disconnected run. Until a new instruction is signed, it is context.
        Ok(None)
    }

    // Legacy persisted fixtures only: exercise the exact prior queue format
    // without reintroducing a production path that fabricates disconnected runs.
    #[cfg(test)]
    fn fixture_legacy_prepare_offline_identity_run_in(db:&Connection,id:&str,chat:&str)->Result<String>{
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
            if matches!(phase.as_str(),"disconnected"|"reconcile"|"connected") && !live {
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

    #[cfg(test)]
    pub(crate) fn fixture_legacy_offline_message(&self,chat:&str,agent:&str,text:&str)->Result<i64>{
        let mut db=self.0.lock().unwrap();let tx=db.transaction().map_err(err)?;
        let a=Self::fixture_legacy_prepare_offline_identity_run_in(&tx,agent,chat)?;
        let session:Option<String>=tx.query_row("SELECT session FROM agents WHERE id=?1",[chat],|r|r.get(0)).map_err(err)?;
        let mid=Self::append(&tx,chat,"user",text,&Uuid::new_v4().to_string())?;Self::record_pool_outbound(&tx,mid,&a)?;
        self.commit_local_message(tx,chat,session.as_deref(),mid,text)?;Ok(mid)
    }

    #[cfg(test)]
    pub(crate) fn fixture_slot_counts(&self,slot:i64)->Result<(i64,i64,Option<String>)>{
        let db=self.0.lock().unwrap();let runs=db.query_row("SELECT count(*) FROM pool_runs WHERE slot=?1",[slot],|r|r.get(0)).map_err(err)?;let active=db.query_row("SELECT count(*) FROM pool_assignments a JOIN pool_runs r ON r.id=a.run_id WHERE r.slot=?1 AND a.ended_at IS NULL",[slot],|r|r.get(0)).map_err(err)?;let chat=db.query_row("SELECT chat_id FROM pool_slot_reservations WHERE slot=?1",[slot],|r|r.get(0)).optional().map_err(err)?;Ok((runs,active,chat))
    }

    #[cfg(test)]
    pub(crate) fn fixture_connect_identity(&self,id:&str,slot_hint:Option<i64>)->Result<RuntimeCredentials>{
        // Direct Store-only setup, never an externally reachable auth route.
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let previous=tx.query_row("SELECT run_id FROM pool_agent_runs ar JOIN pool_runs r ON r.id=ar.run_id WHERE ar.agent_ref=?1 ORDER BY r.rowid DESC LIMIT 1",[id],|r|r.get::<_,String>(0)).optional().map_err(err)?;
        let mut runtime=Self::connect_identity_in(&tx,id,slot_hint,None,previous.as_deref())?;
        if runtime.assignment.is_none()&&tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_slot_reservations WHERE slot=?1 AND anchor_agent_ref=?2)",params![runtime.slot,id],|r|r.get::<_,bool>(0)).map_err(err)?{runtime.assignment=Self::bind_reserved_slot(&tx,&runtime.run_id,runtime.slot)?;}
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(runtime)
    }

    /// Replacing a revoked local transport is not host authentication. Only an
    /// entirely never-accepted v2 prefix may move to a new slot generation.
    /// A stale heartbeat alone cannot satisfy this predicate, and any accepted
    /// work or uncertain effect forces the existing reconciliation path.
    fn can_rebind_unaccepted_reservation(db:&Connection,run:&str,a:&Assignment)->Result<bool>{
        let Some((epoch,expires))=current_device_lease(db)? else{return Ok(false)};
        let pending="SELECT m.id FROM pool_assignment_inbox_members b JOIN messages m ON m.id=b.message_id LEFT JOIN agent_receipts rec ON rec.message_id=m.id WHERE b.assignment_id=?2 AND (coalesce(rec.acknowledged,0)=0 OR m.id>coalesce((SELECT finished_through FROM pool_worker_idle WHERE run_id=?1),0)) AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=m.id AND d.superseded_by IS NOT NULL)";
        let sql=format!("WITH pending AS MATERIALIZED ({pending}) SELECT EXISTS(SELECT 1 FROM pool_runs WHERE id=?1 AND phase='reconcile' AND runtime_hash IS NULL)
            AND EXISTS(SELECT 1 FROM pending)
            AND NOT EXISTS(SELECT 1 FROM pending p WHERE NOT EXISTS(SELECT 1 FROM pool_reservation_owner_tasks t JOIN pool_slot_reservations s ON s.reservation_id=t.reservation_id AND s.chat_id=t.chat_id JOIN pool_runs r ON r.slot=s.slot AND r.id=?1 WHERE t.message_id=p.id AND t.run_id=?1 AND t.assignment_id=?2 AND t.first_accepted_assignment IS NULL AND t.finished_at IS NULL AND t.authorization_epoch=?3 AND t.expires_at=?4 AND NOT EXISTS(SELECT 1 FROM pool_proxy_owner_tasks x WHERE x.owner_message_id=t.message_id)))");
        if !db.query_row(&sql,params![run,a.id,epoch,expires],|r|r.get::<_,bool>(0)).map_err(err)?{return Ok(false);}
        let mut q=db.prepare(&format!("SELECT t.message_id,t.scope FROM ({pending}) p JOIN pool_reservation_owner_tasks t ON t.message_id=p.id")).map_err(err)?;
        let rows=q.query_map(params![run,a.id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).map_err(err)?;
        for row in rows{let (mid,scope)=row.map_err(err)?;let original:crate::message_signing::DeviceMessageScope=from_json(&scope)?;if Self::reservation_message_scope(db,&a.chat_id,mid).ok().flatten().as_ref()!=Some(&original){return Ok(false);}}
        Ok(true)
    }

    // Only an explicit stop made on the exact authenticated old binding may
    // retire its stopped generation. Unknown effects/questions still block.
    fn generation_voluntarily_stopped(db:&Connection,run:&str,a:&Assignment)->Result<bool>{
        db.query_row("SELECT EXISTS(SELECT 1 FROM pool_worker_generation_stops s JOIN pool_runs r ON r.id=s.run_id
            WHERE s.run_id=?1 AND s.assignment_id=?2 AND r.phase='reconcile' AND r.runtime_hash IS NULL)
            AND NOT EXISTS(SELECT 1 FROM proxy_calls pc JOIN pool_message_origin o ON o.message_id=pc.message_id
            WHERE o.assignment_id=?2 AND pc.status IN ('pending','queued','running','unknown'))",
            params![run,a.id],|r|r.get(0)).map_err(err)
    }

    // A seat is not authority. An ordinary new Worker may reuse a seat whose
    // previous local Worker route is demonstrably inactive and settled. Never
    // infer that the external provider stopped, reuse old runtime credentials,
    // or move an outstanding assignment or operation to the new identity.
    /// One read-only eligibility decision shared by the snapshot, UI and admission.
    /// A disconnected/expired route is not proof of completion of pending work.
    pub(in crate::store) fn worker_connect_blocker(db:&Connection,seat:i64)->Result<Option<&'static str>>{
        if !(1..=pool::SLOT_COUNT).contains(&seat){return Ok(Some("Invalid slot preference"));}
        let old=db.query_row("SELECT id,role,phase,last_seen,lease_expires_at FROM pool_runs WHERE slot=?1 AND phase IN ('pending','accepted','connected','reconcile')",[seat],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,Option<i64>>(3)?,r.get::<_,Option<i64>>(4)?))).optional().map_err(err)?;
        let Some((run,role,phase,seen,lease))=old else{
            return Ok((!free_worker_slots(db)?[(seat-1) as usize]).then_some("Slot is reserved or occupied"));
        };
        if role!=pool::WORKER{return Ok(Some("Slot belongs to the Leader"));}
        if matches!(phase.as_str(),"pending"|"accepted"){return Ok(Some("Slot has an outstanding launch"));}
        if phase=="connected"&&seen.is_some_and(|s|s>=now()-pool::HEARTBEAT_SECONDS)&&lease.is_some_and(|t|t>now()){return Ok(Some("Slot has a live Worker"));}
        if db.query_row("SELECT EXISTS(SELECT 1 FROM pool_stop_requests t WHERE t.run_id=?1 AND t.phase IN ('pending','accepted')) OR EXISTS(SELECT 1 FROM pool_controls x WHERE (x.run_id=?1 OR x.replacement=?1) AND x.kind IN ('restore','reset') AND (x.state IN ('pending','accepted') OR x.replacement IS NOT NULL AND x.state<>'confirmed'))",[&run],|r|r.get::<_,bool>(0)).map_err(err)?{return Ok(Some("Previous session change or stop is unresolved"));}
        if db.query_row("SELECT EXISTS(SELECT 1 FROM proxy_calls pc JOIN pool_message_origin o ON o.message_id=pc.message_id WHERE o.run_id=?1 AND pc.status IN ('pending','queued','running'))",[&run],|r|r.get::<_,bool>(0)).map_err(err)?{return Ok(Some("Previous operation is still pending or running"));}
        if let Some(a)=pool_assignment(db,&run)?{
            if control::operations_pending(db,&a.id)?{return Ok(Some("Previous operation is still pending or running"));}
            if db.query_row("SELECT EXISTS(SELECT 1 FROM chat_questions q WHERE q.agent=?1 AND q.status='pending')",[&a.chat_id],|r|r.get::<_,bool>(0)).map_err(err)?{return Ok(Some("Previous assignment has an unanswered question"));}
            if db.query_row("SELECT EXISTS(SELECT 1 FROM messages m LEFT JOIN agent_receipts rec ON rec.message_id=m.id WHERE m.agent=?1 AND m.role='user' AND EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.assignment_id=?2 AND b.message_id=m.id) AND (coalesce(rec.acknowledged,0)=0 OR m.id>coalesce((SELECT finished_through FROM pool_worker_idle WHERE run_id=?3),0)) AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=m.id AND d.superseded_by IS NOT NULL))",params![a.chat_id,a.id,run],|r|r.get::<_,bool>(0)).map_err(err)?{
                if db.query_row("SELECT EXISTS(SELECT 1 FROM proxy_calls pc JOIN pool_message_origin o ON o.message_id=pc.message_id WHERE o.assignment_id=?1 AND pc.status='unknown')",[&a.id],|r|r.get::<_,bool>(0)).map_err(err)?{return Ok(Some("Previous assignment is unfinished and an operation outcome is unknown"));}
                if !Self::can_rebind_unaccepted_reservation(db,&run,&a)?&&!Self::generation_voluntarily_stopped(db,&run,&a)?{return Ok(Some("Previous assignment has unfinished owner messages"));}
            }
        }
        // Releasing this seat must still preserve the existing Leader reservation.
        if control::orchestrator_preference(db)?==Some(true) && !has_active_leader(db)? && !free_slots(db)?.iter().enumerate().any(|(i,free)|*free && (i as i64+1)>seat){return Ok(Some("Slot is reserved or occupied"));}
        Ok(None)
    }

    fn reclaim_settled_worker_seat(db:&Connection,seat:i64)->Result<bool>{
        if let Some(reason)=Self::worker_connect_blocker(db,seat)?{return Err(format!("Cannot connect to slot {seat:02}: {reason}. No other slot was selected."));}
        let old=db.query_row("SELECT id FROM pool_runs WHERE slot=?1 AND role='worker' AND phase IN ('connected','reconcile')",[seat],|r|r.get::<_,String>(0)).optional().map_err(err)?;
        let Some(run)=old else{return Ok(false)};
        if let Some(a)=pool_assignment(db,&run)?{
            if Self::can_rebind_unaccepted_reservation(db,&run,&a)?||Self::generation_voluntarily_stopped(db,&run,&a)?{Self::retire_slot_assignment(db,&run,&a)?;}
            else{Self::release_pool_db(db,&run,&a.id,"Expired settled local Worker route retired; no previous task authority forwarded","managed_mcp")?;}
        }
        if db.execute("UPDATE pool_runs SET phase='disconnected',runtime_hash=NULL,invitation_hash=NULL WHERE id=?1 AND phase IN ('connected','reconcile')",[&run]).map_err(err)?!=1{return Err("Inactive slot changed during connection".into());}
        db.execute("DELETE FROM pool_worker_transport_continuity WHERE run_id=?1",[&run]).map_err(err)?;
        event(db,&run,"runtime.seat_reused","managed_mcp",None,"Expired settled local Worker route retired; external host not stopped or verified")?;
        Ok(true)
    }

    pub(crate) fn connect_fresh_worker(&self,model:&str,slot_hint:Option<i64>,host_session_ref:Option<&str>,reference_hint:Option<&str>)->Result<(String,RuntimeCredentials)>{
        Self::validate_host_label(host_session_ref)?;
        if reference_hint.is_some_and(|id|Uuid::parse_str(id).is_err()){return Err("agent_ref is an optional local identity UUID, not a credential".into());}
        let id=Uuid::new_v4().to_string();
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        Self::create_agent_identity_in(&tx,&id,pool::WORKER,model)?;
        if let Some(host_ref)=host_session_ref{
            tx.execute("INSERT INTO pool_host_session_refs(agent_ref,host_session_ref) VALUES(?1,?2)",params![id,host_ref]).map_err(err)?;
        }
        let ref_slot=if slot_hint.is_none(){if let Some(hint)=reference_hint{
            tx.query_row("SELECT coalesce((SELECT r.slot FROM pool_agent_runs ar JOIN pool_runs r ON r.id=ar.run_id WHERE ar.agent_ref=?1 ORDER BY r.rowid DESC LIMIT 1),(SELECT slot FROM pool_slot_reservations WHERE anchor_agent_ref=?1))",[hint],|r|r.get::<_,Option<i64>>(0)).map_err(err)?
        }else{None}}else{None};
        let named_slot=if slot_hint.is_none()&&ref_slot.is_none(){if let Some(name)=host_session_ref{
            tx.query_row("SELECT r.slot FROM pool_host_session_refs h JOIN pool_agent_runs ar ON ar.agent_ref=h.agent_ref JOIN pool_runs r ON r.id=ar.run_id WHERE h.host_session_ref=?1 AND r.connected_at IS NOT NULL ORDER BY (SELECT max(e.id) FROM pool_events e WHERE e.run_id=r.id AND e.event='runtime.connected') DESC,r.connected_at DESC,r.rowid DESC LIMIT 1",[name],|r|r.get::<_,i64>(0)).optional().map_err(err)?
        }else{None}}else{None};
        let preferred=slot_hint.or(ref_slot).or(named_slot);
        let reclaimed=if let Some(seat)=preferred{Self::reclaim_settled_worker_seat(&tx,seat)?}else{false};
        // An explicit or resolved historical seat is an exact target. Never fall
        // through to another chat, even if capacity changes after retiring the old row.
        if let Some(seat)=preferred{
            if !free_worker_slots(&tx)?[(seat-1) as usize]{return Err(format!("Cannot connect to slot {seat:02}: Slot is reserved or occupied. No other slot was selected."));}
        }
        let seat=if let Some(seat)=preferred{seat}else{let open=free_worker_slots(&tx)?;let mut selected=None;for (i,free) in open.iter().enumerate(){if *free && !tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_slot_reservations WHERE slot=?1)",[i as i64+1],|r|r.get::<_,bool>(0)).map_err(err)?{selected=Some(i as i64+1);break;}}selected.ok_or("No unreserved free Worker slot; choose an exact reserved slot")?};
        let mut runtime=Self::connect_identity_in(&tx,&id,Some(seat),None,None)?;
        if preferred.is_some_and(|seat|seat!=runtime.slot){return Err("Selected slot changed; no other slot was selected".into());}
        // Existing explicit Reset/Stop lifecycle may already have settled an old
        // host. A matching local seat connection can close that local observation,
        // never authenticate the new host as the previous identity.
        if let Some(hint)=reference_hint{
            let changes={let mut q=tx.prepare("SELECT c.id FROM pool_agent_restore_requests e JOIN pool_controls c ON c.id=e.request_id JOIN pool_runs r ON r.id=c.run_id WHERE e.agent_ref=?1 AND r.slot=?2 AND r.role='worker' AND r.phase='disconnected' AND r.runtime_hash IS NULL AND c.state='accepted' AND c.owner_cancelled=0").map_err(err)?;
                q.query_map(params![hint,runtime.slot],|r|r.get::<_,String>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?};
            for change in changes{control::transition(&tx,&change,"confirmed","managed_mcp","Fresh local Worker connected at the preferred seat; previous identity/host context not attested and no old assignment transferred")?;}
        }
        if runtime.assignment.is_none(){runtime.assignment=Self::bind_reserved_slot(&tx,&runtime.run_id,runtime.slot)?;}
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        if reclaimed{self.bump_agent_pass_generation();}
        Ok((id,runtime))
    }

    pub(super) fn validate_host_label(label:Option<&str>)->Result<()> {
        if label.is_some_and(|s|s.is_empty()||s.len()>192||!s.bytes().all(|c|c.is_ascii_alphanumeric()||matches!(c,b'-'|b'_'|b'.'|b':'|b'/'))) {
            return Err("Invalid agent_name; use a bounded public host label, never a secret".into());
        }
        Ok(())
    }

    pub(crate) fn mcp_runtime_present(&self,run:&str,token:&str)->bool{
        // Registry housekeeping must not prolong idle leases or mark a
        // runtime alive as though it had itself contacted the application.
        self.0.lock().unwrap().query_row("SELECT EXISTS(SELECT 1 FROM pool_runs
            WHERE id=?1 AND runtime_hash=?2 AND phase='connected' AND lease_expires_at>?3)",
            params![run,hashed(token),now()],|row|row.get(0)).unwrap_or(true)
    }

    pub(super) fn connect_identity_in(tx:&Connection,id:&str,slot_hint:Option<i64>,fresh_host_ref:Option<&str>,settled_previous:Option<&str>)->Result<RuntimeCredentials>{
        let (role,model)=Self::identity_meta(tx,id)?;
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
        let open=if role==pool::LEADER {free_leader_slots(&tx)?}else{free_worker_slots(&tx)?};
        if slot_hint.is_some_and(|s|!(1..=pool::SLOT_COUNT).contains(&s)){return Err("Invalid slot preference".into());}
        let is_open=|s:i64|(1..=pool::SLOT_COUNT).contains(&s)&&open[(s-1) as usize];
        let previous=if slot_hint.is_some(){None}else if let Some(host_ref)=fresh_host_ref{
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
        if tx.execute("UPDATE pool_historical_escrows SET consumed_at=unixepoch() WHERE run_id=?1 AND consumed_at IS NULL",[&run]).map_err(err)?==1 {
            tx.execute("DELETE FROM pool_worker_idle WHERE run_id=?1",[&run]).map_err(err)?;
        }
        tx.execute("DELETE FROM pool_worker_idle WHERE run_id=?1",[&run]).map_err(err)?;
        control::connected(&tx,&run,&role)?;
        let pending={
            let mut q=tx.prepare("SELECT c.id FROM pool_agent_restore_requests e JOIN pool_controls c ON c.id=e.request_id
               WHERE e.agent_ref=?1 AND c.run_id=?2 AND c.state='accepted' AND c.owner_cancelled=0").map_err(err)?;
            let rows=q.query_map(params![id,settled_previous],|r|r.get::<_,String>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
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
        Ok(RuntimeCredentials{run_id:run,role,slot,runtime_token:token,lease_expires_at:expires,assignment})
    }

    pub(crate) fn host_session_ref(&self,id:&str)->Result<Option<String>>{
        Self::host_session_ref_in(&self.0.lock().unwrap(),id)
    }

    pub(in crate::store) fn host_session_ref_in(db:&Connection,id:&str)->Result<Option<String>>{
        db.query_row("SELECT host_session_ref FROM pool_host_session_refs WHERE agent_ref=?1",
            [id],|r|r.get(0)).optional().map_err(err)
    }


}

#[cfg(test)]
impl Store {
    pub(crate) fn fixture_enroll_identity(&self,model:&str,role:&str)->Result<String> {
        let id=Uuid::new_v4().to_string();
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction().map_err(err)?;
        Self::create_agent_identity_in(&tx,&id,role,model)?;
        tx.commit().map_err(err)?;
        Ok(id)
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
        let mid=store.fixture_legacy_offline_message(&chat,&id,"Synthetic durable offline hello").unwrap();
        // This scenario deliberately writes the v21 format via a test-only
        // helper after startup. Rewind the new layer so reopening actually
        // exercises the versioned migration, not an impossible v22 write.
        {let db=store.0.lock().unwrap();db.execute_batch("DROP VIEW pool_assignment_inbox_members; DROP VIEW pool_historical_owner_routes; DROP VIEW pool_effective_owner_routes; DROP TABLE pool_reservation_owner_tasks; DROP TABLE pool_slot_context; DROP TABLE pool_slot_reservations; DELETE FROM schema_migrations WHERE version>=22;").unwrap();}
        drop(store);
        let store=Store::open_with_desktop(&path,true).unwrap();
        assert_eq!(store.pending_historical_agent_ref(&prior).unwrap(),Some(id.clone()));
        assert!(!store.history(&chat).unwrap()[0].delivered);
        assert!(store.pool_runtime_state(&prior,&old.runtime_token).is_err());
        {
            let mut db=store.0.lock().unwrap();
            let tx=db.transaction().unwrap();
            Store::adopt_pending_agent_metadata_in(&tx,&id,&prior,"completed").unwrap();
            tx.commit().unwrap();
        }
        let actual=store.fixture_connect_identity(&id,None).unwrap();
        let assignment=actual.assignment.unwrap();
        let rows=store.managed_inbox(&actual.run_id,&actual.runtime_token,&assignment.id).unwrap();
        assert!(rows.is_empty());let context=store.reserved_historical_context(&actual.run_id,&actual.runtime_token,&assignment.id).unwrap();assert_eq!(context[0]["message_id"],mid);assert_eq!(context[0]["effective_authority"],false);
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
        let mid=store.fixture_legacy_offline_message(&chat,&id,"Synthetic offline hello").unwrap();
        assert!(!store.history(&chat).unwrap()[0].delivered);
        let other=store.fixture_enroll_identity("gpt-6.2-sol","worker").unwrap();
        assert!(store.fixture_connect_identity(&other,None).unwrap().assignment.is_none());
        assert!(store.fixture_connect_identity(&id,None).is_err());
        {
            let mut db=store.0.lock().unwrap();
            let tx=db.transaction().unwrap();
            assert!(Store::create_agent_identity_in(&tx,&id,"worker","gpt-6.2-sol").is_err());
            assert!(Store::adopt_pending_agent_metadata_in(&tx,&id,"wrong-run","completed").is_err());
            assert!(Store::adopt_pending_agent_metadata_in(&tx,&id,&prior,"unknown").is_err());
            Store::adopt_pending_agent_metadata_in(&tx,&id,&prior,"completed").unwrap();
            tx.commit().unwrap();
        }
        assert!(store.pool_runtime_state(&prior,&old.runtime_token).is_err());
        let actual=store.fixture_connect_identity(&id,None).unwrap();
        let assignment=actual.assignment.unwrap();
        let rows=store.managed_inbox(&actual.run_id,&actual.runtime_token,&assignment.id).unwrap();
        assert_eq!(rows.len(),1);
        assert_eq!(rows[0].id,mid);
        assert!(rows[0].owner_receipt_available);
        assert_eq!(rows[0].signature_present,Some(true));
    }
}
