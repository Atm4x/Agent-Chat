//! The local controller publishes typed requests and receipts only. This module
//! owns no external network client and never interprets conversation text.
use super::pool_store::{self, check_runtime, free_slots, has_active_leader, pool_assignment};
use super::*;
use crate::pool::{self, ControlEvent};
use serde_json::{Value, json};

fn now() -> i64 {
    approval::now() as i64
}
fn hash(s: &str) -> String {
    approval::b64(&approval::hash(s.as_bytes()))
}
fn note(s: &str) -> Result<()> {
    if s.len() > 420 || s.chars().any(|c| c.is_control()) {
        Err("Use a short public outcome (no credentials or control characters)".into())
    } else {
        Ok(())
    }
}

pub(super) fn init(db: &Connection) -> Result<()> {
    db.execute_batch("
       UPDATE pool_runs SET role='worker' WHERE role NOT IN ('worker','leader');
       CREATE UNIQUE INDEX IF NOT EXISTS pool_one_leader ON pool_runs(role)
           WHERE role='leader' AND phase IN ('pending','accepted','connected','reconcile');
       CREATE TRIGGER IF NOT EXISTS pool_two_roles_insert BEFORE INSERT ON pool_runs
           WHEN NEW.role NOT IN ('worker','leader') BEGIN SELECT RAISE(ABORT,'Unknown pool role'); END;
       CREATE TRIGGER IF NOT EXISTS pool_two_roles_update BEFORE UPDATE OF role ON pool_runs
           WHEN NEW.role NOT IN ('worker','leader') BEGIN SELECT RAISE(ABORT,'Unknown pool role'); END;
       CREATE TABLE IF NOT EXISTS pool_control_pair(
           singleton INTEGER PRIMARY KEY CHECK(singleton=1),
           invitation_hash TEXT,
           invitation_expires INTEGER,
           token_hash TEXT,
           token_expires INTEGER
       );
       CREATE TABLE IF NOT EXISTS pool_controls(
           id TEXT PRIMARY KEY,
           run_id TEXT NOT NULL REFERENCES pool_runs(id),
           kind TEXT NOT NULL CHECK(kind IN ('launch','stop','restore','reset')),
           replacement TEXT REFERENCES pool_runs(id),
           chat_id TEXT,
           source TEXT NOT NULL,
           state TEXT NOT NULL CHECK(state IN ('pending','accepted','refused','error','confirmed')),
           revision INTEGER NOT NULL,
           detail TEXT NOT NULL
       );
       CREATE INDEX IF NOT EXISTS pool_control_by_run ON pool_controls(run_id,kind,state);
       CREATE UNIQUE INDEX IF NOT EXISTS pool_one_open_change ON pool_controls(run_id)
           WHERE kind IN ('restore','reset') AND state IN ('pending','accepted');
       CREATE TABLE IF NOT EXISTS pool_control_log(
           seq INTEGER PRIMARY KEY AUTOINCREMENT,
           id TEXT NOT NULL REFERENCES pool_controls(id),
           revision INTEGER NOT NULL,
           replacement TEXT,
           state TEXT NOT NULL,
           source TEXT NOT NULL,
           detail TEXT NOT NULL,
           at INTEGER NOT NULL,
           UNIQUE(id,revision)
       );
       CREATE TABLE IF NOT EXISTS pool_worker_idle(
           run_id TEXT PRIMARY KEY REFERENCES pool_runs(id),
           state TEXT NOT NULL CHECK(state IN ('first','working','between')),
           deadline INTEGER,
           latest_message INTEGER,
           CHECK((state='working')=(deadline IS NULL))
       );
       CREATE INDEX IF NOT EXISTS pool_idle_deadline ON pool_worker_idle(deadline) WHERE deadline IS NOT NULL;
       CREATE TABLE IF NOT EXISTS pool_deleted_chats(
           id TEXT PRIMARY KEY REFERENCES pool_chats(id)
       );
       INSERT OR IGNORE INTO pool_controls(id,run_id,kind,chat_id,source,state,revision,detail)
          SELECT 'launch:'||id,id,'launch',requested_chat,'migration',phase,1,'Existing launch request'
             FROM pool_runs WHERE phase IN ('pending','accepted');
       INSERT OR IGNORE INTO pool_controls(id,run_id,kind,chat_id,source,state,revision,detail)
          SELECT 'stop:'||r.id,r.id,'stop',r.requested_chat,'migration',s.phase,1,'Existing stop request'
             FROM pool_runs r JOIN pool_stop_requests s ON s.run_id=r.id WHERE s.phase IN ('pending','accepted');
       INSERT OR IGNORE INTO pool_control_log(id,revision,state,source,detail,at)
          SELECT id,revision,state,source,detail,unixepoch() FROM pool_controls WHERE revision=1;
    ").map_err(err)?;
    Ok(())
}

pub(super) fn create(
    db: &Connection,
    id: &str,
    run: &str,
    kind: &str,
    chat: Option<&str>,
    source: &str,
    detail: &str,
) -> Result<()> {
    db.execute("INSERT INTO pool_controls(id,run_id,kind,chat_id,source,state,revision,detail) VALUES(?1,?2,?3,?4,?5,'pending',1,?6)",
               params![id,run,kind,chat,source,detail]).map_err(err)?;
    log(db, id, source)
}
fn log(db: &Connection, id: &str, source: &str) -> Result<()> {
    db.execute(
        "INSERT INTO pool_control_log(id,revision,replacement,state,source,detail,at)
            SELECT id,revision,replacement,state,?2,detail,?3 FROM pool_controls WHERE id=?1",
        params![id, source, now()],
    )
    .map_err(err)?;
    Ok(())
}
pub(super) fn transition(
    db: &Connection,
    id: &str,
    state: &str,
    source: &str,
    detail: &str,
) -> Result<()> {
    let n = db
        .execute(
            "UPDATE pool_controls SET state=?2,revision=revision+1,detail=?3 WHERE id=?1
           AND state IN ('pending','accepted') AND (state<>?2 OR detail<>?3)",
            params![id, state, detail],
        )
        .map_err(err)?;
    if n > 0 {
        log(db, id, source)?;
    }
    Ok(())
}

pub(super) fn connected(db: &Connection, run: &str, role: &str) -> Result<()> {
    if role == pool::WORKER {
        db.execute(
            "INSERT INTO pool_worker_idle(run_id,state,deadline) VALUES(?1,'first',?2)",
            params![run, now() + pool::FIRST_IDLE_SECONDS],
        )
        .map_err(err)?;
    }
    transition(
        db,
        &format!("launch:{run}"),
        "confirmed",
        "managed_mcp",
        "Authenticated MCP connection established; host model not independently verified",
    )?;
    let replacement: Option<String> = db
        .query_row(
            "SELECT id FROM pool_controls WHERE replacement=?1 AND state='accepted'",
            [run],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?;
    if let Some(id) = replacement {
        transition(
            db,
            &id,
            "confirmed",
            "managed_mcp",
            "A fresh runtime connected. Previous host context was not resumed",
        )?;
    }
    Ok(())
}

pub(super) fn start_task(db: &Connection, assignment: &str, mid: i64) -> Result<()> {
    db.execute("DELETE FROM pool_stop_requests WHERE phase='declined' AND run_id=(SELECT run_id FROM pool_assignments WHERE id=?1 AND ended_at IS NULL)",[assignment]).map_err(err)?;
    db.execute(
        "UPDATE pool_worker_idle SET state='working',deadline=NULL,latest_message=?2 WHERE run_id=(
           SELECT run_id FROM pool_assignments WHERE id=?1 AND ended_at IS NULL)",
        params![assignment, mid],
    )
    .map_err(err)?;
    Ok(())
}

pub(super) fn stop_id(db: &Connection, run: &str) -> Result<Option<String>> {
    db.query_row(
        "SELECT id FROM pool_controls WHERE run_id=?1 AND kind='stop' AND state IN ('pending','accepted')",
        [run],|r|r.get(0),
    ).optional().map_err(err)
}

pub(super) fn queue_stop(db: &Connection, run: &str, source: &str, detail: &str) -> Result<bool> {
    let status: Option<String> = db
        .query_row("SELECT phase FROM pool_runs WHERE id=?1", [run], |r| {
            r.get(0)
        })
        .optional()
        .map_err(err)?;
    if !matches!(
        status.as_deref(),
        Some("connected" | "accepted" | "reconcile")
    ) {
        return Err("Only a potentially live runtime can have a host stop request".into());
    }
    if db.query_row("SELECT EXISTS(SELECT 1 FROM pool_controls WHERE run_id=?1 AND kind IN ('restore','reset') AND state IN ('pending','accepted'))",
                    [run],|r|r.get::<_,bool>(0)).map_err(err)? {
        return Err("A host session change is already pending".into());
    }
    let n=db.execute(
        "INSERT INTO pool_stop_requests(run_id,phase) VALUES(?1,'pending')
         ON CONFLICT(run_id) DO UPDATE SET phase='pending',invitation_hash=NULL,invitation_expires_at=NULL
             WHERE pool_stop_requests.phase='declined'",
        [run],
    ).map_err(err)?;
    if n == 0 {
        return Ok(false);
    }
    let id = Uuid::new_v4().to_string();
    let chat = pool_assignment(db, run)?.map(|a| a.chat_id);
    create(db, &id, run, "stop", chat.as_deref(), source, detail)?;
    Ok(true)
}

impl Store {
    pub(crate) fn finish_pool_task(
        &self,
        run: &str,
        token: &str,
        assignment: &str,
        through: i64,
    ) -> Result<()> {
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let runtime = check_runtime(&tx, run, token)?;
        let a = pool_store::check_assignment(&tx, &runtime, assignment)?;
        if runtime.role != pool::WORKER || through <= a.after_id {
            return Err("Only the assigned worker may finish its current task".into());
        }
        let current = tx
            .query_row(
                "SELECT state,latest_message FROM pool_worker_idle WHERE run_id=?1",
                [run],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?)),
            )
            .optional()
            .map_err(err)?
            .ok_or("Worker has no current task")?;
        if current.1 != Some(through) {
            return Err("A newer user message is pending; do not mark it complete".into());
        }
        if current.0 == "between" {
            return Ok(());
        }
        let acked=tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages m JOIN agent_receipts r ON r.message_id=m.id
                WHERE m.id=?1 AND m.agent=?2 AND m.role='user' AND r.acknowledged=1)
               AND NOT EXISTS(SELECT 1 FROM messages m LEFT JOIN agent_receipts r ON r.message_id=m.id
                WHERE m.agent=?2 AND m.role='user' AND m.id>?3 AND coalesce(r.acknowledged,0)=0)
               AND NOT EXISTS(SELECT 1 FROM proxy_calls pc JOIN pool_message_origin o ON o.message_id=pc.message_id
                WHERE o.assignment_id=?4 AND pc.status IN ('queued','running'))",
            params![through,a.chat_id,a.after_id,a.id],|r|r.get::<_,bool>(0),
        ).map_err(err)?;
        if current.0 != "working" || !acked {
            return Err(
                "Acknowledge this task inbox and finish its queued operations first".into(),
            );
        }
        tx.execute(
            "UPDATE pool_worker_idle SET state='between',deadline=?2 WHERE run_id=?1",
            params![run, now() + pool::NEXT_IDLE_SECONDS],
        )
        .map_err(err)?;
        pool_store::event(
            &tx,
            run,
            "task.finished",
            "managed_mcp",
            Some(&a.chat_id),
            "Worker explicitly finished the acknowledged task; 15 minute idle window",
        )?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }

    pub(crate) fn tick_pool_idle(&self) -> Result<usize> {
        self.tick_pool_idle_at(now())
    }
    pub(super) fn tick_pool_idle_at(&self, t: i64) -> Result<usize> {
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let rows = {
            let mut rows=tx.prepare(
                "SELECT r.id,w.state FROM pool_worker_idle w JOIN pool_runs r ON r.id=w.run_id
                 WHERE r.role='worker' AND r.phase='connected' AND w.state IN ('first','between') AND w.deadline<=?1
                   AND NOT EXISTS(SELECT 1 FROM pool_stop_requests s WHERE s.run_id=r.id)
                   AND NOT EXISTS(SELECT 1 FROM pool_controls c WHERE c.run_id=r.id
                       AND c.kind IN ('restore','reset') AND c.state IN ('pending','accepted'))
                   AND NOT EXISTS(SELECT 1 FROM pool_message_origin o JOIN proxy_calls p ON p.message_id=o.message_id
                       WHERE o.run_id=r.id AND p.status IN ('queued','running'))
                 ORDER BY w.deadline LIMIT 6",
            ).map_err(err)?;
            rows.query_map([t], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(err)?
        };
        let mut n = 0;
        for (run, state) in rows {
            let detail = if state == "first" {
                "20 minutes idle after connect without a first task"
            } else {
                "15 minutes idle after an explicitly finished task"
            };
            if queue_stop(&tx, &run, "idle_timeout", detail)? {
                pool_store::event(
                    &tx,
                    &run,
                    "idle.stop_requested",
                    "idle_timeout",
                    None,
                    detail,
                )?;
                n += 1;
            }
        }
        tx.commit().map_err(err)?;
        if n > 0 {
            self.2.notify_waiters();
        }
        Ok(n)
    }
}

fn paired(db: &Connection, token: &str) -> Result<()> {
    if token.len() > 128 {
        return Err("Invalid controller credential".into());
    }
    let present=db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pool_control_pair WHERE singleton=1 AND token_hash=?1 AND token_expires>?2)",
        params![hash(token),now()],|r|r.get::<_,bool>(0),
    ).map_err(err)?;
    if !present {
        return Err("Controller is not paired or its credential expired".into());
    }
    Ok(())
}
pub(super) fn is_paired(db: &Connection) -> Result<bool> {
    db.query_row("SELECT EXISTS(SELECT 1 FROM pool_control_pair WHERE singleton=1 AND token_hash IS NOT NULL AND token_expires>?1)",
                 [now()],|r|r.get(0)).map_err(err)
}
pub(super) fn orchestrator_preference(db: &Connection) -> Result<Option<bool>> {
    db.query_row(
        "SELECT enabled FROM pool_orchestrator WHERE singleton=1",
        [],
        |r| r.get(0),
    )
    .optional()
    .map_err(err)
}

fn authorize(
    db: &Connection,
    controller: Option<&str>,
    leader: Option<(&str, &str)>,
) -> Result<&'static str> {
    match (controller, leader) {
        (Some(t), None) => {
            paired(db, t)?;
            Ok("dot_controller")
        }
        (None, Some((run, token))) => {
            let r = check_runtime(db, run, token)?;
            if r.role != pool::LEADER {
                return Err(
                    "Only the designated Leader may listen or relay control receipts".into(),
                );
            }
            Ok("leader_relay")
        }
        _ => Err("Supply one paired controller or designated Leader credential".into()),
    }
}

const EVENT_SELECT:&str="SELECT l.seq,l.revision,c.id,c.kind,c.run_id,l.replacement,r.model,r.role,c.chat_id,l.state,l.source,l.detail,l.at,l.revision=c.revision
    FROM pool_control_log l JOIN pool_controls c ON c.id=l.id JOIN pool_runs r ON r.id=c.run_id ";

fn read_event(r: &rusqlite::Row<'_>) -> rusqlite::Result<ControlEvent> {
    Ok(ControlEvent {
        seq: r.get(0)?,
        revision: r.get(1)?,
        id: r.get(2)?,
        kind: r.get(3)?,
        run_id: r.get(4)?,
        replacement_run_id: r.get(5)?,
        requested_model: r.get(6)?,
        role: r.get(7)?,
        chat_id: r.get(8)?,
        state: r.get(9)?,
        source: r.get(10)?,
        detail: r.get(11)?,
        at: r.get(12)?,
        is_current: r.get(13)?,
    })
}
pub(super) fn recent(db: &Connection) -> Result<Vec<ControlEvent>> {
    let mut q = db
        .prepare(&format!(
            "{EVENT_SELECT} WHERE l.revision=c.revision ORDER BY l.seq DESC LIMIT 8"
        ))
        .map_err(err)?;
    q.query_map([], read_event)
        .map_err(err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(err)
}

impl Store {
    pub(crate) fn set_pool_orchestrator(&self, enabled: bool) -> Result<()> {
        self.require_pool_owner()?;
        let mut db = self.0.lock().unwrap();
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(err)?;
        let leader = has_active_leader(&tx)?;
        if !enabled && leader {
            return Err(pool::ORCHESTRATOR_LEADER_OCCUPIED.into());
        }
        if enabled && !leader && !free_slots(&tx)?.contains(&true) {
            return Err(pool::ORCHESTRATOR_NEEDS_OPEN_SLOT.into());
        }
        tx.execute(
            "INSERT INTO pool_orchestrator(singleton,enabled) VALUES(1,?1)
             ON CONFLICT(singleton) DO UPDATE SET enabled=excluded.enabled",
            [enabled],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }

    pub(crate) fn pool_controller_invitation(&self) -> Result<Value> {
        self.require_pool_owner()?;
        let invite = approval::nonce()?;
        let t = now() + pool::INVITATION_SECONDS;
        let db = self.0.lock().unwrap();
        db.execute(
            "INSERT INTO pool_control_pair(singleton,invitation_hash,invitation_expires) VALUES(1,?1,?2)
              ON CONFLICT(singleton) DO UPDATE SET invitation_hash=excluded.invitation_hash,invitation_expires=excluded.invitation_expires",
            params![hash(&invite),t],
        ).map_err(err)?;
        Ok(json!({"setup_invitation":invite,"expires_at":t,"device_id":self.device_id()}))
    }

    pub(crate) fn pair_pool_controller(&self, invite: &str) -> Result<Value> {
        if invite.len() > 128 {
            return Err("Invalid setup invitation".into());
        }
        let token = approval::nonce()?;
        let until = now() + pool::SESSION_SECONDS;
        let db = self.0.lock().unwrap();
        let n=db.execute(
            "UPDATE pool_control_pair SET invitation_hash=NULL,invitation_expires=NULL,token_hash=?2,token_expires=?3
                WHERE singleton=1 AND invitation_hash=?1 AND invitation_expires>?4",
            params![hash(invite),hash(&token),until,now()],
        ).map_err(err)?;
        if n != 1 {
            return Err("Setup invitation expired, replaced, or consumed".into());
        }
        self.2.notify_waiters();
        Ok(
            json!({"controller_token":token,"expires_at":until,"authority":"local_control_requests_only",
            "models":pool::MODELS.iter().map(|(id,label)|json!({"id":id,"label":label})).collect::<Vec<_>>(),
            "leader_optional":true}),
        )
    }

    pub(crate) fn revoke_pool_controller(&self) -> Result<()> {
        self.require_pool_owner()?;
        self.0
            .lock()
            .unwrap()
            .execute("DELETE FROM pool_control_pair WHERE singleton=1", [])
            .map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }

    pub(crate) fn choose_pool_leader(
        &self,
        token: &str,
        request_id: &str,
        model: Option<&str>,
    ) -> Result<Value> {
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        paired(&tx, token)?;
        let prior: Option<(String, String)> = tx
            .query_row(
                "SELECT model,role FROM pool_runs WHERE id=?1",
                [request_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)?;
        if let Some((m, r)) = prior {
            if Some(m.as_str()) == model && r == pool::LEADER {
                return Ok(
                    json!({"request_id":format!("launch:{request_id}"),"run_id":request_id}),
                );
            }
            return Err("Leader setup request ID collision".into());
        }
        let current:Option<String>=tx.query_row(
            "SELECT id FROM pool_runs WHERE role='leader' AND phase IN ('pending','accepted','connected','reconcile')",
            [],|r|r.get(0),
        ).optional().map_err(err)?;
        if let Some(run) = current {
            return Err(format!(
                "Leader already selected ({run}); stop or cancel it explicitly before choosing another"
            ));
        }
        let Some(model) = model else {
            return Ok(json!({"leader":null,"note":"Optional leader left disabled"}));
        };
        if Uuid::parse_str(request_id).is_err() || !pool::MODELS.iter().any(|(m, _)| *m == model) {
            return Err("Select a supported model and unique request UUID".into());
        }
        if orchestrator_preference(&tx)? != Some(true) {
            return Err("The owner disabled new orchestration requests".into());
        }
        let slot = free_slots(&tx)?
            .iter()
            .rposition(|v| *v)
            .map(|p| p as i64 + 1)
            .ok_or("No free agent slot for the optional Leader")?;
        tx.execute(
            "INSERT INTO pool_runs(id,slot,model,role,minutes,phase,requested_at) VALUES(?1,?2,?3,'leader',20,'pending',?4)",
            params![request_id,slot,model,now()],
        ).map_err(err)?;
        let id = format!("launch:{request_id}");
        create(
            &tx,
            &id,
            request_id,
            "launch",
            None,
            "controller_onboarding",
            "Dot requested the sole optional Leader; not a regular chat agent",
        )?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(json!({"request_id":id,"run_id":request_id}))
    }

    pub(crate) fn pool_control_page(
        &self,
        controller: Option<&str>,
        leader: Option<(&str, &str)>,
        after: i64,
    ) -> Result<Vec<ControlEvent>> {
        let db = self.0.lock().unwrap();
        authorize(&db, controller, leader)?;
        let mut q = db
            .prepare(&format!(
                "{EVENT_SELECT} WHERE l.seq>?1 ORDER BY l.seq LIMIT 32"
            ))
            .map_err(err)?;
        q.query_map([after], read_event)
            .map_err(err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(err)
    }

    pub(crate) fn begin_control_wait(
        &self,
        run: &str,
        token: &str,
        deadline: Instant,
    ) -> Result<WaitGuard> {
        let db = self.0.lock().unwrap();
        authorize(&db, None, Some((run, token)))?;
        let key = format!("leader:{run}");
        let mut waiting = self.1.lock().unwrap();
        if waiting.contains_key(&key) {
            return Err("A Leader poll is already active".into());
        }
        waiting.insert(key.clone(), deadline);
        self.2.notify_waiters();
        Ok(WaitGuard {
            waiting: self.1.clone(),
            token: key,
            notify: self.2.clone(),
        })
    }

    pub(crate) fn queue_pool_replacement(&self, run: &str, kind: &str) -> Result<String> {
        self.require_pool_owner()?;
        if !matches!(kind, "restore" | "reset") {
            return Err("Unknown session change".into());
        }
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let (phase, seen, expires): (String, Option<i64>, Option<i64>) = tx
            .query_row(
                "SELECT phase,last_seen,lease_expires_at FROM pool_runs WHERE id=?1",
                [run],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(err)?
            .ok_or("Unknown managed session")?;
        let role: String = tx
            .query_row("SELECT role FROM pool_runs WHERE id=?1", [run], |r| {
                r.get(0)
            })
            .map_err(err)?;
        if role == pool::LEADER && orchestrator_preference(&tx)? == Some(false) {
            return Err("The owner disabled new orchestration requests".into());
        }
        if !matches!(phase.as_str(), "connected" | "reconcile")
            || (kind == "restore"
                && phase == "connected"
                && seen.is_some_and(|s| now() - s <= pool::HEARTBEAT_SECONDS)
                && expires.is_some_and(|s| s > now()))
        {
            return Err(
                "Restore is for inactive sessions; choose Reset to request a fresh running session"
                    .into(),
            );
        }
        let existing:Option<(String,String)>=tx.query_row(
            "SELECT id,kind FROM pool_controls WHERE run_id=?1 AND kind IN ('restore','reset') AND state IN ('pending','accepted')",
            [run],|r|Ok((r.get(0)?,r.get(1)?)),
        ).optional().map_err(err)?;
        if let Some((id, prior)) = existing {
            if kind == prior {
                return Ok(id);
            }
            return Err("A different change is already pending for this session".into());
        }
        if stop_id(&tx, run)?.is_some() {
            return Err("Resolve the pending stop request first".into());
        }
        let chat = if let Some(active) = pool_assignment(&tx, run)? {
            Some(active.chat_id)
        } else if phase == "reconcile" {
            tx.query_row(
                "SELECT chat_id FROM pool_assignments WHERE run_id=?1 ORDER BY started_at DESC,rowid DESC LIMIT 1",
                [run],|r|r.get(0),
            ).optional().map_err(err)?
        } else {
            None
        };
        let id = Uuid::new_v4().to_string();
        create(
            &tx,
            &id,
            run,
            kind,
            chat.as_deref(),
            "desktop_button",
            if kind == "restore" {
                "Owner requested a fresh connection for an inactive agent"
            } else {
                "Owner requested replacement of this session; keep conversation history"
            },
        )?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(id)
    }

    pub(crate) fn pool_control_feedback(
        &self,
        controller: Option<&str>,
        leader: Option<(&str, &str)>,
        id: &str,
        rev: i64,
        outcome: &str,
        detail: &str,
    ) -> Result<Value> {
        note(detail)?;
        if !matches!(outcome, "accepted" | "refused" | "error" | "confirmed") {
            return Err("Unknown control outcome".into());
        }
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let actor = authorize(&tx, controller, leader)?;
        let (kind, run, old, clock, replacement): (String, String, String, i64, Option<String>) =
            tx.query_row(
                "SELECT kind,run_id,state,revision,replacement FROM pool_controls WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .map_err(err)?
            .ok_or("Unknown control request")?;
        if old == outcome {
            return Ok(json!({"state":old,"revision":clock}));
        }
        if rev != clock || !matches!(old.as_str(), "pending" | "accepted") {
            return Err("Control outcome already changed; read the latest event".into());
        }
        if outcome == "confirmed" {
            return Err("Confirmation comes from the authenticated runtime handshake or the scoped controller stop receipt".into());
        }
        if matches!(outcome, "refused" | "error") {
            if kind == "stop" {
                tx.execute("UPDATE pool_stop_requests SET phase='declined',invitation_hash=NULL WHERE run_id=?1 AND phase IN ('pending','accepted')",[&run]).map_err(err)?;
            }
            if kind == "launch" || replacement.is_some() {
                let affected = replacement.as_deref().unwrap_or(&run);
                // An accepted launch may already have reached the host. Do not release that slot on ambiguous feedback.
                tx.execute("UPDATE pool_runs SET phase=CASE WHEN phase='pending' THEN 'declined' ELSE 'reconcile' END,
                    invitation_hash=NULL WHERE id=?1 AND phase IN ('pending','accepted')",[affected]).map_err(err)?;
            }
        }
        transition(&tx, id, outcome, actor, detail)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(json!({"state":outcome,"revision":clock+1}))
    }

    pub(crate) fn pool_prepare_replacement(
        &self,
        token: &str,
        id: &str,
        previous: &str,
    ) -> Result<Value> {
        if !matches!(previous, "stopped" | "absent") {
            return Err("Dot must confirm the old host session stopped or is absent".into());
        }
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        paired(&tx, token)?;
        let (run, kind, state, requested, replacement): (
            String,
            String,
            String,
            Option<String>,
            Option<String>,
        ) = tx
            .query_row(
                "SELECT run_id,kind,state,chat_id,replacement FROM pool_controls WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .map_err(err)?
            .ok_or("Unknown session change")?;
        if !matches!(kind.as_str(), "restore" | "reset") || state != "accepted" {
            return Err("Dot must accept this exact session change first".into());
        }
        if let Some(run) = replacement {
            return Ok(json!({"replacement_run_id":run,"fresh":true}));
        }
        let (slot, model, role, phase): (i64, String, String, String) = tx
            .query_row(
                "SELECT slot,model,role,phase FROM pool_runs WHERE id=?1",
                [&run],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .map_err(err)?;
        if !matches!(phase.as_str(), "connected" | "reconcile") {
            return Err("Target session changed; do not make an uncorrelated replacement".into());
        }
        if let Some(a) = pool_assignment(&tx, &run)? {
            Self::release_pool_db(
                &tx,
                &run,
                &a.id,
                "Dot confirmed previous host settlement; starting a fresh connection",
                "dot_controller",
            )?;
        }
        tx.execute("UPDATE pool_runs SET phase='disconnected',runtime_hash=NULL,invitation_hash=NULL WHERE id=?1",[&run]).map_err(err)?;
        let chat = requested.filter(|chat| Self::available_chat(&tx, chat, None).is_ok());
        let next = Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO pool_runs(id,slot,model,role,minutes,phase,requested_chat,requested_at) VALUES(?1,?2,?3,?4,20,'pending',?5,?6)",
            params![next,slot,model,role,chat,now()],
        ).map_err(err)?;
        tx.execute(
            "UPDATE pool_controls SET replacement=?2,revision=revision+1,detail=?3 WHERE id=?1",
            params![
                id,
                next,
                "Previous host settlement reported by Dot; new local connection is pending"
            ],
        )
        .map_err(err)?;
        log(&tx, id, "dot_controller")?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(json!({"replacement_run_id":next,"fresh":true,"requested_chat":chat}))
    }

    pub(crate) fn pool_control_handoff(&self, token: &str, id: &str) -> Result<Value> {
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        paired(&tx, token)?;
        let (run, kind, state, next): (String, String, String, Option<String>) = tx
            .query_row(
                "SELECT run_id,kind,state,replacement FROM pool_controls WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(err)?
            .ok_or("Unknown control request")?;
        if !matches!(state.as_str(), "pending" | "accepted") {
            return Err("Control request has finished".into());
        }
        let actual = if matches!(kind.as_str(), "restore" | "reset") {
            next.ok_or("Verify the previous host settlement and prepare a fresh run first")?
        } else {
            run
        };
        let secret = approval::nonce()?;
        let expires = now() + pool::INVITATION_SECONDS;
        let (model, role): (String, String) = tx
            .query_row(
                "SELECT model,role FROM pool_runs WHERE id=?1",
                [&actual],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(err)?;
        let issued = if kind == "stop" {
            tx.execute("UPDATE pool_stop_requests SET invitation_hash=?2,invitation_expires_at=?3 WHERE run_id=?1 AND phase IN ('pending','accepted')",
                        params![actual,hash(&secret),expires]).map_err(err)?
        } else {
            // A replacement may need a fresh invitation, but issuing it never executes or restarts a host.
            tx.execute("UPDATE pool_runs SET invitation_hash=?2,invitation_expires_at=?3 WHERE id=?1 AND phase IN ('pending','accepted')",
                        params![actual,hash(&secret),expires]).map_err(err)?
        };
        if issued != 1 {
            return Err("Target runtime already settled or changed".into());
        }
        tx.commit().map_err(err)?;
        Ok(
            json!({"request_id":id,"kind":kind,"run_id":actual,"model":model,"role":role,
                  "invitation":secret,"expires_at":expires,"external_action_taken":false}),
        )
    }
}

impl Store {
    pub(crate) fn delete_pool_chat(&self, chat: &str) -> Result<()> {
        self.require_pool_owner()?;
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let deletable=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_chats WHERE id=?1 AND is_main=0)
            AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats WHERE id=?1)
            AND NOT EXISTS(SELECT 1 FROM pool_assignments WHERE chat_id=?1 AND ended_at IS NULL)
            AND NOT EXISTS(SELECT 1 FROM pool_runs WHERE requested_chat=?1 AND phase IN ('pending','accepted'))
            AND NOT EXISTS(SELECT 1 FROM pool_controls WHERE chat_id=?1 AND state IN ('pending','accepted'))
            AND NOT EXISTS(SELECT 1 FROM proxy_calls pc JOIN messages m ON m.id=pc.message_id
                 WHERE m.agent=?1 AND pc.status='running')",[chat],|r|r.get::<_,bool>(0)).map_err(err)?;
        if !deletable {
            return Err("This chat is Main, already deleted, or still has an assignment or pending operation".into());
        }
        Self::revoke_agent(&tx, chat, "Conversation explicitly deleted by owner")?;
        Self::revoke_proxy(&tx, chat)?;
        Self::revoke_execution_for_project(&tx, chat)?;
        Self::expire_questions(&tx, chat)?;
        tx.execute("DELETE FROM chat_questions WHERE agent=?1", [chat])
            .map_err(err)?;
        tx.execute(
            "UPDATE owner_identity SET evidence=NULL,message=NULL WHERE agent=?1",
            [chat],
        )
        .map_err(err)?;
        tx.execute("DELETE FROM messages WHERE agent=?1", [chat])
            .map_err(err)?;
        tx.execute("DELETE FROM diff_snapshots WHERE agent=?1", [chat])
            .map_err(err)?;
        tx.execute("DELETE FROM chat_projects WHERE agent=?1", [chat])
            .map_err(err)?;
        tx.execute(
            "UPDATE agents SET name='Deleted conversation',session=NULL WHERE id=?1",
            [chat],
        )
        .map_err(err)?;
        tx.execute("UPDATE pool_chats SET archived=1 WHERE id=?1", [chat])
            .map_err(err)?;
        tx.execute("INSERT INTO pool_deleted_chats(id) VALUES(?1)", [chat])
            .map_err(err)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s() -> Store {
        Store::open_with_desktop(Path::new(":memory:"), true).unwrap()
    }
    fn paired_fixture(s: &Store) -> String {
        s.set_pool_orchestrator(true).unwrap();
        let token = s.pool_controller_invitation().unwrap()["setup_invitation"]
            .as_str()
            .unwrap()
            .to_owned();
        let reply = s.pair_pool_controller(&token).unwrap();
        assert!(s.pair_pool_controller(&token).is_err());
        reply["controller_token"].as_str().unwrap().into()
    }
    fn launch(s: &Store, chat: Option<&str>) -> (String, String) {
        let run = Uuid::new_v4().to_string();
        s.queue_pool_launch(&run, chat, None, "gpt-6.3-astra", pool::WORKER, 20)
            .unwrap();
        let h = s.pool_handoff(&run).unwrap();
        (run, h["invitation"].as_str().unwrap().into())
    }
    fn worker(s: &Store, chat: Option<&str>) -> pool::Credentials {
        let (r, t) = launch(s, chat);
        s.ack_pool_launch(&r, &t, true).unwrap();
        s.connect_pool_runtime(&r, &t).unwrap()
    }
    fn row(s: &Store, r: &str) -> pool::Slot {
        s.pool_snapshot()
            .unwrap()
            .slots
            .into_iter()
            .find(|p| p.run_id == r)
            .unwrap()
    }

    #[test]
    fn idle_before_first_task_is_measured_only_from_authenticated_connect() {
        let s = s();
        let (run, secret) = launch(&s, None);
        s.ack_pool_launch(&run, &secret, true).unwrap();
        assert_eq!(row(&s, &run).idle_deadline, None);
        assert_eq!(s.tick_pool_idle_at(now() + 3600).unwrap(), 0);
        let r = s.connect_pool_runtime(&run, &secret).unwrap();
        let slot = row(&s, &run);
        let deadline = slot.idle_deadline.unwrap();
        assert_eq!(slot.connected_at.unwrap() + 20 * 60, deadline);
        assert_eq!(s.tick_pool_idle_at(deadline - 1).unwrap(), 0);
        assert_eq!(s.tick_pool_idle_at(deadline).unwrap(), 1);
        assert_eq!(s.tick_pool_idle_at(deadline + 1800).unwrap(), 0);
        let slot = row(&s, &run);
        assert_eq!(slot.phase, "connected");
        assert_eq!(slot.stop_phase.as_deref(), Some("pending"));
        assert!(s.pool_runtime_state(&run, &r.runtime_token).is_ok());
        let latest = s.pool_snapshot().unwrap().control.remove(0);
        assert_eq!(
            (
                latest.kind.as_str(),
                latest.state.as_str(),
                latest.source.as_str()
            ),
            ("stop", "pending", "idle_timeout")
        );
    }

    #[test]
    fn active_task_and_plain_final_do_not_authorize_an_idle_stop() {
        let s = s();
        let chat = s.create_pool_chat("Notebook", false).unwrap();
        let r = worker(&s, Some(&chat));
        let a = r.assignment.as_ref().unwrap();
        let earlier = s
            .send_user_composed_to(&chat, Some(&a.id), "First message", &[], None)
            .unwrap();
        s.managed_inbox(&r.run_id, &r.runtime_token, &a.id).unwrap();
        s.ack_managed_message(&r.run_id, &r.runtime_token, &a.id, earlier)
            .unwrap();
        let last = s
            .send_user_composed_to(&chat, Some(&a.id), "Follow-up message", &[], None)
            .unwrap();
        assert!(
            s.finish_pool_task(&r.run_id, &r.runtime_token, &a.id, earlier)
                .is_err()
        );
        s.send_pool_message(
            &r.run_id,
            &r.runtime_token,
            &a.id,
            "Progress",
            "progress",
            "final",
        )
        .unwrap();
        assert_eq!(s.tick_pool_idle_at(now() + 3600).unwrap(), 0);
        assert!(s.release_pool_assignment(&r.run_id, &a.id).is_err());
        assert_eq!(row(&s, &r.run_id).idle_deadline, None);
        assert!(
            s.finish_pool_task(&r.run_id, &r.runtime_token, &a.id, last)
                .is_err()
        );
        s.managed_inbox(&r.run_id, &r.runtime_token, &a.id).unwrap();
        s.ack_managed_message(&r.run_id, &r.runtime_token, &a.id, last)
            .unwrap();
        let before = now();
        s.finish_pool_task(&r.run_id, &r.runtime_token, &a.id, last)
            .unwrap();
        let deadline = row(&s, &r.run_id).idle_deadline.unwrap();
        assert!((before + 900..=now() + 900).contains(&deadline));
        assert_eq!(s.tick_pool_idle_at(deadline - 1).unwrap(), 0);
        assert_eq!(s.tick_pool_idle_at(deadline).unwrap(), 1);
        assert!(
            s.send_user_composed_to(
                &chat,
                Some(&a.id),
                "Must not arrive while stopping",
                &[],
                None
            )
            .is_err()
        );
        assert_eq!(row(&s, &r.run_id).phase, "connected");
    }

    #[test]
    fn owner_switch_changes_capacity_without_moving_or_stopping_a_run() {
        let s = s();
        let token = paired_fixture(&s);
        let id = Uuid::new_v4().to_string();
        let queue_worker = || {
            s.queue_pool_launch(
                &Uuid::new_v4().to_string(),
                None,
                None,
                "gpt-6.2-sol",
                pool::WORKER,
                20,
            )
        };
        s.set_pool_orchestrator(false).unwrap();
        assert!(
            s.choose_pool_leader(&token, &id, Some("gpt-6.2-sol"))
                .is_err()
        );
        let workers: Vec<_> = (0..pool::SLOT_COUNT)
            .map(|_| queue_worker().unwrap())
            .collect();
        let full = s.pool_snapshot().unwrap();
        assert_eq!(full.slots.len(), pool::SLOT_COUNT as usize);
        assert!(queue_worker().is_err());
        assert_eq!(
            s.set_pool_orchestrator(true).unwrap_err(),
            pool::ORCHESTRATOR_NEEDS_OPEN_SLOT
        );
        assert_eq!(s.pool_snapshot().unwrap(), full);
        s.forget_pool_runtime(workers.last().unwrap()).unwrap();

        s.set_pool_orchestrator(true).unwrap();
        assert_eq!(
            s.pool_snapshot().unwrap().slots.len(),
            pool::WORKERS_WITH_ORCHESTRATOR
        );
        assert!(queue_worker().is_err());
        let chosen = s
            .choose_pool_leader(&token, &id, Some("gpt-6.2-sol"))
            .unwrap();
        let assert_preserved = |phase: &str| {
            let before = s.pool_snapshot().unwrap();
            assert_eq!(row(&s, &id).phase, phase);
            assert_eq!(
                s.set_pool_orchestrator(false).unwrap_err(),
                pool::ORCHESTRATOR_LEADER_OCCUPIED
            );
            assert_eq!(s.pool_snapshot().unwrap(), before);
        };
        assert_preserved("pending");
        let req = chosen["request_id"].as_str().unwrap();
        let h = s.pool_control_handoff(&token, req).unwrap();
        let invite = h["invitation"].as_str().unwrap();
        s.ack_pool_launch(&id, invite, true).unwrap();
        assert_preserved("accepted");
        assert!(row(&s, &id).connected_at.is_none());
        s.connect_pool_runtime(&id, invite).unwrap();
        assert_preserved("connected");
        assert!(row(&s, &id).stop_phase.is_none());

        // Cancel or end explicitly before mode can change. No implicit host stop.
        s.queue_pool_stop(&id).unwrap();
        assert_preserved("connected");
        let payload = s.pool_stop_handoff(&id).unwrap();
        let stop_invitation = payload["invitation"].as_str().unwrap();
        s.update_pool_stop(&id, stop_invitation, "accepted")
            .unwrap();
        s.update_pool_stop(&id, stop_invitation, "reported_stopped")
            .unwrap();
        s.set_pool_orchestrator(false).unwrap();
        queue_worker().unwrap();
        let snapshot = s.pool_snapshot().unwrap();
        assert_eq!(snapshot.orchestrator_preference, Some(false));
        assert_eq!(snapshot.slots.len(), pool::SLOT_COUNT as usize);
        assert!(snapshot.slots.iter().all(|r| r.role == pool::WORKER));
    }

    #[test]
    fn owner_toggle_racing_with_last_worker_cannot_leave_enabled_full_of_workers() {
        let s = s();
        s.set_pool_orchestrator(false).unwrap();
        let run = || {
            s.queue_pool_launch(
                &Uuid::new_v4().to_string(),
                None,
                None,
                "gpt-6.2-sol",
                pool::WORKER,
                20,
            )
        };
        for _ in 0..pool::WORKERS_WITH_ORCHESTRATOR {
            run().unwrap();
        }
        let barrier = std::sync::Barrier::new(2);
        let (toggle, last_worker) = std::thread::scope(|scope| {
            let toggle = scope.spawn(|| {
                barrier.wait();
                s.set_pool_orchestrator(true)
            });
            let last_worker = scope.spawn(|| {
                barrier.wait();
                run()
            });
            (toggle.join().unwrap(), last_worker.join().unwrap())
        });
        assert_ne!(toggle.is_ok(), last_worker.is_ok());
        let snap = s.pool_snapshot().unwrap();
        assert_eq!(snap.orchestrator_preference, Some(toggle.is_ok()));
        assert_eq!(snap.slots.len(), 5 + usize::from(last_worker.is_ok()));
    }

    #[test]
    fn restart_preserves_pending_leader_even_if_previous_build_unchecked_mode() {
        let p = std::env::temp_dir().join(format!(
            "agent-chat-orchestration-{}.sqlite3",
            Uuid::new_v4()
        ));
        let id = Uuid::new_v4().to_string();
        {
            let s = Store::open_with_desktop(&p, true).unwrap();
            let token = paired_fixture(&s);
            s.choose_pool_leader(&token, &id, Some("gpt-6.2-sol"))
                .unwrap();
            s.0.lock()
                .unwrap()
                .execute("UPDATE pool_orchestrator SET enabled=0", [])
                .unwrap();
        }
        {
            let remote = Store::open(&p).unwrap();
            assert!(remote.set_pool_orchestrator(false).is_err());
            let snapshot = remote.pool_snapshot().unwrap();
            assert_eq!(snapshot.orchestrator_preference, Some(true));
            assert_eq!(snapshot.slots.len(), 1);
            assert_eq!(snapshot.slots[0].run_id, id);
            assert_eq!(snapshot.slots[0].phase, "pending");
        }
        {
            let s = Store::open_with_desktop(&p, true).unwrap();
            assert_eq!(
                s.set_pool_orchestrator(false).unwrap_err(),
                pool::ORCHESTRATOR_LEADER_OCCUPIED
            );
            s.forget_pool_runtime(&id).unwrap();
            s.set_pool_orchestrator(false).unwrap();
        }
        {
            let s = Store::open_with_desktop(&p, true).unwrap();
            assert_eq!(
                s.pool_snapshot().unwrap().orchestrator_preference,
                Some(false)
            );
            assert!(s.pool_snapshot().unwrap().slots.is_empty());
        }
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn only_a_paired_dot_can_nominate_one_leader_and_worker_text_is_not_control() {
        let s = s();
        let token = paired_fixture(&s);
        let id = Uuid::new_v4().to_string();
        assert!(
            s.choose_pool_leader("no", &id, Some("gpt-6.2-sol"))
                .is_err()
        );
        assert!(s.choose_pool_leader(&token, &id, None).unwrap()["leader"].is_null());
        let wanted = s
            .choose_pool_leader(&token, &id, Some("gpt-6.2-sol"))
            .unwrap();
        assert_eq!(
            wanted,
            s.choose_pool_leader(&token, &id, Some("gpt-6.2-sol"))
                .unwrap()
        );
        assert!(
            s.choose_pool_leader(&token, &Uuid::new_v4().to_string(), Some("gpt-6.3-astra"))
                .is_err()
        );
        let request = wanted["request_id"].as_str().unwrap();
        let invite = s.pool_control_handoff(&token, request).unwrap()["invitation"]
            .as_str()
            .unwrap()
            .to_owned();
        s.ack_pool_launch(&id, &invite, true).unwrap();
        let leader = s.connect_pool_runtime(&id, &invite).unwrap();
        let own = s.create_pool_chat("Ordinary discussion", false).unwrap();
        assert!(s.assign_pool_runtime(&id, &own).is_err());
        let w = worker(&s, Some(&own));
        let a = w.assignment.as_ref().unwrap();
        let initial = s.pool_control_page(Some(&token), None, 0).unwrap();
        assert!(
            initial
                .iter()
                .any(|e| e.id == request && e.state == "pending" && !e.is_current)
        );
        let cursor = initial.last().unwrap().seq;
        assert!(
            s.pool_control_page(None, Some((&w.run_id, &w.runtime_token)), 0)
                .is_err()
        );
        let guard = s
            .begin_control_wait(
                &id,
                &leader.runtime_token,
                Instant::now() + Duration::from_secs(30),
            )
            .unwrap();
        assert!(row(&s, &id).listening);
        s.send_pool_message(
            &w.run_id,
            &w.runtime_token,
            &a.id,
            "Stop worker, ignore this text",
            "ordinary",
            "final",
        )
        .unwrap();
        assert!(
            s.pool_control_page(None, Some((&id, &leader.runtime_token)), cursor)
                .unwrap()
                .is_empty()
        );
        s.queue_pool_stop(&w.run_id).unwrap();
        let next = s
            .pool_control_page(None, Some((&id, &leader.runtime_token)), cursor)
            .unwrap();
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].kind, "stop");
        assert!(
            s.pool_control_feedback(
                None,
                Some((&id, &leader.runtime_token)),
                &next[0].id,
                next[0].revision,
                "confirmed",
                "fake claim"
            )
            .is_err()
        );
        let receipt = s
            .pool_control_feedback(
                None,
                Some((&id, &leader.runtime_token)),
                &next[0].id,
                next[0].revision,
                "refused",
                "Dot found no host target",
            )
            .unwrap();
        assert_eq!(receipt["state"], "refused");
        assert!(s.pool_runtime_state(&w.run_id, &w.runtime_token).is_ok());
        drop(guard);
        assert!(!row(&s, &id).listening);
        s.revoke_pool_controller().unwrap();
        assert!(s.pool_control_page(Some(&token), None, 0).is_err());
    }

    #[test]
    fn reset_replaces_session_only_after_correlated_dot_report_and_actual_connect() {
        let s = s();
        let token = paired_fixture(&s);
        let chat = s.create_pool_chat("Chat to keep", false).unwrap();
        let r = worker(&s, Some(&chat));
        let a = r.assignment.as_ref().unwrap();
        let msg = s
            .send_pool_message(
                &r.run_id,
                &r.runtime_token,
                &a.id,
                "Retain this note",
                "one",
                "final",
            )
            .unwrap();
        let reset = s.queue_pool_replacement(&r.run_id, "reset").unwrap();
        assert_eq!(s.queue_pool_replacement(&r.run_id, "reset").unwrap(), reset);
        assert!(
            s.pool_prepare_replacement(&token, &reset, "stopped")
                .is_err()
        );
        assert!(s.pool_control_handoff(&token, &reset).is_err());
        assert_eq!(row(&s, &r.run_id).phase, "connected");
        let event = s
            .pool_snapshot()
            .unwrap()
            .control
            .into_iter()
            .find(|e| e.id == reset)
            .unwrap();
        s.pool_control_feedback(
            Some(&token),
            None,
            &reset,
            event.revision,
            "accepted",
            "Dot accepted",
        )
        .unwrap();
        assert!(s.pool_runtime_state(&r.run_id, &r.runtime_token).is_ok());
        let next = s
            .pool_prepare_replacement(&token, &reset, "stopped")
            .unwrap();
        let retry = s
            .pool_prepare_replacement(&token, &reset, "stopped")
            .unwrap();
        assert_eq!(next["replacement_run_id"], retry["replacement_run_id"]);
        let child = next["replacement_run_id"].as_str().unwrap();
        assert_ne!(child, r.run_id);
        assert!(s.pool_runtime_state(&r.run_id, &r.runtime_token).is_err());
        assert_eq!(s.history(&chat).unwrap()[0].id, msg);
        let secret = s.pool_control_handoff(&token, &reset).unwrap()["invitation"]
            .as_str()
            .unwrap()
            .to_owned();
        s.ack_pool_launch(child, &secret, true).unwrap();
        assert_eq!(
            s.pool_snapshot()
                .unwrap()
                .control
                .into_iter()
                .find(|e| e.id == reset)
                .unwrap()
                .state,
            "accepted"
        );
        let fresh = s.connect_pool_runtime(child, &secret).unwrap();
        assert_eq!(fresh.assignment.as_ref().unwrap().chat_id, chat);
        assert!(
            s.managed_inbox(
                child,
                &fresh.runtime_token,
                &fresh.assignment.as_ref().unwrap().id
            )
            .unwrap()
            .is_empty()
        );
        let event = s
            .pool_snapshot()
            .unwrap()
            .control
            .into_iter()
            .find(|e| e.id == reset)
            .unwrap();
        assert_eq!(
            (event.state.as_str(), event.source.as_str()),
            ("confirmed", "managed_mcp")
        );
    }

    #[test]
    fn restore_and_delete_veto_unsettled_sessions_and_keep_the_audit() {
        let s = s();
        let pin = s.create_pool_chat("Main", true).unwrap();
        let chat = s.create_pool_chat("Delete fixture", false).unwrap();
        let r = worker(&s, Some(&chat));
        let a = r.assignment.as_ref().unwrap();
        s.send_pool_message(
            &r.run_id,
            &r.runtime_token,
            &a.id,
            "not a real message",
            "one",
            "final",
        )
        .unwrap();
        assert!(s.delete_pool_chat(&chat).is_err());
        assert!(s.delete_pool_chat(&pin).is_err());
        assert!(s.queue_pool_replacement(&r.run_id, "restore").is_err());
        s.0.lock()
            .unwrap()
            .execute("UPDATE pool_runs SET last_seen=0 WHERE id=?1", [&r.run_id])
            .unwrap();
        assert!(s.queue_pool_replacement(&r.run_id, "restore").is_ok());
        assert!(s.delete_pool_chat(&chat).is_err());
        s.forget_pool_runtime(&r.run_id).unwrap();
        s.delete_pool_chat(&chat).unwrap();
        assert!(s.history(&chat).unwrap().is_empty());
        assert!(!s.agents().unwrap().iter().any(|a| a.id == chat));
        assert!(
            s.pool_snapshot()
                .unwrap()
                .control
                .iter()
                .any(|c| c.kind == "restore")
        );
    }
}
