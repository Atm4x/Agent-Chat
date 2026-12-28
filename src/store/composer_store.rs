//! Local composer metadata and advisory questions. Neither contains execution grants.
use super::*;
use serde::Deserialize;

pub(crate) const MAX_ATTACHMENTS: usize = 16;
const MAX_PATH_BYTES: usize = 16 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct QuestionAnswer {
    pub question_id: String,
    pub request_id: String,
    pub question: String,
    pub option_index: Option<usize>,
    pub answer: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct QuestionRequest {
    pub question_id: String,
    pub request_id: String,
    pub question: String,
    pub options: Vec<String>,
    pub status: String,
    pub response_message_id: Option<i64>,
}

/// These are user-disclosed path strings, not file contents, snapshots or read grants.
pub(crate) fn merge_paths(
    existing: &[String],
    paths: &[std::path::PathBuf],
) -> Result<Vec<String>> {
    let mut result = existing.to_vec();
    for path in paths {
        let p = path
            .to_str()
            .ok_or("File path is not representable as UTF-8")?;
        if !path.is_absolute() || p.chars().any(|c| c == '\0') || p.len() > 4096 {
            return Err("Expected an absolute local path up to 4096 bytes".into());
        }
        if !result.iter().any(|old| old == p) {
            result.push(p.to_owned());
        }
    }
    if result.len() > MAX_ATTACHMENTS || json(&result)?.len() > MAX_PATH_BYTES {
        return Err("Too many attached paths (16 files / 16 KiB maximum)".into());
    }
    Ok(result)
}

impl Store {
    pub(super) fn init_composer(db: &Connection) -> Result<()> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS chat_recipient_selection(chat_id TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,agent_ref TEXT NOT NULL); CREATE TABLE IF NOT EXISTS message_composer(message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE, attachments TEXT NOT NULL DEFAULT '[]', question_answer TEXT); CREATE TABLE IF NOT EXISTS chat_questions(question_id TEXT PRIMARY KEY, agent TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE, session_id TEXT NOT NULL, request_id TEXT NOT NULL, question TEXT NOT NULL, options TEXT NOT NULL, status TEXT NOT NULL, response_message_id INTEGER REFERENCES messages(id) ON DELETE SET NULL, created_at INTEGER NOT NULL DEFAULT (unixepoch()), UNIQUE(agent,session_id,request_id)); CREATE INDEX IF NOT EXISTS chat_questions_pending ON chat_questions(agent,status,created_at); UPDATE chat_questions SET status='expired' WHERE status='pending';").map_err(err)
    }
    // Existing selections store their anchor identity. Resolve the slot from that
    // exact historical address, then project its current Worker occupant. No old
    // messages, grants or assignments move when the projection changes.
    const RECIPIENT_SELECTION_SQL:&str="SELECT s.chat_id,coalesce(
        (SELECT new_ar.agent_ref FROM pool_slot_last_identity l
         JOIN pool_runs current ON current.id=l.run_id AND current.role='worker'
         JOIN pool_agent_runs new_ar ON new_ar.run_id=current.id
         WHERE l.slot=coalesce(
           (SELECT slot FROM pool_slot_reservations q WHERE q.chat_id=s.chat_id),
           (SELECT old.slot FROM pool_agent_runs old_ar JOIN pool_runs old ON old.id=old_ar.run_id
            WHERE old_ar.agent_ref=s.agent_ref AND old.connected_at IS NOT NULL ORDER BY old.rowid DESC LIMIT 1),
           (SELECT old.slot FROM pool_agent_pending_addresses p JOIN pool_runs old ON old.id=p.previous_run_id WHERE p.agent_ref=s.agent_ref))),
        s.agent_ref) FROM chat_recipient_selection s";
    fn selected_recipient_in(db:&Connection,chat:&str)->Result<Option<String>> {
        db.query_row(&format!("{} WHERE s.chat_id=?1",Self::RECIPIENT_SELECTION_SQL),[chat],|r|r.get(1)).optional().map_err(err)
    }
    pub(crate) fn chat_recipient_selections(&self)->Result<std::collections::HashMap<String,String>> {
        let db=self.0.lock().unwrap();
        let mut stmt=db.prepare(Self::RECIPIENT_SELECTION_SQL).map_err(err)?;
        let rows=stmt.query_map([],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;
        rows.collect::<rusqlite::Result<_>>().map_err(err)
    }
    pub(crate) fn select_chat_recipient(&self,chat:&str,agent_ref:&str)->Result<()> {
        self.require_app_running()?;
        self.require_pool_owner()?;
        if !self.list_agent_identities()?.iter().any(|a|a.agent_ref==agent_ref&&a.role==crate::pool::WORKER){
            return Err("Choose an authorized Worker.".into());
        }
        let mut conn=self.0.lock().unwrap();let db=conn.transaction().map_err(err)?;
        if !Self::is_pool_chat(&db,chat)? || Self::pool_leader_chat_id(&db)?.as_deref()==Some(chat){
            return Err("Choose a regular managed chat for this Worker.".into());
        }
        let selected_slot:Option<i64>=db.query_row("SELECT r.slot FROM pool_agent_runs ar JOIN pool_runs r ON r.id=ar.run_id WHERE ar.agent_ref=?1 ORDER BY r.rowid DESC LIMIT 1",[agent_ref],|r|r.get(0)).optional().map_err(err)?;
        if let Some(slot)=selected_slot {db.execute("DELETE FROM pool_slot_reservations WHERE chat_id=?1 AND slot<>?2 AND NOT EXISTS(SELECT 1 FROM pool_assignments a WHERE a.chat_id=?1 AND a.ended_at IS NULL)",params![chat,slot]).map_err(err)?;}
        db.execute("INSERT INTO chat_recipient_selection(chat_id,agent_ref) VALUES(?1,?2)
            ON CONFLICT(chat_id) DO UPDATE SET agent_ref=excluded.agent_ref",params![chat,agent_ref]).map_err(err)?;
        db.commit().map_err(err)?;Ok(())
    }
    pub(super) fn expire_questions(db: &Connection, agent: &str) -> Result<()> {
        db.execute(
            "UPDATE chat_questions SET status='expired' WHERE agent=?1 AND status='pending'",
            [agent],
        )
        .map_err(err)?;
        Ok(())
    }
    fn question_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<QuestionRequest> {
        Ok(QuestionRequest {
            question_id: r.get(0)?,
            request_id: r.get(1)?,
            question: r.get(2)?,
            options: decode(r.get(3)?, 3)?,
            status: r.get(4)?,
            response_message_id: r.get(5)?,
        })
    }
    pub(crate) fn ask_question(
        &self,
        id: &str,
        t: &str,
        key: &str,
        question: &str,
        options: Vec<String>,
    ) -> Result<QuestionRequest> {
        if key.is_empty()
            || key.len() > 128
            || question.trim().is_empty()
            || question.len() > 2048
            || !(2..=8).contains(&options.len())
            || options
                .iter()
                .any(|o| o.trim().is_empty() || o.len() > 512 || o.chars().any(|c| c.is_control()))
            || options
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != options.len()
        {
            return Err("Expected a question and 2–8 distinct nonempty options".into());
        }
        let mut conn = self.0.lock().unwrap();
        let db = conn.transaction().map_err(err)?;
        Self::auth(&db, id, t)?;
        let session = approval::session_id(t);
        if let Some(old)=db.query_row("SELECT question_id,request_id,question,options,status,response_message_id FROM chat_questions WHERE agent=?1 AND session_id=?2 AND request_id=?3",params![id,session,key],Self::question_row).optional().map_err(err)? {
            if old.question!=question || old.options!=options {return Err("request_id collision (question)".into());}
            return Ok(old);
        }
        let count: i64 = db
            .query_row(
                "SELECT count(*) FROM chat_questions WHERE agent=?1 AND status='pending'",
                [id],
                |r| r.get(0),
            )
            .map_err(err)?;
        if count >= 4 {
            return Err("At most four outstanding questions per chat".into());
        }
        let q = QuestionRequest {
            question_id: Uuid::new_v4().to_string(),
            request_id: key.into(),
            question: question.into(),
            options,
            status: "pending".into(),
            response_message_id: None,
        };
        db.execute("INSERT INTO chat_questions(question_id,agent,session_id,request_id,question,options,status) VALUES(?1,?2,?3,?4,?5,?6,'pending')",params![q.question_id,id,session,key,question,json(&q.options)?]).map_err(err)?;
        db.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(q)
    }
    pub(crate) fn local_questions(&self, id: &str) -> Result<Vec<QuestionRequest>> {
        let db = self.0.lock().unwrap();
        let mut stmt=db.prepare("SELECT question_id,request_id,question,options,status,response_message_id FROM chat_questions WHERE agent=?1 AND status='pending' ORDER BY created_at,rowid").map_err(err)?;
        stmt.query_map([id], Self::question_row)
            .map_err(err)?
            .collect::<rusqlite::Result<_>>()
            .map_err(err)
    }
    pub(crate) fn answer_question(
        &self,
        id: &str,
        qid: &str,
        option: Option<usize>,
        custom: &str,
    ) -> Result<i64> {
        let mut conn = self.0.lock().unwrap();
        let db = conn.transaction().map_err(err)?;
        let token: String = db
            .query_row("SELECT session FROM agents WHERE id=?1", [id], |r| {
                r.get::<_, Option<String>>(0)
            })
            .map_err(err)?
            .ok_or("Agent disconnected")?;
        let session = approval::session_id(&token);
        let q=db.query_row("SELECT question_id,request_id,question,options,status,response_message_id FROM chat_questions WHERE agent=?1 AND session_id=?2 AND question_id=?3 AND status='pending'",params![id,session,qid],Self::question_row).optional().map_err(err)?.ok_or("Question is no longer pending in this chat")?;
        let answer = match option {
            Some(i) => q.options.get(i).cloned().ok_or("Unknown option")?,
            None => custom.trim().to_owned(),
        };
        if answer.is_empty() || answer.len() > 4096 {
            return Err("Answer must contain 1–4096 bytes".into());
        }
        let response = QuestionAnswer {
            question_id: q.question_id.clone(),
            request_id: q.request_id,
            question: q.question,
            option_index: option,
            answer: answer.clone(),
        };
        let mid = Self::append(&db, id, "user", &answer, &Uuid::new_v4().to_string())?;
        db.execute(
            "INSERT INTO message_composer(message_id,question_answer) VALUES(?1,?2)",
            params![mid, json(&response)?],
        )
        .map_err(err)?;
        db.execute("UPDATE chat_questions SET status='answered',response_message_id=?2 WHERE question_id=?1",params![qid,mid]).map_err(err)?;
        Self::invalidate_steered_mutations(&db, id)?;
        self.commit_local_message(db, id, Some(&token), mid, &answer)?;
        Ok(mid)
    }
    pub(crate) fn send_user_attachments(
        &self,
        id: &str,
        text: &str,
        paths: &[String],
    ) -> Result<i64> {
        self.send_user_composed(id,text,paths,None)
    }
    pub(crate) fn send_user_composed(&self,id:&str,text:&str,paths:&[String],image:Option<(&str,&crate::attachments::ImageAttachment)>)->Result<i64>{
        self.send_user_composed_to(id,None,text,paths,image)
    }
    pub(crate) fn send_user_composed_to(&self,id:&str,assignment:Option<&str>,text:&str,paths:&[String],image:Option<(&str,&crate::attachments::ImageAttachment)>)->Result<i64>{
        self.append_owner_composed(id,assignment.map(OutboundRecipient::Assignment),text,paths,image,&[],false,None)
    }

    #[cfg(test)]
    pub(crate) fn send_user_composed_with_artifacts(&self,id:&str,assignment:Option<&str>,text:&str,
        paths:&[String],image:Option<(&str,&crate::attachments::ImageAttachment)>,artifacts:&[ArtifactDraft])->Result<i64>{
        self.append_owner_composed(id,assignment.map(OutboundRecipient::Assignment),text,paths,image,artifacts,false,None)
    }

    pub(crate) fn send_user_to_recipient(&self,id:&str,recipient:Option<OutboundRecipient<'_>>,text:&str,paths:&[String],image:Option<(&str,&crate::attachments::ImageAttachment)>)->Result<i64> {
        self.send_user_to_recipient_with_artifacts(id,recipient,text,paths,image,&[])
    }

    pub(crate) fn send_user_to_recipient_with_artifacts(&self,id:&str,recipient:Option<OutboundRecipient<'_>>,text:&str,
        paths:&[String],image:Option<(&str,&crate::attachments::ImageAttachment)>,artifacts:&[ArtifactDraft])->Result<i64>{
        self.require_app_running()?;
        if recipient.is_some() {self.require_pool_owner()?;}
        self.append_owner_composed(id,recipient,text,paths,image,artifacts,true,None)
    }

    pub(crate) fn send_new_chat(&self,id:&str,title:&str,project:Option<&str>,profile:Option<&str>,recipient:OutboundRecipient<'_>,text:&str,paths:&[String],artifacts:&[ArtifactDraft])->Result<i64>{
        self.require_app_running()?;
        self.require_pool_owner()?;
        self.append_owner_composed(id,Some(recipient),text,paths,None,artifacts,true,Some((title,project,profile)))
    }

    fn append_owner_composed(&self,id:&str,recipient:Option<OutboundRecipient<'_>>,text:&str,paths:&[String],image:Option<(&str,&crate::attachments::ImageAttachment)>,artifacts:&[ArtifactDraft],lease:bool,new_chat:Option<(&str,Option<&str>,Option<&str>)>)->Result<i64>{
        let paths = merge_paths(
            &[],
            &paths.iter().map(std::path::PathBuf::from).collect::<Vec<_>>(),
        )?;
        if paths.is_empty() && image.is_none() && artifacts.is_empty() {
            if recipient.is_none() { return self.send_user(id,text); }
            if text.trim().is_empty() { return Err("Message cannot be empty".into()); }
        }
        let mut records:Vec<_>=artifacts.iter().map(ArtifactDraft::record).collect();
        // Existing signing protocol covers the complete text, including this canonical
        // immutable ID/content digest manifest. No new unsigned authority field.
        let manifest;
        let text=if records.is_empty(){text}else{
            let signed_entries=records.iter().map(|a|serde_json::json!({"id":a.id,"sha256":a.sha256})).collect::<Vec<_>>();
            manifest=format!("{text}\n\n```agent-chat-artifacts\n{}\n```",json(&signed_entries)?);
            &manifest
        };
        if text.len() > 65536 {
            return Err("Invalid message size".into());
        }
        let mut conn = self.0.lock().unwrap();
        let db = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        if let Some((title,project,profile))=new_chat {
            let root=project.map(|p|db.query_row("SELECT root FROM projects WHERE id=?1",[p],|r|r.get::<_,String>(0)).map_err(err)).transpose()?;
            Self::insert_pool_chat_in(&db,id,title,false,root.as_deref(),true)?;
            if let Some(profile)=profile{Self::set_admin_command_profile_in(&db,id,profile)?;}
            if let Some(OutboundRecipient::SelectedIdentity(agent_ref))=recipient {
                db.execute("INSERT INTO chat_recipient_selection(chat_id,agent_ref) VALUES(?1,?2)",params![id,agent_ref]).map_err(err)?;
            }
        }
        let assigned=match recipient {
            Some(OutboundRecipient::Identity(agent_ref))=>Self::prepare_offline_identity_run_in(&db,agent_ref,id)?,
            Some(OutboundRecipient::SelectedIdentity(agent_ref))=>{
                let selected:Option<String>=Self::selected_recipient_in(&db,id)?;
                if selected.as_deref()!=Some(agent_ref){return Err("Selected slot changed while sending; draft was kept. Retry after the recipient refreshes.".into());}
                Self::prepare_offline_identity_run_in(&db,agent_ref,id)?
            },
            Some(OutboundRecipient::AvailableWorker(run))=>Some(Self::claim_worker_for_owner_send(&db,run,id)?),
            Some(OutboundRecipient::Assignment(id))=>Some(id.to_owned()),
            Some(OutboundRecipient::ContinueWorker{run,assignment})=>Some(Self::continue_worker_for_owner_send(&db,run,id,assignment)?),
            None=>None,
        };
        let assignment=assigned.as_deref();
        // Identity routing validated (including the deliberate offline state) in the same IMMEDIATE transaction.
        if !matches!(recipient,Some(OutboundRecipient::Identity(_)|OutboundRecipient::SelectedIdentity(_))){Self::check_pool_outbound(&db,id,assignment)?;}
        if lease && let Some(a)=assignment {Self::mark_owner_task_lease(&db,a)?;}
        let (resume,session):(String,Option<String>)=db.query_row("SELECT resume,session FROM agents WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;
        if image.is_some_and(|(target,_)|target!=resume){return Err("Chat was replaced before sending image".into());}
        // Attachment-only messages are legitimate.
        db.execute(
            "INSERT INTO messages(agent,role,text,request_id) VALUES(?1,'user',?2,?3)",
            params![id, text, Uuid::new_v4().to_string()],
        )
        .map_err(err)?;
        let mid = db.last_insert_rowid();
        if let Some(assignment)=assignment{Self::record_pool_outbound(&db,mid,assignment)?;}
        else if matches!(recipient,Some(OutboundRecipient::Identity(_)|OutboundRecipient::SelectedIdentity(_))){
            db.execute("INSERT INTO pool_slot_context(message_id,chat_id,slot,reason) SELECT ?1,chat_id,slot,'offline' FROM pool_slot_reservations WHERE chat_id=?2",params![mid,id]).map_err(err)?;
        }
        db.execute(
            "INSERT INTO message_composer(message_id,attachments) VALUES(?1,?2)",
            params![mid, json(&paths)?],
        )
        .map_err(err)?;
        if let Some((_,image))=image{Self::insert_image(&db,mid,image.info.local_path.as_deref().unwrap_or(""),image)?;}
        for (record,draft) in records.iter_mut().zip(artifacts) {
            record.message_id=Some(mid);
            Self::insert_chat_artifact(&db,id,record,draft,None)?;
        }
        Self::invalidate_steered_mutations(&db, id)?;
        self.commit_local_message(db, id, if assignment.is_none()&&matches!(recipient,Some(OutboundRecipient::Identity(_)|OutboundRecipient::SelectedIdentity(_))){None}else{session.as_deref()}, mid, text)?;
        Ok(mid)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum OutboundRecipient<'a> {
    Identity(&'a str),
    SelectedIdentity(&'a str),
    Assignment(&'a str),
    AvailableWorker(&'a str),
    ContinueWorker{run:&'a str,assignment:&'a str},
}
impl<'a> OutboundRecipient<'a> {
    pub(crate) fn worker_run(self)->Option<&'a str>{
        match self {
            Self::AvailableWorker(run)|Self::ContinueWorker{run,..}=>Some(run),
            Self::Assignment(_)|Self::Identity(_)|Self::SelectedIdentity(_)=>None,
        }
    }
}

pub(super) fn decode<T: serde::de::DeserializeOwned>(
    s: String,
    column: usize,
) -> rusqlite::Result<T> {
    serde_json::from_str(&s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, Box::new(e))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn attachments_are_metadata_and_survive_delivery() {
        let s = Store::open(Path::new(":memory:")).unwrap();
        let a = s.connect("a", "A", None).unwrap();
        let b = s.connect("b", "B", None).unwrap();
        let p = std::env::temp_dir()
            .join("does not exist.zip")
            .to_str()
            .unwrap()
            .to_owned();
        let mid = s
            .send_user_attachments("a", "", &[p.clone(), p.clone()])
            .unwrap();
        let m = s.history("a").unwrap().pop().unwrap();
        assert_eq!(m.id, mid);
        assert_eq!(m.text, "");
        assert_eq!(m.attachments, vec![p.clone()]);
        assert_eq!(
            s.inbox_page("a", &a.session_token, None, 32, None, true)
                .unwrap()["messages"][0]["attachments"],
            serde_json::json!([p])
        );
        assert_eq!(
            s.pull("a", &a.session_token, 0)
                .unwrap()
                .unwrap()
                .attachments,
            m.attachments
        );
        assert!(s.pull("b", &b.session_token, 0).unwrap().is_none());
        assert!(
            s.send_user_attachments("a", "x", &["relative".into()])
                .is_err()
        );
    }
    #[test]
    fn persisted_attachment_and_question_response_survive_restart() {
        let db_path = std::env::temp_dir().join(format!("composer-{}.sqlite", Uuid::new_v4()));
        let s = Store::open(&db_path).unwrap();
        let a = s.connect("a", "A", None).unwrap();
        let t = &a.session_token;
        let path = std::env::temp_dir()
            .join("file with spaces.bin")
            .to_str()
            .unwrap()
            .to_owned();
        let mid = s
            .send_user_attachments("a", "Inspect this", &[path.clone()])
            .unwrap();
        let q = s
            .ask_question("a", t, "q", "Which?", vec!["A".into(), "B".into()])
            .unwrap();
        let reply = s.answer_question("a", &q.question_id, None, "C").unwrap();
        s.ask_question(
            "a",
            t,
            "unanswered",
            "Next?",
            vec!["Yes".into(), "No".into()],
        )
        .unwrap();
        let page = s.inbox_page("a", t, None, 32, None, false).unwrap();
        assert_eq!(
            page["messages"][0]["attachments"],
            serde_json::json!([path])
        );
        assert_eq!(page["messages"][1]["question_answer"]["answer"], "C");
        drop(s);
        let s = Store::open(&db_path).unwrap();
        let a = s.connect("a", "A", Some(&a.resume_token)).unwrap();
        let rows = s
            .history_page("a", super::super::HistoryRequest::Latest, &[])
            .unwrap()
            .0;
        assert_eq!(rows[0].id, mid);
        assert_eq!(rows[0].attachments, vec![path]);
        assert_eq!(rows[1].id, reply);
        assert_eq!(
            rows[1].question_answer.as_ref().unwrap().question_id,
            q.question_id
        );
        assert!(s.local_questions("a").unwrap().is_empty());
        let page = s
            .inbox_page("a", &a.session_token, None, 32, None, true)
            .unwrap();
        assert_eq!(page["messages"].as_array().unwrap().len(), 2);
        assert_eq!(
            page["messages"][1]["question_answer"]["option_index"],
            serde_json::Value::Null
        );
        drop(s);
        let _ = std::fs::remove_file(db_path);
    }
    #[test]
    fn questions_are_correlated_idempotent_and_not_approvals() {
        let s = Store::open(Path::new(":memory:")).unwrap();
        let a = s.connect("a", "A", None).unwrap();
        let b = s.connect("b", "B", None).unwrap();
        let t = &a.session_token;
        let options = vec!["A".into(), "B".into()];
        let q = s
            .ask_question("a", t, "q", "Which?", options.clone())
            .unwrap();
        assert_eq!(
            q,
            s.ask_question("a", t, "q", "Which?", options.clone())
                .unwrap()
        );
        assert!(
            s.ask_question("a", t, "q", "Changed?", options.clone())
                .is_err()
        );
        assert!(s.answer_question("b", &q.question_id, Some(0), "").is_err());
        assert!(
            s.ask_question("a", &b.session_token, "b", "Which?", options.clone())
                .is_err()
        );
        assert!(s.answer_question("a", &q.question_id, Some(9), "").is_err());
        let mid = s.answer_question("a", &q.question_id, Some(1), "").unwrap();
        assert!(
            s.answer_question("a", &q.question_id, None, "other")
                .is_err()
        );
        let page = s.inbox_page("a", t, None, 32, None, true).unwrap();
        assert_eq!(page["messages"][0]["question_answer"]["option_index"], 1);
        assert_eq!(page["messages"][0]["content"][0]["text"], "B");
        assert_eq!(
            s.ask_question("a", t, "q", "Which?", options.clone())
                .unwrap()
                .response_message_id,
            Some(mid)
        );
        assert!(s.authenticated_inbox("a", t).unwrap().pending());
        let q = s
            .ask_question("a", t, "custom", "Which?", options.clone())
            .unwrap();
        s.answer_question("a", &q.question_id, None, "custom answer")
            .unwrap();
        assert_eq!(
            s.history("a")
                .unwrap()
                .last()
                .unwrap()
                .question_answer
                .as_ref()
                .unwrap()
                .answer,
            "custom answer"
        );
        let q = s.ask_question("a", t, "stale", "Which?", options).unwrap();
        let _a = s.connect("a", "A", Some(&a.resume_token)).unwrap();
        assert!(s.local_questions("a").unwrap().is_empty());
        assert!(s.answer_question("a", &q.question_id, Some(0), "").is_err());
        s.delete_chat("a").unwrap();
        assert_eq!(
            s.0.lock()
                .unwrap()
                .query_row("SELECT count(*) FROM chat_questions", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}
