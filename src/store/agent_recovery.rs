//! Authenticated Worker transport continuity and exceptional owner-confirmed transport replacement.
//! Ordinary fresh Workers still reclaim expired settled seats without confirmation.
//! No agent label, slot number or request ID can act as a bearer credential.
use super::*;
use serde_json::json;


impl Store {
    /// Only the validated, opaque MCP session capability is accepted here.
    /// Persist its hash, never its raw bearer; it is not a model parameter.
    fn recent_operations(db:&Connection,run:&str,assignment:&str)->Result<Vec<Value>>{
        let mut q=db.prepare("SELECT o.message_id,p.status FROM pool_message_origin o JOIN proxy_calls p ON p.message_id=o.message_id WHERE o.run_id=?1 AND o.assignment_id=?2 ORDER BY o.message_id DESC LIMIT 64").map_err(err)?;
        q.query_map(params![run,assignment],|r|Ok(json!({"operation_id":r.get::<_,i64>(0)?,"status":r.get::<_,String>(1)?}))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)
    }

    pub(crate) fn retain_worker_transport(&self,run:&str,token:&str,session:[u8;32])->Result<()> {
        let db=self.0.lock().unwrap();
        let (role,expires):(String,i64)=db.query_row("SELECT role,lease_expires_at FROM pool_runs WHERE id=?1 AND runtime_hash=?2 AND phase='connected'",params![run,hashed(token)],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)?.ok_or("Runtime changed before transport binding")?;
        if role==pool::WORKER{db.execute("INSERT INTO pool_worker_transport_continuity(run_id,session_hash,expires_at) VALUES(?1,?2,?3) ON CONFLICT(run_id) DO UPDATE SET session_hash=excluded.session_hash,expires_at=excluded.expires_at",params![run,session.as_slice(),expires]).map_err(err)?;}
        Ok(())
    }

    /// Reattach any local process to a slot with an active work session.
    /// No identity proof, owner confirmation, continuity header or owner
    /// message is required; the previous transport is simply fenced.
    pub(crate) fn reconnect_worker_slot(&self,slot_hint:Option<i64>,model:Option<&str>,agent_name:Option<&str>)->Result<Value>{
        self.require_app_running()?;
        Self::validate_host_label(agent_name)?;
        let mut db=self.0.lock().unwrap();let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        if slot_hint.is_some_and(|s|!(1..=pool::SLOT_COUNT).contains(&s)){return Err("Invalid slot_id".into());}
        let now_ts=now();
        let row:Option<(String,Option<String>,i64,String,i64,Option<i64>)>=tx.query_row(
            "SELECT r.id,ar.agent_ref,r.slot,r.model,r.lease_expires_at,r.last_seen
             FROM pool_runs r JOIN pool_assignments a ON a.run_id=r.id AND a.ended_at IS NULL
             LEFT JOIN pool_agent_runs ar ON ar.run_id=r.id
             WHERE r.role='worker' AND (?1 IS NULL OR r.slot=?1)
             ORDER BY r.last_seen DESC,r.rowid DESC LIMIT 1",
            params![slot_hint],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))).optional().map_err(err)?;
        let Some((run,agent_ref,seat,stored_model,lease,last_seen))=row else{
            return Err("No active work session to reconnect. Use managed_connect to attach to a slot.".into());
        };
        if let Some(m)=model{if m!=stored_model{return Err("Model differs from the active work session".into());}}
        let waiting_since=last_seen.unwrap_or(now_ts);
        if now_ts-waiting_since>600{
            if let Some(a)=pool_assignment(&tx,&run)?{
                Self::release_pool_db(&tx,&run,&a.id,"Active work session timed out waiting for reconnect","managed_mcp")?;
            }
            tx.execute("UPDATE pool_runs SET phase='disconnected',runtime_hash=NULL,last_seen=?2 WHERE id=?1",params![run,now_ts]).map_err(err)?;
            tx.commit().map_err(err)?;self.2.notify_waiters();
            return Err("Active work session timed out after 10 minutes waiting for reconnect. Start a new turn with managed_start_work or connect again.".into());
        }
        let token=approval::nonce()?;let expires=now_ts+pool::SESSION_SECONDS;
        // Revoke any old transport and reattach this one to the same active turn.
        tx.execute("UPDATE pool_runs SET phase='connected',runtime_hash=?2,last_seen=?3,lease_expires_at=?4 WHERE id=?1",params![run,hashed(&token),now_ts,expires.max(lease)]).map_err(err)?;
        tx.execute("DELETE FROM pool_worker_transport_continuity WHERE run_id=?1",[&run]).map_err(err)?;
        Self::resume_agent_pass(&tx,&run)?;
        if let (Some(name),Some(agent_ref))=(agent_name,agent_ref.as_deref()){tx.execute("INSERT INTO pool_host_session_refs(agent_ref,host_session_ref) VALUES(?1,?2) ON CONFLICT(agent_ref) DO UPDATE SET host_session_ref=excluded.host_session_ref",params![agent_ref,name]).map_err(err)?;}
        let assignment=pool_assignment(&tx,&run)?;
        let assignment=if assignment.is_some(){assignment}else{Self::bind_reserved_slot(&tx,&run,seat)?};
        let operations=if let Some(a)=&assignment{Self::recent_operations(&tx,&run,&a.id)?}else{vec![]};
        event(&tx,&run,"runtime.reconnected","managed_mcp",assignment.as_ref().map(|a|a.chat_id.as_str()),"Any local process reattached to the active work session; old transport fenced")?;
        tx.commit().map_err(err)?;drop(db);self.bump_agent_pass_generation();self.2.notify_waiters();
        let mut out=serde_json::to_value(RuntimeCredentials{run_id:run.clone(),role:pool::WORKER.into(),slot:seat,runtime_token:token.clone(),lease_expires_at:expires,assignment}).map_err(|e|e.to_string())?;
        out["agent_ref"]=json!(agent_ref);out["assignment_id"]=out["assignment"]["id"].clone();out["state"]=json!("connected");out["slot"]=json!(seat);out["device_id"]=json!(self.device_id());out["app_instance_id"]=json!(self.instance_id());out["recovery"]=json!({"transport_authenticated":false,"slot_reattached":true,"host_context_attested":false,"recent_operations":operations,"task":self.pool_runtime_state(&run,&token).unwrap_or(Value::Null)["task"]});Ok(out)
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
        let count=tx.execute("UPDATE pool_runs SET phase=CASE WHEN EXISTS(SELECT 1 FROM pool_assignments a WHERE a.run_id=?1 AND a.ended_at IS NULL) OR EXISTS(SELECT 1 FROM pool_controls x WHERE x.run_id=?1 AND x.state IN ('pending','accepted')) THEN 'reconcile' ELSE 'disconnected' END,runtime_hash=NULL,last_seen=?3 WHERE id=?1 AND phase='connected' AND runtime_hash=?2",params![run,hashed(token),now()]).map_err(err)?;
        if count==1{Self::pause_agent_pass(&tx,run)?;event(&tx,run,"runtime.transport_closed","managed_mcp",None,"Confirmed local MCP transport closed; external host not stopped or verified")?;}
        tx.commit().map_err(err)?;self.bump_agent_pass_generation();self.2.notify_waiters();Ok(())
    }
}
