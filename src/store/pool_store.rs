//! Managed chats use the durable v0.125 history container without exposing its
//! legacy transport credentials. Launching and assigning are separate actions.
use super::pool_control as control;
use super::*;
use crate::{
    pool,
    pool::{
        Assignment, Credentials as RuntimeCredentials, DeviceChallenge, Event, InboxEntry, Slot,
        Snapshot,
    },
};
use serde_json::Value;

pub(super) const ACTIVE: &str = "'pending','accepted','connected','reconcile'";

fn now() -> i64 {
    approval::now() as i64
}
fn hashed(value: &str) -> String {
    approval::b64(&approval::hash(value.as_bytes()))
}
fn good_text(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.len() <= max && !value.chars().any(|c| c.is_control())
}

#[derive(Clone, Debug)]
pub(super) struct Runtime {
    run_id: String,
    model: String,
    pub(super) role: String,
    credential_hash: String,
}

struct PoolActivity<'a> {
    event: &'a str,
    source: &'a str,
    assignment: Option<&'a str>,
    chat: Option<&'a str>,
    detail: &'a str,
}
fn audit(db: &Connection, run_id: &str, a: PoolActivity<'_>) -> Result<()> {
    db.execute(
        "INSERT INTO pool_events(run_id,assignment_id,chat_id,event,source,detail,at) VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![run_id, a.assignment, a.chat, a.event, a.source, a.detail, now()],
    ).map_err(err)?;
    Ok(())
}
pub(super) fn event(
    db: &Connection,
    run: &str,
    typ: &str,
    source: &str,
    chat: Option<&str>,
    detail: &str,
) -> Result<()> {
    audit(
        db,
        run,
        PoolActivity {
            event: typ,
            source,
            assignment: None,
            chat,
            detail,
        },
    )
}

impl Store {
    pub(super) fn init_pool(db: &Connection) -> Result<()> {
        let tx = db.unchecked_transaction().map_err(err)?;
        tx.execute_batch("
            CREATE TABLE IF NOT EXISTS pool_chats(
                id TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,
                is_main INTEGER NOT NULL DEFAULT 0 CHECK(is_main IN (0,1)),
                archived INTEGER NOT NULL DEFAULT 0 CHECK(archived IN (0,1))
            );
            CREATE UNIQUE INDEX IF NOT EXISTS pool_main_chat ON pool_chats(is_main) WHERE is_main=1;
            CREATE TABLE IF NOT EXISTS pool_legacy_slots(
                agent TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,
                slot INTEGER NOT NULL UNIQUE CHECK(slot BETWEEN 1 AND 6)
            );
            CREATE TABLE IF NOT EXISTS pool_orchestrator(
                singleton INTEGER PRIMARY KEY CHECK(singleton=1),
                enabled INTEGER NOT NULL CHECK(enabled IN (0,1))
            );
            CREATE TABLE IF NOT EXISTS pool_runs(
                id TEXT PRIMARY KEY,
                slot INTEGER NOT NULL CHECK(slot BETWEEN 1 AND 6),
                model TEXT NOT NULL,
                role TEXT NOT NULL,
                minutes INTEGER NOT NULL CHECK(minutes BETWEEN 1 AND 1440),
                phase TEXT NOT NULL CHECK(phase IN ('pending','accepted','connected','reconcile','declined','cancelled','disconnected')),
                requested_chat TEXT,
                requested_at INTEGER NOT NULL,
                invitation_hash TEXT,
                invitation_expires_at INTEGER,
                runtime_hash TEXT,
                connected_at INTEGER,
                lease_expires_at INTEGER,
                last_seen INTEGER
            );
            CREATE UNIQUE INDEX IF NOT EXISTS pool_one_run_per_slot ON pool_runs(slot)
                WHERE phase IN ('pending','accepted','connected','reconcile');
            CREATE UNIQUE INDEX IF NOT EXISTS pool_one_active_leader ON pool_runs(role)
                WHERE role='leader' AND phase IN ('pending','accepted','connected','reconcile');
            CREATE UNIQUE INDEX IF NOT EXISTS pool_one_launch_per_chat ON pool_runs(requested_chat)
                WHERE requested_chat IS NOT NULL AND phase IN ('pending','accepted');
            CREATE TABLE IF NOT EXISTS pool_assignments(
                id TEXT PRIMARY KEY,
                run_id TEXT NOT NULL REFERENCES pool_runs(id),
                chat_id TEXT NOT NULL REFERENCES pool_chats(id),
                after_id INTEGER NOT NULL,
                started_at INTEGER NOT NULL,
                ended_at INTEGER
            );
            CREATE UNIQUE INDEX IF NOT EXISTS pool_one_assignment_per_run ON pool_assignments(run_id) WHERE ended_at IS NULL;
            CREATE UNIQUE INDEX IF NOT EXISTS pool_one_assignment_per_chat ON pool_assignments(chat_id) WHERE ended_at IS NULL;
            CREATE TABLE IF NOT EXISTS pool_message_origin(
                message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
                run_id TEXT NOT NULL REFERENCES pool_runs(id),
                assignment_id TEXT NOT NULL REFERENCES pool_assignments(id),
                model TEXT NOT NULL,
                role TEXT NOT NULL,
                source TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS pool_stop_requests(
                run_id TEXT PRIMARY KEY REFERENCES pool_runs(id),
                phase TEXT NOT NULL CHECK(phase IN ('pending','accepted','declined','reported_stopped')),
                invitation_hash TEXT,
                invitation_expires_at INTEGER
            );
            CREATE TABLE IF NOT EXISTS pool_events(
                id INTEGER PRIMARY KEY,
                run_id TEXT NOT NULL REFERENCES pool_runs(id),
                assignment_id TEXT,
                chat_id TEXT,
                event TEXT NOT NULL,
                source TEXT NOT NULL,
                detail TEXT NOT NULL,
                at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS pool_events_run ON pool_events(run_id,id DESC);
            CREATE TABLE IF NOT EXISTS pool_device_lease(
                singleton INTEGER PRIMARY KEY CHECK(singleton=1),
                fingerprint TEXT NOT NULL,
                expires_at INTEGER NOT NULL CHECK(expires_at>0),
                epoch TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS pool_used_challenges(nonce TEXT PRIMARY KEY, expires_at INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS pool_project_access(
                assignment_id TEXT PRIMARY KEY REFERENCES pool_assignments(id),
                root TEXT NOT NULL,
                device_epoch TEXT NOT NULL
            );
            INSERT INTO pool_events(run_id,event,source,detail,at)
                SELECT id,'runtime.reconcile','restart','Local app restarted; host session not verified',unixepoch()
                FROM pool_runs WHERE phase='connected';
            UPDATE pool_assignments SET ended_at=unixepoch() WHERE ended_at IS NULL;
            UPDATE pool_runs SET phase='reconcile',runtime_hash=NULL WHERE phase='connected';
            DELETE FROM pool_project_access;
            DELETE FROM pool_device_lease;
            DELETE FROM pool_legacy_slots;
        ").map_err(err)?;
        // Older builds let an owner uncheck orchestration while a Leader still held a slot.
        // Preserve that session/request and reconcile the setting to the visible occupied seat.
        tx.execute(
            &format!("INSERT INTO pool_orchestrator(singleton,enabled)
              SELECT 1,1 WHERE EXISTS(SELECT 1 FROM pool_runs WHERE role='leader' AND phase IN ({ACTIVE}))
              ON CONFLICT(singleton) DO UPDATE SET enabled=1 WHERE enabled=0"),
            [],
        ).map_err(err)?;
        control::init(&tx)?;
        tx.commit().map_err(err)?;
        Ok(())
    }

    pub(super) fn require_pool_owner(&self) -> Result<()> {
        if self.3.desktop {
            Ok(())
        } else {
            Err("Agent pool commands require the local desktop interface".into())
        }
    }

    pub(super) fn is_pool_chat(db: &Connection, chat: &str) -> Result<bool> {
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pool_chats WHERE id=?1)",
            [chat],
            |r| r.get(0),
        )
        .map_err(err)
    }

    pub(crate) fn create_pool_chat(&self, title: &str, main: bool) -> Result<String> {
        self.create_pool_chat_bound(title, main, None)
    }

    pub(crate) fn create_pool_chat_in_project(&self, title: &str, root: &str) -> Result<String> {
        self.create_pool_chat_bound(title, false, Some(root))
    }

    fn create_pool_chat_bound(
        &self,
        title: &str,
        main: bool,
        root: Option<&str>,
    ) -> Result<String> {
        self.require_pool_owner()?;
        if let Some(root) = root {
            let path = Path::new(root);
            if crate::project_context::canonical_directory(path)
                .ok()
                .as_deref()
                != Some(path)
            {
                return Err("This project directory is unavailable.".into());
            }
        }
        let title = title.trim();
        if !good_text(title, 160) {
            return Err("Enter a chat title (1–160 bytes)".into());
        }
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        if main {
            let existing = tx
                .query_row("SELECT id FROM pool_chats WHERE is_main=1", [], |r| {
                    r.get(0)
                })
                .optional()
                .map_err(err)?;
            if let Some(id) = existing {
                return Ok(id);
            }
        }
        if let Some(root) = root {
            let current = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM chat_projects p
                 LEFT JOIN pool_chats c ON c.id=p.agent
                 WHERE p.root=?1 AND COALESCE(c.archived,0)=0 AND COALESCE(c.is_main,0)=0)",
                    [root],
                    |r| r.get::<_, bool>(0),
                )
                .map_err(err)?;
            if !current {
                return Err("This project is no longer in the chat list.".into());
            }
        }
        let id = format!("chat-{}", Uuid::new_v4().simple());
        tx.execute(
            "INSERT INTO agents(id,name,resume) VALUES(?1,?2,?3)",
            params![id, title, secret()],
        )
        .map_err(err)?;
        tx.execute(
            "INSERT INTO pool_chats(id,is_main) VALUES(?1,?2)",
            params![id, main],
        )
        .map_err(err)?;
        if let Some(root) = root {
            // A directory binding is metadata only. New chats receive no runtime or grants.
            tx.execute(
                "INSERT INTO chat_projects(agent,root) VALUES(?1,?2)",
                params![id, root],
            )
            .map_err(err)?;
        }
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(id)
    }

    pub(crate) fn rename_pool_chat(&self, id: &str, title: &str) -> Result<()> {
        self.require_pool_owner()?;
        let title = title.trim();
        if !good_text(title, 160) {
            return Err("Enter a chat title (1–160 bytes)".into());
        }
        let wrote = self.0.lock().unwrap().execute(
            "UPDATE agents SET name=?2 WHERE id=?1 AND EXISTS(SELECT 1 FROM pool_chats WHERE id=?1 AND is_main=0 AND archived=0)",
            params![id,title],
        ).map_err(err)?;
        if wrote == 0 {
            return Err("Chat cannot be renamed".into());
        }
        self.2.notify_waiters();
        Ok(())
    }

    pub(crate) fn archive_pool_chat(&self, id: &str, archive: bool) -> Result<()> {
        self.require_pool_owner()?;
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        if archive && tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pool_assignments WHERE chat_id=?1 AND ended_at IS NULL)
                 OR EXISTS(SELECT 1 FROM pool_runs WHERE requested_chat=?1 AND phase IN ('pending','accepted'))",
            [id], |r| r.get::<_,bool>(0),
        ).map_err(err)? { return Err("Release the assignment or cancel its pending request before archiving".into()); }
        let wrote = tx
            .execute(
                "UPDATE pool_chats SET archived=?2 WHERE id=?1 AND is_main=0",
                params![id, archive],
            )
            .map_err(err)?;
        if wrote == 0 {
            return Err("Chat cannot be archived".into());
        }
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }

    pub(super) fn available_chat(db: &Connection, chat: &str, except: Option<&str>) -> Result<()> {
        let is_chat = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pool_chats WHERE id=?1 AND archived=0)",
                [chat],
                |r| r.get::<_, bool>(0),
            )
            .map_err(err)?;
        if !is_chat {
            return Err("Choose an unarchived managed conversation".into());
        }
        let occupied = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pool_assignments WHERE chat_id=?1 AND ended_at IS NULL)
                 OR EXISTS(SELECT 1 FROM pool_runs WHERE requested_chat=?1 AND phase IN ('pending','accepted') AND id<>coalesce(?2,''))",
            params![chat,except], |r| r.get::<_,bool>(0),
        ).map_err(err)?;
        if occupied {
            Err("This chat is already assigned or awaiting a launch".into())
        } else {
            Ok(())
        }
    }

    pub(crate) fn queue_pool_launch(
        &self,
        request_id: &str,
        chat: Option<&str>,
        slot_hint: Option<i64>,
        model: &str,
        role: &str,
        minutes: i64,
    ) -> Result<String> {
        self.require_pool_owner()?;
        if Uuid::parse_str(request_id).is_err()
            || !pool::MODELS.iter().any(|m| m.0 == model)
            || role != pool::WORKER
            || !(1..=1440).contains(&minutes)
            || slot_hint.is_some_and(|s| !(1..=pool::SLOT_COUNT).contains(&s))
        {
            return Err("Invalid model, role, timebox or slot".into());
        }
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let prior = tx
            .query_row(
                "SELECT model,role,minutes,requested_chat,slot FROM pool_runs WHERE id=?1",
                [request_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                },
            )
            .optional()
            .map_err(err)?;
        if let Some((m, r, mins, c, s)) = prior {
            if (m.as_str(), r.as_str(), mins, c.as_deref()) != (model, role, minutes, chat)
                || slot_hint.is_some_and(|wanted| wanted != s)
            {
                return Err("Launch request ID collision".into());
            }
            return Ok(request_id.into());
        }
        if let Some(chat) = chat {
            Self::available_chat(&tx, chat, None)?;
        }
        let open = free_worker_slots(&tx)?;
        let slot = if let Some(s) = slot_hint {
            open[(s - 1) as usize].then_some(s)
        } else {
            open.iter().position(|v| *v).map(|p| p as i64 + 1)
        }
        .ok_or("No free agent slot")?;
        tx.execute(
            "INSERT INTO pool_runs(id,slot,model,role,minutes,phase,requested_chat,requested_at)
              VALUES (?1,?2,?3,?4,?5,'pending',?6,?7)",
            params![request_id, slot, model, role, minutes, chat, now()],
        )
        .map_err(err)?;
        event(
            &tx,
            request_id,
            "launch.requested",
            "desktop",
            chat,
            "Owner queued a host launch request",
        )?;
        control::create(
            &tx,
            &format!("launch:{request_id}"),
            request_id,
            "launch",
            chat,
            "desktop_button",
            "Owner queued a worker launch",
        )?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(request_id.into())
    }

    pub(crate) fn pool_handoff(&self, id: &str) -> Result<Value> {
        self.require_pool_owner()?;
        let invitation = approval::nonce()?;
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let (model, role, _minutes, chat, phase): (String, String, i64, Option<String>, String) =
            tx.query_row(
                "SELECT model,role,minutes,requested_chat,phase FROM pool_runs WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .map_err(err)?
            .ok_or("Unknown launch request")?;
        if phase != "pending" {
            return Err("Only a pending request can issue an invitation".into());
        }
        let expires_at = now() + pool::INVITATION_SECONDS;
        tx.execute(
            "UPDATE pool_runs SET invitation_hash=?2,invitation_expires_at=?3 WHERE id=?1",
            params![id, hashed(&invitation), expires_at],
        )
        .map_err(err)?;
        event(
            &tx,
            id,
            "invitation.issued",
            "desktop",
            chat.as_deref(),
            "Owner exported a one-time invitation; prior invitation invalid",
        )?;
        tx.commit().map_err(err)?;
        Ok(
            serde_json::json!({"run_id":id,"invitation":invitation,"model":model,"role":role,
            "idle_policy":{"first_seconds":pool::FIRST_IDLE_SECONDS,"after_finished_seconds":pool::NEXT_IDLE_SECONDS},"expires_at":expires_at,"device_id":self.device_id()}),
        )
    }

    pub(crate) fn ack_pool_launch(
        &self,
        id: &str,
        invitation: &str,
        accept: bool,
    ) -> Result<String> {
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let (phase, chat) = checked_invitation(&tx, id, invitation)?;
        let next = if accept { "accepted" } else { "declined" };
        if phase == next {
            return Ok(next.into());
        }
        if phase != "pending" {
            return Err("Launch request is no longer pending".into());
        }
        tx.execute(
            "UPDATE pool_runs SET phase=?2 WHERE id=?1",
            params![id, next],
        )
        .map_err(err)?;
        event(
            &tx,
            id,
            if accept {
                "launch.accepted"
            } else {
                "launch.declined"
            },
            "invited_controller",
            chat.as_deref(),
            "Controller disposition, not host status",
        )?;
        control::transition(
            &tx,
            &format!("launch:{id}"),
            if accept { "accepted" } else { "refused" },
            "invited_controller",
            "Controller disposition, not host status",
        )?;
        if !accept {
            let parent: Option<String> = tx
                .query_row(
                    "SELECT id FROM pool_controls WHERE replacement=?1 AND state='accepted'",
                    [id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(err)?;
            if let Some(parent) = parent {
                control::transition(
                    &tx,
                    &parent,
                    "refused",
                    "invited_controller",
                    "Controller declined the fresh launch",
                )?;
            }
        }
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(next.into())
    }

    pub(crate) fn connect_pool_runtime(
        &self,
        id: &str,
        invitation: &str,
    ) -> Result<RuntimeCredentials> {
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let (phase, chat) = checked_invitation(&tx, id, invitation)?;
        if phase != "accepted" {
            return Err("Controller has not accepted this invitation".into());
        }
        let token = approval::nonce()?;
        let expires = now() + pool::SESSION_SECONDS;
        tx.execute(
            "UPDATE pool_runs SET phase='connected',invitation_hash=NULL,runtime_hash=?2,connected_at=?3,lease_expires_at=?4,last_seen=?3 WHERE id=?1",
            params![id,hashed(&token),now(),expires],
        ).map_err(err)?;
        event(
            &tx,
            id,
            "runtime.connected",
            "managed_mcp",
            chat.as_deref(),
            "Invitation consumed; managed MCP connected",
        )?;
        let role: String = tx
            .query_row("SELECT role FROM pool_runs WHERE id=?1", [id], |r| r.get(0))
            .map_err(err)?;
        control::connected(&tx, id, &role)?;
        let assignment = chat
            .as_deref()
            .map(|chat| Self::assign_pool_db(&tx, id, chat))
            .transpose()?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(RuntimeCredentials {
            run_id: id.into(),
            runtime_token: token,
            lease_expires_at: expires,
            assignment,
        })
    }

    fn assign_pool_db(db: &Connection, run: &str, chat: &str) -> Result<Assignment> {
        Self::available_chat(db, chat, Some(run))?;
        let (live,busy):(bool,bool) = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pool_runs WHERE id=?1 AND phase='connected' AND role='worker' AND lease_expires_at>?2
                         AND last_seen>=?2-?3
                         AND NOT EXISTS(SELECT 1 FROM pool_worker_idle WHERE run_id=?1 AND state='working')
                         AND NOT EXISTS(SELECT 1 FROM pool_stop_requests WHERE run_id=?1 AND phase IN ('pending','accepted'))
                         AND NOT EXISTS(SELECT 1 FROM pool_controls WHERE run_id=?1 AND kind IN ('restore','reset') AND state IN ('pending','accepted'))),
                    EXISTS(SELECT 1 FROM pool_assignments WHERE run_id=?1 AND ended_at IS NULL)",
            params![run,now(),pool::HEARTBEAT_SECONDS],|r| Ok((r.get(0)?,r.get(1)?)),
        ).map_err(err)?;
        if !live || busy {
            return Err(
                "Worker isn't available. It must be connected, recently active, and free.".into(),
            );
        }
        let proxy_token = secret(); // Not shared outside Store, and cannot be used with a legacy resume token.
        let id = Uuid::new_v4().to_string();
        let after_id = db
            .query_row(
                "SELECT coalesce(max(id),0) FROM messages WHERE agent=?1",
                [chat],
                |r| r.get(0),
            )
            .map_err(err)?;
        db.execute(
            "INSERT INTO pool_assignments(id,run_id,chat_id,after_id,started_at) VALUES(?1,?2,?3,?4,?5)",
            params![id,run,chat,after_id,now()],
        ).map_err(err)?;
        db.execute(
            "UPDATE agents SET session=?2 WHERE id=?1",
            params![chat, proxy_token],
        )
        .map_err(err)?;
        let chat_title = db
            .query_row("SELECT name FROM agents WHERE id=?1", [chat], |r| r.get(0))
            .map_err(err)?;
        audit(
            db,
            run,
            PoolActivity {
                event: "assignment.started",
                source: "coordinator",
                assignment: Some(&id),
                chat: Some(chat),
                detail: "New assignment; previous messages are not delivered",
            },
        )?;
        Ok(Assignment {
            id,
            chat_id: chat.into(),
            chat_title,
            after_id,
        })
    }

    pub(crate) fn assign_pool_runtime(&self, run: &str, chat: &str) -> Result<Assignment> {
        self.require_pool_owner()?;
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let assigned = Self::assign_pool_db(&tx, run, chat)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(assigned)
    }

    pub(super) fn release_pool_db(
        db: &Connection,
        run: &str,
        assignment: &str,
        reason: &str,
        source: &str,
    ) -> Result<()> {
        let chat: String = db.query_row(
            "SELECT chat_id FROM pool_assignments WHERE id=?1 AND run_id=?2 AND ended_at IS NULL",
            params![assignment,run], |r| r.get(0),
        ).optional().map_err(err)?.ok_or("Assignment already changed")?;
        Self::revoke_proxy(db, &chat)?;
        Self::expire_questions(db, &chat)?;
        Self::revoke_agent(db, &chat, "Managed assignment ended")?;
        Self::revoke_execution_for_project(db, &chat)?;
        db.execute(
            "DELETE FROM pool_project_access WHERE assignment_id=?1",
            [assignment],
        )
        .map_err(err)?;
        db.execute(
            "UPDATE pool_assignments SET ended_at=?2 WHERE id=?1",
            params![assignment, now()],
        )
        .map_err(err)?;
        db.execute("UPDATE agents SET session=NULL WHERE id=?1", [&chat])
            .map_err(err)?;
        audit(
            db,
            run,
            PoolActivity {
                event: "assignment.released",
                source,
                assignment: Some(assignment),
                chat: Some(&chat),
                detail: reason,
            },
        )?;
        Ok(())
    }

    pub(crate) fn release_pool_assignment(&self, run: &str, assignment: &str) -> Result<()> {
        self.require_pool_owner()?;
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        if tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pool_worker_idle WHERE run_id=?1 AND state='working')",
                [run],
                |r| r.get::<_, bool>(0),
            )
            .map_err(err)?
        {
            return Err("The worker still has an active task. Finish it, or explicitly request a host reset/stop.".into());
        }
        Self::release_pool_db(
            &tx,
            run,
            assignment,
            "Conversation preserved; undelivered messages were not forwarded",
            "desktop",
        )?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }

    pub(crate) fn forget_pool_runtime(&self, run: &str) -> Result<()> {
        self.require_pool_owner()?;
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let prior: String = tx
            .query_row("SELECT phase FROM pool_runs WHERE id=?1", [run], |r| {
                r.get(0)
            })
            .optional()
            .map_err(err)?
            .ok_or("Unknown slot request")?;
        if !matches!(
            prior.as_str(),
            "pending" | "accepted" | "connected" | "reconcile"
        ) {
            return Ok(());
        }
        if let Some(a) = pool_assignment(&tx, run)? {
            Self::release_pool_db(
                &tx,
                run,
                &a.id,
                "Owner ended local tracking; host session not stopped",
                "desktop",
            )?;
        }
        let next = if prior == "pending" || prior == "accepted" {
            "cancelled"
        } else {
            "disconnected"
        };
        tx.execute(
            "UPDATE pool_runs SET phase=?2,runtime_hash=NULL,invitation_hash=NULL WHERE id=?1",
            params![run, next],
        )
        .map_err(err)?;
        event(
            &tx,
            run,
            "runtime.forgotten",
            "desktop",
            None,
            "Local tracking ended; no host stop command was sent",
        )?;
        let controls = {
            let mut q=tx.prepare("SELECT id FROM pool_controls WHERE (run_id=?1 OR replacement=?1) AND state IN ('pending','accepted')").map_err(err)?;
            q.query_map([run], |r| r.get::<_, String>(0))
                .map_err(err)?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(err)?
        };
        for id in controls {
            control::transition(
                &tx,
                &id,
                "error",
                "desktop_button",
                "Owner ended local tracking; no host state was confirmed",
            )?;
        }
        tx.execute("UPDATE pool_stop_requests SET phase='declined',invitation_hash=NULL WHERE run_id=?1 AND phase IN ('pending','accepted')",[run]).map_err(err)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }
}

fn checked_invitation(
    db: &Connection,
    id: &str,
    invitation: &str,
) -> Result<(String, Option<String>)> {
    if invitation.len() > 128 {
        return Err("Invalid launch invitation".into());
    }
    db.query_row(
        "SELECT phase,requested_chat FROM pool_runs WHERE id=?1 AND invitation_hash=?2 AND invitation_expires_at>?3",
        params![id,hashed(invitation),now()], |r| Ok((r.get(0)?,r.get(1)?)),
    ).optional().map_err(err)?.ok_or_else(||"Invalid, expired or consumed launch invitation".into())
}

pub(super) fn pool_assignment(db: &Connection, run: &str) -> Result<Option<Assignment>> {
    db.query_row(
        "SELECT p.id,p.chat_id,a.name,p.after_id FROM pool_assignments p JOIN agents a ON a.id=p.chat_id
            WHERE p.run_id=?1 AND p.ended_at IS NULL", [run], |r| {
            Ok(Assignment { id:r.get(0)?,chat_id:r.get(1)?,chat_title:r.get(2)?,after_id:r.get(3)? })
        },
    ).optional().map_err(err)
}

fn pool_activity_key(hash: &str, assignment: Option<&str>) -> String {
    format!("pool:{hash}:{}", assignment.unwrap_or("available"))
}

pub(super) fn check_runtime(db: &Connection, run: &str, token: &str) -> Result<Runtime> {
    if token.len() > 128 {
        return Err("Invalid managed runtime session".into());
    }
    let h = hashed(token);
    let (model,role) = db.query_row(
        "SELECT model,role FROM pool_runs WHERE id=?1 AND runtime_hash=?2 AND phase='connected' AND lease_expires_at>?3",
        params![run,h,now()],|r| Ok((r.get(0)?,r.get(1)?)),
    ).optional().map_err(err)?.ok_or("Invalid, expired or closed managed runtime session")?;
    db.execute(
        "UPDATE pool_runs SET last_seen=?2 WHERE id=?1 AND last_seen<?2-2",
        params![run, now()],
    )
    .map_err(err)?;
    Ok(Runtime {
        run_id: run.into(),
        model,
        role,
        credential_hash: h,
    })
}

pub(super) fn check_assignment(
    db: &Connection,
    runtime: &Runtime,
    assignment: &str,
) -> Result<Assignment> {
    pool_assignment(db, &runtime.run_id)?
        .filter(|a| a.id == assignment)
        .ok_or("Assignment changed; check the current route".into())
}

fn row_event(row: &rusqlite::Row<'_>) -> rusqlite::Result<Event> {
    Ok(Event {
        at: row.get(0)?,
        run_id: row.get(1)?,
        slot: row.get(2)?,
        model: row.get(3)?,
        role: row.get(4)?,
        assignment_id: row.get(5)?,
        chat_id: row.get(6)?,
        event: row.get(7)?,
        source: row.get(8)?,
        detail: row.get(9)?,
    })
}

impl Store {
    pub(crate) fn pool_snapshot(&self) -> Result<Snapshot> {
        let db = self.0.lock().unwrap();
        let waits = self.1.lock().unwrap();
        let activities = self.4.lock().unwrap();
        let mut query = db.prepare(&format!("
            SELECT r.slot,r.id,r.model,r.role,r.phase,r.requested_chat,a.chat_id,c.name,a.id,r.connected_at,
                   r.lease_expires_at,r.minutes,r.last_seen,r.runtime_hash,x.root,
               (SELECT count(*) FROM pool_message_origin o JOIN proxy_calls p ON p.message_id=o.message_id
                 WHERE o.run_id=r.id AND p.status IN ('queued','running')),
               (SELECT phase FROM pool_stop_requests WHERE run_id=r.id AND phase IN ('pending','accepted')),
               w.state,w.deadline,EXISTS(SELECT 1 FROM pool_controls ct WHERE ct.run_id=r.id AND ct.kind IN ('restore','reset') AND ct.state IN ('pending','accepted'))
             FROM pool_runs r LEFT JOIN pool_assignments a ON a.run_id=r.id AND a.ended_at IS NULL
            LEFT JOIN agents c ON c.id=coalesce(a.chat_id,r.requested_chat)
             LEFT JOIN pool_project_access x ON x.assignment_id=a.id
             LEFT JOIN pool_worker_idle w ON w.run_id=r.id
             WHERE r.phase IN ({ACTIVE}) ORDER BY r.slot
        ")).map_err(err)?;
        let t = now();
        let pin = Self::read_pin(&db)?;
        let device_lease = current_device_lease(&db)?.map(|(_, until)| until);
        let mut slots = query
            .query_map([], |r| {
                let hash: Option<String> = r.get(13)?;
                let assignment_id: Option<String> = r.get(8)?;
                let session_key = hash
                    .as_deref()
                    .map(|h| pool_activity_key(h, assignment_id.as_deref()));
                let last_seen: Option<i64> = r.get(12)?;
                let lease_expires_at: Option<i64> = r.get(10)?;
                let phase: String = r.get(4)?;
                let expired =
                    phase == "connected" && lease_expires_at.is_none_or(|until| until <= t);
                let stale = phase == "connected"
                    && last_seen.is_none_or(|seen| t - seen > pool::HEARTBEAT_SECONDS);
                let role: String = r.get(3)?;
                let leader_wait = if role == pool::LEADER {
                    let id: String = r.get(1)?;
                    waits
                        .get(&format!("leader:{id}"))
                        .is_some_and(|t| *t > Instant::now())
                } else {
                    false
                };
                let listening = !expired
                    && (leader_wait
                        || session_key
                            .as_deref()
                            .and_then(|k| waits.get(k))
                            .is_some_and(|until| *until > Instant::now()));
                let activity = (!expired)
                    .then(|| {
                        session_key
                            .as_deref()
                            .and_then(|k| activities.get(k))
                            .filter(|a| a.current())
                            .map(|a| a.detail.clone())
                    })
                    .flatten();
                Ok(Slot {
                    slot: r.get(0)?,
                    run_id: r.get(1)?,
                    model: r.get(2)?,
                    role,
                    phase: if expired { "reconcile".into() } else { phase },
                    requested_chat: r.get(5)?,
                    chat_id: r.get(6)?,
                    chat_title: r.get(7)?,
                    assignment_id,
                    connected_at: r.get(9)?,
                    lease_expires_at,
                    duration_minutes: r.get(11)?,
                    last_seen,
                    stale,
                    listening,
                    activity,
                    access_root: if device_lease.is_some() && !expired {
                        r.get(14)?
                    } else {
                        None
                    },
                    active_reads: r.get(15)?,
                    stop_phase: r.get(16)?,
                    worker_state: r.get(17)?,
                    idle_deadline: r.get(18)?,
                    replacement_in_progress: r.get(19)?,
                })
            })
            .map_err(err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(err)?;
        let mut legacy = db.prepare("SELECT l.slot,a.id,a.name,a.session,c.at_ms FROM pool_legacy_slots l
                JOIN agents a ON a.id=l.agent LEFT JOIN agent_contact c ON c.agent=a.id WHERE a.session IS NOT NULL").map_err(err)?;
        let legacy_slots = legacy
            .query_map([], |r| {
                let chat: String = r.get(1)?;
                let token: String = r.get(3)?;
                let last_seen = r.get::<_, Option<i64>>(4)?.map(|t| t / 1000);
                let listening = waits
                    .get(&token)
                    .is_some_and(|until| *until > Instant::now());
                Ok(Slot {
                    slot: r.get(0)?,
                    run_id: format!("legacy:{chat}"),
                    model: "Legacy MCP".into(),
                    role: "fixed chat".into(),
                    phase: "legacy".into(),
                    requested_chat: None,
                    chat_id: Some(chat),
                    chat_title: Some(r.get(2)?),
                    assignment_id: None,
                    connected_at: None,
                    lease_expires_at: None,
                    duration_minutes: 0,
                    last_seen,
                    listening,
                    stale: last_seen.is_none_or(|seen| t - seen > pool::HEARTBEAT_SECONDS),
                    active_reads: 0,
                    activity: activities
                        .get(&token)
                        .filter(|a| a.current())
                        .map(|a| a.detail.clone()),
                    access_root: None,
                    stop_phase: None,
                    worker_state: None,
                    idle_deadline: None,
                    replacement_in_progress: false,
                })
            })
            .map_err(err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(err)?;
        slots.extend(legacy_slots);
        slots.sort_unstable_by_key(|s| s.slot);
        let mut events = db.prepare(
            "SELECT e.at,r.id,r.slot,r.model,r.role,e.assignment_id,e.chat_id,e.event,e.source,e.detail
             FROM pool_events e JOIN pool_runs r ON r.id=e.run_id ORDER BY e.id DESC LIMIT 12",
        ).map_err(err)?;
        let recent = events
            .query_map([], row_event)
            .map_err(err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(err)?;
        Ok(Snapshot {
            slots,
            recent,
            control: control::recent(&db)?,
            controller_paired: control::is_paired(&db)?,
            orchestrator_preference: control::orchestrator_preference(&db)?,
            device: pool::DeviceView {
                enrolled: pin.is_some(),
                lease_expires_at: device_lease,
            },
        })
    }

    pub(crate) fn pool_runtime_state(&self, run: &str, token: &str) -> Result<Value> {
        let db = self.0.lock().unwrap();
        let session = check_runtime(&db, run, token)?;
        let assignment = pool_assignment(&db, &session.run_id)?;
        Ok(
            serde_json::json!({"state":if assignment.is_some(){"assigned"}else{"available"},"assignment":assignment,
            "model_requested":session.model,"role":session.role,"device_id":self.device_id()}),
        )
    }

    pub(crate) fn pool_report_activity(
        &self,
        run: &str,
        token: &str,
        assignment: Option<&str>,
        detail: &str,
    ) -> Result<()> {
        if !good_text(detail, 160) {
            return Err("Activity must be brief public text".into());
        }
        let db = self.0.lock().unwrap();
        let r = check_runtime(&db, run, token)?;
        let current = pool_assignment(&db, run)?;
        if assignment != current.as_ref().map(|a| a.id.as_str()) {
            return Err("Assignment changed".into());
        }
        let mut activities = self.4.lock().unwrap();
        activities.retain(|_, a| a.current());
        activities.insert(
            pool_activity_key(&r.credential_hash, assignment),
            Activity {
                state: "working".into(),
                detail: detail.into(),
                source: "managed_agent_report",
                reported_at_unix: approval::now(),
                until: Instant::now() + Duration::from_secs(30),
            },
        );
        self.2.notify_waiters();
        Ok(())
    }

    pub(crate) fn begin_pool_wait(
        &self,
        run: &str,
        token: &str,
        assignment: &str,
        deadline: Instant,
    ) -> Result<WaitGuard> {
        let db = self.0.lock().unwrap();
        let r = check_runtime(&db, run, token)?;
        check_assignment(&db, &r, assignment)?;
        let key = pool_activity_key(&r.credential_hash, Some(assignment));
        let mut waiting = self.1.lock().unwrap();
        if waiting.contains_key(&key) {
            return Err("Managed wait already active".into());
        }
        waiting.insert(key.clone(), deadline);
        self.2.notify_waiters();
        Ok(WaitGuard {
            waiting: self.1.clone(),
            token: key,
            notify: self.2.clone(),
        })
    }

    pub(crate) fn managed_inbox(
        &self,
        run: &str,
        token: &str,
        assignment: &str,
    ) -> Result<Vec<InboxEntry>> {
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let r = check_runtime(&tx, run, token)?;
        let a = check_assignment(&tx, &r, assignment)?;
        let rows = {
            let mut rows = tx
                .prepare(
                    "SELECT m.id,m.text,coalesce(c.attachments,'[]'),i.info FROM messages m
                 LEFT JOIN message_composer c ON c.message_id=m.id
                 LEFT JOIN message_images i ON i.message_id=m.id
                 LEFT JOIN agent_receipts r ON r.message_id=m.id
                 WHERE m.agent=?1 AND m.role='user' AND m.id>?2 AND coalesce(r.acknowledged,0)=0
                 ORDER BY m.id LIMIT 8",
                )
                .map_err(err)?;
            rows.query_map(params![a.chat_id, a.after_id], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })
            .map_err(err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(err)?
        };
        let mut out = Vec::new();
        let mut bytes = 0;
        for (id, text, attachments, image) in rows {
            bytes += text.len() + attachments.len() + image.as_ref().map_or(0, |i| i.len());
            if !out.is_empty() && bytes > 192 * 1024 {
                break;
            }
            tx.execute(
                "INSERT OR IGNORE INTO agent_receipts(message_id) VALUES(?1)",
                [id],
            )
            .map_err(err)?;
            out.push(InboxEntry {
                id,
                text,
                attachments: from_json(&attachments)?,
                image: image.as_deref().map(from_json).transpose()?,
            });
        }
        tx.commit().map_err(err)?;
        Ok(out)
    }

    pub(crate) fn ack_managed_message(
        &self,
        run: &str,
        token: &str,
        assignment: &str,
        mid: i64,
    ) -> Result<()> {
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let r = check_runtime(&tx, run, token)?;
        let a = check_assignment(&tx, &r, assignment)?;
        let n = tx
            .execute(
                "UPDATE agent_receipts SET acknowledged=1 WHERE message_id=?1 AND EXISTS(
                 SELECT 1 FROM messages WHERE id=?1 AND agent=?2 AND role='user' AND id>?3)",
                params![mid, a.chat_id, a.after_id],
            )
            .map_err(err)?;
        if n == 0 {
            return Err("Message was not delivered to this assignment".into());
        }
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }

    pub(crate) fn send_pool_message(
        &self,
        run: &str,
        token: &str,
        assignment: &str,
        text: &str,
        request_id: &str,
        kind: &str,
    ) -> Result<i64> {
        if !matches!(kind, "final" | "intermediate") {
            return Err("Invalid message kind".into());
        }
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let r = check_runtime(&tx, run, token)?;
        let a = check_assignment(&tx, &r, assignment)?;
        let key = format!("pool:{}", hashed(&format!("{assignment}\0{request_id}")));
        if request_id.is_empty() || request_id.len() > 128 {
            return Err("Invalid request_id".into());
        }
        // Managed messages may refer only to items visible within this assignment.
        // Diff and image handle references from a previous assignment are not granted here.
        if !crate::message_format::diff_references(text).is_empty()
            || !crate::message_format::attachment_references(text).is_empty()
        {
            return Err(
                "Managed replies cannot reuse existing chat attachment or diff handles".into(),
            );
        }
        let mid = Self::append(&tx, &a.chat_id, "agent", text, &key)?;
        if let Some(prior) = tx
            .query_row(
                "SELECT kind FROM message_kinds WHERE message_id=?1",
                [mid],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(err)?
        {
            if prior != kind {
                return Err("request_id collision (message kind)".into());
            }
        } else {
            tx.execute(
                "INSERT INTO message_kinds(message_id,kind) VALUES(?1,?2)",
                params![mid, kind],
            )
            .map_err(err)?;
            Self::pool_message_origin(&tx, mid, &r, &a, "managed_mcp")?;
        }
        tx.commit().map_err(err)?;
        if kind == "final" {
            self.4
                .lock()
                .unwrap()
                .remove(&pool_activity_key(&r.credential_hash, Some(assignment)));
        }
        self.2.notify_waiters();
        Ok(mid)
    }

    pub(super) fn check_pool_outbound(
        db: &Connection,
        chat: &str,
        expected: Option<&str>,
    ) -> Result<()> {
        if !Self::is_pool_chat(db, chat)? {
            return if expected.is_none() {
                Ok(())
            } else {
                Err("Conversation changed".into())
            };
        }
        let assignment = expected.ok_or("Choose a connected agent before sending")?;
        let at = now();
        let contact = db
            .query_row(
                "SELECT r.last_seen FROM pool_assignments p JOIN pool_runs r ON r.id=p.run_id
                 JOIN pool_chats c ON c.id=p.chat_id
                 WHERE p.id=?1 AND p.chat_id=?2 AND p.ended_at IS NULL AND c.archived=0
                   AND r.phase='connected' AND r.role='worker' AND r.lease_expires_at>?3
                   AND NOT EXISTS(SELECT 1 FROM pool_stop_requests s WHERE s.run_id=r.id AND s.phase IN ('pending','accepted'))
                   AND NOT EXISTS(SELECT 1 FROM pool_controls x WHERE x.run_id=r.id AND x.kind IN ('restore','reset') AND x.state IN ('pending','accepted'))",
                params![assignment, chat, at],
                |r| r.get::<_, Option<i64>>(0),
            )
            .optional()
            .map_err(err)?;
        match contact {
            None => Err(
                "Recipient changed. Your message was not sent; choose the recipient again.".into(),
            ),
            Some(last) if last.is_none_or(|t| at - t > pool::HEARTBEAT_SECONDS) => {
                Err("No recent signal from this worker. Your message was not sent.".into())
            }
            Some(_) => Ok(()),
        }
    }

    #[cfg(any(test, all(debug_assertions, feature = "desktop")))]
    pub(crate) fn age_demo_pool_contact(&self, run: &str) -> Result<()> {
        let db = self.0.lock().unwrap();
        if db.path() != Some("") {
            return Err("Only isolated demo/test fixtures may age a contact".into());
        }
        db.execute(
            "UPDATE pool_runs SET last_seen=?2 WHERE id=?1 AND phase='connected'",
            params![run, now() - pool::HEARTBEAT_SECONDS - 2],
        )
        .map_err(err)?;
        Ok(())
    }

    pub(super) fn pool_message_origin(
        db: &Connection,
        mid: i64,
        r: &Runtime,
        a: &Assignment,
        source: &str,
    ) -> Result<()> {
        db.execute(
            "INSERT INTO pool_message_origin(message_id,run_id,assignment_id,model,role,source) VALUES (?1,?2,?3,?4,?5,?6)",
            params![mid,r.run_id,a.id,r.model,r.role,source],
        ).map_err(err)?;
        Ok(())
    }

    pub(crate) fn verify_managed_assignment(
        &self,
        run: &str,
        token: &str,
        assignment: &str,
    ) -> Result<()> {
        let db = self.0.lock().unwrap();
        let r = check_runtime(&db, run, token)?;
        check_assignment(&db, &r, assignment)?;
        Ok(())
    }

    pub(crate) fn managed_image(
        &self,
        run: &str,
        token: &str,
        assignment: &str,
        mid: i64,
    ) -> Result<crate::attachments::ImageAttachment> {
        let db = self.0.lock().unwrap();
        let r = check_runtime(&db, run, token)?;
        let a = check_assignment(&db, &r, assignment)?;
        let row: (String, Vec<u8>) = db
            .query_row(
                "SELECT i.info,i.bytes FROM message_images i JOIN messages m ON m.id=i.message_id
             WHERE m.id=?1 AND m.agent=?2 AND m.id>?3 AND m.role='user'
               AND EXISTS(SELECT 1 FROM agent_receipts a WHERE a.message_id=m.id)",
                params![mid, a.chat_id, a.after_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)?
            .ok_or("Image was not delivered to this assignment")?;
        Ok(crate::attachments::ImageAttachment {
            info: from_json(&row.0)?,
            bytes: row.1,
        })
    }
}

pub(super) struct ManagedProxyScope<'a> {
    pub run: &'a str,
    pub token: &'a str,
    pub assignment: &'a str,
}

fn current_device_lease(db: &Connection) -> Result<Option<(String, i64)>> {
    let Some(pin) = Store::read_pin(db)? else {
        return Ok(None);
    };
    db.query_row(
        "SELECT epoch,expires_at FROM pool_device_lease WHERE singleton=1 AND fingerprint=?1 AND expires_at>?2",
        params![pin.fingerprint(),now()],|r|Ok((r.get(0)?,r.get(1)?)),
    ).optional().map_err(err)
}

fn check_pool_read(db: &Connection, assignment: &str, chat: &str, root: &str) -> Result<()> {
    let (epoch, _) = current_device_lease(db)?
        .ok_or("Managed project reads require a current Windows Hello device authorization")?;
    let allowed = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pool_project_access p JOIN pool_assignments a ON a.id=p.assignment_id
                 JOIN pool_runs r ON r.id=a.run_id JOIN chat_projects cp ON cp.agent=a.chat_id
                WHERE p.assignment_id=?1 AND a.chat_id=?2 AND p.root=?3 AND cp.root=?3 AND p.device_epoch=?4
                  AND a.ended_at IS NULL AND r.phase='connected' AND r.lease_expires_at>?5)",
        params![assignment,chat,root,epoch,now()],|r|r.get::<_,bool>(0),
    ).map_err(err)?;
    if !allowed {
        return Err("Project read grant was not given or was revoked for this assignment".into());
    }
    Ok(())
}

impl Store {
    pub(crate) fn begin_pool_device_challenge(&self) -> Result<(Pin, DeviceChallenge)> {
        self.require_pool_owner()?;
        let pin = self
            .pin()?
            .ok_or("Enroll Windows Hello in Settings first")?;
        let t = now();
        let request = DeviceChallenge {
            device_id: self.device_id().into(),
            instance_id: self.instance_id().into(),
            fingerprint: pin.fingerprint(),
            challenge_nonce: approval::nonce()?,
            expires_at: t + 120,
            lease_expires_at: t + pool::SESSION_SECONDS,
        };
        Ok((pin, request))
    }

    pub(crate) fn complete_pool_device_challenge(
        &self,
        request: &DeviceChallenge,
        assertion: &approval::Assertion,
    ) -> Result<()> {
        self.require_pool_owner()?;
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let pin = Self::read_pin(&tx)?.ok_or("Windows Hello binding was revoked")?;
        let t = now();
        if request.device_id != self.device_id()
            || request.instance_id != self.instance_id()
            || request.fingerprint != pin.fingerprint()
            || !(t + 1..=t + 120).contains(&request.expires_at)
            || !(t + 1..=t + pool::SESSION_SECONDS).contains(&request.lease_expires_at)
            || approval::decode(&request.challenge_nonce)?.len() != 32
        {
            return Err("Device authorization expired or no longer targets this instance".into());
        }
        approval::verify_assertion(&pin, &request.challenge()?, assertion)?;
        tx.execute("DELETE FROM pool_used_challenges WHERE expires_at<=?1", [t])
            .map_err(err)?;
        if tx
            .execute(
                "INSERT OR IGNORE INTO pool_used_challenges(nonce,expires_at) VALUES(?1,?2)",
                params![request.challenge_nonce, request.expires_at],
            )
            .map_err(err)?
            != 1
        {
            return Err("Windows Hello assertion was already used".into());
        }
        // A new lease intentionally does not renew or extend any existing assignment grants.
        tx.execute("DELETE FROM pool_project_access", [])
            .map_err(err)?;
        tx.execute(
            "INSERT INTO pool_device_lease(singleton,fingerprint,expires_at,epoch) VALUES(1,?1,?2,?3)
             ON CONFLICT(singleton) DO UPDATE SET fingerprint=excluded.fingerprint,expires_at=excluded.expires_at,epoch=excluded.epoch",
            params![request.fingerprint,request.lease_expires_at,request.challenge_nonce],
        ).map_err(err)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }

    pub(crate) fn revoke_pool_device_access(&self) -> Result<()> {
        self.require_pool_owner()?;
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        tx.execute("DELETE FROM pool_device_lease", [])
            .map_err(err)?;
        tx.execute("DELETE FROM pool_project_access", [])
            .map_err(err)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }

    pub(crate) fn allow_pool_project_reads(
        &self,
        run: &str,
        assignment: &str,
        allow: bool,
    ) -> Result<()> {
        self.require_pool_owner()?;
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let a = pool_assignment(&tx, run)?
            .filter(|a| a.id == assignment)
            .ok_or("Assignment changed")?;
        if allow {
            let (epoch, _) =
                current_device_lease(&tx)?.ok_or("Verify this device with Windows Hello first")?;
            let root = Self::project_binding(&tx, &a.chat_id)?
                .ok_or("Set a project directory before granting a scoped read")?;
            if crate::project_context::canonical_directory(Path::new(&root))? != Path::new(&root) {
                return Err("Project path is no longer canonical".into());
            }
            let live = tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_runs WHERE id=?1 AND phase='connected' AND lease_expires_at>?2)",
                                    params![run,now()],|r| r.get::<_,bool>(0)).map_err(err)?;
            if !live {
                return Err("Managed runtime session is no longer connected".into());
            }
            tx.execute(
                "INSERT INTO pool_project_access(assignment_id,root,device_epoch) VALUES(?1,?2,?3)
                 ON CONFLICT(assignment_id) DO UPDATE SET root=excluded.root,device_epoch=excluded.device_epoch",
                params![a.id,root,epoch],
            ).map_err(err)?;
            tx.execute(
                "INSERT INTO execution_access(agent,root,mode,epoch,native_shell) VALUES(?1,?2,'read',1,0)
                 ON CONFLICT(agent) DO UPDATE SET root=excluded.root,mode='read',epoch=execution_access.epoch+1,native_shell=0",
                params![a.chat_id,root],
            ).map_err(err)?;
            audit(
                &tx,
                run,
                PoolActivity {
                    event: "project_read.allowed",
                    source: "desktop",
                    assignment: Some(assignment),
                    chat: Some(&a.chat_id),
                    detail: &root,
                },
            )?;
        } else {
            tx.execute(
                "DELETE FROM pool_project_access WHERE assignment_id=?1",
                [assignment],
            )
            .map_err(err)?;
            Self::revoke_proxy(&tx, &a.chat_id)?;
            Self::revoke_execution_for_project(&tx, &a.chat_id)?;
            audit(
                &tx,
                run,
                PoolActivity {
                    event: "project_read.revoked",
                    source: "desktop",
                    assignment: Some(assignment),
                    chat: Some(&a.chat_id),
                    detail: "Assignment capability revoked",
                },
            )?;
        }
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }

    pub(super) fn check_managed_proxy_request(
        db: &Connection,
        scope: &ManagedProxyScope<'_>,
        chat: &str,
        root: &str,
        op: &crate::local_tool::Operation,
    ) -> Result<(Runtime, Assignment)> {
        if !op.read_only() {
            return Err("Managed bridge only supports project reads".into());
        }
        let r = check_runtime(db, scope.run, scope.token)?;
        let a = check_assignment(db, &r, scope.assignment)?;
        if a.chat_id != chat {
            return Err("Managed proxy route changed".into());
        }
        check_pool_read(db, &a.id, chat, root)?;
        Ok((r, a))
    }

    pub(super) fn check_managed_proxy_worker(
        db: &Connection,
        mid: i64,
        chat: &str,
        root: &str,
    ) -> Result<()> {
        if !Self::is_pool_chat(db, chat)? {
            return Ok(());
        }
        let a:String = db.query_row("SELECT assignment_id FROM pool_message_origin WHERE message_id=?1 AND source='managed_proxy'",[mid],|r| r.get(0))
            .optional().map_err(err)?.ok_or("Managed proxy operation lacks provenance")?;
        check_pool_read(db, &a, chat, root)
    }

    pub(super) fn record_managed_proxy(
        db: &Connection,
        mid: i64,
        r: &Runtime,
        a: &Assignment,
        op: &crate::local_tool::Operation,
    ) -> Result<()> {
        Self::pool_message_origin(db, mid, r, a, "managed_proxy")?;
        audit(
            db,
            &r.run_id,
            PoolActivity {
                event: "project_read.queued",
                source: "managed_proxy",
                assignment: Some(&a.id),
                chat: Some(&a.chat_id),
                detail: &op.display(),
            },
        )
    }

    pub(super) fn finish_managed_proxy(db: &Connection, mid: i64, status: &str) -> Result<()> {
        let row:Option<(String,String,String)> = db.query_row(
            "SELECT o.run_id,o.assignment_id,m.agent FROM pool_message_origin o JOIN messages m ON m.id=o.message_id
             WHERE o.message_id=?1 AND o.source='managed_proxy'",[mid],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
        ).optional().map_err(err)?;
        if let Some((run, assignment, chat)) = row {
            audit(
                db,
                &run,
                PoolActivity {
                    event: "project_read.settled",
                    source: "managed_proxy",
                    assignment: Some(&assignment),
                    chat: Some(&chat),
                    detail: status,
                },
            )?;
        }
        Ok(())
    }

    pub(crate) fn request_pool_read(
        &self,
        run: &str,
        token: &str,
        assignment: &str,
        request_id: &str,
        operation: crate::local_tool::Operation,
    ) -> Result<(i64, crate::local_tool::Call)> {
        if request_id.is_empty() || request_id.len() > 128 || !operation.read_only() {
            return Err("Invalid managed project read".into());
        }
        let (chat, proxy_token) = {
            let db = self.0.lock().unwrap();
            let r = check_runtime(&db, run, token)?;
            let a = check_assignment(&db, &r, assignment)?;
            let proxy_token: String = db
                .query_row(
                    "SELECT session FROM agents WHERE id=?1",
                    [&a.chat_id],
                    |r| r.get(0),
                )
                .map_err(err)?;
            (a.chat_id, proxy_token)
        };
        let request_key = format!(
            "pool-read:{}",
            hashed(&format!("{assignment}\0{request_id}"))
        );
        let scope = ManagedProxyScope {
            run,
            token,
            assignment,
        };
        let (mid, _) =
            self.request_managed_proxy(&chat, &proxy_token, &request_key, operation, &scope)?;
        Ok((mid, self.pool_read_result(run, token, assignment, mid)?))
    }

    pub(crate) fn pool_read_result(
        &self,
        run: &str,
        token: &str,
        assignment: &str,
        mid: i64,
    ) -> Result<crate::local_tool::Call> {
        let db = self.0.lock().unwrap();
        let r = check_runtime(&db, run, token)?;
        let a = check_assignment(&db, &r, assignment)?;
        let text:String = db.query_row(
            "SELECT m.text FROM messages m JOIN pool_message_origin o ON o.message_id=m.id
             WHERE m.id=?1 AND m.agent=?2 AND o.assignment_id=?3 AND o.run_id=?4 AND o.source='managed_proxy'",
            params![mid,a.chat_id,a.id,r.run_id],|r|r.get(0),
        ).optional().map_err(err)?.ok_or("No such operation within this assignment")?;
        let call: crate::local_tool::Call = from_json(&text)?;
        check_pool_read(&db, &a.id, &a.chat_id, &call.root)?;
        Ok(call)
    }
}

impl Store {
    pub(super) fn record_pool_outbound(db: &Connection, mid: i64, assignment: &str) -> Result<()> {
        db.execute(
            "INSERT INTO pool_message_origin(message_id,run_id,assignment_id,model,role,source)
             SELECT ?1,r.id,a.id,r.model,r.role,'desktop' FROM pool_assignments a JOIN pool_runs r ON r.id=a.run_id
              WHERE a.id=?2 AND a.ended_at IS NULL",
            params![mid,assignment],
        ).map_err(err)?;
        control::start_task(db, assignment, mid)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_tool::Operation;

    fn store() -> Store {
        Store::open_with_desktop(Path::new(":memory:"), true).unwrap()
    }
    fn launch(s: &Store, chat: Option<&str>, model: &str) -> RuntimeCredentials {
        let run = Uuid::new_v4().to_string();
        s.queue_pool_launch(&run, chat, None, model, "worker", 30)
            .unwrap();
        let handoff = s.pool_handoff(&run).unwrap();
        let invite = handoff["invitation"].as_str().unwrap();
        assert_eq!(s.ack_pool_launch(&run, invite, true).unwrap(), "accepted");
        s.connect_pool_runtime(&run, invite).unwrap()
    }

    #[test]
    fn managed_routes_move_between_independent_histories() {
        let s = store();
        let a = s.create_pool_chat("Notebook A", false).unwrap();
        let b = s.create_pool_chat("Notebook B", false).unwrap();
        assert!(s.connect(&a, "Uninvited", None).is_err());
        assert!(s.send_user(&a, "Do not queue implicitly").is_err());
        let r = launch(&s, Some(&a), "gpt-6.3-astra");
        let aa = r.assignment.unwrap().id;
        assert!(s.check_session(&a, &r.runtime_token).is_err());
        let mid = s
            .send_user_composed_to(&a, Some(&aa), "A: new task", &[], None)
            .unwrap();
        let undelivered = s
            .send_user_composed_to(&a, Some(&aa), "A: later", &[], None)
            .unwrap();
        assert!(
            s.ack_managed_message(&r.run_id, &r.runtime_token, &aa, mid)
                .is_err()
        );
        let entries = s.managed_inbox(&r.run_id, &r.runtime_token, &aa).unwrap();
        assert_eq!(
            entries.iter().map(|m| m.id).collect::<Vec<_>>(),
            vec![mid, undelivered]
        );
        s.ack_managed_message(&r.run_id, &r.runtime_token, &aa, mid)
            .unwrap();
        let reply = s
            .send_pool_message(&r.run_id, &r.runtime_token, &aa, "A: reply", "id", "final")
            .unwrap();
        assert_eq!(
            reply,
            s.send_pool_message(&r.run_id, &r.runtime_token, &aa, "A: reply", "id", "final")
                .unwrap()
        );
        assert!(
            s.send_pool_message(&r.run_id, &r.runtime_token, &aa, "changed", "id", "final")
                .is_err()
        );
        assert!(s.release_pool_assignment(&r.run_id, &aa).is_err());
        assert!(
            s.finish_pool_task(&r.run_id, &r.runtime_token, &aa, mid)
                .is_err()
        );
        s.ack_managed_message(&r.run_id, &r.runtime_token, &aa, undelivered)
            .unwrap();
        s.finish_pool_task(&r.run_id, &r.runtime_token, &aa, undelivered)
            .unwrap();
        s.release_pool_assignment(&r.run_id, &aa).unwrap();
        assert!(
            s.send_user_composed_to(&a, Some(&aa), "Blocked after release", &[], None)
                .is_err()
        );
        assert!(s.managed_inbox(&r.run_id, &r.runtime_token, &aa).is_err());
        let bb = s.assign_pool_runtime(&r.run_id, &b).unwrap();
        assert!(
            s.send_pool_message(
                &r.run_id,
                &r.runtime_token,
                &aa,
                "Late reply",
                "late",
                "final"
            )
            .is_err()
        );
        assert!(
            s.ack_managed_message(&r.run_id, &r.runtime_token, &bb.id, mid)
                .is_err()
        );
        assert!(
            s.managed_inbox(&r.run_id, &r.runtime_token, &bb.id)
                .unwrap()
                .is_empty()
        );
        s.send_user_composed_to(&b, Some(&bb.id), "B: new task", &[], None)
            .unwrap();
        s.send_pool_message(
            &r.run_id,
            &r.runtime_token,
            &bb.id,
            "B: reply",
            "id",
            "final",
        )
        .unwrap();
        let history = s.history(&a).unwrap();
        assert_eq!(history.len(), 3);
        assert!(history[0].read);
        assert!(history[1].read);
        assert_eq!(history[2].origin.as_ref().unwrap().model, "gpt-6.3-astra");
        assert_eq!(history[0].origin.as_ref().unwrap().assignment_id, aa);
        assert_eq!(s.history(&b).unwrap().len(), 2);
        let fresh = launch(&s, Some(&a), "gpt-6.2-sol");
        let new_a = fresh.assignment.unwrap().id;
        assert!(
            s.managed_inbox(&fresh.run_id, &fresh.runtime_token, &new_a)
                .unwrap()
                .is_empty()
        );
        s.send_pool_message(
            &fresh.run_id,
            &fresh.runtime_token,
            &new_a,
            "Second author",
            "id",
            "final",
        )
        .unwrap();
        let history = s.history(&a).unwrap();
        assert_eq!(history[2].origin.as_ref().unwrap().model, "gpt-6.3-astra");
        assert_eq!(history[3].origin.as_ref().unwrap().model, "gpt-6.2-sol");
        assert!(s.archive_pool_chat(&a, true).is_err());
        s.release_pool_assignment(&fresh.run_id, &new_a).unwrap();
        s.archive_pool_chat(&a, true).unwrap();
        assert_eq!(s.history(&a).unwrap().len(), 4);
    }

    #[test]
    fn managed_pool_enforces_six_and_request_is_idempotent() {
        let s = store();
        let stale = Uuid::new_v4().to_string();
        s.queue_pool_launch(&stale, None, Some(3), "gpt-6.3-astra", "worker", 30)
            .unwrap();
        s.queue_pool_launch(&stale, None, Some(3), "gpt-6.3-astra", "worker", 30)
            .unwrap();
        assert!(
            s.queue_pool_launch(&stale, None, Some(3), "gpt-6.2-sol", "worker", 30)
                .is_err()
        );
        let results = std::thread::scope(|scope| {
            let jobs: Vec<_> = (0..10)
                .map(|_| {
                    scope.spawn(|| {
                        s.queue_pool_launch(
                            &Uuid::new_v4().to_string(),
                            None,
                            None,
                            "gpt-6.2-sol",
                            "worker",
                            60,
                        )
                    })
                })
                .collect();
            jobs.into_iter()
                .map(|j| j.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 5);
        assert_eq!(
            s.pool_snapshot().unwrap().slots.len(),
            pool::SLOT_COUNT as usize
        );
        s.forget_pool_runtime(&stale).unwrap();
        assert_eq!(
            s.pool_snapshot().unwrap().slots.len(),
            pool::SLOT_COUNT as usize - 1
        );
    }

    #[test]
    fn managed_invitation_needs_acceptance_and_is_one_use() {
        let s = store();
        let run = Uuid::new_v4().to_string();
        s.queue_pool_launch(&run, None, None, "gpt-6.3-astra", "worker", 30)
            .unwrap();
        assert_eq!(s.pool_snapshot().unwrap().slots[0].phase, "pending");
        let a = s.pool_handoff(&run).unwrap();
        let b = s.pool_handoff(&run).unwrap();
        let aa = a["invitation"].as_str().unwrap();
        let bb = b["invitation"].as_str().unwrap();
        assert!(s.ack_pool_launch(&run, aa, true).is_err());
        assert!(s.connect_pool_runtime(&run, bb).is_err());
        assert_eq!(s.ack_pool_launch(&run, bb, true).unwrap(), "accepted");
        assert_eq!(s.ack_pool_launch(&run, bb, true).unwrap(), "accepted");
        assert_eq!(s.pool_snapshot().unwrap().slots[0].phase, "accepted");
        let r = s.connect_pool_runtime(&run, bb).unwrap();
        assert!(r.assignment.is_none());
        assert_eq!(s.pool_snapshot().unwrap().slots[0].phase, "connected");
        assert!(s.connect_pool_runtime(&run, bb).is_err());
        assert!(s.pool_runtime_state(&run, bb).is_err());
        s.forget_pool_runtime(&r.run_id).unwrap();
        assert!(s.pool_runtime_state(&run, &r.runtime_token).is_err());
    }

    struct FixturePath(std::path::PathBuf);
    impl FixturePath {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("agent-chat-managed-test-{}", Uuid::new_v4()));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for FixturePath {
        fn drop(&mut self) {
            // Deliberately only remove known files; this is never a project folder.
            for name in [
                "fixture.sqlite3",
                "fixture.sqlite3-journal",
                "fixture.sqlite3-shm",
                "fixture.sqlite3-wal",
                "fixture.txt",
            ] {
                let _ = std::fs::remove_file(self.0.join(name));
            }
            let _ = std::fs::remove_dir(&self.0);
        }
    }

    #[test]
    fn app_reopen_preserves_legacy_and_requires_managed_reconciliation() {
        let p = FixturePath::new();
        let path = p.0.join("fixture.sqlite3");
        let s = Store::open_with_desktop(&path, true).unwrap();
        let old = s.connect("legacy-a", "Legacy chat", None).unwrap();
        let old_mid = s
            .send_agent(
                &old.agent_id,
                &old.session_token,
                "Legacy history",
                "legacy",
            )
            .unwrap();
        let chat = s.create_pool_chat("Managed chat", false).unwrap();
        let r = launch(&s, Some(&chat), "gpt-6.2-sol");
        let a = r.assignment.unwrap().id;
        let mid = s
            .send_pool_message(
                &r.run_id,
                &r.runtime_token,
                &a,
                "Persistent message",
                "x",
                "final",
            )
            .unwrap();
        drop(s);
        let s = Store::open_with_desktop(&path, true).unwrap();
        assert!(s.pool_runtime_state(&r.run_id, &r.runtime_token).is_err());
        let slot = s.pool_snapshot().unwrap().slots.remove(0);
        assert_eq!(slot.phase, "reconcile");
        assert!(slot.assignment_id.is_none());
        assert_eq!(s.history(&chat).unwrap()[0].id, mid);
        assert_eq!(
            s.history(&chat).unwrap()[0].origin.as_ref().unwrap().model,
            "gpt-6.2-sol"
        );
        assert_eq!(s.history(&old.agent_id).unwrap()[0].id, old_mid);
        assert!(s.history(&old.agent_id).unwrap()[0].origin.is_none());
        let resumed = s
            .connect(&old.agent_id, "Legacy chat", Some(&old.resume_token))
            .unwrap();
        assert!(
            s.check_session(&resumed.agent_id, &resumed.session_token)
                .is_ok()
        );
    }

    fn authorize_fixture(s: &Store) -> (DeviceChallenge, approval::Assertion) {
        use ring::rand::SystemRandom;
        let (pin, key) = approval::tests::test_key(s.device_id());
        s.0.lock()
            .unwrap()
            .execute(
                "UPDATE owner_config SET pin=?1 WHERE singleton=1",
                [json(&pin).unwrap()],
            )
            .unwrap();
        let (_, challenge) = s.begin_pool_device_challenge().unwrap();
        let client = approval::client_data("webauthn.get", &challenge.challenge().unwrap());
        let mut data = approval::hash(approval::RP_ID.as_bytes()).to_vec();
        data.extend([5, 0, 0, 0, 0]);
        let mut signed = data.clone();
        signed.extend(approval::hash(&client));
        let sig = key.sign(&SystemRandom::new(), &signed).unwrap();
        let proof = approval::Assertion {
            credential_id: pin.credential_id,
            authenticator_data: approval::b64(&data),
            client_data_json: approval::b64(&client),
            signature: approval::b64(sig.as_ref()),
        };
        s.complete_pool_device_challenge(&challenge, &proof)
            .unwrap();
        (challenge, proof)
    }

    #[test]
    fn hello_signed_device_lease_and_proxy_reads_are_assignment_scoped() {
        let p = FixturePath::new();
        std::fs::write(p.0.join("fixture.txt"), "correct scoped output").unwrap();
        let s = store();
        let a = s.create_pool_chat("Scoped A", false).unwrap();
        let b = s.create_pool_chat("Scoped B", false).unwrap();
        s.set_project_root(&a, Some(&p.0)).unwrap();
        let r = launch(&s, Some(&a), "gpt-6.3-astra");
        let a1 = r.assignment.unwrap().id;
        let op = || Operation::ReadFile {
            path: "fixture.txt".into(),
        };
        assert!(
            s.request_pool_read(&r.run_id, &r.runtime_token, &a1, "one", op())
                .is_err()
        );
        let (challenge, proof) = authorize_fixture(&s);
        assert!(
            s.complete_pool_device_challenge(&challenge, &proof)
                .is_err()
        );
        assert!(
            s.request_pool_read(&r.run_id, &r.runtime_token, &a1, "one", op())
                .is_err()
        );
        s.allow_pool_project_reads(&r.run_id, &a1, true).unwrap();
        assert!(
            s.request_pool_read(&r.run_id, &r.runtime_token, &a1, "x", Operation::GitStatus)
                .is_err()
        );
        let (mid, _) = s
            .request_pool_read(&r.run_id, &r.runtime_token, &a1, "one", op())
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        let call = loop {
            let call = s
                .pool_read_result(&r.run_id, &r.runtime_token, &a1, mid)
                .unwrap();
            if !matches!(call.status.as_str(), "queued" | "running") {
                break call;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(call.status, "succeeded");
        assert_eq!(call.stdout, "correct scoped output");
        assert_eq!(
            s.request_pool_read(&r.run_id, &r.runtime_token, &a1, "one", op())
                .unwrap()
                .0,
            mid
        );
        let record = s
            .history(&a)
            .unwrap()
            .into_iter()
            .find(|m| m.id == mid)
            .unwrap();
        assert_eq!(record.origin.unwrap().source, "managed_proxy");
        assert!(
            s.pool_snapshot()
                .unwrap()
                .recent
                .iter()
                .any(|e| e.event == "project_read.settled" && e.run_id == r.run_id)
        );
        s.release_pool_assignment(&r.run_id, &a1).unwrap();
        s.set_project_root(&b, Some(&p.0)).unwrap();
        let b1 = s.assign_pool_runtime(&r.run_id, &b).unwrap();
        assert!(
            s.pool_read_result(&r.run_id, &r.runtime_token, &b1.id, mid)
                .is_err()
        );
        assert!(
            s.request_pool_read(&r.run_id, &r.runtime_token, &b1.id, "one", op())
                .is_err()
        );
        s.allow_pool_project_reads(&r.run_id, &b1.id, true).unwrap();
        s.revoke_pool_device_access().unwrap();
        assert!(
            s.request_pool_read(&r.run_id, &r.runtime_token, &b1.id, "one", op())
                .is_err()
        );
        assert!(
            s.complete_pool_device_challenge(&challenge, &proof)
                .is_err()
        );
    }
}

impl Store {
    pub(crate) fn queue_pool_stop(&self, run: &str) -> Result<()> {
        self.require_pool_owner()?;
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        if control::queue_stop(
            &tx,
            run,
            "desktop_button",
            "Owner clicked Request stop; no host command was sent",
        )? {
            event(
                &tx,
                run,
                "stop.requested",
                "desktop",
                None,
                "Owner requested a host stop; no host command was sent",
            )?;
        }
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }

    pub(crate) fn pool_stop_handoff(&self, run: &str) -> Result<Value> {
        self.require_pool_owner()?;
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let (model,role,phase):(String,String,String)=tx.query_row(
            "SELECT r.model,r.role,st.phase FROM pool_runs r JOIN pool_stop_requests st ON st.run_id=r.id
              WHERE r.id=?1 AND r.phase IN ('connected','accepted','reconcile')",
            [run],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
        ).optional().map_err(err)?.ok_or("No pending managed stop request")?;
        if !matches!(phase.as_str(), "pending" | "accepted") {
            return Err("Stop request already resolved".into());
        }
        let secret = approval::nonce()?;
        let until = now() + pool::INVITATION_SECONDS;
        tx.execute("UPDATE pool_stop_requests SET invitation_hash=?2,invitation_expires_at=?3 WHERE run_id=?1",params![run,hashed(&secret),until]).map_err(err)?;
        event(
            &tx,
            run,
            "stop_handoff.issued",
            "desktop",
            None,
            "Owner exported a scoped stop handoff",
        )?;
        tx.commit().map_err(err)?;
        Ok(
            serde_json::json!({"run_id":run,"invitation":secret,"model":model,"role":role,"expires_at":until,"phase":phase}),
        )
    }

    pub(crate) fn update_pool_stop(
        &self,
        run: &str,
        invite: &str,
        disposition: &str,
    ) -> Result<String> {
        if invite.len() > 128
            || !matches!(disposition, "accepted" | "declined" | "reported_stopped")
        {
            return Err("Invalid managed stop update".into());
        }
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let (old, run_phase): (String, String) = tx
            .query_row(
                "SELECT s.phase,r.phase FROM pool_stop_requests s JOIN pool_runs r ON r.id=s.run_id
                WHERE s.run_id=?1 AND s.invitation_hash=?2 AND s.invitation_expires_at>?3",
                params![run, hashed(invite), now()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)?
            .ok_or("Invalid or expired stop handoff")?;
        if disposition == old {
            return Ok(old);
        }
        if !matches!(run_phase.as_str(), "accepted" | "connected" | "reconcile")
            || !matches!(
                (old.as_str(), disposition),
                ("pending", "accepted")
                    | ("pending", "declined")
                    | ("accepted", "declined")
                    | ("accepted", "reported_stopped")
            )
        {
            return Err("Stop update is out of order or the local run changed".into());
        }
        tx.execute(
            "UPDATE pool_stop_requests SET phase=?2 WHERE run_id=?1",
            params![run, disposition],
        )
        .map_err(err)?;
        if disposition == "reported_stopped" {
            if let Some(a) = pool_assignment(&tx, run)? {
                Self::release_pool_db(
                    &tx,
                    run,
                    &a.id,
                    "Controller reported host stop; local capabilities revoked",
                    "invited_controller",
                )?;
            }
            tx.execute("UPDATE pool_runs SET phase='disconnected',runtime_hash=NULL,invitation_hash=NULL WHERE id=?1",[run]).map_err(err)?;
        }
        let detail = if disposition == "reported_stopped" {
            "Stop reported by controller, not independently verified"
        } else {
            "Controller disposition only; host not confirmed stopped"
        };
        event(
            &tx,
            run,
            &format!("stop.{disposition}"),
            "invited_controller",
            None,
            detail,
        )?;
        if let Some(id) = control::stop_id(&tx, run)? {
            let status = match disposition {
                "reported_stopped" => "confirmed",
                "declined" => "refused",
                _ => "accepted",
            };
            control::transition(&tx, &id, status, "invited_controller", detail)?;
        }
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(disposition.into())
    }
}

pub(super) fn free_slots(db: &Connection) -> Result<[bool; pool::SLOT_COUNT as usize]> {
    let mut open = [true; pool::SLOT_COUNT as usize];
    let mut rows=db.prepare(&format!(
        "SELECT slot FROM pool_runs WHERE phase IN ({ACTIVE}) UNION ALL SELECT slot FROM pool_legacy_slots",
    )).map_err(err)?;
    for slot in rows.query_map([], |r| r.get::<_, i64>(0)).map_err(err)? {
        open[(slot.map_err(err)? - 1) as usize] = false;
    }
    Ok(open)
}

pub(super) fn has_active_leader(db: &Connection) -> Result<bool> {
    db.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM pool_runs WHERE role='leader' AND phase IN ({ACTIVE}))"
        ),
        [],
        |r| r.get(0),
    )
    .map_err(err)
}

/// Reserve the highest vacant physical slot only while orchestration is on.
/// Once a Leader occupies a seat, its own run already counts against the six.
pub(super) fn free_worker_slots(db: &Connection) -> Result<[bool; pool::SLOT_COUNT as usize]> {
    let mut open = free_slots(db)?;
    if control::orchestrator_preference(db)? == Some(true) && !has_active_leader(db)? {
        if let Some(reserved) = open.iter().rposition(|v| *v) {
            open[reserved] = false;
        }
    }
    Ok(open)
}

impl Store {
    pub(super) fn reserve_legacy_slot(db: &Connection, id: &str) -> Result<()> {
        let exists = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pool_legacy_slots WHERE agent=?1)",
                [id],
                |r| r.get::<_, bool>(0),
            )
            .map_err(err)?;
        if exists {
            return Ok(());
        }
        let slot = free_worker_slots(db)?
            .iter()
            .position(|v| *v)
            .map(|p| p as i64 + 1)
            .ok_or("No free worker slot")?;
        db.execute(
            "INSERT INTO pool_legacy_slots(agent,slot) VALUES(?1,?2)",
            params![id, slot],
        )
        .map_err(err)?;
        Ok(())
    }

    pub(crate) fn release_legacy_slot(&self, id: &str) -> Result<()> {
        self.require_pool_owner()?;
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let existing:Option<String>=tx.query_row("SELECT a.session FROM agents a JOIN pool_legacy_slots l ON l.agent=a.id WHERE a.id=?1",[id],|r|r.get(0))
            .optional().map_err(err)?;
        let Some(token) = existing else {
            return Err("Legacy session already disconnected".into());
        };
        // Keep the lock across revocation. A reconnect cannot slip between observation and teardown.
        Self::revoke_agent(&tx, id, "Legacy session disconnected by local owner")?;
        Self::revoke_proxy(&tx, id)?;
        Self::expire_connection_permissions(&tx, id)?;
        Self::expire_questions(&tx, id)?;
        tx.execute("DELETE FROM pool_legacy_slots WHERE agent=?1", [id])
            .map_err(err)?;
        tx.execute("UPDATE agents SET session=NULL WHERE id=?1", [id])
            .map_err(err)?;
        tx.commit().map_err(err)?;
        self.3.signing.lock().unwrap().stop_agent(id);
        self.4.lock().unwrap().remove(&token);
        self.2.notify_waiters();
        Ok(())
    }
}

#[cfg(test)]
mod control_tests {
    use super::*;
    #[test]
    fn legacy_clients_also_count_against_capacity_without_moving_their_history() {
        let s = Store::open_with_desktop(Path::new(":memory:"), true).unwrap();
        let legacy = s.connect("legacy", "Legacy", None).unwrap();
        let msg = s
            .send_agent(
                &legacy.agent_id,
                &legacy.session_token,
                "visible legacy reply",
                "m",
            )
            .unwrap();
        for _ in 0..(pool::SLOT_COUNT as usize - 1) {
            s.queue_pool_launch(
                &Uuid::new_v4().to_string(),
                None,
                None,
                "gpt-6.2-sol",
                "worker",
                30,
            )
            .unwrap();
        }
        let slots = s.pool_snapshot().unwrap().slots;
        assert_eq!(slots.len(), pool::SLOT_COUNT as usize);
        assert!(
            slots
                .iter()
                .any(|slot| slot.phase == "legacy" && slot.chat_id.as_deref() == Some("legacy"))
        );
        assert!(s.connect("new-legacy", "Other", None).is_err());
        assert!(
            s.queue_pool_launch(
                &Uuid::new_v4().to_string(),
                None,
                None,
                "gpt-6.3-astra",
                "worker",
                30
            )
            .is_err()
        );
        s.release_legacy_slot(&legacy.agent_id).unwrap();
        assert_eq!(s.history(&legacy.agent_id).unwrap()[0].id, msg);
        assert!(
            s.check_session(&legacy.agent_id, &legacy.session_token)
                .is_err()
        );
        s.connect("legacy", "Legacy", Some(&legacy.resume_token))
            .unwrap();
    }
    #[test]
    fn stop_handoff_requires_owner_and_keeps_slot_until_controller_reports_outcome() {
        let s = Store::open_with_desktop(Path::new(":memory:"), true).unwrap();
        let run = Uuid::new_v4().to_string();
        let chat = s.create_pool_chat("Stop fixture", false).unwrap();
        s.queue_pool_launch(&run, Some(&chat), None, "gpt-6.3-astra", "worker", 30)
            .unwrap();
        let h = s.pool_handoff(&run).unwrap();
        let invite = h["invitation"].as_str().unwrap();
        s.ack_pool_launch(&run, invite, true).unwrap();
        let r = s.connect_pool_runtime(&run, invite).unwrap();
        let aid = r.assignment.unwrap().id;
        assert!(
            s.update_pool_stop(&run, invite, "reported_stopped")
                .is_err()
        );
        s.queue_pool_stop(&run).unwrap();
        let h = s.pool_stop_handoff(&run).unwrap();
        let stop = h["invitation"].as_str().unwrap();
        assert!(s.update_pool_stop(&run, stop, "reported_stopped").is_err());
        s.update_pool_stop(&run, stop, "accepted").unwrap();
        assert_eq!(
            s.pool_snapshot().unwrap().slots[0].stop_phase.as_deref(),
            Some("accepted")
        );
        assert!(s.pool_runtime_state(&run, &r.runtime_token).is_ok());
        s.send_pool_message(&run, &r.runtime_token, &aid, "last message", "a", "final")
            .unwrap();
        s.update_pool_stop(&run, stop, "reported_stopped").unwrap();
        assert!(s.pool_snapshot().unwrap().slots.is_empty());
        assert!(s.pool_runtime_state(&run, &r.runtime_token).is_err());
        assert_eq!(s.history(&chat).unwrap()[0].text, "last message");
    }
}

#[cfg(test)]
mod activity_scope_tests {
    use super::*;
    #[test]
    fn old_wait_and_report_never_appear_under_a_new_assignment() {
        let s = Store::open_with_desktop(Path::new(":memory:"), true).unwrap();
        let a = s.create_pool_chat("A", false).unwrap();
        let b = s.create_pool_chat("B", false).unwrap();
        let run = Uuid::new_v4().to_string();
        s.queue_pool_launch(&run, Some(&a), None, "gpt-6.3-astra", "worker", 30)
            .unwrap();
        let h = s.pool_handoff(&run).unwrap();
        let key = h["invitation"].as_str().unwrap();
        s.ack_pool_launch(&run, key, true).unwrap();
        let r = s.connect_pool_runtime(&run, key).unwrap();
        let previous = r.assignment.unwrap().id;
        let old = s
            .begin_pool_wait(
                &run,
                &r.runtime_token,
                &previous,
                Instant::now() + Duration::from_secs(30),
            )
            .unwrap();
        s.pool_report_activity(&run, &r.runtime_token, Some(&previous), "Old chat report")
            .unwrap();
        let slot = s.pool_snapshot().unwrap().slots.remove(0);
        assert!(slot.listening);
        assert_eq!(slot.activity.as_deref(), Some("Old chat report"));
        s.release_pool_assignment(&run, &previous).unwrap();
        let next = s.assign_pool_runtime(&run, &b).unwrap();
        let slot = s.pool_snapshot().unwrap().slots.remove(0);
        assert!(!slot.listening);
        assert_eq!(slot.activity, None);
        let fresh = s
            .begin_pool_wait(
                &run,
                &r.runtime_token,
                &next.id,
                Instant::now() + Duration::from_secs(30),
            )
            .unwrap();
        drop(old);
        assert!(s.pool_snapshot().unwrap().slots[0].listening);
        drop(fresh);
        assert!(!s.pool_snapshot().unwrap().slots[0].listening);
    }
}
