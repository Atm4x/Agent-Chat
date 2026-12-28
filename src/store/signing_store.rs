use super::*;
use serde_json::{json, Value};
use crate::{
    identity::Evidence,
    message_signing::{DeviceMessageScope, Receipt},
};
use super::pool_store::{check_assignment, check_runtime, current_device_lease};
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
    #[cfg(feature="desktop")]
    pub(crate) fn local_draft_signing_remaining(&self)->u64 {
        let db=self.0.lock().unwrap();let now=approval::now();
        let Some((epoch,until)) = current_device_lease(&db).ok().flatten() else { return 0; };
        self.3.signing.lock().unwrap().device_proof(&epoch,now).map_or(0, |_| (until as u64).saturating_sub(now))
    }
    pub fn local_message_signing_remaining(&self,id:&str)->u64{
        let db=self.0.lock().unwrap();
        let token=db.query_row("SELECT session FROM agents WHERE id=?1",[id],|r|r.get::<_,Option<String>>(0)).ok().flatten();
        let now=approval::now();
        if Self::is_pool_chat(&db,id).unwrap_or(false) {
            // An idle Worker has no chat session yet. A first desktop send
            // binds the recipient and signs inside the same transaction.
            let Some((epoch,until)) = current_device_lease(&db).ok().flatten() else { return 0; };
            return self.3.signing.lock().unwrap().device_proof(&epoch,now)
                .map_or(0, |_| (until as u64).saturating_sub(now));
        }
        token.map(|t|self.3.signing.lock().unwrap().remaining(id,&approval::session_id(&t),now)).unwrap_or(0)
    }
    /// Context bound by the exact SQLite transaction which wrote the owner's
    /// message. No runtime input, generated tool result or question answer
    /// without managed provenance can acquire this scope.
    pub(super) fn managed_owner_message_scope(
        db: &Connection, chat: &str, mid: i64,
    ) -> Result<Option<DeviceMessageScope>> {
        let epoch=Self::execution_access_db(db,chat)?.epoch;
        let scope=db.query_row(
            "SELECT o.run_id,o.role,o.assignment_id,e.revision FROM messages m
              JOIN pool_message_origin o ON o.message_id=m.id
              JOIN pool_assignments a ON a.id=o.assignment_id AND a.run_id=o.run_id
              JOIN inbox_entries e ON e.message_id=m.id
              WHERE m.id=?1 AND m.agent=?2 AND m.role='user' AND o.source='desktop'
                AND a.chat_id=m.agent AND a.ended_at IS NULL AND m.id>a.after_id AND e.kind='message'",
            params![mid,chat],
            |r| {
                Ok(DeviceMessageScope {
                    chat_id: chat.into(), run_id:r.get(0)?, recipient_role:r.get(1)?,
                    assignment_id:r.get(2)?, message_id:mid, revision:r.get(3)?,
                    project_sha256:None, execution_epoch:epoch, project_write_epoch:0, reservation_id:None,slot:None,profile_sha256:None,
                })
            },
        ).optional().map_err(err)?;
        let Some(mut scope)=scope else {return Ok(None);};
        if let Some(workspace)=Self::managed_workspace_db(db,chat,Some(&scope.assignment_id))? {
            scope.project_sha256=Some(approval::b64(&approval::hash(workspace.root.as_bytes())));
            scope.project_write_epoch=Self::managed_workspace_write_policy(db,&workspace)?.1;
        }
        Ok(Some(scope))
    }

    /// Snapshot one stable reservation, not the live process. The hash includes
    /// all actual local profile/write-policy attributes and their revocation epoch.
    pub(super) fn reservation_message_scope(db:&Connection,chat:&str,mid:i64)->Result<Option<DeviceMessageScope>> {
        let Some((reservation,slot,revision))=db.query_row("SELECT s.reservation_id,s.slot,e.revision FROM pool_slot_reservations s JOIN messages m ON m.agent=s.chat_id JOIN inbox_entries e ON e.message_id=m.id WHERE s.chat_id=?1 AND m.id=?2 AND m.role='user' AND e.kind='message' AND (EXISTS(SELECT 1 FROM pool_slot_context c WHERE c.message_id=m.id AND c.reason='offline') OR EXISTS(SELECT 1 FROM pool_message_origin o WHERE o.message_id=m.id AND o.role='worker' AND o.source='desktop') OR EXISTS(SELECT 1 FROM pool_reservation_owner_tasks t WHERE t.message_id=m.id))",params![chat,mid],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?))).optional().map_err(err)? else{return Ok(None)};
        let epoch:i64=db.query_row("SELECT epoch FROM pool_owner_policy_epoch WHERE chat=?1",[chat],|r|r.get(0)).optional().map_err(err)?.unwrap_or(0);
        let mut profile:Option<(String,String,String,String,i64)>=db.query_row("SELECT profile_id,root,source,mode,project_write_epoch FROM pool_host_profiles WHERE chat=?1",[chat],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional().map_err(err)?;
        let workspace=Self::reservation_workspace_db(db,chat)?;
        let (blocked,write_epoch)=workspace.as_ref().map(|w|Self::managed_workspace_write_policy(db,w)).transpose()?.unwrap_or((false,0));
        let kind=Self::managed_host_profile_kind(db,chat)?;
        // Provisioning the already selected Restricted default AppContainer
        // is not a new owner profile. Explicit policy changes still bump epoch.
        if kind=="restricted"{profile=None;}
        let profile_hash=approval::b64(&approval::hash(&serde_json::to_vec(&(profile,kind,workspace.as_ref().map(|w|w.source),blocked)).map_err(|e|e.to_string())?));
        Ok(Some(DeviceMessageScope{chat_id:chat.into(),run_id:String::new(),recipient_role:"worker".into(),assignment_id:String::new(),message_id:mid,revision,
            project_sha256:workspace.as_ref().map(|w|approval::b64(&approval::hash(w.root.as_bytes()))),execution_epoch:epoch,project_write_epoch:write_epoch,
            reservation_id:Some(reservation),slot:Some(slot),profile_sha256:Some(profile_hash)}))
    }

    pub(super) fn owner_message_scope_for_route(db:&Connection,chat:&str,run:&str,assignment:&str,mid:i64)->Result<Option<DeviceMessageScope>>{
        let v2:Option<String>=db.query_row("SELECT t.scope FROM pool_reservation_owner_tasks t JOIN pool_effective_owner_routes o ON o.message_id=t.message_id WHERE t.chat_id=?1 AND t.message_id=?2 AND o.run_id=?3 AND o.assignment_id=?4 AND t.finished_at IS NULL",params![chat,mid,run,assignment],|r|r.get(0)).optional().map_err(err)?;
        if let Some(raw)=v2 {let signed:DeviceMessageScope=from_json(&raw)?;return Ok(Self::reservation_message_scope(db,chat,mid)?.filter(|s|*s==signed));}
        if db.query_row("SELECT EXISTS(SELECT 1 FROM pool_reservation_owner_tasks WHERE message_id=?1)",[mid],|r|r.get::<_,bool>(0)).map_err(err)?{return Ok(None);}
        Ok(Self::managed_owner_message_scope(db,chat,mid)?.filter(|s|s.run_id==run&&s.assignment_id==assignment))
    }

    pub(super) fn bind_pending_reservation_tasks(db:&Connection,chat:&str,run:&str,assignment:&str)->Result<()> {
        let Some((epoch,expires))=current_device_lease(db)? else{return Ok(())};
        let candidates={let mut q=db.prepare("SELECT t.message_id,t.scope FROM pool_reservation_owner_tasks t JOIN pool_slot_reservations s ON s.reservation_id=t.reservation_id AND s.chat_id=t.chat_id JOIN pool_runs r ON r.id=?2 AND r.slot=s.slot LEFT JOIN agent_receipts rec ON rec.message_id=t.message_id WHERE t.chat_id=?1 AND t.authorization_epoch=?3 AND t.expires_at=?4 AND coalesce(rec.acknowledged,0)=0 AND t.first_accepted_assignment IS NULL AND t.finished_at IS NULL AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=t.message_id AND d.superseded_by IS NOT NULL) AND (t.assignment_id IS NULL OR EXISTS(SELECT 1 FROM pool_assignments a WHERE a.id=t.assignment_id AND a.ended_at IS NOT NULL)) AND NOT EXISTS(SELECT 1 FROM pool_proxy_owner_tasks p WHERE p.owner_message_id=t.message_id) ORDER BY t.message_id").map_err(err)?;
            q.query_map(params![chat,run,epoch,expires],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?};
        for (mid,raw) in candidates {
            let signed:DeviceMessageScope=from_json(&raw)?;
            if Self::reservation_message_scope(db,chat,mid)?.as_ref()!=Some(&signed){continue;}
            db.execute("UPDATE pool_reservation_owner_tasks SET run_id=?2,assignment_id=?3 WHERE message_id=?1",params![mid,run,assignment]).map_err(err)?;
            super::pool_control::record_queued_task(db,assignment,mid)?;
            Self::mark_owner_task_lease(db,assignment)?;
            Self::audit(db,chat,"inbox.reservation_bound",Some(mid),Some(signed.revision),"Pending v2 message bound to current generation; verification required")?;
        }
        Ok(())
    }

    pub(crate) fn managed_owner_message_authentication(
        &self, run: &str, token: &str, assignment: &str, mid: i64,
    ) -> Result<Value> {
        let db=self.0.lock().unwrap();
        let r=check_runtime(&db,run,token)?;
        let a=check_assignment(&db,&r,assignment)?;
        let scope=Self::owner_message_scope_for_route(&db,&a.chat_id,run,assignment,mid)?
            .ok_or("Unknown owner message for this assignment")?;
        let Some((epoch,_))=current_device_lease(&db)? else{
            return Ok(json!({"verification":"no_active_authorization","current_owner_message":false,"delegation":null,"receipt":null}));
        };
        let signer=self.3.signing.lock().unwrap();
        let now=approval::now();
        let receipt=signer.device_receipt(&epoch,assignment,mid,now);
        let receipt_is_current = receipt.is_some_and(|x|
            x.body.scope==scope)
            && Self::latest_managed_owner_message(&db,assignment)?==Some(mid)
            && Self::inbox_state(&db,&a.chat_id)?.inbox_revision==scope.revision;
        Ok(json!({"verification":if receipt.is_some(){"signed"}else{"receipt_unavailable"},
            "current_owner_message":receipt_is_current,
            "delegation":receipt.and_then(|_|signer.device_proof(&epoch,now)),
            "receipt":receipt}))
    }

    /// Terminalize only the unavailable signed historical prefix captured by
    /// an exact owner-confirmed recovery. A live newer signature and independent
    /// verified report are both required; neither old receipt nor ACK is minted.
    pub(super) fn supersede_recovery_messages(&self,db:&Connection,chat:&str,run:&str,assignment:&str,mid:i64)->Result<Vec<i64>>{
        let mut settled={let mut q=db.prepare("SELECT message_id FROM pool_recovery_messages WHERE run_id=?1 AND assignment_id=?2 AND superseded_by=?3 ORDER BY message_id").map_err(err)?;
            q.query_map(params![run,assignment,mid],|r|r.get::<_,i64>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?};
        let Some(scope)=Self::owner_message_scope_for_route(db,chat,run,assignment,mid)?.filter(|s|s.recipient_role=="worker") else{return Ok(settled)};
        if Self::latest_managed_owner_message(db,assignment)?!=Some(mid)||Self::inbox_state(db,chat)?.inbox_revision!=scope.revision{return Ok(settled);}
        let Some((epoch,_))=current_device_lease(db)? else{return Ok(settled)};
        let now=approval::now();
        let signer=self.3.signing.lock().unwrap();
        if signer.device_proof(&epoch,now).is_none()||!signer.device_receipt(&epoch,assignment,mid,now).is_some_and(|r|r.body.scope==scope){return Ok(settled);}
        let candidates={let mut q=db.prepare("SELECT d.message_id,d.revision FROM pool_recovery_messages d
            JOIN messages m ON m.id=d.message_id JOIN pool_effective_owner_routes o ON o.message_id=m.id
            JOIN inbox_entries e ON e.message_id=m.id LEFT JOIN agent_receipts r ON r.message_id=m.id
            WHERE d.run_id=?1 AND d.assignment_id=?2 AND d.message_id<?3 AND d.superseded_by IS NULL
              AND m.agent=?4 AND m.role='user' AND o.run_id=d.run_id AND o.assignment_id=d.assignment_id
              AND o.source='desktop' AND e.revision=d.revision AND coalesce(r.acknowledged,0)=0
            UNION SELECT t.message_id,t.revision FROM pool_reservation_owner_tasks t JOIN pool_effective_owner_routes o ON o.message_id=t.message_id
              JOIN inbox_entries e ON e.message_id=t.message_id LEFT JOIN agent_receipts r ON r.message_id=t.message_id
              WHERE t.run_id=?1 AND t.assignment_id=?2 AND t.message_id<?3 AND t.chat_id=?4 AND e.revision=t.revision AND coalesce(r.acknowledged,0)=0
              AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=t.message_id AND d.superseded_by IS NOT NULL)
            ORDER BY 1").map_err(err)?;
            q.query_map(params![run,assignment,mid,chat],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?};
        for (old,revision) in candidates{
            if signer.device_receipt(&epoch,assignment,old,now).is_some_and(|receipt|receipt.body.version==1||Self::owner_message_scope_for_route(db,chat,run,assignment,old).ok().flatten().as_ref()==Some(&receipt.body.scope)){continue;}
            // A newer independently verified instruction can retire an older
            // unavailable v2 receipt in the same assignment; never ACK/re-sign it.
            db.execute("INSERT OR IGNORE INTO pool_recovery_messages(message_id,run_id,assignment_id,revision) SELECT message_id,run_id,assignment_id,revision FROM pool_reservation_owner_tasks WHERE message_id=?1 AND run_id=?2 AND assignment_id=?3 AND revision=?4",params![old,run,assignment,revision]).map_err(err)?;
            if db.execute("UPDATE pool_recovery_messages SET superseded_by=?2 WHERE message_id=?1 AND superseded_by IS NULL",params![old,mid]).map_err(err)?!=1{continue;}
            db.execute("UPDATE managed_signature_checks SET state='unavailable' WHERE message_id=?1 AND run_id=?2 AND assignment_id=?3 AND revision=?4",
                params![old,run,assignment,revision]).map_err(err)?;
            Self::audit(db,chat,"inbox.recovery_superseded",Some(old),Some(revision),&format!("Historical owner signature unavailable; superseded by verified owner message #{mid}; not acknowledged or executed"))?;
            settled.push(old);
        }
        settled.sort_unstable();Ok(settled)
    }

    // Link a work attempt to the exact verified live instruction. This only
    // narrows existing project/executor permissions; it never creates any.
    pub(super) fn check_signed_managed_task(
        &self, db: &Connection, chat: &str, run: &str, assignment: &str, mid: i64, root:&str,
        patch:&str,
    ) -> Result<()> {
        let text=self.verify_signed_managed_instruction(db,chat,run,assignment,mid,root)?;
        for removal in crate::patch::managed_removed_paths(patch)? {
            let path=match removal{
                crate::patch::RemovedPath::Delete(path)=>path,
                crate::patch::RemovedPath::Move(from,to)=>{
                    let en=format!("Move project file: {from} -> {to}");
                    let ru=format!("Переместить файл проекта: {from} -> {to}");
                    if !text.lines().any(|line|line==en||line==ru){
                        return Err("Move requires both exact paths in the current signed task: Move project file: source -> destination".into());
                    }
                    continue;
                }
            };
            if !text.lines().any(|line|line.strip_prefix("Delete project file: ")==Some(path)
                || line.strip_prefix("Удалить файл проекта: ")==Some(path)) {
                return Err("Deletion needs the exact project-relative file path explicitly declared in the signed owner task".into());
            }
        }
        Ok(())
    }

    pub(super) fn check_signed_host_task(&self,db:&Connection,chat:&str,run:&str,assignment:&str,mid:i64,root:&str)->Result<()> {
        self.verify_signed_managed_instruction(db,chat,run,assignment,mid,root).map(|_|())
    }

    fn verify_signed_managed_instruction(&self,db:&Connection,chat:&str,run:&str,assignment:&str,mid:i64,root:&str)->Result<String> {
        let workspace=Self::managed_workspace_db(db,chat,Some(assignment))?
            .filter(|w|w.root==root).ok_or("WORKSPACE_CHANGED: the authorized workspace root no longer matches")?;
        if Self::managed_workspace_write_policy(db,&workspace)?.0 {
            return Err("Project writes are forbidden by the owner".into());
        }
        let exact_root=approval::b64(&approval::hash(root.as_bytes()));
        let member=db.query_row("SELECT EXISTS(SELECT 1 FROM pool_effective_owner_routes o JOIN messages m ON m.id=o.message_id WHERE o.message_id=?1 AND o.run_id=?2 AND o.assignment_id=?3 AND o.role='worker' AND o.source='desktop' AND m.agent=?4 AND m.role='user')",params![mid,run,assignment,chat],|r|r.get::<_,bool>(0)).map_err(err)?;
        if !member{return Err("ASSIGNMENT_MISMATCH: the owner instruction is not in this active Worker assignment".into());}
        if Self::latest_managed_owner_message(db,assignment)?!=Some(mid) {
            return Err("STEERING_REQUIRED: signed task is not the latest owner instruction".into());
        }
        let scope=Self::owner_message_scope_for_route(db,chat,run,assignment,mid)?.filter(|s|s.recipient_role=="worker")
            .ok_or("UNTRUSTED_INSTRUCTION: signed reservation scope changed; a new owner instruction is required")?;
        if scope.project_sha256.as_deref()!=Some(exact_root.as_str()){
            return Err("WORKSPACE_CHANGED: the instruction scope has a different working root".into());
        }
        if Self::pool_mutation_revision(db,chat,assignment)?!=scope.revision {
            return Err("STEERING_REQUIRED: signed task revision changed".into());
        }
        let (epoch,_)=current_device_lease(db)?.ok_or("Device authorization expired before this signed task could run")?;
        let now=approval::now();
        let signer=self.3.signing.lock().unwrap();
        let receipt=signer.device_receipt(&epoch,assignment,mid,now)
            .filter(|r|r.body.scope==scope)
            .ok_or("UNTRUSTED_INSTRUCTION: no current trusted owner signature for this instruction")?;
        let proof=signer.device_proof(&epoch,now).ok_or("No active device signing authorization")?;
        let (text,paths,answer,image):(String,String,Option<String>,Option<String>)=db.query_row(
            "SELECT m.text,coalesce(c.attachments,'[]'),c.question_answer,i.info FROM messages m
              LEFT JOIN message_composer c ON c.message_id=m.id
              LEFT JOIN message_images i ON i.message_id=m.id WHERE m.id=?1",
            [mid],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)),
        ).map_err(err)?;
        let paths:Vec<String>=from_json(&paths)?;
        let answer:Option<QuestionAnswer>=answer.as_deref().map(from_json).transpose()?;
        let image:Option<crate::attachments::ImageInfo>=image.as_deref().map(from_json).transpose()?;
        let payload=crate::message_signing::MessagePayload{
            text:&text,attachments:&paths,question_answer:answer.as_ref(),image:image.as_ref(),
        };
        receipt.verify_payload(&proof.authorization.message_public_key,&payload).map_err(|e|format!("SIGNATURE_INVALID: {e}"))?;
        Ok(text)
    }

    pub(super) fn latest_managed_owner_message(db: &Connection, assignment: &str) -> Result<Option<i64>> {
        db.query_row(
            "SELECT max(m.id) FROM messages m JOIN pool_effective_owner_routes o ON o.message_id=m.id
             WHERE o.assignment_id=?1 AND m.role='user' AND o.source='desktop'",
            [assignment], |r|r.get(0),
        ).map_err(err)
    }

    /// The native owner can stop signing; there is no remote start/stop shortcut.
    pub fn local_stop_message_signing(&self,id:&str){
        let _db=self.0.lock().unwrap();
        self.3.signing.lock().unwrap().stop_agent(id);
        self.2.notify_waiters();
    }
}
