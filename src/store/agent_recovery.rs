//! Authenticated Worker transport continuity and exceptional owner-confirmed transport replacement.
//! Ordinary fresh Workers still reclaim expired settled seats without confirmation.
//! No agent label, slot number or request ID can act as a bearer credential.
use super::*;
use serde_json::json;

const TTL:i64=300;
#[derive(Clone,Debug,PartialEq,Eq)]
struct Target { agent:String,run:Option<String>,assignment:Option<String>,slot:i64,model:String,chat_title:Option<String>,prior_run:Option<String>,fence:String }
#[derive(Debug)]
struct Pending { id:String,target:Target,agent_name:Option<String>,expires:i64,state:String }

fn recent_operations(db:&Connection,run:&str,assignment:&str)->Result<Vec<Value>>{
    let mut q=db.prepare("SELECT o.message_id,p.status FROM pool_message_origin o JOIN proxy_calls p ON p.message_id=o.message_id WHERE o.run_id=?1 AND o.assignment_id=?2 ORDER BY o.message_id DESC LIMIT 64").map_err(err)?;
    q.query_map(params![run,assignment],|r|Ok(json!({"operation_id":r.get::<_,i64>(0)?,"status":r.get::<_,String>(1)?}))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)
}

impl Store {
    /// Only the validated, opaque MCP session capability is accepted here.
    /// Persist its hash, never its raw bearer; it is not a model parameter.
    pub(crate) fn retain_worker_transport(&self,run:&str,token:&str,session:[u8;32])->Result<()> {
        let db=self.0.lock().unwrap();
        let (role,expires):(String,i64)=db.query_row("SELECT role,lease_expires_at FROM pool_runs WHERE id=?1 AND runtime_hash=?2 AND phase='connected'",params![run,hashed(token)],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)?.ok_or("Runtime changed before transport binding")?;
        if role==pool::WORKER{db.execute("INSERT INTO pool_worker_transport_continuity(run_id,session_hash,expires_at) VALUES(?1,?2,?3) ON CONFLICT(run_id) DO UPDATE SET session_hash=excluded.session_hash,expires_at=excluded.expires_at",params![run,session.as_slice(),expires]).map_err(err)?;}
        Ok(())
    }

    pub(crate) fn resume_worker_transport(&self,previous:[u8;32],session:[u8;32],slot:Option<i64>,agent:Option<&str>,model:Option<&str>,agent_name:Option<&str>)->Result<Value>{
        self.require_app_running()?;
        let mut db=self.0.lock().unwrap();let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let (run,identity,seat,stored_model,expires):(String,String,i64,String,i64)=tx.query_row("SELECT r.id,ar.agent_ref,r.slot,r.model,c.expires_at FROM pool_worker_transport_continuity c JOIN pool_runs r ON r.id=c.run_id JOIN pool_agent_runs ar ON ar.run_id=r.id WHERE c.session_hash=?1 AND c.expires_at>?2 AND r.lease_expires_at>?2 AND r.role='worker' AND r.phase IN ('connected','reconcile')",params![previous.as_slice(),now()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional().map_err(err)?.ok_or("Previous authenticated Worker transport is unavailable; a name or slot cannot recover its authority")?;
        let stored_name:Option<String>=tx.query_row("SELECT host_session_ref FROM pool_host_session_refs WHERE agent_ref=?1",[&identity],|r|r.get(0)).optional().map_err(err)?;
        if slot.is_some_and(|s|s!=seat)||agent.is_some_and(|a|a!=identity)||model.is_some_and(|m|m!=stored_model)||agent_name.is_some_and(|name|Some(name)!=stored_name.as_deref()){return Err("Recovery target differs from the exact previous authenticated Worker".into());}
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_runs WHERE slot=?1 AND id<>?2 AND phase IN ('pending','accepted','connected','reconcile')) OR EXISTS(SELECT 1 FROM pool_stop_requests WHERE run_id=?2 AND phase IN ('pending','accepted')) OR EXISTS(SELECT 1 FROM pool_controls WHERE (run_id=?2 OR replacement=?2) AND (kind='reset' OR kind='restore' AND replacement IS NOT NULL) AND state IN ('pending','accepted'))",params![seat,run],|r|r.get::<_,bool>(0)).map_err(err)?{return Err("Previous route has a competing slot occupant or unresolved Stop/Reset".into());}
        let assignment=pool_assignment(&tx,&run)?;
        if let Some(a)=&assignment{
            let closed=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_chats WHERE id=?1 AND archived<>0) OR EXISTS(SELECT 1 FROM pool_deleted_chats WHERE id=?1)",[&a.chat_id],|r|r.get::<_,bool>(0)).map_err(err)?;
            if closed{return Err("The previous conversation is closed".into());}
            let foreign=tx.query_row("SELECT EXISTS(SELECT 1 FROM messages m LEFT JOIN agent_receipts rec ON rec.message_id=m.id WHERE m.agent=?1 AND m.role='user' AND EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.assignment_id=?4 AND b.message_id=m.id) AND (coalesce(rec.acknowledged,0)=0 AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=m.id AND d.superseded_by IS NOT NULL)) AND NOT EXISTS(SELECT 1 FROM pool_effective_owner_routes o WHERE o.message_id=m.id AND o.run_id=?3 AND o.assignment_id=?4 AND o.source IN ('desktop','dot')))",params![a.chat_id,a.after_id,run,a.id],|r|r.get::<_,bool>(0)).map_err(err)?;
            if foreign{return Err("The unaccepted queue contains another route; recovery cannot forward it".into());}
            tx.execute("UPDATE agents SET session=?2 WHERE id=?1 AND session IS NULL",params![a.chat_id,secret()]).map_err(err)?;
        }
        let token=approval::nonce()?;
        // Rotation fences the old MCP binding. Same run and assignment, no
        // replay, signature generation, task ACK, execution grant or queue move.
        if tx.execute("UPDATE pool_runs SET phase='connected',runtime_hash=?2,last_seen=?3 WHERE id=?1 AND phase IN ('connected','reconcile')",params![run,hashed(&token),now()]).map_err(err)?!=1{return Err("Previous runtime changed during recovery".into());}
        if tx.execute("UPDATE pool_worker_transport_continuity SET session_hash=?2 WHERE run_id=?1 AND session_hash=?3",params![run,session.as_slice(),previous.as_slice()]).map_err(err)?!=1{return Err("Previous transport changed during recovery".into());}
        control::confirm_worker_restore_contact(&tx,&run,true)?;
        Self::resume_agent_pass(&tx,&run)?;
        let assignment=if assignment.is_some(){assignment}else{Self::bind_reserved_slot(&tx,&run,seat)?};
        let operations=if let Some(a)=&assignment{recent_operations(&tx,&run,&a.id)?}else{vec![]};
        event(&tx,&run,"runtime.transport_resumed","managed_mcp",assignment.as_ref().map(|a|a.chat_id.as_str()),"Previous opaque MCP session authenticated; same assignment retained, provider context not attested")?;
        tx.commit().map_err(err)?;drop(db);self.bump_agent_pass_generation();self.2.notify_waiters();
        let mut out=serde_json::to_value(RuntimeCredentials{run_id:run.clone(),role:pool::WORKER.into(),slot:seat,runtime_token:token.clone(),lease_expires_at:expires,assignment}).map_err(|e|e.to_string())?;
        out["agent_ref"]=json!(identity);out["agent_name"]=json!(stored_name);out["assignment_id"]=out["assignment"]["id"].clone();out["state"]=json!("connected");out["device_id"]=json!(self.device_id());out["app_instance_id"]=json!(self.instance_id());out["recovery"]=json!({"transport_authenticated":true,"host_context_attested":false,"recent_operations":operations,"task":self.pool_runtime_state(&run,&token).unwrap_or(Value::Null)["task"],"next_action":"Inspect prior operation IDs and current task before effects; do not replay uncertain work"});Ok(out)
    }

    /// Only actual incoming authenticated MCP contact can satisfy a stale
    /// pending Restore on an existing binding. Background process checks
    /// and unauthenticated status snapshots must not do so.
    pub(crate) fn confirm_bound_worker_contact(&self,run:&str,token:&str)->Result<()> {
        if self.app_shutdown_signal().is_some(){return Ok(());}
        let mut db=self.0.lock().unwrap();
        let pending=db.query_row("SELECT EXISTS(SELECT 1 FROM pool_controls WHERE run_id=?1 AND kind='restore' AND state='pending' AND owner_cancelled=0 AND replacement IS NULL)",[run],|r|r.get::<_,bool>(0)).map_err(err)?;
        if !pending{return Ok(());}
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let worker=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_runs WHERE id=?1 AND runtime_hash=?2 AND role='worker' AND phase='connected' AND lease_expires_at>?3)",params![run,hashed(token),now()],|r|r.get::<_,bool>(0)).map_err(err)?;
        if worker&&!control::idle_view(&tx,run,now())?.is_some_and(|v|v.expired){
            tx.execute("UPDATE pool_runs SET last_seen=?2 WHERE id=?1",params![run,now()]).map_err(err)?;
            control::confirm_worker_restore_contact(&tx,run,false)?;
        }
        tx.commit().map_err(err)?;drop(db);self.2.notify_waiters();Ok(())
    }

    pub(crate) fn discard_recovery_transport(&self,session:[u8;32])->Result<()> {
        self.0.lock().unwrap().execute("DELETE FROM pool_agent_recovery WHERE transport=?1",[session.as_slice()]).map_err(err)?;
        self.2.notify_waiters();Ok(())
    }
    pub(crate) fn retire_mcp_transport(&self,run:&str,token:&str)->Result<()> {
        let mut db=self.0.lock().unwrap();let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let count=tx.execute("UPDATE pool_runs SET phase=CASE WHEN EXISTS(SELECT 1 FROM pool_assignments a WHERE a.run_id=?1 AND a.ended_at IS NULL) OR EXISTS(SELECT 1 FROM pool_controls x WHERE x.run_id=?1 AND x.state IN ('pending','accepted')) THEN 'reconcile' ELSE 'disconnected' END,runtime_hash=NULL WHERE id=?1 AND phase='connected' AND runtime_hash=?2",params![run,hashed(token)]).map_err(err)?;
        if count==1{Self::pause_agent_pass(&tx,run)?;event(&tx,run,"runtime.transport_closed","managed_mcp",None,"Confirmed local MCP transport closed; external host not stopped or verified")?;}
        tx.commit().map_err(err)?;self.bump_agent_pass_generation();self.2.notify_waiters();Ok(())
    }
    fn recovery_target(db:&Connection,agent:Option<&str>,slot:Option<i64>)->Result<Target>{
        if slot.is_some_and(|s|!(1..=pool::SLOT_COUNT).contains(&s)){return Err("Invalid recovery slot".into());}
        let agent=match (agent,slot){
            (Some(id),_) if Uuid::parse_str(id).is_ok()=>id.to_owned(),
            (None,Some(slot))=>db.query_row("SELECT ar.agent_ref FROM pool_slot_last_identity l JOIN pool_agent_runs ar ON ar.run_id=l.run_id WHERE l.slot=?1",[slot],|r|r.get(0)).optional().map_err(err)?.ok_or("No retained identity for this slot")?,
            _=>return Err("Recovery requires an exact retained agent_ref or slot_id".into()),
        };
        let (role,model)=Self::identity_meta(db,&agent)?;
        // A Worker can request an owner-selected replacement transport only
        // for an exact, outstanding desktop Restore. Ordinary fresh connect
        // and authenticated continuity never enter this confirmation route.
        let worker=role==pool::WORKER;
        let current=Self::identity_live_or_dormant(db,&agent)?;
        let last=db.query_row("SELECT r.id,r.slot FROM pool_agent_runs ar JOIN pool_runs r ON r.id=ar.run_id WHERE ar.agent_ref=?1 ORDER BY r.rowid DESC LIMIT 1",[&agent],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?))).optional().map_err(err)?;
        let run=current.as_ref().map(|(r,_)|r.clone()).or_else(||last.as_ref().map(|(r,_)|r.clone()));
        let worker_restore=if worker{
            let run=run.as_deref().ok_or("Worker recovery requires an exact owner-requested Restore")?;
            let a=pool_assignment(db,run)?.ok_or("Worker recovery requires the retained unfinished assignment")?;
            Some(db.query_row("SELECT c.id FROM pool_controls c JOIN pool_change_targets t ON t.request_id=c.id WHERE c.run_id=?1 AND c.kind='restore' AND c.state IN ('pending','accepted') AND c.owner_cancelled=0 AND c.replacement IS NULL AND t.assignment_id=?2",params![run,a.id],|r|r.get::<_,String>(0)).optional().map_err(err)?.ok_or("Worker recovery requires an exact owner-requested Restore")?)
        }else{None};
        let mut prior_run=None;
        let slot=if let Some(run)=&run{
            let (seat,phase,seen,lease):(i64,String,Option<i64>,Option<i64>)=db.query_row("SELECT slot,phase,last_seen,lease_expires_at FROM pool_runs WHERE id=?1",[run],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).map_err(err)?;
            if slot.is_some_and(|requested|requested!=seat){return Err("Requested slot does not match the retained route".into());}
            if !matches!(phase.as_str(),"connected"|"reconcile"|"disconnected")||phase=="connected"&&seen.is_some_and(|t|t>=now()-pool::HEARTBEAT_SECONDS)&&lease.is_some_and(|t|t>now()){
                return Err("The previous runtime is still active; recovery cannot take its slot".into());
            }
            // No competing occupant, live stop/reset, accepted unknown external operation, or unfinished acknowledged task.
            let occupant=db.query_row("SELECT r.id,ar.agent_ref,r.phase,r.last_seen,r.lease_expires_at FROM pool_runs r LEFT JOIN pool_agent_runs ar ON ar.run_id=r.id WHERE r.slot=?1 AND r.id<>?2 AND r.phase IN ('pending','accepted','connected','reconcile')",params![seat,run],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,String>(2)?,r.get::<_,Option<i64>>(3)?,r.get::<_,Option<i64>>(4)?))).optional().map_err(err)?;
            if let Some((old,identity,old_phase,old_seen,old_lease))=occupant{
                // Offline sends can create a disconnected queue beside a stale idle run of the same identity.
                if phase!="disconnected"||identity.as_deref()!=Some(agent.as_str())||!matches!(old_phase.as_str(),"connected"|"reconcile")||old_phase=="connected"&&old_seen.is_some_and(|t|t>=now()-pool::HEARTBEAT_SECONDS)&&old_lease.is_some_and(|t|t>now())||pool_assignment(db,&old)?.is_some(){return Err("Slot belongs to another or still-active runtime".into());}
                prior_run=Some(old);
            }
            for id in std::iter::once(run).chain(prior_run.iter()){
                if db.query_row("SELECT EXISTS(SELECT 1 FROM pool_stop_requests t WHERE t.run_id=?1 AND t.phase IN ('pending','accepted')) OR EXISTS(SELECT 1 FROM pool_controls x WHERE x.run_id=?1 AND x.kind IN ('restore','reset') AND x.state IN ('pending','accepted') AND x.id IS NOT ?3 AND NOT EXISTS(SELECT 1 FROM pool_agent_restore_requests e WHERE e.request_id=x.id AND e.agent_ref=?2))",params![id,agent,worker_restore],|r|r.get::<_,bool>(0)).map_err(err)?{return Err("Exact lifecycle route changed; no recovery was authorized".into());}
            }
            seat
        }else{
            let open=if role==pool::LEADER{free_leader_slots(db)?}else{free_worker_slots(db)?};
            match slot{Some(seat) if open[(seat-1)as usize]=>seat,Some(_)=>return Err("Requested recovery slot is occupied".into()),None=>open.iter().position(|v|*v).map(|p|p as i64+1).ok_or("No free slot for the enrolled identity")?}
        };
        let assignment=run.as_deref().map(|r|pool_assignment(db,r)).transpose()?.flatten();
        if let Some(a)=&assignment{
            if control::operations_pending(db,&a.id)?{return Err("Pending operations are still running or queued; wait for settlement and retry this exact Restore".into());}
            if db.query_row("SELECT EXISTS(SELECT 1 FROM chat_questions q WHERE q.agent=?1 AND q.status='pending') OR EXISTS(SELECT 1 FROM pool_chats c WHERE c.id=?1 AND c.archived<>0) OR EXISTS(SELECT 1 FROM pool_deleted_chats d WHERE d.id=?1)",[&a.chat_id],|r|r.get::<_,bool>(0)).map_err(err)?{return Err("An unanswered question or closed conversation requires settlement before recovery".into());}
            let unfinished:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM messages m JOIN agent_receipts rec ON rec.message_id=m.id AND rec.acknowledged=1 WHERE m.agent=?1 AND m.role='user' AND EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.run_id=?3 AND b.chat_id=?1 AND b.message_id=m.id) AND m.id>coalesce((SELECT finished_through FROM pool_worker_idle WHERE run_id=?3),0))",params![a.chat_id,a.after_id,run],|r|r.get(0)).map_err(err)?;
            let foreign:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM messages m LEFT JOIN agent_receipts rec ON rec.message_id=m.id WHERE m.agent=?1 AND m.role='user' AND EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.assignment_id=?4 AND b.message_id=m.id) AND (coalesce(rec.acknowledged,0)=0 AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=m.id AND d.superseded_by IS NOT NULL)) AND NOT EXISTS(SELECT 1 FROM pool_effective_owner_routes o WHERE o.message_id=m.id AND o.run_id=?3 AND o.assignment_id=?4 AND o.source IN ('desktop','dot')))",params![a.chat_id,a.after_id,run,a.id],|r|r.get(0)).map_err(err)?;
            if foreign{return Err("The unaccepted queue contains another route; recovery cannot forward it".into());}
            if unfinished&&!worker{return Err("An accepted unfinished task needs explicit settlement; recovering a queue does not inherit its authority".into());}
        }
        let chat_title=assignment.as_ref().map(|a|db.query_row("SELECT name FROM agents WHERE id=?1",[&a.chat_id],|r|r.get::<_,String>(0)).map_err(err)).transpose()?;
        let mut material=Vec::new();
        for id in run.iter().chain(prior_run.iter()){
            let version=db.query_row("SELECT phase,last_seen,lease_expires_at,runtime_hash FROM pool_runs WHERE id=?1",[id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<i64>>(1)?,r.get::<_,Option<i64>>(2)?,r.get::<_,Option<String>>(3)?))).map_err(err)?;
            material.push((id,version));
        }
        let fence=approval::b64(&approval::hash(serde_json::to_string(&(material,assignment.as_ref().map(|a|a.after_id),worker_restore)).map_err(|e|e.to_string())?.as_bytes()));
        Ok(Target{agent,run,assignment:assignment.map(|a|a.id),slot,model,chat_title,prior_run,fence})
    }

    fn recovery_row(db:&Connection,id:&str)->Result<Pending>{
        db.query_row("SELECT id,agent_ref,run_id,assignment_id,slot,model,agent_name,expires_at,state,prior_run_id,route_fence,
            (SELECT ag.name FROM pool_assignments a JOIN agents ag ON ag.id=a.chat_id WHERE a.id=pool_agent_recovery.assignment_id)
            FROM pool_agent_recovery WHERE id=?1",[id],|r|Ok(Pending{id:r.get(0)?,target:Target{agent:r.get(1)?,run:r.get(2)?,assignment:r.get(3)?,slot:r.get(4)?,model:r.get(5)?,chat_title:r.get(11)?,prior_run:r.get(9)?,fence:r.get(10)?},agent_name:r.get(6)?,expires:r.get(7)?,state:r.get(8)?})).optional().map_err(err)?.ok_or("Recovery request no longer exists".into())
    }

    pub(crate) fn request_agent_recovery(&self,session:[u8;32],agent:Option<&str>,slot:Option<i64>,agent_name:Option<&str>,model:Option<&str>)->Result<Value>{
        self.require_app_running()?;
        Self::validate_host_label(agent_name)?;
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        tx.execute("DELETE FROM pool_agent_recovery WHERE expires_at<=?1",[now()]).map_err(err)?;
        let target=Self::recovery_target(&tx,agent,slot)?;
        if model.is_some_and(|m|m!=target.model){return Err("Recovery model differs from retained route; connect as a new Worker instead".into());}
        if Self::identity_meta(&tx,&target.agent)?.0==pool::WORKER {
            // The desktop Restore is the owner's one-shot authority to hand
            // this exact assignment to a new transport. No pending claim or
            // second owner interaction; this is NOT identity continuity.
            let result=self.consume_owner_worker_restore(&tx,&target)?;
            tx.commit().map_err(err)?;self.2.notify_waiters();return Ok(result);
        }
        let existing=tx.query_row("SELECT id FROM pool_agent_recovery WHERE transport=?1",[session.as_slice()],|r|r.get::<_,String>(0)).optional().map_err(err)?;
        let row=if let Some(id)=existing{
            let row=Self::recovery_row(&tx,&id)?;
            if row.target!=target||row.agent_name.as_deref()!=agent_name{return Err("Recovery retry changed its exact target or declared label".into());}
            row
        }else{
            if tx.query_row("SELECT count(*) FROM pool_agent_recovery",[],|r|r.get::<_,i64>(0)).map_err(err)?>=pool::SLOT_COUNT*2{return Err("Too many pending recovery requests".into());}
            let id=Uuid::new_v4().to_string();let expires=now()+TTL;
            tx.execute("INSERT INTO pool_agent_recovery(id,transport,agent_ref,run_id,assignment_id,slot,model,agent_name,expires_at,state,prior_run_id,route_fence) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,'pending',?10,?11)",params![id,session.as_slice(),target.agent,target.run,target.assignment,target.slot,target.model,agent_name,expires,target.prior_run,target.fence]).map_err(err)?;
            Self::recovery_row(&tx,&id)?
        };
        let result=if row.state=="approved"{
            // The same exact target is revalidated in this transaction; no label is trusted.
            if let Some(prior)=&row.target.prior_run{
                tx.execute("UPDATE pool_runs SET phase='disconnected',runtime_hash=NULL,invitation_hash=NULL WHERE id=?1",[prior]).map_err(err)?;
                event(&tx,prior,"runtime.recovery","desktop",None,"Owner approved exact stale local route fence; host not stopped")?;
            }
            if let Some(run)=&row.target.run{
                if let Some(a)=pool_assignment(&tx,run)?{
                    Self::disconnect_agent_pass(&tx,&a.id)?;
                    Self::revoke_proxy(&tx,&a.chat_id)?;
                    Self::revoke_agent(&tx,&a.chat_id,"Local owner approved a different MCP transport")?;
                    Self::revoke_managed_assignment_execution(&tx,&a.chat_id)?;
                    tx.execute("DELETE FROM pool_project_access WHERE assignment_id=?1",[&a.id]).map_err(err)?;
                    // Retain original messages and proof history, but never let a
                    // new transport reuse authority of an already settled prefix.
                    tx.execute("UPDATE pool_assignments SET after_id=max(after_id,coalesce((SELECT finished_through FROM pool_worker_idle WHERE run_id=?2),0)) WHERE id=?1",params![a.id,run]).map_err(err)?;
                    tx.execute("UPDATE agents SET session=?2 WHERE id=?1",params![a.chat_id,secret()]).map_err(err)?;
                }
                tx.execute("UPDATE pool_runs SET phase='disconnected',runtime_hash=NULL,invitation_hash=NULL WHERE id=?1",[run]).map_err(err)?;
                event(&tx,run,"runtime.recovery","desktop",None,"Owner approved exact new local MCP route; previous external host not verified or stopped")?;
            }
            let runtime=Self::connect_identity_in(&tx,&row.target.agent,Some(row.target.slot),None,row.target.prior_run.as_deref().or(row.target.run.as_deref()))?;
            if runtime.slot!=row.target.slot || runtime.assignment.as_ref().map(|a|a.id.as_str())!=row.target.assignment.as_deref() && runtime.role!=pool::LEADER{return Err("The exact approved slot/assignment changed".into());}
            if let Some(label)=&row.agent_name{tx.execute("INSERT INTO pool_host_session_refs(agent_ref,host_session_ref) VALUES(?1,?2) ON CONFLICT(agent_ref) DO UPDATE SET host_session_ref=excluded.host_session_ref",params![row.target.agent,label]).map_err(err)?;}
            tx.execute("DELETE FROM pool_agent_recovery WHERE id=?1",[&row.id]).map_err(err)?;
            let mut out=serde_json::to_value(runtime).map_err(|e|e.to_string())?;
            out["agent_ref"]=json!(row.target.agent);out["assignment_id"]=out["assignment"]["id"].clone();
            out["device_id"]=json!(self.device_id());out["app_instance_id"]=json!(self.instance_id());
            out["recovery_request_id"]=json!(row.id);out["state"]=json!("connected");out["host_verified"]=json!(false);out
        }else{json!({"state":if row.state=="declined"{"declined"}else{"pending_owner"},"recovery_request_id":row.id,"agent_ref":row.target.agent,"slot":row.target.slot,"expires_at":row.expires,"host_verified":false})};
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(result)
    }

    fn consume_owner_worker_restore(&self,tx:&Connection,target:&Target)->Result<Value>{
            let run=target.run.as_deref().ok_or("Worker recovery lost its previous run")?;
            let a=pool_assignment(&tx,run)?.filter(|a|Some(a.id.as_str())==target.assignment.as_deref()).ok_or("Worker recovery lost its exact assignment")?;
            let restore=tx.query_row("SELECT c.id FROM pool_controls c JOIN pool_change_targets t ON t.request_id=c.id WHERE c.run_id=?1 AND c.kind='restore' AND c.state IN ('pending','accepted') AND c.owner_cancelled=0 AND c.replacement IS NULL AND t.assignment_id=?2",params![run,a.id],|r|r.get::<_,String>(0)).optional().map_err(err)?.ok_or("Owner Restore changed")?;
            // This claimant has no proof of the old transport. The owner has
            // explicitly authorized the exact assignment handoff, not continuity.
            // Preserve operation/history rows, and require a fresh independent
            // check of the ORIGINAL message (never sign or reissue it here).
            Self::revoke_proxy(&tx,&a.chat_id)?;Self::revoke_agent(&tx,&a.chat_id,"Owner-requested replacement transport")?;Self::revoke_managed_assignment_execution(&tx,&a.chat_id)?;
            tx.execute("DELETE FROM pool_project_access WHERE assignment_id=?1",[&a.id]).map_err(err)?;
            let finished:i64=tx.query_row("SELECT coalesce((SELECT finished_through FROM pool_worker_idle WHERE run_id=?1),0)",[run],|r|r.get(0)).map_err(err)?;
            // Freeze the exact historical signed prefix before any fresh message can arrive.
            // A marker alone has no authority and does not settle a receipt.
            tx.execute("INSERT OR IGNORE INTO pool_recovery_messages(message_id,run_id,assignment_id,revision)
                SELECT m.id,o.run_id,o.assignment_id,e.revision FROM messages m
                JOIN pool_effective_owner_routes o ON o.message_id=m.id JOIN inbox_entries e ON e.message_id=m.id
                WHERE m.agent=?1 AND m.role='user' AND m.id>?2 AND o.run_id=?3 AND o.assignment_id=?4 AND o.source='desktop'
                AND EXISTS(SELECT 1 FROM steering_audit sa WHERE sa.message_id=m.id AND sa.revision=e.revision AND sa.event='owner_message.signed')",
                params![a.chat_id,finished,run,a.id]).map_err(err)?;
            tx.execute("UPDATE managed_signature_checks SET state=NULL WHERE run_id=?1 AND assignment_id=?2 AND message_id>?3 AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=managed_signature_checks.message_id AND d.superseded_by IS NOT NULL)",params![run,a.id,finished]).map_err(err)?;
            tx.execute("UPDATE agent_receipts SET acknowledged=0 WHERE message_id IN (SELECT m.id FROM messages m JOIN pool_effective_owner_routes o ON o.message_id=m.id WHERE m.agent=?1 AND m.role='user' AND m.id>?2 AND o.run_id=?3 AND o.assignment_id=?4 AND o.source IN ('desktop','dot'))",params![a.chat_id,finished,run,a.id]).map_err(err)?;
            tx.execute("UPDATE pool_worker_idle SET claimed_through=finished_through,state='working',deadline=NULL WHERE run_id=?1",[run]).map_err(err)?;
            tx.execute("UPDATE agents SET session=?2 WHERE id=?1",params![a.chat_id,secret()]).map_err(err)?;
            let token=approval::nonce()?;let expires=now()+pool::SESSION_SECONDS;
            if tx.execute("UPDATE pool_runs SET phase='connected',runtime_hash=?2,last_seen=?3,lease_expires_at=?4 WHERE id=?1 AND phase IN ('connected','reconcile','disconnected')",params![run,hashed(&token),now(),expires]).map_err(err)?!=1{return Err("Previous runtime changed during owner handoff".into());}
            // Any old private session capability is revoked by the explicit owner handoff.
            tx.execute("DELETE FROM pool_worker_transport_continuity WHERE run_id=?1",[run]).map_err(err)?;
            control::transition(&tx,&restore,"confirmed","managed_mcp","Owner-requested Restore consumed by replacement Worker transport; unfinished original instructions require independent verification")?;
            event(&tx,run,"runtime.owner_handoff","desktop",Some(&a.chat_id),"Owner-requested Restore consumed; existing operation results retained, original unfinished messages require re-verification; host context not attested")?;
            tx.execute("DELETE FROM pool_agent_recovery WHERE run_id=?1",[run]).map_err(err)?;
            let operations=recent_operations(&tx,run,&a.id)?;
            let mut out=serde_json::to_value(RuntimeCredentials{run_id:run.into(),role:pool::WORKER.into(),slot:target.slot,runtime_token:token,lease_expires_at:expires,assignment:Some(a)}).map_err(|e|e.to_string())?;
            out["agent_ref"]=json!(target.agent);out["assignment_id"]=out["assignment"]["id"].clone();out["device_id"]=json!(self.device_id());out["app_instance_id"]=json!(self.instance_id());out["recovery_request_id"]=json!(restore);out["state"]=json!("connected");out["recovery"]=json!({"transport_authenticated":false,"owner_confirmed_handoff":true,"second_owner_confirmation_required":false,"host_context_attested":false,"requires_reverification":true,"recent_operations":operations,"next_action":"Verify original unfinished messages and inspect recorded operation IDs; never replay uncertain work"});Ok(out)
    }

    pub(crate) fn approve_agent_recovery(&self,id:&str)->Result<()> {
        self.require_pool_owner()?;self.require_app_running()?;
        let mut db=self.0.lock().unwrap();let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let row=Self::recovery_row(&tx,id)?;
        if row.expires<=now()||row.state!="pending"||Self::recovery_target(&tx,Some(&row.target.agent),Some(row.target.slot))?!=row.target{return Err("Recovery changed or expired; ask the client to retry".into());}
        tx.execute("UPDATE pool_agent_recovery SET state='approved' WHERE id=?1",[id]).map_err(err)?;tx.commit().map_err(err)?;
        self.2.notify_waiters();Ok(())
    }
    pub(crate) fn decline_agent_recovery(&self,id:&str)->Result<()> {
        self.require_pool_owner()?;self.require_app_running()?;
        let db=self.0.lock().unwrap();
        if db.execute("UPDATE pool_agent_recovery SET state='declined' WHERE id=?1 AND state='pending' AND expires_at>?2",params![id,now()]).map_err(err)?!=1{return Err("Recovery request changed".into());}
        self.2.notify_waiters();Ok(())
    }
    pub(super) fn agent_recovery_requests_in(db:&Connection)->Result<Vec<pool::RecoveryRequest>>{
        let mut stmt=db.prepare("SELECT id FROM pool_agent_recovery WHERE state='pending' AND expires_at>?1 ORDER BY expires_at,id").map_err(err)?;
        let ids=stmt.query_map([now()],|r|r.get::<_,String>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        ids.iter().map(|id|{let row=Self::recovery_row(db,id)?;Ok(pool::RecoveryRequest{id:row.id,slot:row.target.slot,agent_ref:row.target.agent,agent_name:row.agent_name,model:row.target.model,chat_title:row.target.chat_title,expires_at:row.expires})}).collect()
    }
}
