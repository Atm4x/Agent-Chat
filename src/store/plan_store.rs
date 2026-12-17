use super::*;
use crate::task_plan::{Plan, Step};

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
          CREATE INDEX IF NOT EXISTS chat_plan_receipt_revision ON chat_plan_receipt(chat,revision);")
            .map_err(err)
    }
    fn plan_at(db: &Connection, chat: &str) -> Result<Plan> {
        let raw: Option<String> = db
            .query_row("SELECT payload FROM chat_plan WHERE chat=?1", [chat], |r| {
                r.get(0)
            })
            .optional()
            .map_err(err)?;
        raw.as_deref()
            .map(from_json)
            .transpose()
            .map(Option::unwrap_or_default)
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
    pub(crate) fn managed_plan(&self, run: &str, token: &str, assignment: &str) -> Result<Plan> {
        self.require_app_running()?;
        let db = self.0.lock().unwrap();
        let r = pool_store::check_runtime(&db, run, token)?;
        let a = pool_store::check_assignment(&db, &r, assignment)?;
        Self::plan_at(&db, &a.chat_id)
    }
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
        self.require_app_running()?;
        if key.is_empty() || key.len() > 128 || key.chars().any(char::is_control) {
            return Err("Invalid plan request_id".into());
        }
        let plan = Plan::update(expected, explanation, steps)?;
        let payload = json(&plan)?;
        let mut conn = self.0.lock().unwrap();
        let db = conn.transaction().map_err(err)?;
        let r = pool_store::check_runtime(&db, run, token)?;
        let a = pool_store::check_assignment(&db, &r, assignment)?;
        if let Some(raw)=db.query_row("SELECT payload FROM chat_plan_receipt WHERE chat=?1 AND assignment=?2 AND request_id=?3",
            params![a.chat_id,a.id,key],|r|r.get::<_,String>(0)).optional().map_err(err)?{
            if raw!=payload{return Err("Plan request_id collision".into());}
            return from_json(&raw);
        }
        Self::pool_mutation_revision(&db, &a.chat_id, a.after_id)?;
        if !Self::managed_owner_message_delivered(&db, &a.chat_id, &a.id)? {
            return Err("Read the first owner message before publishing a plan".into());
        }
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
        db.execute(
            "INSERT INTO chat_plan(chat,revision,payload) VALUES(?1,?2,?3)
            ON CONFLICT(chat) DO UPDATE SET revision=excluded.revision,payload=excluded.payload",
            params![a.chat_id, plan.revision, payload],
        )
        .map_err(err)?;
        db.execute("INSERT INTO chat_plan_receipt(chat,assignment,request_id,revision,payload) VALUES(?1,?2,?3,?4,?5)",
            params![a.chat_id,a.id,key,plan.revision,payload]).map_err(err)?;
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
            .update_managed_plan(
                &run,
                token,
                aid,
                "durable-plan",
                0,
                None,
                vec![Step {
                    step: "Keep the fixture plan".into(),
                    status: crate::task_plan::Status::Completed,
                }],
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
        drop(store);
        let reopened = Store::open_with_desktop(&path, true).unwrap();
        assert_eq!(reopened.local_plan(&chat).unwrap(), plan);
        assert!(reopened.local_plan(&other).unwrap().steps.is_empty());
        drop(reopened);
        std::fs::remove_file(path).unwrap();
    }
}
