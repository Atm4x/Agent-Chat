use super::*;
use crate::task_plan::{Plan, PlanAuthor, Step, TaskState};

impl Store {
    pub(super) fn init_plan(db: &Connection) -> Result<()> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS chat_plan(
            chat TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,
            revision INTEGER NOT NULL, payload TEXT NOT NULL);
          CREATE TABLE IF NOT EXISTS chat_plan_receipt(
            chat TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
            assignment TEXT NOT NULL, request_id TEXT NOT NULL,
            revision INTEGER NOT NULL, payload TEXT NOT NULL,
            PRIMARY KEY(chat,assignment,request_id));
          CREATE TABLE IF NOT EXISTS chat_plan_binding(
            chat TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,
            assignment TEXT NOT NULL, owner_message_id INTEGER NOT NULL, revision INTEGER NOT NULL,
            finished INTEGER NOT NULL DEFAULT 0);
          CREATE TABLE IF NOT EXISTS chat_plan_presentation(
            chat TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,
            assignment TEXT NOT NULL, plan_id TEXT NOT NULL,
            revision INTEGER NOT NULL);
          CREATE TABLE IF NOT EXISTS chat_plan_archive(
            chat TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
            revision INTEGER NOT NULL, payload TEXT NOT NULL, PRIMARY KEY(chat,revision));
          CREATE INDEX IF NOT EXISTS chat_plan_receipt_revision ON chat_plan_receipt(chat,revision);")
            .map_err(err)
    }
    pub(super) fn plan_at(db: &Connection, chat: &str) -> Result<Plan> {
        let raw: Option<String> = db
            .query_row("SELECT payload FROM chat_plan WHERE chat=?1", [chat], |r| {
                r.get(0)
            })
            .optional()
            .map_err(err)?;
        let mut plan:Plan=raw.as_deref().map(from_json).transpose()?.unwrap_or_default();
        Self::decorate_plan(db,chat,&mut plan)?;
        Ok(plan)
    }
    fn decorate_plan(db:&Connection,chat:&str,plan:&mut Plan)->Result<()> {
        if plan.cancelled_at.is_some(){plan.task_state=Some(TaskState::Cancelled);return Ok(());}
        if db.query_row("SELECT EXISTS(SELECT 1 FROM chat_plan_presentation WHERE chat=?1 AND revision=?2)",params![chat,plan.revision],|r|r.get::<_,bool>(0)).map_err(err)? {
            return Ok(());
        }
        // Legacy plans retain their historical display state until explicitly updated.
        let binding=db.query_row("SELECT b.owner_message_id,a.ended_at,b.finished,
            EXISTS(SELECT 1 FROM messages m JOIN pool_message_origin o ON o.message_id=m.id WHERE m.agent=b.chat AND m.role='user' AND o.source='desktop' AND m.id>b.owner_message_id)
            FROM chat_plan_binding b JOIN pool_assignments a ON a.id=b.assignment WHERE b.chat=?1 AND b.revision=?2",
            params![chat,plan.revision],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,Option<i64>>(1)?,r.get::<_,bool>(2)?,r.get::<_,bool>(3)?))).optional().map_err(err)?;
        if let Some((mid,ended,finished,newer))=binding{plan.owner_message_id=Some(mid);plan.task_state=Some(if newer{TaskState::NewerInstruction}else if finished{TaskState::Finished}else if ended.is_some(){TaskState::AssignmentEnded}else{TaskState::Active});}
        Ok(())
    }
    #[cfg(any(feature = "desktop", test))]
    pub(crate) fn local_plan(&self, chat: &str) -> Result<Plan> {
        Self::plan_at(&self.0.lock().unwrap(), chat)
    }
    #[cfg(feature = "desktop")]
    pub(crate) fn plan_generation(&self) -> u64 {
        self.3
            .plan_generation
            .load(std::sync::atomic::Ordering::Acquire)
    }
    /// A target is a presentation address, never an assignment credential.
    /// A designated live Leader may edit only an owner-reserved, currently
    /// assigned Worker chat in this local pool. The check and mutation share
    /// one database transaction; an unavailable target cannot silently fall back.
    fn plan_target(db: &Connection, caller: &pool_store::Runtime,
        own: &crate::pool::Assignment, target: Option<&str>) -> Result<crate::pool::Assignment> {
        let Some(chat) = target.filter(|chat| *chat != own.chat_id) else {return Ok(own.clone())};
        if caller.role != crate::pool::LEADER || Self::pool_leader_chat_id(db)?.as_deref()!=Some(&own.chat_id) {
            return Err("Only the designated Leader can address an assigned Worker plan".into());
        }
        db.query_row("SELECT a.id,a.chat_id,a.after_id FROM pool_slot_reservations s
            JOIN pool_chats c ON c.id=s.chat_id AND c.archived=0
            JOIN pool_assignments a ON a.chat_id=s.chat_id AND a.ended_at IS NULL
            JOIN pool_runs r ON r.id=a.run_id AND r.slot=s.slot AND r.role='worker'
            WHERE s.chat_id=?1 AND r.phase='connected' AND r.lease_expires_at>?2
              AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats d WHERE d.id=s.chat_id)
              AND NOT EXISTS(SELECT 1 FROM pool_stop_requests t WHERE t.run_id=r.id AND t.phase IN ('pending','accepted'))
              AND NOT EXISTS(SELECT 1 FROM pool_controls x WHERE x.run_id=r.id AND x.kind IN ('restore','reset') AND x.state IN ('pending','accepted'))",
            params![chat,crate::approval::now() as i64],|r|Ok(crate::pool::Assignment{id:r.get(0)?,chat_id:r.get(1)?,after_id:r.get(2)?}))
            .optional().map_err(err)?.ok_or_else(||"Target is not a live assigned Worker chat in the owner's managed pool".into())
    }
    pub(crate) fn managed_plan(&self, run: &str, token: &str, assignment: &str) -> Result<Plan> {
        self.managed_plan_target(run,token,assignment,None)
    }
    pub(crate) fn managed_plan_target(&self, run: &str, token: &str, assignment: &str,target:Option<&str>) -> Result<Plan> {
        self.require_app_running()?;
        let db = self.0.lock().unwrap();
        let r = pool_store::check_runtime(&db, run, token)?;
        let a = pool_store::check_assignment(&db, &r, assignment)?;
        let target=Self::plan_target(&db,&r,&a,target)?;
        Self::plan_at(&db, &target.chat_id)
    }
    /// Archive this exact visible local plan; leave host/assignment/message
    /// state untouched. A later owner instruction can receive a new plan.
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn cancel_local_plan(&self,chat:&str,expected:i64)->Result<Plan>{
        self.require_app_running()?;
        self.require_pool_owner()?;
        let mut conn=self.0.lock().unwrap();
        let db=conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let mut plan=Self::plan_at(&db,chat)?;
        if plan.revision!=expected || expected==0 || plan.task_state!=Some(TaskState::Active)
            || !plan.steps.iter().any(|s|s.status!=crate::task_plan::Status::Completed) {
            return Err("The plan changed or is no longer active.".into());
        }
        plan.revision=plan.revision.checked_add(1).ok_or("Plan revision exhausted")?;
        plan.cancelled_at=Some(crate::approval::now());
        plan.task_state=Some(TaskState::Cancelled);
        plan.authored_by=Some(PlanAuthor{role:"owner".into(),chat_id:chat.into()});
        let payload=json(&plan)?;
        let updated=db.execute("UPDATE chat_plan SET revision=?2,payload=?3 WHERE chat=?1 AND revision=?4",
            params![chat,plan.revision,payload,expected]).map_err(err)?;
        if updated!=1{return Err("The plan changed or is no longer active.".into());}
        db.execute("INSERT INTO chat_plan_archive(chat,revision,payload) VALUES(?1,?2,?3)",
            params![chat,plan.revision,payload]).map_err(err)?;
        db.commit().map_err(err)?;
        drop(conn);
        self.3.plan_generation.fetch_add(1,std::sync::atomic::Ordering::AcqRel);
        self.2.notify_waiters();
        Ok(plan)
    }

    #[cfg(test)]
    pub(crate) fn update_managed_plan(
        &self,
        run: &str,
        token: &str,
        assignment: &str,
        key: &str,
        expected: i64,
        explanation: Option<String>,
        steps: Vec<Step>,
    ) -> Result<Plan> {
        self.update_managed_plan_for_message(run,token,assignment,key,expected,explanation,steps,None,None,None,None)
    }
    pub(crate) fn update_managed_plan_for_message(
        &self,run:&str,token:&str,assignment:&str,key:&str,expected:i64,
        explanation:Option<String>,steps:Vec<Step>,owner_message_id:Option<i64>,
        work_context:Option<String>,verification_note:Option<String>,action:Option<&str>,
    )->Result<Plan>{
        self.update_managed_plan_target(run,token,assignment,key,expected,explanation,steps,owner_message_id,work_context,verification_note,action,None)
    }
    pub(crate) fn update_managed_plan_target(
        &self,run:&str,token:&str,assignment:&str,key:&str,expected:i64,
        explanation:Option<String>,steps:Vec<Step>,owner_message_id:Option<i64>,
        work_context:Option<String>,verification_note:Option<String>,action:Option<&str>,target:Option<&str>,
    )->Result<Plan>{
        self.require_app_running()?;
        if key.is_empty() || key.len() > 128 || key.chars().any(char::is_control) {
            return Err("Invalid plan request_id".into());
        }
        let mut plan = Plan::update(expected, explanation, steps, work_context.clone(), verification_note.clone())?;
        // Keep legacy receipt comparison for callers who omit an explicit binding.
        plan.owner_message_id=owner_message_id;
        let action=action.unwrap_or("update");
        if !matches!(action,"update"|"replace"|"complete"|"archive"){return Err("Invalid plan_action".into());}
        let payload = if action=="update"{json(&plan)?}else{json(&(&plan,action))?};
        let mut conn = self.0.lock().unwrap();
        let db = conn.transaction().map_err(err)?;
        let r = pool_store::check_runtime(&db, run, token)?;
        let caller = pool_store::check_assignment(&db, &r, assignment)?;
        let a=Self::plan_target(&db,&r,&caller,target)?;
        if let Some(raw)=db.query_row("SELECT payload FROM chat_plan_receipt WHERE chat=?1 AND assignment=?2 AND request_id=?3",
            params![a.chat_id,caller.id,key],|r|r.get::<_,String>(0)).optional().map_err(err)?{
            let (request,mut receipt)=match from_json::<(String,Plan)>(&raw) {
                Ok(pair)=>pair,
                Err(_)=>(raw.clone(),from_json::<Plan>(&raw)?),
            };
            if request!=payload{return Err("Plan request_id collision".into());}
            let live=Self::plan_at(&db,&a.chat_id)?;
            if live.cancelled_at.is_some() {
                return Err("PLAN_CANCELLED: the owner cancelled this plan".into());
            }
            Self::decorate_plan(&db,&a.chat_id,&mut receipt)?;
            return Ok(receipt);
        }
        // A plan is presentation only. Own live assignment or designated scoped Leader owns updates;
        // owner task/steering/operation authorization are independent.
        let revision = db
            .query_row(
                "SELECT revision FROM chat_plan WHERE chat=?1",
                [&a.chat_id],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .map_err(err)?
            .unwrap_or(0);
        if revision != expected {
            return Err(format!(
                "PLAN_REVISION_CONFLICT: current revision is {revision}; read managed_get_plan"
            ));
        }
        let previous=Self::plan_at(&db,&a.chat_id)?;
        if previous.cancelled_at.is_some() && action!="replace"{return Err("PLAN_CANCELLED: explicitly replace the cancelled checklist".into());}
        if action=="update" && matches!(previous.task_state,Some(TaskState::Archived|TaskState::Finished)) && previous.plan_id.is_some(){return Err("PLAN_FINISHED: explicitly replace the closed checklist".into());}
        let same=action!="replace";
        if same{plan.explanation=plan.explanation.or(previous.explanation);plan.work_context=work_context.or(previous.work_context);}
        plan.verification_note=verification_note.or_else(||same.then_some(previous.verification_note).flatten());
        plan.owner_message_id=None;
        plan.authored_by=Some(PlanAuthor{role:r.role.clone(),chat_id:caller.chat_id.clone()});
        plan.plan_id=Some(if same{previous.plan_id.unwrap_or_else(||Uuid::new_v4().to_string())}else{Uuid::new_v4().to_string()});
        plan.task_state=Some(match action{"complete"=>TaskState::Finished,"archive"=>TaskState::Archived,_=>TaskState::Active});
        let saved_payload=json(&plan)?;
        db.execute(
            "INSERT INTO chat_plan(chat,revision,payload) VALUES(?1,?2,?3)
            ON CONFLICT(chat) DO UPDATE SET revision=excluded.revision,payload=excluded.payload",
            params![a.chat_id, plan.revision, saved_payload],
        )
        .map_err(err)?;
        db.execute("INSERT INTO chat_plan_presentation(chat,assignment,plan_id,revision) VALUES(?1,?2,?3,?4)
            ON CONFLICT(chat) DO UPDATE SET assignment=excluded.assignment,plan_id=excluded.plan_id,revision=excluded.revision",params![a.chat_id,a.id,plan.plan_id,plan.revision]).map_err(err)?;
        if matches!(action,"complete"|"archive") {db.execute("INSERT INTO chat_plan_archive(chat,revision,payload) VALUES(?1,?2,?3)",params![a.chat_id,plan.revision,saved_payload]).map_err(err)?;}
        db.execute("INSERT INTO chat_plan_receipt(chat,assignment,request_id,revision,payload) VALUES(?1,?2,?3,?4,?5)",
            params![a.chat_id,caller.id,key,plan.revision,json(&(payload,&plan))?]).map_err(err)?;
        db.execute(
            "DELETE FROM chat_plan_receipt WHERE chat=?1 AND revision <= ?2",
            params![a.chat_id, plan.revision - 256],
        )
        .map_err(err)?;
        db.commit().map_err(err)?;
        drop(conn);
        self.3
            .plan_generation
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        self.2.notify_waiters();
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn chat_plan_survives_restart_without_exposing_other_chat() {
        use super::*;
        let path =
            std::env::temp_dir().join(format!("chat-plan-fixture-{}.sqlite3", Uuid::new_v4()));
        let store = Store::open_with_desktop(&path, true).unwrap();
        let chat = store.create_pool_chat("Plan owner", true).unwrap();
        let other = store.create_pool_chat("Unrelated chat", false).unwrap();
        assert_ne!(chat, other, "fixture must have two distinct chat IDs");
        let run = Uuid::new_v4().to_string();
        store
            .queue_pool_launch(&run, Some(&chat), None, "gpt-6.2-sol", "worker", 20)
            .unwrap();
        let invite = store.pool_handoff(&run).unwrap()["invitation"]
            .as_str()
            .unwrap()
            .to_owned();
        store.ack_pool_launch(&run, &invite, true).unwrap();
        let worker = store.connect_pool_runtime_fixture(&run, &invite).unwrap();
        let token = &worker.runtime_token;
        let aid = &worker.assignment.as_ref().unwrap().id;
        let mid = store
            .send_user_composed_to(&chat, Some(aid), "Render a fixture plan.", &[], None)
            .unwrap();
        store.managed_inbox(&run, token, aid).unwrap();
        store.ack_managed_message(&run, token, aid, mid).unwrap();
        let plan = store
            .update_managed_plan_for_message(
                &run,
                token,
                aid,
                "durable-plan",
                0,
                None,
                vec![Step {
                    description: Some("Persist the optional detail".into()),
                    step: "Keep the fixture plan".into(),
                    status: crate::task_plan::Status::Pending,
                }],
                Some(mid),Some("Restorable context".into()),Some("One check passed".into()),None,
            )
            .unwrap();
        let other_run = Uuid::new_v4().to_string();
        store
            .queue_pool_launch(&other_run, Some(&other), None, "gpt-6.2-sol", "worker", 20)
            .unwrap();
        let other_invite = store.pool_handoff(&other_run).unwrap()["invitation"]
            .as_str()
            .unwrap()
            .to_owned();
        store
            .ack_pool_launch(&other_run, &other_invite, true)
            .unwrap();
        let other_worker = store
            .connect_pool_runtime_fixture(&other_run, &other_invite)
            .unwrap();
        let other_assignment = &other_worker.assignment.as_ref().unwrap().id;
        assert!(
            store
                .managed_plan(&other_run, &other_worker.runtime_token, other_assignment)
                .unwrap()
                .steps
                .is_empty()
        );
        assert!(
            store
                .managed_plan(&other_run, &other_worker.runtime_token, aid)
                .is_err()
        );
        let cancelled=store.cancel_local_plan(&chat,plan.revision).unwrap();
        drop(store);
        let reopened = Store::open_with_desktop(&path, true).unwrap();
        assert_eq!(reopened.local_plan(&chat).unwrap(), cancelled);
        {
            let db=reopened.0.lock().unwrap();
            let archive:String=db.query_row("SELECT payload FROM chat_plan_archive WHERE chat=?1 AND revision=?2",params![chat,cancelled.revision],|r|r.get(0)).unwrap();
            assert_eq!(from_json::<Plan>(&archive).unwrap().verification_note,cancelled.verification_note);
        }
        assert!(reopened.local_plan(&other).unwrap().steps.is_empty());
        drop(reopened);
        std::fs::remove_file(path).unwrap();
    }
}
