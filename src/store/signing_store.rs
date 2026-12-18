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
                    project_sha256:None, execution_epoch:epoch, project_write_epoch:0,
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

    pub(crate) fn managed_owner_message_authentication(
        &self, run: &str, token: &str, assignment: &str, mid: i64,
    ) -> Result<Value> {
        self.managed_owner_message_proof(run,token,assignment,mid,None)
    }

    pub(crate) fn managed_owner_message_relay(
        &self, run: &str, token: &str, assignment: &str, mid: i64,
        after_mid: i64, after_revision: i64,
    ) -> Result<Value> {
        self.managed_owner_message_proof(run,token,assignment,mid,Some((after_mid,after_revision)))
    }

    fn managed_owner_message_proof(
        &self, run: &str, token: &str, assignment: &str, mid: i64,
        relay_after: Option<(i64,i64)>,
    ) -> Result<Value> {
        let db=self.0.lock().unwrap();
        let r=check_runtime(&db,run,token)?;
        let a=check_assignment(&db,&r,assignment)?;
        let scope=Self::managed_owner_message_scope(&db,&a.chat_id,mid)?
            .filter(|s|s.assignment_id==assignment&&s.run_id==run)
            .ok_or("Unknown owner message for this assignment")?;
        let Some((epoch,_))=current_device_lease(&db)? else{
            if relay_after.is_some() { return Err("No active owner message authorization".into()); }
            return Ok(json!({"verification":"no_active_authorization","current_owner_message":false,"delegation":null,"receipt":null}));
        };
        let signer=self.3.signing.lock().unwrap();
        let now=approval::now();
        let receipt=signer.device_receipt(&epoch,assignment,mid,now);
        let receipt_is_current = receipt.is_some_and(|x|
            x.body.scope==scope)
            && Self::latest_managed_owner_message(&db,assignment)?==Some(mid)
            && Self::inbox_state(&db,&a.chat_id)?.inbox_revision==scope.revision;
        let proof= json!({"verification":if receipt.is_some(){"signed"}else{"receipt_unavailable"},
            "current_owner_message":receipt_is_current,
            "delegation":receipt.and_then(|_|signer.device_proof(&epoch,now)),
            "receipt":receipt});
        let Some((after_mid,after_revision))=relay_after else { return Ok(proof); };
        if !receipt_is_current || scope.recipient_role!="worker" {
            return Err("Receipt relay requires the current signed Worker message".into());
        }
        if after_mid<0 || after_revision<0 || after_mid>=mid || after_revision>=scope.revision {
            return Err("Invalid receipt relay replay cursor".into());
        }
        let acknowledged=db.query_row("SELECT EXISTS(SELECT 1 FROM agent_receipts WHERE message_id=?1 AND acknowledged=1)",
            [mid],|row|row.get::<_,bool>(0)).map_err(err)?;
        if !acknowledged {
            return Err("Receipt relay requires the exact delivered and acknowledged message".into());
        }
        let (text,paths,answer,image):(String,String,Option<String>,Option<String>)=db.query_row(
            "SELECT m.text,coalesce(c.attachments,'[]'),c.question_answer,i.info FROM messages m
              LEFT JOIN message_composer c ON c.message_id=m.id
              LEFT JOIN message_images i ON i.message_id=m.id WHERE m.id=?1",
            [mid],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)),
        ).map_err(err)?;
        let paths:Vec<String>=from_json(&paths)?;
        let answer:Option<QuestionAnswer>=answer.as_deref().map(from_json).transpose()?;
        let image:Option<crate::attachments::ImageInfo>=image.as_deref().map(from_json).transpose()?;
        let payload=crate::message_signing::MessagePayload {
            text:&text,attachments:&paths,question_answer:answer.as_ref(),image:image.as_ref(),
        };
        Ok(json!({
            "route":{"device_id":self.device_id(),"app_instance_id":self.instance_id(),
                "chat_id":scope.chat_id,"run_id":scope.run_id,"assignment_id":scope.assignment_id,
                "recipient_role":scope.recipient_role},
            "message_id":mid,"revision":scope.revision,
            "replay_after":{"message_id":after_mid,"revision":after_revision},
            "payload":payload,"proof":proof,
        }))
    }

    pub(super) fn record_live_dot_task_scope(db:&Connection,e:&crate::dot_signature::Envelope,assignment:&str,mid:i64,application_route:bool)->Result<()>{
        let grant=db.query_row("SELECT n.grant_id FROM pool_active_dot_task_grants n
            JOIN pool_host_dot_live s ON s.run=n.run AND s.claim_id=n.claim_id
            WHERE n.run=?1 AND n.claim_id=?2 AND s.chat=?3",
            params![e.run_id,e.claim_id,e.chat_id],|r|r.get::<_,String>(0)).optional().map_err(err)?;
        let Some(grant)=grant else{return Ok(());}; // legacy private handoffs do not enroll scoped coding
        let Some(workspace)=Self::managed_workspace_db(db,&e.chat_id,Some(assignment))? else{return Ok(());};
        let profile_epoch=Self::execution_access_db(db,&e.chat_id)?.epoch;
        let (_,write_epoch)=Self::managed_workspace_write_policy(db,&workspace)?;
        let sq=if application_route{"INSERT INTO pool_app_dot_task_scope"}else{"INSERT INTO pool_dot_task_scope"};
        db.execute(&format!("{sq}(message_id,grant_id,assignment,root,execution_epoch,write_epoch,revision,accepted_at)
            VALUES(?1,?2,?3,?4,?5,?6,?7,unixepoch())"),params![mid,grant,assignment,workspace.root,profile_epoch,write_epoch,e.revision]).map_err(err)?;
        Ok(())
    }

    fn verify_dot_managed_instruction(&self,db:&Connection,chat:&str,run:&str,assignment:&str,mid:i64,
        workspace:&super::pool_store::ManagedWorkspace)->Result<String>{
        let exact=db.query_row("SELECT EXISTS(SELECT 1 FROM pool_assignments a
            JOIN pool_message_origin o ON o.assignment_id=a.id AND o.run_id=a.run_id
            JOIN messages m ON m.id=o.message_id AND m.agent=a.chat_id
            WHERE a.chat_id=?1 AND a.run_id=?2 AND a.id=?3 AND a.ended_at IS NULL
              AND m.id=?4 AND m.id>a.after_id AND o.source='dot_delegated')",
            params![chat,run,assignment,mid],|r|r.get::<_,bool>(0)).map_err(err)?;
        if !exact{return Err("ASSIGNMENT_MISMATCH: the Dot instruction is not in this active Worker assignment".into());}
        let acknowledged=db.query_row("SELECT EXISTS(SELECT 1 FROM agent_receipts WHERE message_id=?1 AND acknowledged=1)",
            [mid],|r|r.get::<_,bool>(0)).map_err(err)?;
        if !acknowledged{return Err("INSTRUCTION_NOT_ACKNOWLEDGED: read and acknowledge this instruction first".into());}
        let task_root=db.query_row("SELECT root FROM pool_any_dot_task_scope WHERE message_id=?1 AND assignment=?2",
            params![mid,assignment],|r|r.get::<_,String>(0)).optional().map_err(err)?;
        if task_root.as_deref().is_some_and(|p|p!=workspace.root){
            return Err("WORKSPACE_CHANGED: the instruction is bound to an earlier workspace root".into());
        }
        let (key,signature,body,text,epoch,write_epoch,revision,after,accepted):
            (String,String,String,String,i64,i64,i64,i64,i64)=db.query_row("
            SELECT d.public_key,d.signature,d.envelope,m.text,p.execution_epoch,p.write_epoch,p.revision,a.after_id,p.accepted_at
              FROM pool_any_dot_task_scope p
              JOIN pool_any_dot_messages d ON d.message_id=p.message_id
              JOIN pool_host_dot_live actor ON actor.run=d.run AND actor.chat=?1 AND actor.public_key=d.public_key AND actor.claim_id=json_extract(d.envelope,'$.claim_id')
              JOIN pool_active_dot_task_grants host ON host.run=actor.run AND host.grant_id=p.grant_id AND host.claim_id=actor.claim_id
              JOIN pool_dot_access_grants_live g ON g.id=p.grant_id AND g.public_key=actor.public_key
              JOIN pool_assignments a ON a.id=p.assignment AND a.chat_id=?1 AND a.run_id=?2 AND a.ended_at IS NULL
              JOIN pool_runs r ON r.id=a.run_id AND r.phase='connected' AND r.role='worker' AND r.lease_expires_at>unixepoch()
              JOIN messages m ON m.id=p.message_id AND m.agent=a.chat_id AND m.role='user'
              JOIN inbox_entries inbox ON inbox.message_id=m.id AND inbox.revision=p.revision AND inbox.kind='dot_delegated'
              JOIN pool_message_origin o ON o.message_id=m.id AND o.run_id=r.id AND o.assignment_id=a.id AND o.source='dot_delegated'
              JOIN agent_receipts receipt ON receipt.message_id=m.id AND receipt.acknowledged=1
              WHERE m.id=?4 AND a.id=?3 AND p.root=?5 AND m.id>a.after_id",
              params![chat,run,assignment,mid,workspace.root],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?,r.get(8)?)))
            .optional().map_err(err)?.ok_or("UNTRUSTED_INSTRUCTION: no live trusted Dot authorization for this instruction (missing or revoked)")?;
        let instruction:crate::dot_signature::Envelope=from_json(&body)?;
        if instruction.device_id!=self.device_id()||instruction.chat_id!=chat||instruction.run_id!=run||instruction.revision!=revision{
            return Err("The Dot signature is bound to another instruction context".into());
        }
        if instruction.expires_at<=accepted{return Err("The Dot instruction was not accepted before its signature expired".into());}
        if Self::latest_managed_owner_message(db,assignment)?!=Some(mid)||Self::pool_mutation_revision(db,chat,after)?!=revision{
            return Err("STEERING_REQUIRED: signed Dot instruction is not current".into());
        }
        if Self::execution_access_db(db,chat)?.epoch!=epoch||Self::managed_workspace_write_policy(db,workspace)?.1!=write_epoch{
            return Err("The workspace or access policy changed since the Dot instruction was sent".into());
        }
        crate::dot_signature::verify(&key,&signature,&instruction,&text).map_err(|e|format!("SIGNATURE_INVALID: {e}"))?;
        Ok(text)
    }

    // Link a work attempt to the exact verified live instruction. This only
    // narrows existing project/executor permissions; it never creates any.
    pub(super) fn check_signed_managed_task(
        &self, db: &Connection, chat: &str, run: &str, assignment: &str, mid: i64, root:&str,
        patch:&str,
    ) -> Result<()> {
        let text=self.verify_signed_managed_instruction(db,chat,run,assignment,mid,root)?;
        for path in crate::patch::managed_delete_paths(patch)? {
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
        if db.query_row("SELECT EXISTS(SELECT 1 FROM pool_any_dot_messages WHERE message_id=?1)",[mid],|r|r.get::<_,bool>(0)).map_err(err)?{
            return self.verify_dot_managed_instruction(db,chat,run,assignment,mid,&workspace);
        }
        let exact_root=approval::b64(&approval::hash(root.as_bytes()));
        let scope=Self::managed_owner_message_scope(db,chat,mid)?
            .filter(|s|s.assignment_id==assignment&&s.run_id==run&&s.recipient_role=="worker")
            .ok_or("ASSIGNMENT_MISMATCH: the owner instruction is not in this active Worker assignment")?;
        if scope.project_sha256.as_deref()!=Some(exact_root.as_str()){
            return Err("WORKSPACE_CHANGED: the instruction scope has a different working root".into());
        }
        if Self::latest_managed_owner_message(db,assignment)?!=Some(mid) {
            return Err("STEERING_REQUIRED: signed task is not the latest owner instruction".into());
        }
        let after:i64=db.query_row("SELECT after_id FROM pool_assignments WHERE id=?1",[assignment],|r|r.get(0)).map_err(err)?;
        if Self::pool_mutation_revision(db,chat,after)?!=scope.revision {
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
            "SELECT max(m.id) FROM messages m JOIN pool_message_origin o ON o.message_id=m.id
             WHERE o.assignment_id=?1 AND m.role='user' AND o.source IN ('desktop','dot_delegated')
               AND m.id NOT IN (SELECT message_id FROM pool_dot_suppressed)",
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
