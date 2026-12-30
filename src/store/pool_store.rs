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
pub(super) fn good_text(value: &str, max: usize) -> bool {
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

const LEGACY_SLOT_COUNT: i64 = 6;
const POOL_SLOT_TABLES: [&str; 2] = ["pool_runs", "pool_legacy_slots"];

/// SQLite cannot alter an embedded CHECK. Replace just the two parent tables,
/// keeping their names, rows and explicit indexes/triggers. Referencing tables
/// are neither renamed nor rewritten. This runs before startup reconciliation.
fn migrate_pool_slot_capacity(db: &Connection) -> Result<()> {
    let old_check = format!("slot BETWEEN 1 AND {LEGACY_SLOT_COUNT})");
    let old: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name IN ('pool_runs','pool_legacy_slots')
                       AND type='table' AND instr(sql,?1)>0)",
        [&old_check],
        |r| r.get(0),
    ).map_err(err)?;
    if !old {
        return Ok(());
    }

    // Use SQLite's table rebuild procedure. Cascades must not run while the
    // old parent is dropped. Verify all refs before commit; restore the pragma
    // even on rollback. A new Store connection is private during init.
    let foreign_keys: bool = db.pragma_query_value(None, "foreign_keys", |r| r.get(0)).map_err(err)?;
    db.pragma_update(None, "foreign_keys", false).map_err(err)?;
    let result = (|| {
        let tx = rusqlite::Transaction::new_unchecked(db, rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        for table in POOL_SLOT_TABLES {
            rebuild_slot_table(&tx, table, LEGACY_SLOT_COUNT, pool::SLOT_COUNT)?;
        }
        let violation: Option<(String, String)> = tx.query_row("PRAGMA foreign_key_check", [], |r| {
            Ok((r.get(0)?, r.get(2)?))
        }).optional().map_err(err)?;
        if let Some((child, parent)) = violation {
            return Err(format!("Pool slot migration would break foreign keys: {child} -> {parent}"));
        }
        tx.commit().map_err(err)
    })();
    let restore = db.pragma_update(None, "foreign_keys", foreign_keys).map_err(err);
    result.and(restore)
}

fn rebuild_slot_table(db: &Connection, table: &str, from: i64, to: i64) -> Result<()> {
    debug_assert!(POOL_SLOT_TABLES.contains(&table));
    let old: Option<String> = db.query_row(
        "SELECT sql FROM sqlite_schema WHERE type='table' AND name=?1",
        [table],
        |r| r.get(0),
    ).optional().map_err(err)?;
    let Some(sql) = old else { return Ok(()) };
    let old_check = format!("slot BETWEEN 1 AND {from})");
    if !sql.contains(&old_check) {
        return Ok(());
    }
    let body = sql.find('(').ok_or("Malformed pool slot table definition")?;
    let shadow = format!("{table}_slot_capacity_new");
    let body = sql[body..].replacen(&old_check, &format!("slot BETWEEN 1 AND {to})"), 1);
    let attached = {
        let mut stmt = db.prepare("SELECT sql FROM sqlite_schema WHERE tbl_name=?1
             AND type IN ('index','trigger') AND sql IS NOT NULL ORDER BY type,name").map_err(err)?;
        stmt.query_map([table], |r| r.get::<_, String>(0)).map_err(err)?
            .collect::<rusqlite::Result<Vec<_>>>().map_err(err)?
    };
    // Existing v2 routing views are derived schema, not stored authority.
    // SQLite validates view dependencies during ALTER TABLE, so retain their
    // exact definitions across the parent table rebuild.
    let mut views=Vec::new();
    if table=="pool_runs" {
        for name in ["pool_assignment_inbox_members","pool_historical_owner_routes","pool_effective_owner_routes"] {
            if let Some(sql)=db.query_row("SELECT sql FROM sqlite_schema WHERE type='view' AND name=?1",[name],|r|r.get::<_,String>(0)).optional().map_err(err)? {
                db.execute_batch(&format!("DROP VIEW {name}")).map_err(err)?;views.push(sql);
            }
        }
    }
    db.execute_batch(&format!(
        "CREATE TABLE {shadow}{body};
         INSERT INTO {shadow} SELECT * FROM {table};
         DROP TABLE {table};
         ALTER TABLE {shadow} RENAME TO {table};"
    )).map_err(err)?;
    for ddl in attached {
        db.execute_batch(&ddl).map_err(err)?;
    }
    for ddl in views.into_iter().rev(){db.execute_batch(&ddl).map_err(err)?;}
    Ok(())
}

impl Store {
    pub(super) fn init_pool(db: &Connection) -> Result<()> {
        migrate_pool_slot_capacity(db)?;
        let tx = db.unchecked_transaction().map_err(err)?;
        let slot_count = pool::SLOT_COUNT;
        tx.execute_batch(&format!("
            CREATE TABLE IF NOT EXISTS pool_chats(
                id TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,
                is_main INTEGER NOT NULL DEFAULT 0 CHECK(is_main IN (0,1)),
                archived INTEGER NOT NULL DEFAULT 0 CHECK(archived IN (0,1))
            );
            CREATE UNIQUE INDEX IF NOT EXISTS pool_main_chat ON pool_chats(is_main) WHERE is_main=1;
            CREATE TABLE IF NOT EXISTS pool_legacy_slots(
                agent TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,
                slot INTEGER NOT NULL UNIQUE CHECK(slot BETWEEN 1 AND {slot_count})
            );
            CREATE TABLE IF NOT EXISTS pool_orchestrator(
                singleton INTEGER PRIMARY KEY CHECK(singleton=1),
                enabled INTEGER NOT NULL CHECK(enabled IN (0,1))
            );
            CREATE TABLE IF NOT EXISTS pool_runs(
                id TEXT PRIMARY KEY,
                slot INTEGER NOT NULL CHECK(slot BETWEEN 1 AND {slot_count}),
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
            CREATE TABLE IF NOT EXISTS pool_agent_identities(
                agent_ref TEXT PRIMARY KEY, credential_hash TEXT NOT NULL,
                role TEXT NOT NULL CHECK(role IN ('worker','leader')), model TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS pool_agent_runs(
                run_id TEXT PRIMARY KEY REFERENCES pool_runs(id),
                agent_ref TEXT NOT NULL REFERENCES pool_agent_identities(agent_ref)
            );
            CREATE INDEX IF NOT EXISTS pool_agent_run_by_identity ON pool_agent_runs(agent_ref);
            CREATE TABLE IF NOT EXISTS pool_agent_restore_requests(
                request_id TEXT PRIMARY KEY, agent_ref TEXT NOT NULL REFERENCES pool_agent_identities(agent_ref)
            );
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
            CREATE INDEX IF NOT EXISTS pool_latest_ended_by_run ON pool_assignments(run_id,ended_at) WHERE ended_at IS NOT NULL;
            CREATE TABLE IF NOT EXISTS pool_task_leases(
                assignment_id TEXT PRIMARY KEY REFERENCES pool_assignments(id),
                finished_through INTEGER
            );
            CREATE TABLE IF NOT EXISTS pool_message_origin(
                message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
                run_id TEXT NOT NULL REFERENCES pool_runs(id),
                assignment_id TEXT NOT NULL REFERENCES pool_assignments(id),
                model TEXT NOT NULL,
                role TEXT NOT NULL,
                source TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS pool_managed_operation_history ON pool_message_origin(run_id,assignment_id,message_id) WHERE source='managed_proxy';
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
        ")).map_err(err)?;
        schema_migrations::apply(&tx)?;
        control::init(&tx)?;
        tx.execute_batch("CREATE TEMP TABLE IF NOT EXISTS pool_agent_recovery(
            id TEXT PRIMARY KEY, transport BLOB NOT NULL UNIQUE,
            agent_ref TEXT NOT NULL, run_id TEXT, assignment_id TEXT,
            slot INTEGER NOT NULL, model TEXT NOT NULL, agent_name TEXT,
            expires_at INTEGER NOT NULL, state TEXT NOT NULL CHECK(state IN ('pending','approved','declined')),
            prior_run_id TEXT, route_fence TEXT NOT NULL
        );").map_err(err)?;
        tx.execute_batch("
            INSERT INTO pool_events(run_id,event,source,detail,at)
                SELECT id,'runtime.reconcile','restart','Local app restarted; host session not verified',unixepoch()
                FROM pool_runs WHERE phase='connected';
            UPDATE pool_assignments SET ended_at=unixepoch() WHERE ended_at IS NULL
                AND NOT EXISTS(SELECT 1 FROM pool_runs r WHERE r.id=pool_assignments.run_id
                    AND r.phase='disconnected' AND r.connected_at IS NULL AND r.runtime_hash IS NULL
                    AND (EXISTS(SELECT 1 FROM pool_agent_runs ar WHERE ar.run_id=r.id)
                      OR EXISTS(SELECT 1 FROM pool_agent_pending_addresses p WHERE p.queue_run_id=r.id)))
                AND NOT EXISTS(SELECT 1 FROM pool_historical_escrows e
                    WHERE e.assignment_id=pool_assignments.id AND e.run_id=pool_assignments.run_id
                        AND e.consumed_at IS NULL)
                AND NOT EXISTS(SELECT 1 FROM pool_runs r JOIN pool_agent_runs ar ON ar.run_id=r.id
                    WHERE r.id=pool_assignments.run_id AND r.role='worker' AND r.phase IN ('connected','reconcile','disconnected')
                    AND EXISTS(SELECT 1 FROM messages m JOIN pool_effective_owner_routes o ON o.message_id=m.id
                        LEFT JOIN agent_receipts rec ON rec.message_id=m.id
                        WHERE m.agent=pool_assignments.chat_id AND m.role='user' AND EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.assignment_id=pool_assignments.id AND b.message_id=m.id)
                        AND o.run_id=r.id AND o.assignment_id=pool_assignments.id
                        AND (coalesce(rec.acknowledged,0)=0 OR m.id>coalesce((SELECT finished_through FROM pool_worker_idle WHERE run_id=r.id),0)) AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=m.id AND d.superseded_by IS NOT NULL))
                    AND NOT EXISTS(SELECT 1 FROM messages m LEFT JOIN agent_receipts rec ON rec.message_id=m.id
                        WHERE m.agent=pool_assignments.chat_id AND m.role='user' AND EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.assignment_id=pool_assignments.id AND b.message_id=m.id) AND (coalesce(rec.acknowledged,0)=0 AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=m.id AND d.superseded_by IS NOT NULL))
                        AND NOT EXISTS(SELECT 1 FROM pool_effective_owner_routes o WHERE o.message_id=m.id AND o.run_id=r.id AND o.assignment_id=pool_assignments.id AND o.source IN ('desktop','dot'))));
            UPDATE pool_runs SET phase='reconcile',runtime_hash=NULL WHERE phase='connected';
            DELETE FROM pool_slot_reservations WHERE NOT EXISTS(SELECT 1 FROM pool_assignments a JOIN pool_runs r ON r.id=a.run_id WHERE a.chat_id=pool_slot_reservations.chat_id AND r.slot=pool_slot_reservations.slot AND a.ended_at IS NULL) AND NOT EXISTS(SELECT 1 FROM pool_slot_context c WHERE c.chat_id=pool_slot_reservations.chat_id);
            CREATE TABLE IF NOT EXISTS pool_shared_workspace(singleton INTEGER PRIMARY KEY CHECK(singleton=1), root TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS pool_enrolled_workspaces(
                chat TEXT PRIMARY KEY NOT NULL REFERENCES pool_chats(id) ON DELETE CASCADE,
                root TEXT NOT NULL
            );
            CREATE TEMP TABLE IF NOT EXISTS pool_default_workspace(
                singleton INTEGER PRIMARY KEY CHECK(singleton=1), root TEXT NOT NULL
            );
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
        Self::init_harness(&tx)?;
        Self::init_managed_host_profiles(&tx)?;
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
        self.create_pool_chat_bound(title, main, None, false)
    }

    #[cfg(test)]
    pub(crate) fn create_new_pool_chat(&self,title:&str,root:Option<&str>)->Result<String>{
        self.create_pool_chat_bound(title,false,root,true)
    }
    fn create_pool_chat_bound(
        &self,
        title: &str,
        main: bool,
        root: Option<&str>,
        suggest_title: bool,
    ) -> Result<String> {
        self.require_pool_owner()?;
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
        let id = format!("chat-{}", Uuid::new_v4().simple());
        Self::insert_pool_chat_in(&tx,&id,title,main,root,suggest_title)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(id)
    }
    pub(super) fn insert_pool_chat_in(tx:&Connection,id:&str,title:&str,main:bool,root:Option<&str>,suggest_title:bool)->Result<()> {
        let title=title.trim();
        if !good_text(title,160){return Err("Enter a chat title (1-160 bytes)".into());}
        if let Some(root)=root {
            if crate::project_context::canonical_directory(Path::new(root)).ok().as_deref()!=Some(Path::new(root)) {return Err("This project directory is unavailable.".into());}
            let current=tx.query_row("SELECT EXISTS(SELECT 1 FROM projects WHERE root=?1)",[root],|r|r.get::<_,bool>(0)).map_err(err)?;
            if !current{return Err("This project is no longer in the chat list.".into());}
        }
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
        if suggest_title{tx.execute("INSERT INTO chat_title_suggestions(chat) VALUES(?1)",[&id]).map_err(err)?;}
        Self::install_new_chat_access_defaults(tx,id)?;
        Ok(())
    }

    pub(crate) fn rename_pool_chat(&self, id: &str, title: &str) -> Result<()> {
        self.require_pool_owner()?;
        let title = title.trim();
        if !good_text(title, 160) {
            return Err("Enter a chat title (1–160 bytes)".into());
        }
        let mut db=self.0.lock().unwrap();let tx=db.transaction().map_err(err)?;
        Self::rename_pool_chat_in(&tx,id,title)?;
        tx.commit().map_err(err)?;drop(db);
        self.2.notify_waiters();
        Ok(())
    }

    pub(super) fn rename_pool_chat_in(db:&Connection,id:&str,title:&str)->Result<()> {
        let title=title.trim();if !good_text(title,160){return Err("Enter a chat title (1-160 bytes)".into());}
        let wrote=db.execute("UPDATE agents SET name=?2 WHERE id=?1 AND EXISTS(SELECT 1 FROM pool_chats WHERE id=?1 AND is_main=0 AND archived=0)",params![id,title]).map_err(err)?;
        if wrote==0{return Err("Chat cannot be renamed".into());}
        db.execute("DELETE FROM chat_title_suggestions WHERE chat=?1",[id]).map_err(err)?;Ok(())
    }
    pub(crate) fn managed_set_chat_title(&self,run:&str,token:&str,assignment:&str,request:&str,title:&str)->Result<Value>{
        self.require_app_running()?;let title=title.trim();if !good_text(title,160)||!good_text(request,128){return Err("Use a 1-160 byte title and valid request_id".into());}
        let mut db=self.0.lock().unwrap();let tx=db.transaction().map_err(err)?;let r=check_runtime(&tx,run,token)?;let a=check_assignment(&tx,&r,assignment)?;
        if r.role!=pool::WORKER{return Err("Only a Worker can rename its current non-main chat".into());}
        crate::code_mode::check_parent(||self.code_scope_db(&tx,&a))?;
        if let Some(prior)=tx.query_row("SELECT title FROM chat_title_receipts WHERE chat=?1 AND assignment=?2 AND request_id=?3",params![a.chat_id,a.id,request],|r|r.get::<_,String>(0)).optional().map_err(err)?{
            if prior!=title{return Err("Chat title request_id collision".into());}
            return Ok(serde_json::json!({"chat_id":a.chat_id,"title":prior,"replayed":true}));
        }
        Self::pool_mutation_revision(&tx,&a.chat_id,&a.id)?;
        let accepted:Option<i64>=tx.query_row("SELECT max(m.id) FROM messages m JOIN pool_effective_owner_routes o ON o.message_id=m.id JOIN agent_receipts r ON r.message_id=m.id WHERE m.agent=?1 AND o.assignment_id=?2 AND o.source='desktop' AND m.role='user' AND r.acknowledged=1",params![a.chat_id,a.id],|r|r.get(0)).map_err(err)?;
        let accepted=accepted.ok_or("Read and accept an owner message before naming the chat")?;
        let finished:Option<i64>=tx.query_row("SELECT finished_through FROM pool_worker_idle WHERE run_id=?1",[run],|r|r.get(0)).optional().map_err(err)?.flatten();
        if finished.is_some_and(|id|id>=accepted){return Err("Wait for the next owner message before renaming this chat".into());}
        Self::rename_pool_chat_in(&tx,&a.chat_id,title)?;
        tx.execute("INSERT INTO chat_title_receipts VALUES(?1,?2,?3,?4)",params![a.chat_id,a.id,request,title]).map_err(err)?;
        tx.commit().map_err(err)?;drop(db);self.2.notify_waiters();Ok(serde_json::json!({"chat_id":a.chat_id,"title":title,"replayed":false}))
    }
    pub(crate) fn archive_pool_chat(&self, id: &str, archive: bool) -> Result<()> {
        self.require_pool_owner()?;
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        Self::archive_pool_chat_in(&tx,id,archive)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }

    pub(super) fn archive_pool_chat_in(db:&Connection,id:&str,archive:bool)->Result<()>{
        if archive && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pool_assignments WHERE chat_id=?1 AND ended_at IS NULL)
                 OR EXISTS(SELECT 1 FROM pool_runs WHERE requested_chat=?1 AND phase IN ('pending','accepted'))
                 OR EXISTS(SELECT 1 FROM pool_controls WHERE chat_id=?1 AND kind IN ('restore','reset') AND state IN ('pending','accepted'))",
            [id], |r| r.get::<_,bool>(0),
        ).map_err(err)? { return Err("Release the assignment or cancel its pending request before archiving".into()); }
        let wrote = db
            .execute(
                "UPDATE pool_chats SET archived=?2 WHERE id=?1 AND is_main=0 AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats WHERE id=?1) AND NOT EXISTS(SELECT 1 FROM pool_leader_chat WHERE chat_id=?1)",
                params![id, archive],
            )
            .map_err(err)?;
        if wrote == 0 {
            return Err("Chat cannot be archived".into());
        }
        if archive {db.execute("DELETE FROM pool_slot_reservations WHERE chat_id=?1",[id]).map_err(err)?;}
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
                 OR EXISTS(SELECT 1 FROM pool_runs WHERE requested_chat=?1 AND phase IN ('pending','accepted') AND id<>coalesce(?2,''))
                 OR EXISTS(SELECT 1 FROM pool_controls WHERE chat_id=?1 AND kind IN ('restore','reset')
                      AND state IN ('pending','accepted') AND run_id<>coalesce(?2,'')
                      AND (replacement IS NULL OR replacement<>coalesce(?2,'')))",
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
        Self::queue_pool_launch_in(&tx,request_id,chat,slot_hint,model,role,minutes)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(request_id.into())
    }

    pub(super) fn queue_pool_launch_in(tx:&Connection,request_id:&str,chat:Option<&str>,slot_hint:Option<i64>,model:&str,role:&str,minutes:i64)->Result<String>{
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
            if Self::pool_leader_chat_id(&tx)?.as_deref() == Some(chat) {
                return Err(
                    "Use the designated Leader, not a Worker, for this conversation".into(),
                );
            }
            Self::available_chat(&tx, chat, None)?;
        }
        let reserved=if let Some(chat)=chat{tx.query_row("SELECT slot FROM pool_slot_reservations WHERE chat_id=?1",[chat],|r|r.get::<_,i64>(0)).optional().map_err(err)?}else{None};
        if reserved.is_some()&&slot_hint.is_some()&&reserved!=slot_hint{return Err("Conversation is reserved to a different slot".into());}
        let mut open = free_worker_slots(&tx)?;
        if slot_hint.is_none()&&reserved.is_none(){let mut q=tx.prepare("SELECT slot FROM pool_slot_reservations").map_err(err)?;for row in q.query_map([],|r|r.get::<_,i64>(0)).map_err(err)?{let s=row.map_err(err)?;if (1..=pool::SLOT_COUNT).contains(&s){open[(s-1)as usize]=false;}}}
        let slot = if let Some(s) = slot_hint.or(reserved) {
            open[(s - 1) as usize].then_some(s)
        } else {
            open.iter().position(|v| *v).map(|p| p as i64 + 1)
        }
        .ok_or("No free agent slot")?;
        if let Some(chat)=chat{if tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_slot_reservations WHERE slot=?1 AND chat_id<>?2)",params![slot,chat],|r|r.get::<_,bool>(0)).map_err(err)?{return Err("Selected slot is reserved by another conversation".into());}}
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
        Self::prevent_host_claim_reissue(&tx,id)?;
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_controls WHERE replacement=?1)",[id],|r|r.get::<_,bool>(0)).map_err(err)? {
            return Err("Use the existing session-change request to refresh this replacement connection.".into());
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
        let owner_read=Self::mint_owner_host_read_in(&tx,chat.as_deref())?;
        let owner_launch=Self::mint_host_launch_offer_in(&tx,id,&invitation,expires_at)?;
        tx.commit().map_err(err)?;
        Ok(
            serde_json::json!({"run_id":id,"invitation":invitation,"model":model,"role":role,"owner_host_read":owner_read,"owner_host_launch":owner_launch,
            "idle_policy":{"first_seconds":pool::FIRST_IDLE_SECONDS,"after_finished_seconds":pool::NEXT_IDLE_SECONDS},"expires_at":expires_at,"device_id":self.device_id()}),
        )
    }

    /// Legacy accepted rows are seeded only in tests to exercise stored state migration.
    #[cfg(test)]
    pub(crate) fn ack_pool_launch(&self,id:&str,invitation:&str,accept:bool)->Result<String> {
        if !accept {
            self.decline_pool_launch(id,invitation)?;
            return Ok("declined".into());
        }
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction().map_err(err)?;
        let LaunchInvitation{phase,chat,..}=checked_invitation(&tx,id,invitation)?;
        if phase=="accepted" {return Ok(phase);}
        if phase!="pending" {return Err("Launch request is no longer pending".into());}
        tx.execute("UPDATE pool_runs SET phase='accepted' WHERE id=?1",[id]).map_err(err)?;
        const ACTOR:&str="invited_controller";
        const NOTE:&str="Controller disposition, not host status";
        event(&tx,id,"launch.accepted",ACTOR,chat.as_deref(),NOTE)?;
        control::transition(&tx,&format!("launch:{id}"),"accepted",ACTOR,NOTE)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok("accepted".into())
    }

    pub(crate) fn decline_pool_launch(&self, id: &str, invitation: &str) -> Result<()> {
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let LaunchInvitation{phase,chat,role,slot}=checked_invitation(&tx,id,invitation)?;
        if phase=="declined" {return Ok(());}
        if phase!="pending" {return Err("Launch request is no longer pending".into());}
        let changed=tx.execute(
            "UPDATE pool_runs SET phase='declined'
             WHERE id=?1 AND invitation_hash=?2 AND invitation_expires_at>?3
                AND phase='pending' AND role=?4 AND slot=?5",
            params![id,hashed(invitation),now(),role,slot],
        ).map_err(err)?;
        if changed!=1 {return Err("Invalid, expired or consumed launch invitation".into());}
        const ACTOR:&str="invited_controller";
        const NOTE:&str="Invitation refused, not host status";
        event(&tx,id,"launch.declined",ACTOR,chat.as_deref(),NOTE)?;
        control::transition(&tx,&format!("launch:{id}"),"refused",ACTOR,NOTE)?;
        let parent:Option<String>=tx.query_row(
            "SELECT id FROM pool_controls WHERE replacement=?1 AND state='accepted'",
            [id],|r|r.get(0),
        ).optional().map_err(err)?;
        if let Some(parent)=parent {
            control::transition(&tx,&parent,"refused",ACTOR,"Controller declined the fresh launch")?;
        }
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn connect_pool_runtime(&self,id:&str,invitation:&str)->Result<RuntimeCredentials> {
        self.connect_pool_runtime_inner(id,invitation,None,false)
    }

    pub(crate) fn connect_pool_runtime_with_consent(
        &self,id:&str,invitation:&str,accept_role:&str,
    )->Result<RuntimeCredentials>{
        self.connect_pool_runtime_inner(id,invitation,Some(AcceptedLaunchRole::parse(accept_role)?),false)
    }

    // Seed a bound chat only in synthetic fixtures.
    #[cfg(test)]
    pub(crate) fn connect_pool_runtime_fixture(&self,id:&str,invitation:&str)->Result<RuntimeCredentials> {
        self.connect_pool_runtime_inner(id,invitation,None,true)
    }

    #[cfg(all(debug_assertions,feature="desktop"))]
    pub(crate) fn connect_pool_runtime_demo(&self,id:&str,invitation:&str,accept_role:&str)->Result<RuntimeCredentials> {
        self.connect_pool_runtime_inner(id,invitation,Some(AcceptedLaunchRole::parse(accept_role)?),true)
    }

    fn connect_pool_runtime_inner(
        &self,
        id: &str,
        invitation: &str,
        accept_role: Option<AcceptedLaunchRole>,
        seed_bound_fixture: bool,
    ) -> Result<RuntimeCredentials> {
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let LaunchInvitation{phase,chat,role,slot}=checked_invitation(&tx,id,invitation)?;
        if accept_role.is_some_and(|expected| expected.as_str()!=role) {
            return Err("Invitation is for a different agent role".into());
        }
        let self_accept=phase=="pending"&&accept_role.is_some();
        if phase!="accepted"&&!self_accept {
            return Err(if phase=="pending" {
                "This invitation is pending; the intended runtime must explicitly accept its role"
            }else{
                "Launch request is no longer open"
            }.into());
        }
        let token = approval::nonce()?;
        let now=now();
        let expires = now + pool::SESSION_SECONDS;
        // Exact run/slot/role and current, unexpired single-use secret are
        // checked again at the atomic state change. No intermediate accepted
        // state, and no new capability is issued for any other run or slot.
        let changed=tx.execute(
            "UPDATE pool_runs SET phase='connected',invitation_hash=NULL,invitation_expires_at=NULL,
                runtime_hash=?2,connected_at=?3,lease_expires_at=?4,last_seen=?3
             WHERE id=?1 AND invitation_hash=?5 AND invitation_expires_at>?3
                AND phase=?6 AND role=?7 AND slot=?8",
            params![id,hashed(&token),now,expires,hashed(invitation),phase,role,slot],
        ).map_err(err)?;
        if changed!=1 {return Err("Invalid, expired or consumed launch invitation".into());}
        if self_accept {
            event(&tx,id,"launch.accepted_by_runtime","managed_mcp",chat.as_deref(),
                "Intended runtime explicitly accepted the role in the owner-issued handoff")?;
        }
        event(
            &tx,
            id,
            "runtime.connected",
            "managed_mcp",
            chat.as_deref(),
            "Invitation consumed; managed MCP connected",
        )?;
        control::connected(&tx, id, &role)?;
        let assignment = if role == pool::LEADER {
            let dedicated = Self::ensure_pool_leader_chat(&tx)?;
            Some(Self::assign_pool_db(&tx, id, &dedicated, pool::LEADER)?)
        } else if seed_bound_fixture {
            chat.as_deref().map(|chat| Self::assign_pool_db(&tx,id,chat,pool::WORKER)).transpose()?
        } else {
            // Only a pre-existing owner reservation binds a fresh generation;
            // an unbound launch hint remains metadata.
            Self::bind_reserved_slot(&tx,id,slot)?
        };
        let assignment=if assignment.is_some(){assignment}else{pool_assignment(&tx,id)?};
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(RuntimeCredentials {
            run_id: id.into(),
            role,
            slot,
            runtime_token: token,
            lease_expires_at: expires,
            assignment,
        })
    }

    pub(super) fn reserve_worker_slot(db:&Connection,slot:i64,chat:&str)->Result<()> {
        if !(1..=pool::SLOT_COUNT).contains(&slot){return Err("Invalid Worker slot".into());}
        if !db.query_row("SELECT EXISTS(SELECT 1 FROM pool_chats c WHERE c.id=?1 AND c.archived=0 AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats d WHERE d.id=c.id))",[chat],|r|r.get::<_,bool>(0)).map_err(err)?{return Err("Choose an unarchived managed conversation".into());}
        if db.query_row("SELECT EXISTS(SELECT 1 FROM pool_slot_reservations WHERE (slot=?1 AND chat_id<>?2) OR (chat_id=?2 AND slot<>?1))",params![slot,chat],|r|r.get::<_,bool>(0)).map_err(err)?{return Err("Worker slot or conversation is reserved by another conversation or slot".into());}
        db.execute("INSERT OR IGNORE INTO pool_slot_reservations(slot,chat_id,reservation_id) VALUES(?1,?2,?3)",params![slot,chat,Uuid::new_v4().to_string()]).map_err(err)?;Ok(())
    }

    /// Close only a terminal generation; preserve immutable signed origin and
    /// contextual queue. Nothing here acknowledges or transfers authority.
    pub(super) fn retire_slot_assignment(db:&Connection,run:&str,a:&Assignment)->Result<()> {
        let slot:i64=db.query_row("SELECT slot FROM pool_runs WHERE id=?1 AND role='worker'",[run],|r|r.get(0)).map_err(err)?;
        if control::operations_pending(db,&a.id)?{return Err("Previous operation is still pending or running".into());}
        db.execute("INSERT OR IGNORE INTO pool_slot_context(message_id,chat_id,slot,reason)
            SELECT m.id,a.chat_id,?2,'retired_generation' FROM pool_assignments a JOIN messages m ON m.agent=a.chat_id AND m.role='user'
            JOIN pool_effective_owner_routes o ON o.message_id=m.id AND o.assignment_id=a.id AND o.run_id=a.run_id
            LEFT JOIN agent_receipts rec ON rec.message_id=m.id WHERE a.id=?1 AND (coalesce(rec.acknowledged,0)=0 OR m.id>coalesce((SELECT finished_through FROM pool_worker_idle WHERE run_id=a.run_id),0))
            AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=m.id AND d.superseded_by IS NOT NULL)",params![a.id,slot]).map_err(err)?;
        Self::release_pool_db_inner(db,run,&a.id,"Generation retired; pending messages preserved as historical context", "managed_mcp",true)?;
        Self::reserve_worker_slot(db,slot,&a.chat_id)
    }

    pub(super) fn bind_reserved_slot(db:&Connection,run:&str,slot:i64)->Result<Option<Assignment>> {
        let chat:Option<String>=db.query_row("SELECT chat_id FROM pool_slot_reservations WHERE slot=?1",[slot],|r|r.get(0)).optional().map_err(err)?;
        let Some(chat)=chat else{return Ok(None)};
        let old:Option<String>=db.query_row("SELECT a.run_id FROM pool_assignments a WHERE a.chat_id=?1 AND a.ended_at IS NULL",[&chat],|r|r.get(0)).optional().map_err(err)?;
        if let Some(old)=old {
            if old==run{return pool_assignment(db,run)}
            let terminal:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pool_runs WHERE id=?1 AND phase='disconnected' AND slot=?2 AND NOT EXISTS(SELECT 1 FROM pool_stop_requests t WHERE t.run_id=?1 AND t.phase IN ('pending','accepted')) AND NOT EXISTS(SELECT 1 FROM pool_controls x WHERE x.run_id=?1 AND x.kind IN ('restore','reset') AND x.state IN ('pending','accepted')))",params![old,slot],|r|r.get(0)).map_err(err)?;
            if !terminal{return Err("Reserved conversation still has a nonterminal generation".into());}
            if let Some(a)=pool_assignment(db,&old)?{Self::retire_slot_assignment(db,&old,&a)?;}
        }
        Self::assign_pool_db(db,run,&chat,pool::WORKER).map(Some)
    }

    fn assign_pool_db(db: &Connection, run: &str, chat: &str, role: &str) -> Result<Assignment> {
        let leader_chat = Self::pool_leader_chat_id(db)?;
        if (role == pool::LEADER) != (leader_chat.as_deref() == Some(chat)) {
            return Err("The Leader conversation cannot be assigned to a Worker".into());
        }
        Self::available_chat(db, chat, Some(run))?;
        if role==pool::WORKER {let slot:i64=db.query_row("SELECT slot FROM pool_runs WHERE id=?1",[run],|r|r.get(0)).map_err(err)?;Self::reserve_worker_slot(db,slot,chat)?;}
        let (live,busy):(bool,bool) = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pool_runs WHERE id=?1 AND phase='connected' AND role=?4 AND lease_expires_at>?2
                         AND last_seen>=?2-?3
                         AND NOT EXISTS(SELECT 1 FROM pool_worker_idle WHERE run_id=?1 AND state='working')
                         AND NOT EXISTS(SELECT 1 FROM pool_stop_requests WHERE run_id=?1 AND phase IN ('pending','accepted'))
                         AND NOT EXISTS(SELECT 1 FROM pool_controls WHERE run_id=?1 AND kind IN ('restore','reset') AND state IN ('pending','accepted'))),
                    EXISTS(SELECT 1 FROM pool_assignments WHERE run_id=?1 AND ended_at IS NULL)",
            params![run,now(),pool::HEARTBEAT_SECONDS,role],|r| Ok((r.get(0)?,r.get(1)?)),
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
        if role==pool::WORKER {Self::bind_pending_reservation_tasks(db,chat,run,&id)?;}
        Ok(Assignment {
            id,
            chat_id: chat.into(),
            after_id,
        })
    }


    pub(super) fn continue_worker_for_owner_send(db:&Connection,run:&str,chat:&str,assignment:&str)->Result<String>{
        let active=pool_assignment(db,run)?;
        let same=active.as_ref().is_some_and(|a|a.id==assignment&&a.chat_id==chat);
        if !same {
            // Only a settled latest assignment for this exact run and chat
            // may turn a pinned draft into a new claim. Manual reassignment,
            // a new run, or an intervening released assignment is not that.
            let prior=db.query_row(
                "SELECT p.id,p.chat_id,t.finished_through FROM pool_assignments p
                   LEFT JOIN pool_task_leases t ON t.assignment_id=p.id
                  WHERE p.run_id=?1 AND p.ended_at IS NOT NULL
                  ORDER BY p.ended_at DESC,p.rowid DESC LIMIT 1",
                [run],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<i64>>(2)?)),
            ).optional().map_err(err)?;
            if !prior.is_some_and(|(id,origin,finished)|id==assignment&&origin==chat&&finished.is_some()){
                return Err("Recipient changed. Your message was not sent; choose the recipient again.".into());
            }
        }
        // This is the same transaction as the owner append and signature.
        // An intervening claim by another window/chat wins without any send.
        Self::claim_worker_for_owner_send(db,run,chat)
    }

    pub(super) fn claim_worker_for_owner_send(db:&Connection,run:&str,chat:&str)->Result<String> {
        if !Self::is_pool_chat(db,chat)? || Self::pool_leader_chat_id(db)?.as_deref()==Some(chat) {
            return Err("Choose a regular managed chat for this Worker.".into());
        }
        let at=now();
        let Some((role,phase,lease,last,stopping))=db.query_row(
            "SELECT r.role,r.phase,r.lease_expires_at,r.last_seen,
               EXISTS(SELECT 1 FROM pool_stop_requests s WHERE s.run_id=r.id AND s.phase IN ('pending','accepted'))
             FROM pool_runs r WHERE r.id=?1",[run],
            |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<i64>>(2)?,
                    r.get::<_,Option<i64>>(3)?,r.get::<_,bool>(4)?)),
        ).optional().map_err(err)? else {
            return Err("This Worker is no longer in the pool. Choose another Worker; your draft is kept.".into());
        };
        if role!=pool::WORKER {
            return Err("The Leader can only receive messages in its dedicated chat.".into());
        }
        if stopping || control::has_open_replacement(db,run)? {
            return Err("This Worker has a session change pending. Wait for it or choose another Worker; your draft is kept.".into());
        }
        if phase!="connected" || lease.is_none_or(|t|t<=at) || last.is_none_or(|t|at-t>pool::HEARTBEAT_SECONDS) {
            return Err("This Worker is not currently connected. Restore it or choose another Worker; your draft is kept.".into());
        }
        if let Some(a)=pool_assignment(db,run)? {
            if a.chat_id!=chat {
                return Err("This Worker is handling another chat. Wait for its task to finish or choose another Worker; your draft is kept.".into());
            }
            Self::check_pool_outbound(db,chat,Some(&a.id))?;
            return Ok(a.id);
        }
        if control::idle_view(db,run,at)?.is_some_and(|i|i.expired) {
            return Err("This Worker reached its idle limit. Restore it or choose another Worker; your draft is kept.".into());
        }
        // Owner append, provenance, revision and signing use this same transaction.
        Self::assign_pool_db(db,run,chat,pool::WORKER).map(|a|a.id)
    }

    pub(super) fn mark_owner_task_lease(db:&Connection,assignment:&str)->Result<()> {
        db.execute(
            "INSERT OR IGNORE INTO pool_task_leases(assignment_id)
             SELECT a.id FROM pool_assignments a JOIN pool_runs r ON r.id=a.run_id
             WHERE a.id=?1 AND a.ended_at IS NULL AND r.role='worker'",
            [assignment],
        ).map_err(err)?;
        Ok(())
    }

    #[cfg(any(test,all(debug_assertions,feature="desktop")))]
    pub(crate) fn assign_pool_runtime(&self, run: &str, chat: &str) -> Result<Assignment> {
        self.require_pool_owner()?;
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let assigned = Self::assign_pool_db(&tx, run, chat, pool::WORKER)?;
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
        Self::release_pool_db_inner(db,run,assignment,reason,source,false)
    }

    fn release_pool_db_inner(db:&Connection,run:&str,assignment:&str,reason:&str,source:&str,retain_reservation:bool)->Result<()> {
        let chat: String = db.query_row(
            "SELECT chat_id FROM pool_assignments WHERE id=?1 AND run_id=?2 AND ended_at IS NULL",
            params![assignment,run], |r| r.get(0),
        ).optional().map_err(err)?.ok_or("Assignment already changed")?;
        Self::disconnect_agent_pass(db,assignment)?;
        Self::revoke_proxy(db, &chat)?;
        Self::expire_questions(db, &chat)?;
        Self::revoke_agent(db, &chat, "Managed assignment ended")?;
        Self::revoke_managed_assignment_execution(db, &chat)?;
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
        let preserve_context=retain_reservation||(reason.starts_with("Runtime ended local")||reason.starts_with("Idle local route"))&&db.query_row("SELECT EXISTS(SELECT 1 FROM pool_slot_context WHERE chat_id=?1)",[&chat],|r|r.get::<_,bool>(0)).map_err(err)?;
        if !preserve_context {db.execute("DELETE FROM pool_slot_reservations WHERE chat_id=?1 AND slot=(SELECT slot FROM pool_runs WHERE id=?2 AND role='worker')",params![chat,run]).map_err(err)?;}
        db.execute("UPDATE agents SET session=NULL WHERE id=?1", [&chat])
            .map_err(err)?;
        db.execute("UPDATE pool_worker_idle SET state=CASE state WHEN 'first' THEN state ELSE 'between' END,
                     deadline=CASE state WHEN 'first' THEN deadline ELSE ?2 END,latest_message=NULL,
                     claimed_through=NULL,finished_through=NULL WHERE run_id=?1",
            params![run,now()+pool::NEXT_IDLE_SECONDS]).map_err(err)?;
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
        Self::release_pool_assignment_in(&tx,run,assignment,"desktop")?;
        tx.commit().map_err(err)?;
        self.bump_agent_pass_generation();
        self.2.notify_waiters();
        Ok(())
    }

    pub(super) fn release_pool_assignment_in(tx:&Connection,run:&str,assignment:&str,source:&str)->Result<()> {
        if control::has_open_replacement(tx,run)? {
            return Err("The conversation is reserved by the pending session change".into());
        }
        if tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pool_runs WHERE id=?1 AND role='leader')",
                [run],
                |r| r.get::<_, bool>(0),
            )
            .map_err(err)?
        {
            return Err(
                "The Leader stays in its dedicated conversation until the session ends".into(),
            );
        }
        if tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pool_worker_idle WHERE run_id=?1 AND (state='working' OR coalesce(latest_message,0)>coalesce(finished_through,0)))",
                [run],
                |r| r.get::<_, bool>(0),
            )
            .map_err(err)?
        {
            return Err("The worker still has an active task. Finish it, or explicitly request a host reset/stop.".into());
        }
        Self::release_pool_db(
            tx,
            run,
            assignment,
            "Conversation preserved; undelivered messages were not forwarded",
            source,
        )?;
        Ok(())
    }

    pub(crate) fn forget_pool_runtime(&self, run: &str, confirm_unverified_host:bool) -> Result<()> {
        self.require_pool_owner()?;
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        Self::forget_pool_runtime_in(&tx,run,confirm_unverified_host,"desktop")?;
        tx.commit().map_err(err)?;
        self.bump_agent_pass_generation();
        self.2.notify_waiters();
        Ok(())
    }

    pub(crate) fn pool_release_needs_confirmation(&self,run:&str)->Result<bool>{
        Self::pool_release_needs_confirmation_in(&self.0.lock().unwrap(),run)
    }

    fn pool_release_needs_confirmation_in(tx:&Connection,run:&str)->Result<bool>{
        tx.query_row("SELECT phase<>'pending' OR invitation_hash IS NOT NULL OR
            EXISTS(SELECT 1 FROM pool_launch_host_claims WHERE run=?1) FROM pool_runs WHERE id=?1",[run],|r|r.get(0))
            .map_err(err)
    }

    pub(super) fn forget_pool_runtime_in(tx:&Connection,run:&str,confirm_unverified_host:bool,source:&str)->Result<bool> {
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_controls
            WHERE replacement=?1 AND kind IN ('restore','reset') AND state IN ('pending','accepted'))",
            [run],|r|r.get::<_,bool>(0)).map_err(err)? {
            return Err("Cancel the active session-change request before freeing this slot.".into());
        }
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
            return Ok(false);
        }
        if Self::pool_release_needs_confirmation_in(tx,run)?&&!confirm_unverified_host {
            return Err("The host may still be running. Confirm local-only release or verify that the host ended.".into());
        }
        if let Some(a) = pool_assignment(tx, run)? {
            Self::release_pool_db(
                tx,
                run,
                &a.id,
                "Owner ended local tracking; host session not stopped",
                source,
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
            tx,
            run,
            "runtime.forgotten",
            source,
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
                tx,
                &id,
                "error",
                source,
                "Owner ended local tracking; no host state was confirmed",
            )?;
        }
        tx.execute("DELETE FROM pool_change_tickets WHERE request_id IN
                    (SELECT id FROM pool_controls WHERE run_id=?1 OR replacement=?1)",[run]).map_err(err)?;
        tx.execute("UPDATE pool_stop_requests SET phase='declined',invitation_hash=NULL WHERE run_id=?1 AND phase IN ('pending','accepted')",[run]).map_err(err)?;
        Ok(true)
    }

}

#[derive(Clone, Copy)]
enum AcceptedLaunchRole { Worker, Leader }
impl AcceptedLaunchRole {
    fn parse(value:&str)->Result<Self> {
        match value {
            pool::WORKER=>Ok(Self::Worker),
            pool::LEADER=>Ok(Self::Leader),
            _=>Err("Invalid accept_role; use worker or leader as named in the exact handoff".into()),
        }
    }
    fn as_str(self)->&'static str {
        match self {Self::Worker=>pool::WORKER,Self::Leader=>pool::LEADER}
    }
}

struct LaunchInvitation{
    phase:String,
    chat:Option<String>,
    role:String,
    slot:i64,
}

fn checked_invitation(db:&Connection,id:&str,invitation:&str)->Result<LaunchInvitation>{
    if invitation.is_empty()||invitation.len()>128 {
        return Err("Invalid launch invitation".into());
    }
    db.query_row(
        "SELECT phase,requested_chat,role,slot FROM pool_runs
         WHERE id=?1 AND invitation_hash=?2 AND invitation_expires_at>?3",
        params![id,hashed(invitation),now()], |r| Ok(LaunchInvitation{
            phase:r.get(0)?,chat:r.get(1)?,role:r.get(2)?,slot:r.get(3)?
        }),
    ).optional().map_err(err)?.ok_or_else(||"Invalid, expired or consumed launch invitation".into())
}

pub(super) fn pool_assignment(db: &Connection, run: &str) -> Result<Option<Assignment>> {
    db.query_row(
        "SELECT p.id,p.chat_id,p.after_id FROM pool_assignments p
            WHERE p.run_id=?1 AND p.ended_at IS NULL", [run], |r| {
            Ok(Assignment { id:r.get(0)?,chat_id:r.get(1)?,after_id:r.get(2)? })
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
                 WHERE o.run_id=r.id AND o.assignment_id=a.id AND p.status='running'
                    AND NOT EXISTS(SELECT 1 FROM pool_signed_patch_plans pp WHERE pp.operation_id=p.message_id)),
               (SELECT phase FROM pool_stop_requests WHERE run_id=r.id AND phase IN ('pending','accepted')),
               w.state,w.deadline,coalesce(ch.state IN ('pending','accepted'),0),
                   coalesce(w.latest_message,0)>coalesce(w.finished_through,0),
               ch.id,CASE WHEN ch.owner_cancelled=1 THEN 'cancelled' ELSE ch.state END,
               (SELECT coalesce(v.preview ->> '$.operation.tool.name',v.preview ->> '$.operation.kind','tool')
                 FROM pool_message_origin o JOIN proxy_calls p ON p.message_id=o.message_id
                 LEFT JOIN history_tool_previews v ON v.message_id=o.message_id
                 WHERE o.run_id=r.id AND o.assignment_id=a.id AND p.status='running'
                 ORDER BY p.message_id DESC LIMIT 1),
               CASE WHEN r.role='worker' AND a.id IS NOT NULL AND coalesce(w.latest_message,0)>coalesce(w.finished_through,0)
               THEN (SELECT CASE WHEN max(ar.message_id IS NOT NULL)=1 THEN 'unread'
                                 WHEN count(*)>0 THEN 'queued' END
                 FROM messages m LEFT JOIN agent_receipts ar ON ar.message_id=m.id
                 WHERE m.agent=a.chat_id AND m.role='user' AND EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.assignment_id=a.id AND b.message_id=m.id)
                    AND m.id>coalesce(w.finished_through,0) AND m.id<=w.latest_message
                    AND (coalesce(ar.acknowledged,0)=0 AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=m.id AND d.superseded_by IS NOT NULL)))
               END,
               ch.revision,coalesce(ch.replacement IS NOT NULL AND ch.state<>'confirmed',0),
               CASE WHEN ch.replacement=r.id AND r.invitation_hash IS NOT NULL THEN r.invitation_expires_at
                    WHEN ch.replacement IS NULL AND ticket.revision=ch.revision THEN ticket.expires_at END,
               (SELECT CASE WHEN t.finished_through IS NOT NULL THEN p.id END FROM pool_assignments p
                LEFT JOIN pool_task_leases t ON t.assignment_id=p.id
                WHERE p.run_id=r.id AND p.ended_at IS NOT NULL ORDER BY p.ended_at DESC,p.rowid DESC LIMIT 1),
               (SELECT CASE WHEN i.paused_since_ms IS NULL THEN 'active' ELSE 'waiting' END FROM agent_passes p LEFT JOIN agent_pass_interruptions i ON i.pass_id=p.id WHERE p.assignment=a.id AND p.run=r.id AND p.ended_ms IS NULL),
               (SELECT count(*) FROM pool_message_origin o JOIN proxy_calls pc ON pc.message_id=o.message_id WHERE o.run_id=r.id AND o.assignment_id=a.id AND pc.status='running')
             FROM pool_runs r LEFT JOIN pool_assignments a ON a.run_id=r.id AND a.ended_at IS NULL
            LEFT JOIN pool_controls ch ON ch.id=(SELECT ct.id FROM pool_controls ct
               WHERE (ct.run_id=r.id OR ct.replacement=r.id) AND ct.kind IN ('restore','reset')
               ORDER BY CASE WHEN ct.state IN ('pending','accepted') OR ct.replacement IS NOT NULL AND ct.state<>'confirmed' THEN 0 ELSE 1 END,ct.rowid DESC LIMIT 1)
            LEFT JOIN pool_change_tickets ticket ON ticket.request_id=ch.id
            LEFT JOIN agents c ON c.id=coalesce(a.chat_id,CASE WHEN r.phase IN ('pending','accepted') THEN r.requested_chat END)
             LEFT JOIN chat_projects x ON x.agent=a.chat_id
             LEFT JOIN pool_worker_idle w ON w.run_id=r.id
             WHERE r.phase IN ({ACTIVE}) ORDER BY r.slot
        ")).map_err(err)?;
        let t = now();
        let pin = Self::read_pin(&db)?;
        let device_lease = current_device_lease(&db)?.and_then(|(epoch,until)|
            self.3.signing.lock().unwrap().device_proof(&epoch,t as u64).map(|_|until));
        let device_expired = match pin.as_ref() {
            Some(pin)=>db.query_row(
                "SELECT EXISTS(SELECT 1 FROM pool_device_lease WHERE singleton=1 AND fingerprint=?1 AND expires_at<=?2)",
                params![pin.fingerprint(),t],|r|r.get::<_,bool>(0),
            ).map_err(err)?,
            None=>false,
        };
        let device_expiry_local = device_lease
            .map(|at| {
                db.query_row(
                    "SELECT strftime('%Y-%m-%d %H:%M',?1,'unixepoch','localtime')",
                    [at],
                    |r| r.get::<_, Option<String>>(0),
                )
                .map_err(err)
            })
            .transpose()?
            .flatten();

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
                let contact=pool::transport_observation(&phase,last_seen,lease_expires_at,t);
                let role: String = r.get(3)?;
                let leader_wait = if role == pool::LEADER {
                    let id: String = r.get(1)?;
                    waits
                        .get(&format!("leader:{id}"))
                        .is_some_and(|t| *t > Instant::now())
                } else {
                    false
                };
                let listening = !expired && !stale && phase=="connected"
                    && (leader_wait
                        || session_key
                            .as_deref()
                            .and_then(|k| waits.get(k))
                            .is_some_and(|until| *until > Instant::now()));
                let activity = (!expired && !stale && phase=="connected")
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
                    access_root: if !expired && r.get::<_,String>(4)?=="connected" && r.get::<_,String>(3)?==pool::WORKER {
                        r.get(14)?
                    } else {
                        None
                    },
                    active_reads: r.get(15)?,
                    active_tool: r.get(23)?,
                    transport_observation:contact.into(),
                    logical_turn_state:r.get(29)?,
                    managed_operations_running:r.get(30)?,
                    inbox_receipt: r.get(24)?,
                    stop_phase: r.get(16)?,
                    worker_state: r.get(17)?,
                    idle_deadline: r.get(18)?,
                    replacement_in_progress: r.get(19)?,
                    pending_owner_work:r.get(20)?,
                    worker_connect_blocker:None,
                    replacement_request_id:r.get(21)?,
                    replacement_state:r.get(22)?,
                    replacement_revision:r.get(25)?,
                    replacement_reserved:r.get(26)?,
                    replacement_code_expiry:r.get(27)?,
                    replacement_code_expired:r.get::<_,Option<i64>>(27)?.is_some_and(|expiry|expiry<=t),
                    last_completed_assignment:r.get(28)?,
                })
            })
            .map_err(err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(err)?;
        for slot in &mut slots {
            if slot.role==pool::WORKER && (slot.stale||slot.phase=="reconcile") {
                slot.worker_connect_blocker=Self::worker_connect_blocker(&db,slot.slot)?.map(str::to_owned);
            }
        }
        #[cfg(test)]
        let slots = {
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
                        model: "Agent".into(),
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
                        active_tool: None,
                        transport_observation:if last_seen.is_some_and(|seen|t-seen<=pool::HEARTBEAT_SECONDS){"recent_contact".into()}else{"contact_stale".into()},
                        logical_turn_state:None,managed_operations_running:0,
                        inbox_receipt: None,
                        activity: activities
                            .get(&token)
                            .filter(|a| a.current())
                            .map(|a| a.detail.clone()),
                        access_root: None,
                        stop_phase: None,
                        worker_state: None,
                        idle_deadline: None,
                        pending_owner_work:false,
                        worker_connect_blocker:None,
                        replacement_in_progress: false,
                        replacement_request_id:None,
                        replacement_state:None,
                        replacement_revision:None,
                        replacement_reserved:false,
                        replacement_code_expiry:None,
                        replacement_code_expired:false,
                        last_completed_assignment:None,
                    })
                })
                .map_err(err)?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(err)?;
            let mut slots=slots;
            slots.extend(legacy_slots);
            slots.sort_unstable_by_key(|s| s.slot);
            slots
        };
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
            recovery_requests: Self::agent_recovery_requests_in(&db)?,
            slots,
            recent,
            control: control::recent(&db)?,
            controller_paired: control::is_paired(&db)?,
            leader_chat_id: Self::pool_leader_chat_id(&db)?,
            orchestrator_preference: control::orchestrator_preference(&db)?,
            device: pool::DeviceView {
                enrolled: pin.is_some(),
                authorization_expired: device_expired,
                #[cfg(all(debug_assertions, feature = "desktop"))]
                fixture: self.3.harness.get().is_some_and(|(_,_,synthetic)|*synthetic),
                #[cfg(not(all(debug_assertions, feature = "desktop")))]
                fixture: false,
                lease_expires_at: device_lease,
                lease_expires_local: device_expiry_local,
            },
        })
    }

    #[cfg(test)]
    pub(crate) fn lifecycle_test_age_contact(&self,run:&str)->Result<()> {
        self.0.lock().unwrap().execute("UPDATE pool_runs SET last_seen=unixepoch()-?2 WHERE id=?1",
            params![run,pool::HEARTBEAT_SECONDS+1]).map_err(err)?;
        Ok(())
    }


    #[cfg(test)]
    pub(crate) fn lifecycle_test_expire_change_ticket(&self,id:&str)->Result<()> {
        self.0.lock().unwrap().execute("UPDATE pool_change_tickets SET expires_at=unixepoch()-1 WHERE request_id=?1",[id]).map_err(err)?;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn lifecycle_test_expire_invitation(&self,run:&str)->Result<()> {
        self.0.lock().unwrap().execute("UPDATE pool_runs SET invitation_expires_at=unixepoch()-1 WHERE id=?1",[run]).map_err(err)?;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn lifecycle_test_make_idle_due(&self,run:&str)->Result<()> {
        self.0.lock().unwrap().execute("UPDATE pool_worker_idle SET deadline=unixepoch()
             WHERE run_id=?1 AND state<>'working'",[run]).map_err(err)?;
        Ok(())
    }

    pub(crate) fn runtime_shutdown_signal(&self,run:&str,token:&str,assignment:Option<&str>)->Result<Option<Value>>{
        let Some(signal)=self.app_shutdown_signal() else{return Ok(None);};
        let db=self.0.lock().unwrap();
        let runtime=check_runtime(&db,run,token)?;
        if let Some(assignment)=assignment{check_assignment(&db,&runtime,assignment)?;}
        Ok(Some(signal))
    }

    pub(crate) fn pool_runtime_state(&self, run: &str, token: &str) -> Result<Value> {
        let db = self.0.lock().unwrap();
        let session = check_runtime(&db, run, token)?;
        let assignment = pool_assignment(&db, &session.run_id)?;
        let (seen,expires):(i64,i64)=db.query_row(
            "SELECT last_seen,lease_expires_at FROM pool_runs WHERE id=?1",[run],|r|Ok((r.get(0)?,r.get(1)?)),
        ).map_err(err)?;
        let idle=control::idle_view(&db,run,now())?;
        let wait_key = pool_activity_key(&session.credential_hash,assignment.as_ref().map(|a|a.id.as_str()));
        let waits = self.1.lock().unwrap();
        let listening = waits.get(&wait_key).is_some_and(|t| *t > Instant::now())
            || (session.role == pool::LEADER
                && waits.get(&format!("leader:{run}")).is_some_and(|t| *t > Instant::now()));
        // A report is an observation of the agent's own statement, not host
        // inference or an admitted operation. Ownerless turns can report too.
        let working=self.4.lock().unwrap().get(&wait_key).is_some_and(Activity::current);
        let managed_operations_running=if let Some(a)=assignment.as_ref(){db.query_row("SELECT count(*) FROM pool_message_origin o JOIN proxy_calls pc ON pc.message_id=o.message_id WHERE o.run_id=?1 AND o.assignment_id=?2 AND pc.status='running'",params![run,a.id],|r|r.get::<_,i64>(0)).map_err(err)?}else{0};
        // A task frontier is not a heartbeat. Expose identifiers only for
        // instructions attributable to this exact currently bound assignment.
        let task=if let Some(a)=assignment.as_ref().filter(|_|session.role==pool::WORKER) {
            let (claimed,finished)=db.query_row(
                "SELECT w.claimed_through,w.finished_through FROM pool_worker_idle w
                 WHERE w.run_id=?1", [run],|r|Ok((r.get::<_,Option<i64>>(0)?,r.get::<_,Option<i64>>(1)?)))
                .optional().map_err(err)?.unwrap_or_default();
            let bound=|mid:Option<i64>|->Result<Option<i64>> {
                let Some(mid)=mid else{return Ok(None);};
                let valid=db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM pool_effective_owner_routes o JOIN agent_receipts r ON r.message_id=o.message_id
                     WHERE o.run_id=?1 AND o.assignment_id=?2 AND o.message_id=?3 AND r.acknowledged=1
                     AND o.source='desktop')",
                    params![run,a.id,mid],|r|r.get::<_,bool>(0)).map_err(err)?;
                Ok(valid.then_some(mid))
            };
            let finished=bound(finished)?;
            let claimed=bound(claimed)?.filter(|mid|Some(*mid)>finished);
            let has_pending=idle.as_ref().is_some_and(|v|v.unfinished);
            Some(serde_json::json!({"state":if claimed.is_some(){"active"}else if has_pending{"awaiting_ack"}else if finished.is_some(){"settled"}else{"awaiting_instruction"},
                "assignment_id":a.id,"owner_message_id":claimed,"finished_through_message_id":finished,
                "operations_pending":control::operations_pending(&db,&a.id)?}))
        }else{None};

        let logical_turn=if let Some(a)=assignment.as_ref(){db.query_row("SELECT p.id,p.first_owner_message_id,CASE WHEN i.paused_since_ms IS NULL THEN 'active' ELSE 'waiting' END FROM agent_passes p LEFT JOIN agent_pass_interruptions i ON i.pass_id=p.id WHERE p.assignment=?1 AND p.run=?2 AND p.ended_ms IS NULL",params![a.id,run],|r|Ok(serde_json::json!({"id":r.get::<_,i64>(0)?,"owner_message_id":r.get::<_,Option<i64>>(1)?,"state":r.get::<_,String>(2)?}))).optional().map_err(err)?}else{None};
        Ok(serde_json::json!({
            "logical_turn":logical_turn,
            "state":if assignment.is_some(){"assigned"}else{"available"},"assignment":assignment,
            "model_requested":session.model,"role":session.role,"device_id":self.device_id(),"app_instance_id":self.instance_id(),
            "observed":if listening{"listening"}else if working{"working"}else{"connected"},
            "last_contact_unix":seen,"lease_expires_at":expires,"stale_after_seconds":pool::HEARTBEAT_SECONDS,
            "transport_observation":pool::transport_observation("connected",Some(seen),Some(expires),now()),
            "agent_activity_report_fresh":working,"managed_operations_running":managed_operations_running,"host_state_verified":false,
            "idle":idle,"task":task,"working_means_fresh_agent_report_not_host_inference":true
        }))
    }

    pub(crate) fn pool_find_managed_repository(&self,run:&str,token:&str,assignment:&str,name:&str)->Result<Value>{
        let db=self.0.lock().unwrap();
        let r=check_runtime(&db,run,token)?;
        let a=check_assignment(&db,&r,assignment)?;
        if r.role!=pool::WORKER||!Self::managed_owner_message_delivered(&db,&a.chat_id,&a.id)? {
            return Err("Workspace discovery requires a live Worker that received this chat's instruction".into());
        }
        let Some(workspace)=Self::managed_workspace_db(&db,&a.chat_id,Some(&a.id))? else{
            return Ok(serde_json::json!({"status":"no_approved_workspace","matches":[],"complete":false,
                "searched_roots":[],"search_scope":null,"stop_reasons":["no_approved_workspace"],
                "message":"No approved managed workspace is available; nothing was searched."}));
        };
        check_pool_read(&db,&a.id,&a.chat_id,&workspace.root)?;
        let mut found=crate::project_context::discover_repositories(Path::new(&workspace.root),name)?;
        found["workspace_source"]=workspace.source.into();
        found["search_scope"]["workspace_display"]=if workspace.source=="default_workspace"{
            serde_json::json!("~/.chatagent/workspace")
        }else{found["search_scope"]["workspace_name"].clone()};
        Ok(found)
    }

    pub(crate) fn pool_project_context_after_delivery(
        &self,run:&str,token:&str,assignment:&str,
    )->Result<Value>{
        let db=self.0.lock().unwrap();
        let r=check_runtime(&db,run,token)?;
        let a=check_assignment(&db,&r,assignment)?;
        let received=Self::managed_owner_message_delivered(&db,&a.chat_id,&a.id)?;
        if r.role!=pool::WORKER || !received {
            return Err("Project context is available after this Worker receives an owner message".into());
        }
        let native_workspace = |write_policy: &str| serde_json::json!({
            "route":"use_host_provided_coding_tools",
            "availability":"not_visible_to_agent_chat",
            "authority":"host_enforces_its_existing_workspace_and_approvals",
            "agent_chat_folder_required":false,
            "agent_chat_project_write_policy":write_policy,
            "enforces_native_effects":false,
            "tool_events_observed":false,
        });
        let mode=Self::managed_host_profile_kind(&db,&a.chat_id)?;
        let timeout=Self::managed_shell_timeout_seconds(&db)?;
        let timeout_ms=(timeout!=0).then(||timeout*1000);
        if let Some(workspace)=Self::managed_workspace_db(&db,&a.chat_id,Some(&a.id))? {
            check_pool_read(&db,&a.id,&a.chat_id,&workspace.root)?;
            let name=Path::new(&workspace.root).file_name().and_then(|p|p.to_str());
            let project=workspace.source=="selected_project";
            let write_forbidden=Self::managed_workspace_write_policy(&db,&workspace)?.0;
            let display=if workspace.source=="default_workspace"{Some("~/.chatagent/workspace")}else{name};
            let shell=Self::has_managed_host_access(&db,&a.chat_id,&a.id,&workspace)?;
            let profile=Self::managed_host_profile_status(&db,&a.chat_id,Some(&workspace))?;
            let isolation=match (mode,profile,shell){
                ("restricted","enabled",true)=>"configured_appcontainer",
                ("restricted","isolation_pending",_)=>"appcontainer_not_yet_provisioned",
                ("full","enabled",true)=>"host_permissions_not_sandboxed_by_agent_chat",
                _=>"unavailable_or_unconfirmed",
            };
            return Ok(serde_json::json!({"native_workspace":native_workspace(if write_forbidden{"deny_writes"}else{"no_app_write_block"}),"project_selected":project,"project_name":if project{name}else{None},
                "workspace_available":true,"workspace_name":name,"workspace_source":workspace.source,"paths":"workspace_relative",
                "approved_roots":[{"path":".","display":display,"source":workspace.source,"path_kind":"approved_workspace_relative"}],
                "shell_execution":{"initial_cwd":".","cwd_display":display,"workdir_parameter":"workspace_relative",
                    "profile":profile,"mode":mode,"profile_ready":shell,"max_timeout_ms":timeout_ms,"timeout_unlimited":timeout==0,
                    "bootstrap_pending":profile=="isolation_pending","process_isolation":isolation,
                    "process_launch_observed":false,"default_shell":if cfg!(windows){"powershell"}else{"sh"},
                    "full_mode_scope":"host executor permissions; not a claim of machine-wide access"},
                "code_mode_runtime":crate::code_mode::runtime_availability_for_timeout(timeout),
                "lsp":crate::coding::lsp::capabilities(),"dap":crate::coding::dap::capabilities(),
                "write_forbidden":write_forbidden,
                "initial_managed_cwd":".","workspace_display":display,
                "requires_signed_task_for_writes":true,"managed_shell":shell,
                "managed_shell_profile":profile,
                "managed_shell_mode":mode,
                "managed_shell_schedule":Self::managed_host_schedule_mode(&db,&a.chat_id,&workspace)?,
                "managed_shell_schedule_scope":"overlapping_workspace", "managed_shell_budget_scope":"worker_run", "managed_shell_independent_workspaces":true,
                "managed_shell_grant_scope":"current_chat","managed_shell_cwd_is_not_sandbox":true,
                "managed_shell_instruction_authors":["owner"],
                "managed_shell_requires_authorized_signed_instruction":true,"managed_read_only_shell":false,
                "coding_access":"scoped","bounded_patch_requires_signature":true}));
        }
        Ok(serde_json::json!({"native_workspace":native_workspace("no_managed_workspace"),"project_selected":false,"workspace_available":false,"workspace_source":"none",
            "approved_roots":[],"shell_execution":{"initial_cwd":null,"cwd_display":null,"workdir_parameter":"workspace_relative",
                "profile":"workspace_unavailable","mode":mode,"profile_ready":false,"max_timeout_ms":timeout_ms,"timeout_unlimited":timeout==0,"bootstrap_pending":false,"process_isolation":"unavailable_or_unconfirmed",
                "process_launch_observed":false,"default_shell":if cfg!(windows){"powershell"}else{"sh"}},
            "code_mode_runtime":crate::code_mode::runtime_availability_for_timeout(timeout),
            "lsp":crate::coding::lsp::capabilities(),"dap":crate::coding::dap::capabilities(),
            "coding_access":"unavailable","paths":"workspace_relative","managed_shell":false,
            "managed_shell_profile":"workspace_unavailable","managed_shell_mode":mode,"managed_shell_schedule":null,
            "managed_shell_grant_scope":"current_chat",
            "managed_shell_requires_authorized_signed_instruction":true,"managed_read_only_shell":false}))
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

    pub(super) fn clear_pool_activity(&self,r:&Runtime,assignment:Option<&str>){
        self.4.lock().unwrap().remove(&pool_activity_key(&r.credential_hash,assignment));
    }

    pub(crate) fn begin_pool_wait(
        &self,run:&str,token:&str,assignment:&str,deadline:Instant,
    )->Result<WaitGuard>{
        self.begin_pool_wait_exact(run,token,Some(assignment),deadline)
    }

    pub(crate) fn begin_pool_wait_exact(
        &self,run:&str,token:&str,assignment:Option<&str>,deadline:Instant,
    )->Result<WaitGuard>{
        let db=self.0.lock().unwrap();
        let r=check_runtime(&db,run,token)?;
        if pool_assignment(&db,run)?.as_ref().map(|a|a.id.as_str())!=assignment{
            return Err("Assignment changed; check the current route".into());
        }
        let key=pool_activity_key(&r.credential_hash,assignment);
        let mut waiting=self.1.lock().unwrap();
        if waiting.contains_key(&key){return Err("Managed wait already active".into());}
        waiting.insert(key.clone(),deadline);
        self.clear_pool_activity(&r,assignment);
        self.2.notify_waiters();
        Ok(WaitGuard{waiting:self.1.clone(),token:key,notify:self.2.clone()})
    }

    pub(crate) fn reserved_historical_context(&self,run:&str,token:&str,assignment:&str)->Result<Value>{
        let db=self.0.lock().unwrap();let r=check_runtime(&db,run,token)?;let a=check_assignment(&db,&r,assignment)?;
        let mut q=db.prepare("SELECT m.id,m.text,c.reason FROM pool_slot_context c JOIN messages m ON m.id=c.message_id WHERE c.chat_id=?1 AND m.id<=?2 AND NOT EXISTS(SELECT 1 FROM pool_reservation_owner_tasks t WHERE t.message_id=m.id AND t.finished_at IS NOT NULL) AND NOT EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.message_id=m.id AND b.run_id=?3) AND EXISTS(SELECT 1 FROM pool_slot_reservations q JOIN pool_runs r ON r.slot=q.slot WHERE q.chat_id=c.chat_id AND r.id=?3) ORDER BY m.id DESC LIMIT 8").map_err(err)?;
        let mut rows=Vec::new();let mut bytes=0;
        for row in q.query_map(params![a.chat_id,a.after_id,run],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).map_err(err)?{let (id,text,reason)=row.map_err(err)?;bytes+=text.len();if !rows.is_empty()&&bytes>192*1024{break;}rows.push(serde_json::json!({"message_id":id,"text":text,"reason":reason,"effective_authority":false}));}
        rows.reverse();Ok(serde_json::json!(rows))
    }

    pub(crate) fn managed_inbox(
        &self,
        run: &str,
        token: &str,
        assignment: &str,
    ) -> Result<Vec<InboxEntry>> {
        self.managed_inbox_bounded(run,token,assignment,None,None)
    }

    pub(crate) fn managed_inbox_bounded(
        &self,run:&str,token:&str,assignment:&str,sidecar_limit:Option<usize>,exclude_message:Option<i64>,
    ) -> Result<Vec<InboxEntry>> {
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let r = check_runtime(&tx, run, token)?;
        let a = check_assignment(&tx, &r, assignment)?;
        let rows = {
            let mut rows = tx
                .prepare(
                    "SELECT m.id,m.text,coalesce(c.attachments,'[]'),i.info,coalesce(e.kind,'message'),e.revision,c.question_answer
                 FROM messages m LEFT JOIN message_composer c ON c.message_id=m.id
                 LEFT JOIN message_images i ON i.message_id=m.id
                 LEFT JOIN inbox_entries e ON e.message_id=m.id
                 LEFT JOIN agent_receipts r ON r.message_id=m.id
                 WHERE m.agent=?1 AND m.role='user' AND EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.assignment_id=?2 AND b.message_id=m.id) AND (coalesce(r.acknowledged,0)=0 AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=m.id AND d.superseded_by IS NOT NULL)) AND (?3 IS NULL OR m.id<>?3)
                 ORDER BY m.id LIMIT 8",
                )
                .map_err(err)?;
            rows.query_map(params![a.chat_id, a.id,exclude_message], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_,String>(4)?,
                    row.get::<_,Option<i64>>(5)?,
                    row.get::<_,Option<String>>(6)?,
                ))
            })
            .map_err(err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(err)?
        };
        let title_hint:Option<i64>=tx.query_row("SELECT min(m.id) FROM chat_title_suggestions t JOIN messages m ON m.agent=t.chat WHERE t.chat=?1 AND m.role='user'",[&a.chat_id],|r|r.get(0)).map_err(err)?;
        let mut out = Vec::new();
        let mut bytes = 0;
        let mut sidecar_bytes = 0usize;
        let mut newly_delivered = false;
        let lease = current_device_lease(&tx)?;
        let signer = self.3.signing.lock().unwrap();
        let now = approval::now();
        for (id,text,attachments,image,kind,revision,answer) in rows {
            let artifacts=Self::artifact_message_rows(&tx,&a.chat_id,id)?;
            bytes += text.len() + attachments.len() + image.as_ref().map_or(0, |i| i.len()) + answer.as_ref().map_or(0,|v|v.len())
                + artifacts.iter().map(|a|a.name.len()+a.mime.len()+a.sha256.len()+a.id.len()+96).sum::<usize>();
            if !out.is_empty() && bytes > 192 * 1024 {
                break;
            }
            let stable=Self::owner_message_scope_for_route(&tx,&a.chat_id,run,assignment,id)?.filter(|s|s.reservation_id.is_some());
            let entry=InboxEntry {
                owner_reservation_scope:stable.as_ref().map(|s|serde_json::json!({"reservation_id":s.reservation_id,"slot":s.slot,"profile_sha256":s.profile_sha256,"project_sha256":s.project_sha256,"execution_epoch":s.execution_epoch,"project_write_epoch":s.project_write_epoch})),
                chat_title_suggestion:(title_hint==Some(id)&&kind=="message").then_some("After accepting this first user message, set an informative short chat title with managed_set_chat_title; do not alter the signed message."),
                sender:match kind.as_str(){"message"=>"user","dot"=>"dot",_=>"runtime"},
                kind,
                owner_receipt_available: lease.as_ref().is_some_and(|(epoch,_)|
                    signer.device_receipt(epoch,assignment,id,now).is_some_and(|receipt| receipt.body.version==1 || stable.as_ref()==Some(&receipt.body.scope))),
                signature_present: Self::managed_signature_presence(&tx,id,revision.unwrap_or(0))?,
                id,
                revision,
                text,
                attachments: from_json(&attachments)?,
                artifacts,
                question_answer: answer.as_deref().map(from_json).transpose()?,
                image: image.as_deref().map(from_json).transpose()?,
            };
            if let Some(limit)=sidecar_limit {
                sidecar_bytes+=serde_json::to_vec(&entry).map_err(|e|e.to_string())?.len()+1;
                if sidecar_bytes>limit{break;}
            }
            newly_delivered |= tx.execute(
                "INSERT OR IGNORE INTO agent_receipts(message_id) VALUES(?1)",
                [id],
            ).map_err(err)?!=0;
            tx.execute("INSERT OR IGNORE INTO managed_signature_checks(message_id,run_id,assignment_id,revision)
                VALUES(?1,?2,?3,?4)",params![id,run,a.id,revision.unwrap_or(0)]).map_err(err)?;
            out.push(entry);
        }
        tx.commit().map_err(err)?;
        if newly_delivered{self.2.notify_waiters();}
        Ok(out)
    }

    fn managed_signature_presence(db:&Connection,mid:i64,revision:i64)->Result<Option<bool>>{
        let (signed,unsigned):(bool,bool)=db.query_row("SELECT
            EXISTS(SELECT 1 FROM steering_audit WHERE message_id=?1 AND event='owner_message.signed' AND revision=?2),
            EXISTS(SELECT 1 FROM steering_audit WHERE message_id=?1 AND event='owner_message.unsigned')",
            params![mid,revision],|row|Ok((row.get(0)?,row.get(1)?))).map_err(err)?;
        Ok(if signed{Some(true)}else if unsigned{Some(false)}else{None})
    }

    pub(crate) fn report_signature_check(
        &self,run:&str,token:&str,assignment:&str,mid:i64,revision:i64,next:&str,
    )->Result<Vec<i64>>{
        if !matches!(next,"checking"|"verified"|"unsigned"|"failed"|"unavailable"){return Err("Unknown signature check state".into());}
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction().map_err(err)?;
        let r=check_runtime(&tx,run,token)?;
        let a=check_assignment(&tx,&r,assignment)?;
        let current=tx.query_row("SELECT c.state FROM managed_signature_checks c
            JOIN messages m ON m.id=c.message_id JOIN agent_receipts receipt ON receipt.message_id=m.id
            LEFT JOIN inbox_entries e ON e.message_id=m.id
            WHERE c.message_id=?1 AND c.run_id=?2 AND c.assignment_id=?3 AND c.revision=?4
              AND coalesce(e.revision,0)=c.revision AND m.role='user' AND m.agent=?5 AND EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.assignment_id=?3 AND b.message_id=m.id AND b.run_id=?2)
              AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=m.id AND d.superseded_by IS NOT NULL)
              AND NOT EXISTS(SELECT 1 FROM pool_effective_owner_routes o WHERE o.message_id=m.id
                AND (o.run_id!=c.run_id OR o.assignment_id!=c.assignment_id))
              ",
            params![mid,run,a.id,revision,a.chat_id],|row|row.get::<_,Option<String>>(0))
            .optional().map_err(err)?.ok_or("Signature check requires the exact delivered message and revision")?;
        if next=="verified"&&tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_reservation_owner_tasks WHERE message_id=?1)",[mid],|r|r.get::<_,bool>(0)).map_err(err)? {
            let scope=Self::owner_message_scope_for_route(&tx,&a.chat_id,run,assignment,mid)?.ok_or("Reservation scope changed; owner receipt is no longer current")?;
            let available=current_device_lease(&tx)?.is_some_and(|(epoch,_)|self.3.signing.lock().unwrap().device_receipt(&epoch,assignment,mid,approval::now()).is_some_and(|r|r.body.version==2&&r.body.scope==scope));
            if !available{return Err("Reservation owner receipt is unavailable or expired".into());}
        }
        if current.as_deref()==Some(next) {
            if matches!(next,"verified"|"unsigned") {
                let accepted=tx.query_row("SELECT acknowledged FROM agent_receipts WHERE message_id=?1",[mid],|row|row.get::<_,bool>(0)).map_err(err)?;
                if !accepted {Self::accept_delivered_message(&tx,&r,&a,run,mid)?;}
                let settled=if next=="verified"&&r.role==pool::WORKER{self.supersede_recovery_messages(&tx,&a.chat_id,run,&a.id,mid)?}else{vec![]};
                tx.commit().map_err(err)?;self.2.notify_waiters();return Ok(settled);
            }
            return Ok(vec![]);
        }
        if (next=="checking" && !matches!(current.as_deref(),None|Some("failed"|"unavailable")))
            || (next!="checking" && current.as_deref()!=Some("checking")){
            return Err("Invalid signature check transition; report checking before an outcome".into());
        }
        if next=="verified"&&tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_recovery_messages
            WHERE message_id=?1 AND run_id=?2 AND assignment_id=?3 AND revision=?4 AND superseded_by IS NULL)",
            params![mid,run,a.id,revision],|r|r.get::<_,bool>(0)).map_err(err)?{
            let available=current_device_lease(&tx)?.is_some_and(|(epoch,_)|
                self.3.signing.lock().unwrap().device_receipt(&epoch,&a.id,mid,approval::now()).is_some());
            if !available{return Err("Historical recovery signature receipt unavailable; report unavailable, then verify a fresh owner instruction".into());}
        }
        let present=Self::managed_signature_presence(&tx,mid,revision)?;
        if next=="verified"&&present!=Some(true) || next=="unsigned"&&present!=Some(false){
            return Err("Reported result does not match recorded signature presence".into());
        }
        tx.execute("UPDATE managed_signature_checks SET state=?1 WHERE message_id=?2 AND run_id=?3 AND assignment_id=?4 AND revision=?5",
            params![next,mid,run,a.id,revision]).map_err(err)?;
        if matches!(next,"verified"|"unsigned") {
            Self::accept_delivered_message(&tx,&r,&a,run,mid)?;
        }
        let settled=if next=="verified"&&r.role==pool::WORKER{self.supersede_recovery_messages(&tx,&a.chat_id,run,&a.id,mid)?}else{vec![]};
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(settled)
    }

    #[cfg(test)]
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
        Self::accept_delivered_message(&tx,&r,&a,run,mid)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }

    fn accept_delivered_message(tx:&Connection,r:&Runtime, a:&pool::Assignment,run:&str,mid:i64)->Result<()> {
        let n = tx
            .execute(
                "UPDATE agent_receipts SET acknowledged=1 WHERE message_id=?1 AND EXISTS(
                 SELECT 1 FROM pool_assignment_inbox_members WHERE message_id=?1 AND chat_id=?2 AND assignment_id=?3)",
                params![mid, a.chat_id, a.id],
            )
            .map_err(err)?;
        if n == 0 {
            return Err("Message was not delivered to this assignment".into());
        }
        let from_owner=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_effective_owner_routes
            WHERE message_id=?1 AND assignment_id=?2 AND run_id=?3 AND source='desktop')",
            params![mid,a.id,run],|r|r.get::<_,bool>(0)).map_err(err)?;
        if from_owner {
            tx.execute("UPDATE pool_reservation_owner_tasks SET first_accepted_assignment=coalesce(first_accepted_assignment,?2) WHERE message_id=?1 AND assignment_id=?2",params![mid,a.id]).map_err(err)?;
            if r.role==pool::WORKER {control::claim_task(tx,run,mid)?;}
            Self::claim_agent_pass(tx,a,run,mid)?;
        }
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
        self.send_pool_composed(run, token, assignment, text, request_id, kind, None)
    }

    pub(crate) fn send_pool_composed(
        &self,
        run: &str,
        token: &str,
        assignment: &str,
        text: &str,
        request_id: &str,
        kind: &str,
        document: Option<&DocumentPayload>,
    ) -> Result<i64> {
        self.send_pool_composed_bound(run,token,assignment,text,request_id,kind,document,None)
            .map(|r|r.0)
    }

    pub(crate) fn send_pool_composed_bound(
        &self,run:&str,token:&str,assignment:&str,text:&str,request_id:&str,kind:&str,
        document:Option<&DocumentPayload>,reply_to:Option<i64>,
    )->Result<(i64,Option<i64>)>{
        self.send_pool_composed_bound_with_artifacts(run,token,assignment,text,request_id,kind,document,reply_to,&[])
    }

    pub(crate) fn send_pool_composed_bound_with_artifacts(
        &self,run:&str,token:&str,assignment:&str,text:&str,request_id:&str,kind:&str,
        document:Option<&DocumentPayload>,reply_to:Option<i64>,artifact_ids:&[String],
    )->Result<(i64,Option<i64>)>{
        self.send_pool_message_referenced(run,token,assignment,text,request_id,kind,document,reply_to,None,artifact_ids)
    }

    pub(crate) fn send_pool_message_referenced(
        &self,run:&str,token:&str,assignment:&str,text:&str,request_id:&str,kind:&str,
        document:Option<&DocumentPayload>,reply_to:Option<i64>,reference:Option<(i64,i64)>,artifact_ids:&[String],
    )->Result<(i64,Option<i64>)>{
        if reply_to.is_some() && kind!="final" {
            return Err("reply_to_message_id is only valid for a final Worker reply".into());
        }
        if !matches!(kind, "final" | "intermediate") {
            return Err("Invalid message kind".into());
        }
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let r = check_runtime(&tx, run, token)?;
        if request_id.is_empty() || request_id.len() > 128 {
            return Err("Invalid request_id".into());
        }
        let key = format!("pool:{}", hashed(&format!("{assignment}\0{request_id}")));
        let a = match check_assignment(&tx,&r,assignment) {
            Ok(a)=>a,
            Err(e)=>{
                // An uncertain final may be retried after automatic release.
                // Only replay an existing exact receipt; no transcript, token,
                // new reply, or write authority is returned for the old chat.
                if kind!="final" || control::finished_task_lease(&tx,run,assignment)?.is_none() {return Err(e);}
                let Some((mid,chat,original,asked,done))=tx.query_row(
                    "SELECT m.id,m.agent,m.text,f.requested_through,f.finished_through
                     FROM messages m JOIN pool_message_origin o ON o.message_id=m.id
                     JOIN pool_final_references f ON f.message_id=m.id
                     WHERE m.request_id=?1 AND o.run_id=?2 AND o.assignment_id=?3
                       AND o.source='managed_mcp' AND m.role='agent'",
                    params![key,run,assignment],|row|Ok((row.get::<_,i64>(0)?,row.get::<_,String>(1)?,
                        row.get::<_,String>(2)?,row.get::<_,Option<i64>>(3)?,row.get::<_,Option<i64>>(4)?)),
                ).optional().map_err(err)? else{return Err(e);};
                if original!=text || asked!=reply_to {return Err("request_id collision (completed reply)".into());}
                Self::persist_message_reply_reference(&tx,mid,reference,true)?;
                Self::persist_pool_document(&tx,&chat,mid,document,true)?;
                Self::persist_reply_artifacts(&tx,&chat,mid,run,assignment,artifact_ids,true)?;
                tx.commit().map_err(err)?;
                return Ok((mid,done));
            }
        };
        // Managed messages may refer only to items visible within this assignment.
        // Diff and image handle references from a previous assignment are not granted here.
        if !crate::message_format::diff_references(text).is_empty()
            || !crate::message_format::attachment_references(text).is_empty()
        {
            return Err(
                "Managed replies cannot reuse existing chat attachment or diff handles".into(),
            );
        }
        if let Some((target,revision))=reference {
            let visible:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM messages m
                JOIN agent_receipts receipt ON receipt.message_id=m.id
                JOIN managed_signature_checks c ON c.message_id=m.id AND c.run_id=?2 AND c.assignment_id=?3
                LEFT JOIN inbox_entries e ON e.message_id=m.id
                WHERE m.id=?1 AND m.agent=?4 AND m.role='user' AND EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.assignment_id=?3 AND b.message_id=m.id AND b.run_id=?2)
                  AND c.revision=?5 AND coalesce(e.revision,0)=c.revision
                  AND NOT EXISTS(SELECT 1 FROM pool_effective_owner_routes o WHERE o.message_id=m.id
                    AND (o.run_id!=c.run_id OR o.assignment_id!=c.assignment_id))
                  )",
                params![target,run,a.id,a.chat_id,revision],|r|r.get(0)).map_err(err)?;
            if !visible{return Err("Reply reference requires an exact delivered message and revision in this assignment".into());}
        }
        let mid = Self::append(&tx, &a.chat_id, "agent", text, &key)?;
        let prior_kind = tx
            .query_row(
                "SELECT kind FROM message_kinds WHERE message_id=?1",
                [mid],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(err)?;
        let existed = prior_kind.is_some();
        if let Some(prior) = prior_kind {
            if prior != kind {
                return Err("request_id collision (message kind)".into());
            }
        } else {
            Self::guard_managed_artifact_images(&tx,&a.chat_id,run,assignment,text)?;
            tx.execute(
                "INSERT INTO message_kinds(message_id,kind) VALUES(?1,?2)",
                params![mid, kind],
            )
            .map_err(err)?;
            Self::pool_message_origin(&tx, mid, &r, &a, "managed_mcp")?;
        }
        Self::persist_message_reply_reference(&tx,mid,reference,existed)?;
        Self::persist_pool_document(&tx,&a.chat_id,mid,document,existed)?;
        Self::persist_reply_artifacts(&tx,&a.chat_id,mid,run,assignment,artifact_ids,existed)?;
        let finished=if kind=="final" {
            if existed {
                let prior:Option<(Option<i64>,Option<i64>)>=tx.query_row(
                    "SELECT requested_through,finished_through FROM pool_final_references WHERE message_id=?1",
                    [mid],|r|Ok((r.get(0)?,r.get(1)?)),
                ).optional().map_err(err)?;
                let (asked,done)=prior.unwrap_or((None,None));
                if asked!=reply_to{return Err("request_id collision (final reply target)".into());}
                done
            } else {
                let done=if r.role==pool::WORKER {
                    control::finish_through(&tx,run,&a,reply_to,reply_to.is_none(),Some(mid))?
                }else if reply_to.is_some(){return Err("Only a Worker can finish a task".into());}
                else{Self::finish_agent_pass(&tx,&a,run,None,Some(mid))?;None};
                if reply_to.is_none()&&done.is_none(){Self::finish_standalone_agent_pass(&tx,&a,run,mid)?;}
                tx.execute("INSERT INTO pool_final_references(message_id,requested_through,finished_through)
                    VALUES(?1,?2,?3)",params![mid,reply_to,done]).map_err(err)?;
                done
            }
        }else{
            if !existed{Self::append_agent_pass_row(&tx,&a,run,mid)?;}
            None
        };
        tx.commit().map_err(err)?;
        self.bump_agent_pass_generation();
        if kind=="final"&&!existed {self.clear_pool_activity(&r,Some(assignment));self.3.plan_generation.fetch_add(1,std::sync::atomic::Ordering::AcqRel);}
        self.2.notify_waiters();
        Ok((mid,finished))
    }

    /// Resolve a retry against this exact run, never against a newer
    /// assignment merely because it now owns the same MCP session.
    pub(crate) fn bound_reply_assignment(&self,run:&str,token:&str,request_id:&str)->Result<Option<String>>{
        if request_id.is_empty()||request_id.len()>128{return Err("Invalid request_id".into());}
        let db=self.0.lock().unwrap();
        check_runtime(&db,run,token)?;
        let mut q=db.prepare("SELECT id FROM pool_assignments WHERE run_id=?1 ORDER BY rowid DESC").map_err(err)?;
        let rows=q.query_map([run],|r|r.get::<_,String>(0)).map_err(err)?;
        for id in rows {
            let id=id.map_err(err)?;
            let key=format!("pool:{}",hashed(&format!("{id}\0{request_id}")));
            if db.query_row("SELECT EXISTS(SELECT 1 FROM messages m JOIN pool_message_origin o ON o.message_id=m.id
                WHERE m.request_id=?1 AND o.run_id=?2 AND o.assignment_id=?3 AND o.source='managed_mcp')",
                params![key,run,id],|r|r.get::<_,bool>(0)).map_err(err)? {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    fn persist_message_reply_reference(db:&Connection,mid:i64,reference:Option<(i64,i64)>,existed:bool)->Result<()> {
        if existed {
            let prior:Option<(i64,i64)>=db.query_row("SELECT target_message_id,target_revision FROM pool_reply_references WHERE message_id=?1",[mid],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)?;
            if prior!=reference{return Err("request_id collision (reply reference)".into());}
        }else if let Some((target,revision))=reference {
            db.execute("INSERT INTO pool_reply_references(message_id,target_message_id,target_revision) VALUES(?1,?2,?3)",params![mid,target,revision]).map_err(err)?;
        }
        Ok(())
    }

    pub(super) fn check_pool_outbound(
        db: &Connection,
        chat: &str,
        expected: Option<&str>,
    ) -> Result<()> {
        Self::check_pool_route(db,chat,expected,true)
    }

    // Presence is for new dispatch, not an already recorded queued operation.
    // All durable route/lifecycle/lease checks below apply to both.
    fn check_pool_route(db:&Connection,chat:&str,expected:Option<&str>,require_presence:bool)->Result<()> {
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
                   AND r.phase='connected' AND r.lease_expires_at>?3
                   AND ((r.role='worker' AND NOT EXISTS(SELECT 1 FROM pool_leader_chat WHERE chat_id=p.chat_id))
                     OR (r.role='leader' AND EXISTS(SELECT 1 FROM pool_leader_chat WHERE chat_id=p.chat_id)))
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
            Some(last) if require_presence && last.is_none_or(|t| at - t > pool::HEARTBEAT_SECONDS) => {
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
        if source=="managed_proxy"{Self::append_agent_pass_row(db,a,&r.run_id,mid)?;}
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
        let row: (String, String) = db
            .query_row(
                "SELECT i.info,i.object_digest FROM message_images i JOIN messages m ON m.id=i.message_id
             WHERE m.id=?1 AND m.agent=?2 AND m.role='user' AND EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.assignment_id=?3 AND b.message_id=m.id)
               AND EXISTS(SELECT 1 FROM agent_receipts a WHERE a.message_id=m.id)
               AND (NOT EXISTS(SELECT 1 FROM pool_reservation_owner_tasks t WHERE t.message_id=m.id) OR EXISTS(SELECT 1 FROM managed_signature_checks sc JOIN inbox_entries e ON e.message_id=sc.message_id AND e.revision=sc.revision WHERE sc.message_id=m.id AND sc.assignment_id=?3))",
                params![mid, a.chat_id, a.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)?
            .ok_or("Image was not delivered to this assignment")?;
        Store::read_legacy_image_object(&db,&row.0,&row.1)
    }
}

pub(super) struct ManagedProxyScope<'a> {
    pub run: &'a str,
    pub token: &'a str,
    pub assignment: &'a str,
    pub owner_message: Option<i64>,
    pub patch_link: Option<&'a crate::patchable::Link>,
}

pub(super) fn current_device_lease(db: &Connection) -> Result<Option<(String, i64)>> {
    let Some(pin) = Store::read_pin(db)? else {
        return Ok(None);
    };
    db.query_row(
        "SELECT epoch,expires_at FROM pool_device_lease WHERE singleton=1 AND fingerprint=?1 AND expires_at>?2",
        params![pin.fingerprint(),now()],|r|Ok((r.get(0)?,r.get(1)?)),
    ).optional().map_err(err)
}

pub(super) const NO_MANAGED_WORKSPACE: &str =
    "No authorized working folder is available to Agent Chat managed tools. A project selection is optional. This server cannot inherit the caller native executor workspace or permission policy.";

pub(super) struct ManagedWorkspace {
    pub root: String,
    pub source: &'static str,
}

fn coding_workspace(db:&Connection,assignment:&str,chat:&str,mutation:bool)->Result<ManagedWorkspace>{
    coding_workspace_admission(db,assignment,chat,mutation,true)
}
fn coding_workspace_admission(db:&Connection,assignment:&str,chat:&str,mutation:bool,require_presence:bool)->Result<ManagedWorkspace>{
    Store::check_pool_route(db,chat,Some(assignment),require_presence)?;
    let live:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pool_assignments a JOIN pool_runs r ON r.id=a.run_id
        WHERE a.id=?1 AND a.chat_id=?2 AND a.ended_at IS NULL AND r.phase='connected' AND r.role='worker' AND r.lease_expires_at>?3)",
        params![assignment,chat,now()],|row|row.get(0)).map_err(err)?;
    if !live{return Err("Coding tools require an active worker assignment".into())}
    let workspace=Store::managed_workspace_db(db,chat,Some(assignment))?.ok_or(NO_MANAGED_WORKSPACE)?;
    check_pool_read_admission(db,assignment,chat,&workspace.root,require_presence)?;
    if mutation && Store::managed_workspace_write_policy(db,&workspace)?.0 {
        return Err("The owner has disabled writes for this project, including shell commands".into())
    }
    Ok(workspace)
}

impl Store {
    pub(super) fn coding_cwd(db:&Connection,chat:&str)->Result<ManagedWorkspace>{
        Self::managed_workspace_db(db,chat,None)?.ok_or(NO_MANAGED_WORKSPACE.into())
    }
    /// Resolve a semantic project separately from the authorized managed
    /// working directory. The latter remains the signed/Code Mode route.
    /// Full default-workspace host execution may address a local project,
    /// but a selected or owner-enrolled scope never broadens by this tool.
    pub(super) fn resolve_lsp_project(workspace:&ManagedWorkspace,project:Option<&str>)->Result<std::path::PathBuf>{
        let base=Path::new(&workspace.root);
        let requested=match project {
            None if workspace.source=="selected_project"=>base.to_path_buf(),
            None=>return Err("LSP project required: supply an explicit project directory or select a chat project".into()),
            Some(value)=>{
                if value.is_empty()||value.len()>1024||value.chars().any(|c|c.is_control()) {
                    return Err("Invalid LSP project directory".into());
                }
                let path=Path::new(value);
                if path.is_absolute(){
                    if path.components().any(|c|matches!(c,std::path::Component::ParentDir)){
                        return Err("LSP project must not contain parent traversal".into());
                    }
                    path.to_path_buf()
                }else if value=="."{
                    base.to_path_buf()
                }else{
                    crate::managed_path::relative_source(value)?;
                    base.join(path)
                }
            }
        };
        #[cfg(windows)]
        if !matches!(requested.components().next(),Some(std::path::Component::Prefix(prefix))
            if matches!(prefix.kind(),std::path::Prefix::Disk(_))){
            return Err("LSP project must use an ordinary absolute local drive path".into());
        }
        // Do not let canonicalization hide links in the requested traversal.
        // This is the same local directory restriction as enrolled workspaces.
        for part in requested.ancestors(){
            let meta=std::fs::symlink_metadata(part).map_err(|_|"LSP project directory unavailable")?;
            if !meta.is_dir()||crate::managed_path::is_link(&meta){
                return Err("LSP project may not include a link or redirected directory".into());
            }
        }
        let target=crate::project_context::canonical_directory(&requested)
            .map_err(|_|"LSP project is not a canonical local directory")?;
        Self::validate_enrolled_workspace(&target)
            .map_err(|_|"LSP project is outside supported local working directories")?;
        let within=crate::managed_path::path_contains(base,&target);
        if workspace.source!="default_workspace"&&!within{
            return Err("ACCESS_DENIED: LSP project must remain within the selected or owner-enrolled workspace".into());
        }
        if within&&target!=base{
            let relative=if let Ok(rel)=target.strip_prefix(base){
                rel.to_string_lossy().replace('\\',"/")
            }else{
                return Err("ACCESS_DENIED: LSP project must be a canonical workspace descendant".into());
            };
            crate::managed_path::relative_source(&relative)?;
        }
        Ok(target)
    }

    /// The analyzer can cause build-side effects. Check *all* overlapping
    /// project policies, even if its own chat selected a different working
    /// directory. A block/unblock advances the epoch of already admitted work.
    pub(super) fn lsp_target_epoch(db:&Connection,target:&Path)->Result<i64>{
        let project=ManagedWorkspace{root:target.to_str().ok_or("LSP project is not UTF-8")?.to_owned(),source:"lsp_project"};
        let (blocked,epoch)=Self::managed_workspace_write_policy(db,&project)?;
        if blocked{return Err("ACCESS_DENIED: LSP project overlaps an owner write-blocked project".into());}
        Ok(epoch)
    }

    pub(crate) fn managed_shell_timeout_for_route(&self,run:&str,token:&str,assignment:&str)->Result<u64>{
        let db=self.0.lock().unwrap();
        let runtime=check_runtime(&db,run,token)?;
        check_assignment(&db,&runtime,assignment)?;
        Self::managed_shell_timeout_seconds(&db)
    }

    fn check_coding_tool_admission(db:&Connection,chat:&str,assignment:&str,workspace:&ManagedWorkspace,tool:&crate::coding::Tool,pending_allowed:bool)->Result<()> {
        use crate::coding::Tool;
        if let Tool::ExecCommand{cmd,timeout_seconds,..}=tool {
            crate::terminal::validate_managed(cmd,*timeout_seconds)?;
            let limit=Self::managed_shell_timeout_seconds(db)?;
            if limit!=0&&(*timeout_seconds==0||*timeout_seconds>limit){return Err(format!("Requested command timeout exceeds the application owner-set limit ({limit} seconds). Owner UI: Settings > Access > Command timeout."));}
        }
        if let Tool::Lsp{server,project,queries,timeout_seconds}=tool {
            if project.is_none()&&workspace.source!="selected_project"{
                return Err("LSP project required: supply an explicit project directory or select a chat project".into());
            }
            crate::coding::lsp::validate(*server,queries)?;
            let limit=Self::managed_shell_timeout_seconds(db)?;
            if *timeout_seconds==0||*timeout_seconds>120||(limit!=0&&*timeout_seconds>limit){return Err("LSP timeout exceeds allowed limit".into());}
            if !cfg!(all(windows,feature="desktop"))||Self::managed_host_profile_kind(db,chat)?!="full"{
                // Language servers can launch build tools; Restricted is not
                // implicitly promoted and typed file navigation remains distinct.
                return Err("ACCESS_DENIED: LSP requires the owner-selected Windows Full profile".into());
            }
            if !Self::has_managed_host_access(db,chat,assignment,workspace)?{
                return Err("ACCESS_DENIED: LSP host profile or assignment unavailable".into());
            }
            let target=Self::resolve_lsp_project(workspace,project.as_deref())?;
            if !pending_allowed && project.as_deref()!=target.to_str(){
                return Err("ACCESS_DENIED: admitted LSP project changed".into());
            }
            Self::lsp_target_epoch(db,&target)?;
        }
        if let Tool::Dap{project,action,timeout_seconds,wait_ms,max_session_seconds}=tool {
            crate::coding::dap::validate(action)?;
            let limit=Self::managed_shell_timeout_seconds(db)?;
            if (pending_allowed&&*max_session_seconds!=limit)||*timeout_seconds==0||*timeout_seconds>120||*wait_ms>30000||*wait_ms>=timeout_seconds*1000||(limit!=0&&*timeout_seconds>limit){
                return Err("DAP timeout/wait exceeds allowed limit".into());
            }
            if !cfg!(all(windows,feature="desktop"))||Self::managed_host_profile_kind(db,chat)?!="full"||
                !Self::has_managed_host_access(db,chat,assignment,workspace)?{
                return Err("ACCESS_DENIED: DAP requires the owner-selected Windows Full profile".into());
            }
            let target=Self::resolve_lsp_project(workspace,project.as_deref())?;
            if !pending_allowed && project.as_deref()!=target.to_str(){return Err("ACCESS_DENIED: admitted DAP project changed".into());}
            Self::lsp_target_epoch(db,&target)?;
        }
        match tool {
            Tool::ExecCommand{..} if pending_allowed && Self::managed_host_profile_status(db,chat,Some(workspace))?=="isolation_pending"=>Ok(()),
            Tool::ExecCommand{..} if !Self::has_managed_host_access(db,chat,assignment,workspace)?=>
                Err(match Self::managed_host_profile_status(db,chat,Some(workspace))? {
                    "isolation_scope_unavailable"=>"ACCESS_DENIED: Restricted commands use the app workspace, not a selected project or another folder. Use scoped file tools in this folder, or move the chat to standalone chats to run in the app workspace.".into(),
                    state=>format!("ACCESS_DENIED: Command isolation is not ready ({state}). Check the composer access control > Access level."),
                }),
            Tool::Mcp{..} if !Self::has_managed_host_access(db,chat,assignment,workspace)?||Self::managed_host_profile_kind(db,chat)?=="restricted"=>
                Err("ACCESS_DENIED: External MCP effects are not part of the AppContainer command profile.".into()),
            Tool::ApplyPatch{..}=>Err("ACCESS_DENIED: use the signed managed patch route".into()),
            _=>Ok(()),
        }
    }
    #[cfg(test)]
    pub(crate) fn fixture_bridge_home(&self,home:std::path::PathBuf){
        assert_eq!(self.0.lock().unwrap().path(),Some(""));
        *self.3.bridge.home.lock().unwrap()=Some(home);
    }
    pub(crate) fn begin_code_observation(
        &self, run:&str, token:&str, assignment:&str, cell_id:&str, code:&str,
        scope:&(i64,i64,String),
    )->Result<i64>{
        self.begin_code_observation_patched(run,token,assignment,cell_id,code,scope,None,None)
    }
    fn code_request_key(assignment:&str,key:&str)->String{format!("code-request:{}",hashed(&format!("{assignment}\0{key}")))}
    pub(crate) fn code_receipt_by_request(&self,run:&str,token:&str,assignment:&str,key:&str,code:&str,link:Option<&crate::patchable::Link>)->Result<Option<(i64,crate::local_tool::Call)>>{
        let db=self.0.lock().unwrap();let r=check_runtime(&db,run,token)?;let a=check_assignment(&db,&r,assignment)?;
        let key=Self::code_request_key(assignment,key);
        let row:Option<(i64,String,String)>=db.query_row("SELECT m.id,m.text,c.source FROM messages m JOIN proxy_code_sources c ON c.message_id=m.id JOIN pool_message_origin o ON o.message_id=m.id WHERE m.agent=?1 AND m.request_id=?2 AND m.role='tool' AND o.run_id=?3 AND o.assignment_id=?4 AND o.source='managed_proxy'",params![a.chat_id,key,run,a.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(err)?;
        let Some((mid,_raw,source))=row else{return Ok(None)};
        if source!=code||Self::stored_patch_link(&db,mid)?.as_ref()!=link{return Err("Cell request_id collision".into());}
        Ok(Some((mid,Self::pool_read_result_db(&db,run,token,assignment,mid)?)))
    }
    pub(crate) fn begin_code_observation_patched(&self,run:&str,token:&str,assignment:&str,cell_id:&str,code:&str,scope:&(i64,i64,String),request_id:Option<&str>,link:Option<&crate::patchable::Link>)->Result<i64>{
        use crate::local_tool::{Call,Operation};
        let mut conn=self.0.lock().unwrap();
        let db=conn.transaction().map_err(err)?;
        self.require_app_running()?;
        let r=check_runtime(&db,run,token)?;
        let a=check_assignment(&db,&r,assignment)?;
        if &self.code_scope_db(&db,&a)?!=scope {
            return Err("STEERING_REQUIRED: Code Mode scope changed before start".into());
        }
        if code.len()>crate::code_mode::MAX_SOURCE{return Err("Code Mode source exceeds request budget".into());}
        if let Some(link)=link{Self::verify_patch_link_db(&db,run,token,assignment,link)?;}
        let key=request_id.map(|k|Self::code_request_key(assignment,k)).unwrap_or_else(||format!("code-cell:{cell_id}"));
        let owner_timeout=Self::managed_shell_timeout_seconds(&db)?;
        let lease:i64=db.query_row("SELECT lease_expires_at FROM pool_runs WHERE id=?1",[run],|r|r.get(0)).map_err(err)?;
        let expires_at=if owner_timeout==0{lease as u64}else{(now() as u64).saturating_add(owner_timeout).min(lease as u64)};
        crate::file_io::require_space(&super::artifact_store::object_root(&db)?,code.len() as u64+4096)?;
        let call=Call{operation:Operation::CodeMode{cell_id:cell_id.to_owned(),code_bytes:code.len()},
            root:scope.2.clone(),status:"running".into(),expires_at,
            stdout:String::new(),stderr:String::new(),exit_code:None,elapsed_ms:Some(0),
            output:None,cancel_requested:false,trace:None,diagnostics:vec![]};
        let mid=Self::append(&db,&a.chat_id,"tool",&json(&call)?,&key)?;
        db.execute("INSERT INTO proxy_code_sources(message_id,source) VALUES(?1,?2)",params![mid,code]).map_err(err)?;
        let route:String=db.query_row("SELECT session FROM agents WHERE id=?1",[&a.chat_id],|row|row.get(0)).map_err(err)?;
        db.execute("INSERT INTO proxy_calls(message_id,session_id,status,expires) VALUES(?1,?2,'running',?3)",
            params![mid,approval::session_id(&route),call.expires_at as i64]).map_err(err)?;
        Self::pool_message_origin(&db,mid,&r,&a,"managed_proxy")?;
        if let Some(link)=link{Self::record_patch_link(&db,mid,link)?;}
        audit(&db,run,PoolActivity{event:"coding.cell_started",source:"managed_proxy",
            assignment:Some(assignment),chat:Some(&a.chat_id),detail:cell_id})?;
        db.commit().map_err(err)?;
        drop(conn);
        self.2.notify_waiters();
        Ok(mid)
    }
    /// The actual local supervisor is the only publisher. All updates address
    /// the pre-existing scoped receipt; late output never resurrects a settled row.
    pub(crate) fn publish_code_observation(
        &self, mid:i64, cell_id:&str, stdout:String, elapsed_ms:u64, outcome:Option<(&str,Option<String>)>,
    )->Result<()>{
        self.publish_code_observation_with_eligibility(mid,cell_id,stdout,elapsed_ms,outcome,None)
    }
    pub(crate) fn publish_code_observation_with_eligibility(&self,mid:i64,cell_id:&str,stdout:String,elapsed_ms:u64,outcome:Option<(&str,Option<String>)>,eligible_operations:Option<&[i64]>)->Result<()>{
        use crate::local_tool::{Call,Operation};
        let mut conn=self.0.lock().unwrap();
        let db=conn.transaction().map_err(err)?;
        let row:Option<(String,String,String,String)>=db.query_row(
            "SELECT m.text,m.agent,o.run_id,o.assignment_id FROM messages m
              JOIN proxy_calls p ON p.message_id=m.id AND p.status='running'
              JOIN pool_message_origin o ON o.message_id=m.id AND o.source='managed_proxy'
              WHERE m.id=?1",[mid],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))
            .optional().map_err(err)?;
        let Some((raw,chat,run,assignment))=row else{return Ok(())};
        let mut call:Call=from_json(&raw)?;
        if !matches!(&call.operation,Operation::CodeMode{cell_id:id,..} if id==cell_id) {
            return Err("Code Mode receipt identity changed".into());
        }
        call.stdout=stdout;
        call.elapsed_ms=Some(elapsed_ms);
        if let Some((status,error))=outcome {
            call.status=match status {
                "completed"=>"succeeded","interrupted"=>"interrupted",
                "terminated"=>"cancelled",_=>"failed",
            }.into();
            call.stderr=error.unwrap_or_default();
            if matches!(call.status.as_str(),"succeeded"|"failed") && let Some(operations)=eligible_operations {
                // The runtime saw a normal terminal event, no unawaited jobs
                // and no uncertain tool result. Verify every observed operation
                // still has a known terminal outcome in the same assignment.
                let mut known=true;
                for child in operations {
                    let raw:Option<String>=db.query_row("SELECT m.text FROM messages m JOIN proxy_calls p ON p.message_id=m.id JOIN pool_message_origin o ON o.message_id=m.id WHERE m.id=?1 AND o.run_id=?2 AND o.assignment_id=?3 AND o.source='managed_proxy'",params![child,run,assignment],|r|r.get(0)).optional().map_err(err)?;
                    if raw.as_deref().map(from_json::<Call>).transpose()?.is_none_or(|c|!Self::known_patch_effect(&c)){known=false;break;}
                }
                if known{db.execute("INSERT INTO pool_code_replay_safe(operation_id) VALUES(?1)",[mid]).map_err(err)?;}
            }
            audit(&db,&run,PoolActivity{event:"coding.cell_settled",source:"managed_proxy",
                assignment:Some(&assignment),chat:Some(&chat),detail:&call.status})?;
        }
        Self::set_proxy(&db,mid,&call)?;
        db.commit().map_err(err)?;
        drop(conn);
        self.2.notify_waiters();
        Ok(())
    }
    pub(crate) fn code_cells(&self)->&crate::code_mode::Cells{&self.3.cells}
    fn code_scope_db(&self,db:&Connection,a:&Assignment)->Result<(i64,i64,String)>{
        if !self.3.desktop{return Err("Code Mode requires AgentChat Desktop".into())}
        let workspace=coding_workspace(db,&a.id,&a.chat_id,false)?;
        #[cfg(all(debug_assertions,feature="desktop"))]
        if self.3.harness.get().is_some_and(|(root,_,_)| Path::new(&workspace.root)!=root) {
            return Err("Code Mode is limited to this fixture workspace".into());
        }
        Ok((Self::pool_mutation_revision(db,&a.chat_id,&a.id)?,Self::execution_access_db(db,&a.chat_id)?.epoch,workspace.root))
    }
    pub(crate) fn code_scope(&self,run:&str,token:&str,assignment:&str)->Result<(i64,i64,String)>{
        self.require_app_running()?;
        let db=self.0.lock().unwrap();
        let r=check_runtime(&db,run,token)?;
        let a=check_assignment(&db,&r,assignment)?;
        self.code_scope_db(&db,&a)
    }
    /// Publishing a local file is a scoped read followed by a chat write, not
    /// a grant to read arbitrary Full-host paths. Reuse the exact managed
    /// workspace and steering/epoch fence, and retain the checked file handle.
    pub(super) fn open_managed_artifact_source(
        &self,run:&str,token:&str,assignment:&str,path:&Path,
    )->Result<(std::fs::File,(i64,i64,String,bool),std::path::PathBuf)>{
        let source=path.to_str().ok_or("Artifact source must be a UTF-8 local path")?;
        if source.is_empty()||source.len()>1024||source.chars().any(|c|c.is_control()){return Err("Invalid artifact source path".into());}
        let db=self.0.lock().unwrap();
        let scope=self.managed_artifact_source_scope_db(&db,run,token,assignment)?;
        let workspace=Path::new(&scope.2);
        let external=path.is_absolute()&&!crate::managed_path::path_contains(workspace,path);
        let target=if external{
            self.check_full_artifact_source_db(&db,run,token,assignment)?;
            // Full without a bound project already admits local host paths.
            // Still protect file-only reads: no devices, links, system roots,
            // account/credential locations, traversal or noncanonical aliases.
            #[cfg(windows)]
            if !matches!(path.components().next(),Some(std::path::Component::Prefix(prefix))
                if matches!(prefix.kind(),std::path::Prefix::Disk(_))){
                return Err("Artifact source must use an ordinary absolute local drive path".into());
            }
            if path.components().any(|c|matches!(c,std::path::Component::ParentDir|std::path::Component::CurDir)){
                return Err("Artifact path may not contain traversal".into());
            }
            let normals=path.components().filter_map(|c|match c{std::path::Component::Normal(v)=>v.to_str(),_=>None})
                .collect::<Vec<_>>().join("/");
            crate::managed_path::relative_source(&normals)?;
            let parent=path.parent().ok_or("A regular local file is required")?;
            Self::validate_enrolled_workspace(parent)?;
            let filename=path.file_name().and_then(|v|v.to_str()).ok_or("Invalid artifact source filename")?;
            crate::managed_path::target_file(parent,filename)?
        }else{
            let relative=if path.is_absolute(){
                path.strip_prefix(workspace).map_err(|_|"Artifact path must be a canonical workspace descendant")?.to_string_lossy().replace('\\',"/")
            }else{source.to_owned()};
            crate::managed_path::target_file(workspace,&relative)?
        };
        let file=crate::managed_path::checked_open(&target)?;
        Ok((file,(scope.0,scope.1,scope.2,external),target))
    }
    fn check_full_artifact_source_db(&self,db:&Connection,run:&str,token:&str,assignment:&str)->Result<()> {
        let r=check_runtime(db,run,token)?;
        let a=check_assignment(db,&r,assignment)?;
        let workspace=coding_workspace(db,&a.id,&a.chat_id,false)?;
        if workspace.source!="default_workspace"||!cfg!(all(windows,feature="desktop"))
            ||Self::managed_host_profile_kind(db,&a.chat_id)?!="full"
            ||!Self::has_managed_host_access(db,&a.chat_id,&a.id,&workspace)? {
            return Err("ACCESS_DENIED: an outside local artifact path requires an already-authorized Full host profile without a selected or enrolled project".into());
        }
        Ok(())
    }
    fn managed_artifact_source_scope_db(
        &self,db:&Connection,run:&str,token:&str,assignment:&str,
    )->Result<(i64,i64,String)>{
        self.require_app_running()?;
        let r=check_runtime(db,run,token)?;
        let a=check_assignment(db,&r,assignment)?;
        if !Self::managed_owner_message_delivered(db,&a.chat_id,&a.id)?{
            return Err("Read and acknowledge the owner instruction before publishing a local file".into());
        }
        // code_scope_db calls coding_workspace/check_pool_read and checks
        // the acknowledged inbox revision, current access epoch and root.
        self.code_scope_db(db,&a)
    }
    pub(super) fn revalidate_managed_artifact_source(
        &self,db:&Connection,run:&str,token:&str,assignment:&str,scope:&(i64,i64,String,bool),
    )->Result<()>{
        let current=self.managed_artifact_source_scope_db(db,run,token,assignment)?;
        if (current.0,current.1,current.2.as_str())!=(scope.0,scope.1,scope.2.as_str()){
            return Err("STEERING_REQUIRED: artifact source scope changed; read the current inbox and do not replay stale publication".into());
        }
        if scope.3{self.check_full_artifact_source_db(db,run,token,assignment)?;}
        Ok(())
    }
    pub(crate) fn coding_steering(&self,run:&str,token:&str,assignment:&str)->Result<Option<serde_json::Value>>{
        self.coding_steering_excluding(run,token,assignment,None)
    }
    pub(crate) fn coding_steering_excluding(&self,run:&str,token:&str,assignment:&str,exclude_message:Option<i64>)->Result<Option<serde_json::Value>>{
        let db=self.0.lock().unwrap();
        let r=check_runtime(&db,run,token)?;
        let a=check_assignment(&db,&r,assignment)?;
        let state=Self::inbox_state(&db,&a.chat_id)?;
        let pending:Option<i64>=db.query_row("SELECT min(m.id) FROM messages m LEFT JOIN agent_receipts r ON r.message_id=m.id
            WHERE m.agent=?1 AND m.role='user' AND EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.assignment_id=?2 AND b.message_id=m.id) AND (coalesce(r.acknowledged,0)=0 AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=m.id AND d.superseded_by IS NOT NULL)) AND (?3 IS NULL OR m.id<>?3)
                 ",
            params![a.chat_id,a.id,exclude_message],|row|row.get(0)).map_err(err)?;
        Ok((pending.is_some()||state.paused).then(||serde_json::json!({"pending_message_id":pending,
            "paused":state.paused,"revision":state.inbox_revision,"next_action":"Read managed_read_inbox, process and acknowledge the new instruction before further changes. Do not retry stale work."})))
    }
    pub(crate) fn coding_input(&self,run:&str,token:&str,assignment:&str,mid:i64,chars:&str,stop:&std::sync::atomic::AtomicBool)->Result<()> {
        use std::io::Write;
        let call=self.pool_read_result(run,token,assignment,mid)?;
        if !matches!(call.operation,crate::local_tool::Operation::Coding{tool:crate::coding::Tool::ExecCommand{interactive:true,..}}){
            return Err("Session does not accept input. Start with tty=true for ConPTY or pipe_input=true for non-PTY stdin.".into())
        }
        let process=self.3.active_processes.lock().unwrap().get(&mid).cloned().ok_or("Session is not running")?;
        if chars.len()>4*1024*1024{return Err("Terminal input exceeds 4 MiB request budget".into());}
        let mut guard=process.stdin.try_lock().map_err(|_|"Terminal input is already busy")?;
        if process.cancel.load(std::sync::atomic::Ordering::Acquire){return Err("Operation is stopping".into());}
        let pipe=guard.as_mut().ok_or("Input pipe not ready or closed")?;
        self.admit_proxy_worker(mid)?;
        for chunk in chars.as_bytes().chunks(16*1024){
            if stop.load(std::sync::atomic::Ordering::Acquire)||process.cancel.load(std::sync::atomic::Ordering::Acquire){return Err("Terminal input may have been partially written; do not replay".into());}
            self.admit_proxy_worker(mid).map_err(|e|format!("Terminal input may have been partially written; do not replay: {e}"))?;
            pipe.write_all(chunk).map_err(|e|format!("Terminal input may have been partially written: {e}"))?;
        }
        pipe.flush().map_err(|e|e.to_string())
    }
    pub(crate) fn coding_resize(&self,run:&str,token:&str,assignment:&str,mid:i64,size:crate::local_tool::PtySize)->Result<()> {
        let call=self.pool_read_result(run,token,assignment,mid)?;
        if !matches!(call.operation,crate::local_tool::Operation::Coding{tool:crate::coding::Tool::ExecCommand{terminal_size:Some(_),..}})
            ||call.status!="running"||call.cancel_requested{return Err("No active ConPTY in this assignment".into());}
        #[cfg(windows)] {
            let process=self.3.active_processes.lock().unwrap().get(&mid).cloned().ok_or("Terminal has already closed")?;
            let endpoint=process.pty.lock().unwrap().clone().ok_or("Terminal is not ready or has closed")?;
            self.admit_proxy_worker(mid)?;
            endpoint.resize(size)
        }
        #[cfg(not(windows))] {let _=size;Err("ConPTY is unavailable on this OS".into())}
    }
}

fn check_pool_read(db: &Connection, assignment: &str, chat: &str, root: &str) -> Result<()> {
    check_pool_read_admission(db,assignment,chat,root,true)
}
fn check_pool_read_admission(db:&Connection,assignment:&str,chat:&str,root:&str,require_presence:bool)->Result<()> {
    // Scope and exact live Worker route are the read boundary, never Hello.
    Store::check_pool_route(db,chat,Some(assignment),require_presence)?;
    let active=db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pool_assignments a JOIN pool_runs r ON r.id=a.run_id
                WHERE a.id=?1 AND a.chat_id=?2 AND a.ended_at IS NULL
                  AND r.phase='connected' AND r.role='worker' AND r.lease_expires_at>?3)",
        params![assignment,chat,now()],|r|r.get::<_,bool>(0),
    ).map_err(err)?;
    if !active {return Err("Managed file access requires an active worker assignment".into());}
    let workspace=Store::managed_workspace_db(db,chat,Some(assignment))?.ok_or(NO_MANAGED_WORKSPACE)?;
    if workspace.root!=root {return Err("The authorized working folder changed".into());}
    if workspace.source=="default_workspace" {
        if !Store::managed_owner_message_delivered(db,chat,assignment)? {
            return Err("Read the first owner message before using the default working folder".into());
        }
        crate::managed_path::validate_default_workspace(Path::new(root))
    } else {
        crate::managed_path::check_root(Path::new(root))
    }
}

impl Store {
    pub(super) fn managed_owner_message_delivered(db:&Connection,chat:&str,assignment:&str)->Result<bool>{
        db.query_row("SELECT EXISTS(SELECT 1 FROM messages m JOIN agent_receipts r ON r.message_id=m.id
                        JOIN pool_effective_owner_routes o ON o.message_id=m.id
                       WHERE m.agent=?1 AND m.role='user' AND o.assignment_id=?2 AND o.source='desktop'
                        AND (NOT EXISTS(SELECT 1 FROM pool_reservation_owner_tasks t WHERE t.message_id=m.id) OR EXISTS(SELECT 1 FROM managed_signature_checks sc JOIN inbox_entries e ON e.message_id=sc.message_id AND e.revision=sc.revision WHERE sc.message_id=m.id AND sc.assignment_id=o.assignment_id AND sc.run_id=o.run_id)))",
            params![chat,assignment],|q|q.get(0)).map_err(err)
    }
    /// Managed bridge never inherits the desktop process CWD or legacy env
    /// settings. A native platform executor owns its own independent scope.
    /// Resolve the owner's selected workspace even with no runtime. This is a
    /// signing snapshot only; no file/command capability is granted by it.
    pub(super) fn reservation_workspace_db(db:&Connection,chat:&str)->Result<Option<ManagedWorkspace>>{
        if let Some(root)=Self::project_binding(db,chat)? {return Ok(Some(ManagedWorkspace{root,source:"selected_project"}));}
        let enrolled:Option<String>=db.query_row("SELECT coalesce((SELECT root FROM pool_enrolled_workspaces WHERE chat=?1),(SELECT root FROM pool_shared_workspace WHERE singleton=1))",[chat],|r|r.get(0)).map_err(err)?;
        if let Some(root)=enrolled {Self::validate_enrolled_workspace(Path::new(&root))?;return Ok(Some(ManagedWorkspace{root,source:"owner_workspace"}));}
        let root=db.query_row("SELECT root FROM temp.pool_default_workspace WHERE singleton=1",[],|r|r.get::<_,String>(0)).optional().map_err(err)?;
        Ok(root.map(|root|ManagedWorkspace{root,source:"default_workspace"}))
    }

    pub(super) fn managed_workspace_db(
        db:&Connection, chat:&str, assignment:Option<&str>,
    )->Result<Option<ManagedWorkspace>> {
        if let Some(root)=Self::project_binding(db,chat)? {
            return Ok(Some(ManagedWorkspace{root,source:"selected_project"}));
        }
        let enrolled=db.query_row(
            "SELECT coalesce((SELECT root FROM pool_enrolled_workspaces WHERE chat=?1),
                            (SELECT root FROM pool_shared_workspace WHERE singleton=1))
              WHERE EXISTS(SELECT 1 FROM pool_assignments a JOIN pool_runs r ON r.id=a.run_id
                WHERE a.chat_id=?1 AND a.ended_at IS NULL AND (?2 IS NULL OR a.id=?2)
                  AND r.role='worker' AND r.phase='connected' AND r.lease_expires_at>?3)",
            params![chat,assignment,now()],|r|r.get::<_,Option<String>>(0),
        ).optional().map_err(err)?.flatten();
        if let Some(root)=enrolled {
            Self::validate_enrolled_workspace(Path::new(&root))?;
            return Ok(Some(ManagedWorkspace{root,source:"owner_workspace"}));
        }
        let root=db.query_row(
            "SELECT w.root FROM temp.pool_default_workspace w WHERE singleton=1
              AND EXISTS(SELECT 1 FROM pool_assignments a JOIN pool_runs r ON r.id=a.run_id
                WHERE a.chat_id=?1 AND a.ended_at IS NULL AND (?2 IS NULL OR a.id=?2)
                  AND r.role='worker' AND r.phase='connected' AND r.lease_expires_at>?3)",
            params![chat,assignment,now()],|r|r.get::<_,String>(0),
        ).optional().map_err(err)?;
        Ok(root.map(|root|ManagedWorkspace{root,source:"default_workspace"}))
    }

    pub(super) fn validate_enrolled_workspace(root:&Path)->Result<()> {
        crate::managed_path::check_workspace_root(root)?;
        for part in root.ancestors() {
            let metadata=std::fs::symlink_metadata(part).map_err(|e|format!("Working folder unavailable: {e}"))?;
            if !metadata.is_dir() || crate::managed_path::is_link(&metadata) {
                return Err("Workspace may not include a link or redirected directory".into());
            }
        }
        Ok(())
    }

    pub(super) fn enrolled_workspace_db(db:&Connection,chat:&str)->Result<Option<String>> {
        db.query_row("SELECT root FROM pool_enrolled_workspaces WHERE chat=?1",
            [chat],|r|r.get(0)).optional().map_err(err)
    }

    #[cfg(any(feature="desktop",test))]
    pub(crate) fn local_managed_workspace_root(&self,chat:&str)->Result<Option<String>> {
        self.require_pool_owner()?;
        Self::enrolled_workspace_db(&self.0.lock().unwrap(),chat)
    }

    #[cfg(any(feature="desktop",test))]
    pub(crate) fn revoke_managed_workspace_root(&self,chat:&str,expected:Option<&str>)->Result<()> {
        self.set_managed_workspace_root(chat,None,expected)
    }

    #[cfg(any(feature="desktop",test))]
    fn set_managed_workspace_root(&self,chat:&str,root:Option<&Path>,expected:Option<&str>)->Result<()> {
        #[cfg(not(test))]
        if root.is_some(){return Err("Existing workspace access can only be revoked".into());}
        self.require_pool_owner()?;
        self.require_app_running()?;
        if let Some(root)=root { Self::validate_enrolled_workspace(root)?; }
        let root=root.map(|p|p.to_str().ok_or("Working folder is not UTF-8")).transpose()?;
        let mut conn=self.0.lock().unwrap();
        let db=conn.transaction().map_err(err)?;
        if !db.query_row("SELECT EXISTS(SELECT 1 FROM pool_chats WHERE id=?1)
            AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats WHERE id=?1)
            AND NOT EXISTS(SELECT 1 FROM pool_leader_chat WHERE chat_id=?1)",
            [chat],|r|r.get::<_,bool>(0)).map_err(err)? {
            return Err("Choose a managed Worker chat".into());
        }
        let old=Self::enrolled_workspace_db(&db,chat)?;
        if old.as_deref()!=expected { return Err("Workspace enrollment changed; reopen Access".into()); }
        if old.as_deref()==root { return Ok(()); }
        match root {
            Some(root)=>{ db.execute("INSERT INTO pool_enrolled_workspaces(chat,root) VALUES(?1,?2)
                ON CONFLICT(chat) DO UPDATE SET root=excluded.root",params![chat,root]).map_err(err)?; },
            None=>{ db.execute("DELETE FROM pool_enrolled_workspaces WHERE chat=?1",[chat]).map_err(err)?; },
        }
        Self::advance_managed_execution_epoch(&db,chat)?;
        db.commit().map_err(err)?;
        drop(conn);self.2.notify_waiters();Ok(())
    }

    pub(super) fn shared_workspace_db(db:&Connection)->Result<Option<String>> {
        db.query_row("SELECT root FROM pool_shared_workspace WHERE singleton=1",[],|row|row.get(0)).optional().map_err(err)
    }
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn local_shared_workspace(&self)->Result<Option<String>> {
        self.require_pool_owner()?;
        Self::shared_workspace_db(&self.0.lock().unwrap())
    }
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn revoke_shared_workspace(&self,expected:Option<&str>)->Result<()> {
        self.set_shared_workspace(None,expected)
    }

    #[cfg(any(feature="desktop",test))]
    pub(crate) fn set_shared_workspace(&self,root:Option<&Path>,expected:Option<&str>)->Result<()> {
        #[cfg(not(test))]
        if root.is_some(){return Err("Existing workspace access can only be revoked".into());}
        self.require_pool_owner()?;self.require_app_running()?;
        if let Some(p)=root{Self::validate_enrolled_workspace(p)?;}
        let root=root.map(crate::project_context::canonical_directory).transpose()?;
        if let Some(p)=root.as_deref(){Self::validate_enrolled_workspace(p)?;}
        let root=root.as_deref().map(|p|p.to_str().ok_or("Working folder is not UTF-8")).transpose()?;
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let old=Self::shared_workspace_db(&tx)?;
        if old.as_deref()!=expected{return Err("Shared workspace changed; reopen Access".into());}
        if old.as_deref()==root{return Ok(());}
        if let Some(root)=root{
            tx.execute("INSERT INTO pool_shared_workspace VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET root=excluded.root",[root]).map_err(err)?;
        }else{tx.execute("DELETE FROM pool_shared_workspace WHERE singleton=1",[]).map_err(err)?;}
        let chats={
            let mut rows=tx.prepare("SELECT c.id FROM pool_chats c WHERE c.archived=0
                AND NOT EXISTS(SELECT 1 FROM chat_projects p WHERE p.agent=c.id)
                AND NOT EXISTS(SELECT 1 FROM pool_enrolled_workspaces w WHERE w.chat=c.id)").map_err(err)?;
            rows.query_map([],|r|r.get::<_,String>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?
        };
        for chat in chats{Self::advance_managed_execution_epoch(&tx,&chat)?;}
        tx.commit().map_err(err)?;
        self.2.notify_waiters();Ok(())
    }

    /// Main's local desktop bootstrap is the only production caller. The path
    /// is prevalidated, never remotely set, and lives only in this connection.
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn install_default_pool_workspace(&self,root:&Path)->Result<()> {
        self.require_pool_owner()?;
        crate::managed_path::validate_default_workspace(root)?;
        self.0.lock().unwrap().execute(
            "INSERT INTO temp.pool_default_workspace(singleton,root) VALUES(1,?1)",
            [root.to_str().ok_or("Working folder is not UTF-8")?],
        ).map_err(err)?;
        Ok(())
    }

    pub(crate) fn begin_pool_device_challenge(&self) -> Result<(Pin, DeviceChallenge)> {
        self.begin_pool_device_challenge_for(pool::SESSION_SECONDS)
    }

    pub(super) fn begin_pool_device_challenge_for(&self, seconds: i64) -> Result<(Pin, DeviceChallenge)> {
        self.require_pool_owner()?;
        if !(1..=pool::SESSION_SECONDS).contains(&seconds) {
            return Err("Invalid device authorization lifetime".into());
        }
        let db = self.0.lock().unwrap();
        let pin = Self::read_pin(&db)?.ok_or("Enroll Windows Hello in App settings first")?;
        let t = now();
        let key = crate::message_signing::PendingKey::new()?;
        let request = DeviceChallenge {
            device_id: self.device_id().into(),
            instance_id: self.instance_id().into(),
            fingerprint: pin.fingerprint(),
            message_public_key: key.public_key(),
            challenge_nonce: approval::nonce()?,
            expires_at: t + 120,
            lease_expires_at: t + seconds,
        };
        self.3.signing.lock().unwrap().stage_device(request.clone(), key);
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
        // Fresh Hello rotates the signing key. Never carry work from an old
        // lease into the new process-local authorization.
        Self::cancel_managed_writes(&tx,None,"Device authorization rotated")?;
        tx.execute(
            "INSERT INTO pool_device_lease(singleton,fingerprint,expires_at,epoch) VALUES(1,?1,?2,?3)
             ON CONFLICT(singleton) DO UPDATE SET fingerprint=excluded.fingerprint,expires_at=excluded.expires_at,epoch=excluded.epoch",
            params![request.fingerprint,request.lease_expires_at,request.challenge_nonce],
        ).map_err(err)?;
        let mut signer = self.3.signing.lock().unwrap();
        signer.authorize_device(crate::message_signing::DeviceSigningProof {
            authorization: request.clone(), pin, assertion: assertion.clone(),
        })?;
        if let Err(e) = tx.commit().map_err(err) {
            signer.revoke_device();
            return Err(e);
        }
        self.2.notify_waiters();
        Ok(())
    }

    pub(crate) fn revoke_pool_device_access(&self) -> Result<()> {
        self.require_pool_owner()?;
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        tx.execute("DELETE FROM pool_device_lease", []).map_err(err)?;
        Self::cancel_managed_writes(&tx,None,"Device authorization revoked")?;
        tx.commit().map_err(err)?;
        self.3.signing.lock().unwrap().revoke_device();
        self.2.notify_waiters();
        Ok(())
    }

    pub(super) fn check_managed_proxy_request(
        db: &Connection,
        scope: &ManagedProxyScope<'_>,
        chat: &str,
        op: &crate::local_tool::Operation,
    ) -> Result<(Runtime, Assignment, ManagedWorkspace)> {
        match op {
            crate::local_tool::Operation::Coding{..}=>{},
            crate::local_tool::Operation::ReadFile{path} => crate::managed_path::relative_source(path)?,
            crate::local_tool::Operation::ApplyPatch{patch} => crate::patch::validate_managed_update(patch)?,
            _ => return Err("Managed bridge supports only project files and bounded patch review".into()),
        }
        let r = check_runtime(db, scope.run, scope.token)?;
        let a = check_assignment(db, &r, scope.assignment)?;
        if a.chat_id != chat {
            return Err("Managed proxy route changed".into());
        }
        let workspace=if let crate::local_tool::Operation::Coding{tool}=op {
            if let crate::coding::Tool::Lsp{project:None,..}|crate::coding::Tool::Dap{project:None,..}=tool
                && Self::project_binding(db,chat)?.is_none() {
                let name=if matches!(tool,crate::coding::Tool::Dap{..}){"DAP"}else{"LSP"};
                return Err(format!("{name} project required: supply an explicit project directory or select a chat project"));
            }
            let workspace=coding_workspace(db,&a.id,chat,!op.read_only())?;
            Self::check_coding_tool_admission(db,chat,&a.id,&workspace,tool,true)?;
            workspace
        }else{
            // The original file/patch route retains its original signed-task
            // validation and exact write-forbidden diagnostics downstream.
            let workspace=Self::managed_workspace_db(db,chat,Some(&a.id))?.ok_or(NO_MANAGED_WORKSPACE)?;
            check_pool_read(db,&a.id,chat,&workspace.root)?;
            workspace
        };
        crate::code_mode::check_parent(|| Ok((Self::pool_mutation_revision(db,chat,&a.id)?,
            Self::execution_access_db(db,chat)?.epoch,workspace.root.clone())))?;
        Ok((r,a,workspace))
    }

    pub(super) fn check_managed_proxy_worker(
        &self,
        db: &Connection,
        mid: i64,
        chat: &str,
        root: &str,
        op: &crate::local_tool::Operation,
        require_presence:bool,
    ) -> Result<()> {
        if !Self::is_pool_chat(db, chat)? {
            return Ok(());
        }
        let (run,a,task):(String,String,Option<i64>) = db.query_row(
            "SELECT o.run_id,o.assignment_id,t.owner_message_id FROM pool_message_origin o
             LEFT JOIN pool_proxy_owner_tasks t ON t.operation_id=o.message_id
             WHERE o.message_id=?1 AND o.source='managed_proxy'",
            [mid], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))
        ).optional().map_err(err)?.ok_or("Managed proxy operation lacks provenance")?;
        if let crate::local_tool::Operation::Coding{tool}=op {
            let workspace=coding_workspace_admission(db,&a,chat,!tool.read_only(),require_presence)?;
            if workspace.root!=root{return Err("Working directory changed".into())}
            Self::check_coding_tool_admission(db,chat,&a,&workspace,tool,false)?;
            if tool.requires_signed_owner_task(){
                let mid=task.ok_or("A current signed owner task is required for this host operation")?;
                self.check_signed_host_task(db,chat,&run,&a,mid,&workspace.root)?;
            }
            return Ok(())
        }
        check_pool_read_admission(db,&a,chat,root,require_presence)?;
        match op {
            crate::local_tool::Operation::ReadFile{path} => crate::managed_path::relative_source(path)?,
            crate::local_tool::Operation::ApplyPatch{patch} => {
                let task=task.ok_or("A current signed owner task is required for a managed write")?;
                if !Self::pool_signed_patch_hash(db,mid)?.is_some() {
                    return Err("Managed patch has no validated preimage plan".into());
                }
                self.check_signed_managed_task(db,chat,&run,&a,task,root,patch)?;
            },
            _=>return Err("This operation is not available in the managed file bridge".into()),
        }
        Ok(())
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
                event: if matches!(op,crate::local_tool::Operation::Coding{..}) {"coding.queued"} else if op.read_only() {
                    "project_read.queued"
                } else {
                    "patch.queued"
                },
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
                    event: if db.query_row("SELECT json_extract(text,'$.operation.kind')='coding' FROM messages WHERE id=?1",[mid],|r|r.get::<_,bool>(0)).map_err(err)? {"coding.settled"} else if Self::pool_signed_patch_hash(db, mid)?.is_some() {
                        "patch.settled"
                    } else {
                        "project_read.settled"
                    },
                    source: "managed_proxy",
                    assignment: Some(&assignment),
                    chat: Some(&chat),
                    detail: status,
                },
            )?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn request_pool_read(
        &self, run: &str, token: &str, assignment: &str, request_id: &str,
        operation: crate::local_tool::Operation,
    ) -> Result<(i64, crate::local_tool::Call)> {
        self.request_pool_project_operation(run,token,assignment,request_id,operation,None)
    }

    pub(crate) fn request_pool_project_operation(
        &self,
        run: &str,
        token: &str,
        assignment: &str,
        request_id: &str,
        operation: crate::local_tool::Operation,
        owner_message: Option<i64>,
    ) -> Result<(i64, crate::local_tool::Call)> {
        self.request_pool_project_operation_patched(run,token,assignment,request_id,operation,owner_message,None)
    }
    pub(crate) fn request_pool_project_operation_patched(
        &self,run:&str,token:&str,assignment:&str,request_id:&str,
        operation:crate::local_tool::Operation,owner_message:Option<i64>,patch_link:Option<&crate::patchable::Link>,
    )->Result<(i64,crate::local_tool::Call)>{
        if request_id.is_empty()
            || request_id.len() > 128
            || (!operation.read_only()
                && !matches!(&operation, crate::local_tool::Operation::ApplyPatch { .. }|crate::local_tool::Operation::Coding{..}))
        {
            return Err("Invalid managed project operation".into());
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
            "{}{}",
            if matches!(&operation,crate::local_tool::Operation::Coding{..}) {"coding:"}else if operation.read_only() {
                "pool-read:"
            } else {
                "pool-patch:"
            },
            hashed(&format!("{assignment}\0{request_id}"))
        );
        let scope = ManagedProxyScope {
            run,
            token,
            assignment,
            owner_message,
            patch_link,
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
        Self::pool_read_result_db(&self.0.lock().unwrap(), run, token, assignment, mid)
    }

    pub(super) fn pool_read_result_db(
        db: &Connection,
        run: &str,
        token: &str,
        assignment: &str,
        mid: i64,
    ) -> Result<crate::local_tool::Call> {
        let r = check_runtime(db, run, token)?;
        let a = check_assignment(db, &r, assignment)?;
        let text:String = db.query_row(
            "SELECT m.text FROM messages m JOIN pool_message_origin o ON o.message_id=m.id
             WHERE m.id=?1 AND m.agent=?2 AND o.assignment_id=?3 AND o.run_id=?4 AND o.source='managed_proxy'",
            params![mid,a.chat_id,a.id,r.run_id],|r|r.get(0),
        ).optional().map_err(err)?.ok_or("No such operation within this assignment")?;
        let call: crate::local_tool::Call = from_json(&text)?;
        if matches!(call.operation,crate::local_tool::Operation::Coding{..}){
            if coding_workspace(db,&a.id,&a.chat_id,false)?.root!=call.root{return Err("Working directory changed".into())}
        }else{check_pool_read(db, &a.id, &a.chat_id, &call.root)?;}
        Ok(call)
    }

    fn known_patch_effect(call:&crate::local_tool::Call)->bool{
        use crate::{local_tool::Operation,coding::Tool};
        if call.cancel_requested||!matches!(call.status.as_str(),"succeeded"|"failed"){return false;}
        match &call.operation {
            Operation::Coding{tool:Tool::ExecCommand{..}}=>call.process_exit_code().is_some(),
            Operation::Coding{tool:Tool::Mcp{request}} if !request.read_only()=>call.status=="succeeded"||
                serde_json::from_str::<Value>(&call.stdout).is_ok_and(|v|v["isError"]==true),
            // Read-only child results cannot have mutated workspace state.
            _=>call.status=="succeeded"||call.operation.read_only(),
        }
    }
    pub(crate) fn patch_source(&self,run:&str,token:&str,assignment:&str,mid:i64)->Result<(crate::local_tool::Call,Option<String>,[u8;32])>{
        Self::patch_source_db(&self.0.lock().unwrap(),run,token,assignment,mid)
    }
    pub(super) fn patch_source_db(db:&Connection,run:&str,token:&str,assignment:&str,mid:i64)->Result<(crate::local_tool::Call,Option<String>,[u8;32])>{
        use crate::{local_tool::Operation,coding::Tool};
        let call=Self::pool_read_result_db(db,run,token,assignment,mid)?;
        if call.cancel_requested||!matches!(call.status.as_str(),"succeeded"|"failed"){
            return Err("Patch source is not a known terminal result; reconcile it first (denied, unknown, cancelled and in-flight operations cannot be patched)".into());
        }
        let code=match &call.operation {
            Operation::Coding{tool:Tool::ExecCommand{interactive:false,..}}|Operation::Coding{tool:Tool::Mcp{..}} if Self::known_patch_effect(&call)=>None,
            Operation::CodeMode{..}=>{
                let eligible:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pool_code_replay_safe WHERE operation_id=?1)",[mid],|r|r.get(0)).map_err(err)?;
                if !eligible{return Err("Code Mode source lacks a known terminal execution/settled nested-effect receipt".into());}
                Some(db.query_row("SELECT source FROM proxy_code_sources WHERE message_id=?1",[mid],|r|r.get::<_,String>(0)).optional().map_err(err)?.ok_or("Stored Code Mode source unavailable")?)
            },
            _=>return Err("Source is not a replayable known-terminal noninteractive command or external MCP call".into()),
        };
        let digest=crate::approval::hash(&serde_json::to_vec(&(&call.operation,&code)).map_err(|e|e.to_string())?);
        Ok((call,code,digest))
    }
    pub(super) fn verify_patch_link_db(db:&Connection,run:&str,token:&str,assignment:&str,link:&crate::patchable::Link)->Result<()> {
        let (_,_,digest)=Self::patch_source_db(db,run,token,assignment,link.source)?;
        if digest!=link.source_digest{return Err("Patch source changed; inspect it again".into());}Ok(())
    }
    pub(super) fn stored_patch_link(db:&Connection,mid:i64)->Result<Option<crate::patchable::Link>>{
        db.query_row("SELECT source_operation_id,patch_digest,source_digest FROM pool_operation_patches WHERE operation_id=?1",[mid],|r|Ok(crate::patchable::Link{source:r.get(0)?,digest:r.get(1)?,source_digest:r.get(2)?})).optional().map_err(err)
    }
    pub(super) fn record_patch_link(db:&Connection,mid:i64,link:&crate::patchable::Link)->Result<()> {
        if mid==link.source{return Err("Operation cannot patch itself".into());}
        db.execute("INSERT INTO pool_operation_patches(operation_id,source_operation_id,patch_digest,source_digest) VALUES(?1,?2,?3,?4)",params![mid,link.source,&link.digest[..],&link.source_digest[..]]).map_err(err)?;Ok(())
    }
    pub(crate) fn operation_patch_source(&self,run:&str,token:&str,assignment:&str,mid:i64)->Result<Option<i64>>{
        let db=self.0.lock().unwrap();let r=check_runtime(&db,run,token)?;let a=check_assignment(&db,&r,assignment)?;
        db.query_row("SELECT p.source_operation_id FROM pool_operation_patches p JOIN pool_message_origin o ON o.message_id=p.operation_id WHERE p.operation_id=?1 AND o.run_id=?2 AND o.assignment_id=?3 AND o.source='managed_proxy'",params![mid,run,a.id],|r|r.get(0)).optional().map_err(err)
    }

    pub(crate) fn managed_operation_by_request(&self,run:&str,token:&str,assignment:&str,request:&str)->Result<i64>{
        if request.is_empty()||request.len()>128{return Err("Invalid operation request_id".into());}
        let db=self.0.lock().unwrap();
        let runtime=check_runtime(&db,run,token)?;
        let a=check_assignment(&db,&runtime,assignment)?;
        let digest=hashed(&format!("{assignment}\0{request}"));
        let keys=[format!("coding:{digest}"),format!("pool-read:{digest}"),format!("pool-patch:{digest}")];
        let mut stmt=db.prepare("SELECT m.id FROM messages m JOIN proxy_calls p ON p.message_id=m.id
            JOIN pool_message_origin o ON o.message_id=m.id WHERE m.agent=?1 AND o.run_id=?2
            AND o.assignment_id=?3 AND o.source='managed_proxy' AND m.request_id IN (?4,?5,?6) LIMIT 2").map_err(err)?;
        let ids=stmt.query_map(params![a.chat_id,run,assignment,keys[0],keys[1],keys[2]],|r|r.get::<_,i64>(0))
            .map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        match ids.as_slice(){[id]=>Ok(*id),[]=>Err("Unknown operation request within this assignment".into()),_=>Err("Ambiguous operation request; supply operation_id".into())}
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
        control::record_queued_task(db, assignment, mid)?;
        Ok(())
    }
}

#[cfg(test)]
impl Store {
    pub(crate) fn authorize_synthetic_owner_for_acceptance(&self)->String {
        tests::authorize_fixture(self).0.fingerprint
    }
    pub(crate) fn expire_synthetic_device_for_acceptance(&self) {
        let db=self.0.lock().unwrap();
        assert_eq!(db.path(),Some(""),"only a synthetic in-memory fixture");
        db.execute("UPDATE pool_device_lease SET expires_at=unixepoch()-1 WHERE singleton=1",[]).unwrap();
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
        s.connect_pool_runtime_fixture(&run, invite).unwrap()
    }

    #[test]
    fn reservation_v2_new_generation_requires_new_delivery_before_workspace_discovery() {
        let s=store();s.authorize_synthetic_owner_for_acceptance();
        let root=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
        let chat=s.create_pool_chat("Exact v2 delivery generation",false).unwrap();s.set_project_root(&chat,Some(&root)).unwrap();
        let (agent,old)=s.connect_fresh_worker("gpt-6.2-sol",Some(2),None,None).unwrap();
        let mid=s.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Identity(&agent)),"Read this project",&[],None).unwrap();
        let old_a=s.pool_snapshot().unwrap().slots.into_iter().find(|r|r.run_id==old.run_id).unwrap().assignment_id.unwrap();
        assert_eq!(s.managed_inbox(&old.run_id,&old.runtime_token,&old_a).unwrap()[0].id,mid);
        assert!(s.pool_project_context_after_delivery(&old.run_id,&old.runtime_token,&old_a).is_ok());
        s.retire_mcp_transport(&old.run_id,&old.runtime_token).unwrap();
        // Observe the exact gap between the fresh connection transaction and
        // the HTTP connect-inbox sidecar, before the new generation receives it.
        let (_,fresh)=s.connect_fresh_worker("gpt-6.3-astra",Some(2),None,None).unwrap();let a=fresh.assignment.as_ref().unwrap();assert_ne!(a.id,old_a);
        assert!(s.pool_project_context_after_delivery(&fresh.run_id,&fresh.runtime_token,&a.id).is_err());
        assert!(s.pool_project_context_after_delivery(&old.run_id,&old.runtime_token,&old_a).is_err());
        assert_eq!(s.managed_inbox(&fresh.run_id,&fresh.runtime_token,&a.id).unwrap()[0].id,mid);
        assert!(s.pool_project_context_after_delivery(&fresh.run_id,&fresh.runtime_token,&a.id).is_ok());
    }

    #[test]
    fn six_slot_database_reopens_at_scaled_capacity_without_losing_refs() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("target")
            .join(format!("pool-upgrade-fixture-{}.sqlite3", Uuid::new_v4()));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let (chat, run, assignment, mid, stop);
        {
            let s = Store::open_with_desktop(&path, true).unwrap();
            chat = s.create_pool_chat("Pool upgrade fixture", false).unwrap();
            let legacy = s.connect("upgrade-legacy", "Legacy fixture", None).unwrap();
            assert!(s.check_session(&legacy.agent_id, &legacy.session_token).is_ok());
            run = Uuid::new_v4().to_string();
            s.queue_pool_launch(&run, Some(&chat), Some(6), "gpt-6.2-sol", "worker", 30).unwrap();
            let handoff = s.pool_handoff(&run).unwrap();
            let invite = handoff["invitation"].as_str().unwrap();
            s.ack_pool_launch(&run, invite, true).unwrap();
            let runtime = s.connect_pool_runtime_fixture(&run, invite).unwrap();
            assignment = runtime.assignment.unwrap().id;
            mid = s.send_pool_message(&run, &runtime.runtime_token, &assignment,
                "Preserved message", "upgrade-message", "final").unwrap();
            s.queue_pool_stop(&run).unwrap();
            let db = s.0.lock().unwrap();
            stop = db.query_row("SELECT phase FROM pool_stop_requests WHERE run_id=?1", [&run], |r| r.get::<_,String>(0)).unwrap();
            // Recreate the historical on-disk six-seat DDL with real rows and
            // dependent references before using the public reopen path.
            db.pragma_update(None, "foreign_keys", false).unwrap();
            let tx = db.unchecked_transaction().unwrap();
            for table in POOL_SLOT_TABLES {
                rebuild_slot_table(&tx, table, pool::SLOT_COUNT, LEGACY_SLOT_COUNT).unwrap();
            }
            tx.commit().unwrap();
            db.pragma_update(None, "foreign_keys", true).unwrap();
            assert!(db.execute("UPDATE pool_runs SET slot=7 WHERE id=?1", [&run]).is_err());
            assert!(db.execute("UPDATE pool_legacy_slots SET slot=7 WHERE agent=?1", [&legacy.agent_id]).is_err());
        }
        {
            let s = Store::open_with_desktop(&path, true).unwrap();
            let snap = s.pool_snapshot().unwrap();
            let seat = snap.slots.iter().find(|r| r.run_id == run).unwrap();
            assert_eq!(seat.slot, 6);
            assert_eq!(seat.phase, "reconcile");
            assert_eq!(s.history(&chat).unwrap()[0].id, mid);
            let db = s.0.lock().unwrap();
            assert!(db.pragma_query_value(None, "foreign_keys", |r| r.get::<_,bool>(0)).unwrap());
            assert!(!db.prepare("PRAGMA foreign_key_check").unwrap().exists([]).unwrap());
            assert_eq!(db.query_row("SELECT run_id FROM pool_assignments WHERE id=?1 AND ended_at IS NOT NULL", [&assignment], |r| r.get::<_,String>(0)).unwrap(), run);
            assert_eq!(db.query_row("SELECT assignment_id FROM pool_message_origin WHERE message_id=?1", [mid], |r| r.get::<_,String>(0)).unwrap(), assignment);
            assert_eq!(db.query_row("SELECT phase FROM pool_stop_requests WHERE run_id=?1", [&run], |r| r.get::<_,String>(0)).unwrap(), stop);
            assert!(db.prepare("SELECT 1 FROM pool_events WHERE run_id=?1 AND event='runtime.reconcile'").unwrap().exists([&run]).unwrap());
            assert!(db.execute("UPDATE pool_runs SET role='not_a_role' WHERE id=?1", [&run]).is_err());
            drop(db);
            let more = Uuid::new_v4().to_string();
            s.queue_pool_launch(&more, None, Some(21), "gpt-6.2-sol", "worker", 30).unwrap();
            assert!(s.queue_pool_launch(&Uuid::new_v4().to_string(), None, Some(21), "gpt-6.2-sol", "worker", 30).is_err());
            assert_eq!(s.pool_snapshot().unwrap().slots.last().unwrap().slot, 21);
        }
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn twenty_one_locally_authorized_workers_listen_and_receive_independent_mcp_inboxes() {
        use serde_json::json;
        use std::time::Duration;
        const WORKERS: i64 = 21;
        let s = store();
        let home = Path::new(env!("CARGO_MANIFEST_DIR")).join("target")
            .join(format!("pool-read-fixture-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&home).unwrap();
        let home = crate::project_context::canonical_directory(&home).unwrap();
        let workspace = crate::managed_path::prepare_default_workspace(&home).unwrap();
        let fixture_file = workspace.join("pool-fixture.txt");
        std::fs::write(&fixture_file, "Shared read-only fixture\n").unwrap();
        s.install_default_pool_workspace(&workspace).unwrap();
        let read_barrier = std::sync::Arc::new(tokio::sync::Barrier::new(WORKERS as usize));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let server = tokio::spawn(crate::mcp::serve(s.clone(), listener));
        let mut jobs = tokio::task::JoinSet::new();
        let mut routes = Vec::new();
        for slot in 1..=WORKERS {
            let chat = s.create_pool_chat(&format!("Synthetic chat #{slot}"), false).unwrap();
            let task = format!("Only for synthetic slot #{slot}");
            let addr = url.clone();
            routes.push((chat, slot, task.clone()));
            let read_barrier = read_barrier.clone();
            jobs.spawn(async move {
                let mut client = crate::mcp::TestMcpClient::connect(addr).await;
                let bound = client.call("managed_connect", json!({
                    "model":"gpt-6.2-sol","slot_id":slot
                })).await;
                let run=bound["run_id"].as_str().unwrap();
                assert_eq!(bound["slot"], slot);
                assert!(bound["assignment"].is_null());
                let waiting = client.call("managed_read_inbox", json!({
                    "wait_ms":7000
                })).await;
                let aid = waiting["assignment"]["id"].as_str().expect("assigned route");
                let only = waiting["messages"].as_array().expect("first exact inbox messages");
                assert_eq!(only.len(), 1);
                assert_eq!(only[0]["text"].as_str(), Some(task.as_str()));
                let ack = client.accept_fixture( json!({
                    "message_id":only[0]["id"]
                })).await;
                assert_eq!(ack["acknowledged"], true);
                read_barrier.wait().await;
                let reply = client.rpc("tools/call", json!({"name":"managed_read_file","arguments":{
                    "path":"pool-fixture.txt"
                }}), false).await;
                assert_ne!(reply["isError"], true, "slot {slot} fixture read refused: {}", reply["content"][0]["text"]);
                let read = &reply["structuredContent"];
                assert_eq!(read["status"], "succeeded", "slot {slot} exact authorized scoped read");
                assert_eq!(read["stdout"], "Shared read-only fixture\n");
                client.close().await;
            });
        }
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let snapshot = s.pool_snapshot().unwrap();
                if snapshot.slots.iter().filter(|r| r.phase == "connected" && r.listening).count() == WORKERS as usize {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }).await.expect("all 21 real loopback MCP requests must overlap");
        for (chat, slot, task) in routes {
            let seat=s.pool_snapshot().unwrap().slots.into_iter().find(|r|r.slot==slot).unwrap();
            let agent_ref=s.agent_ref_for_run(&seat.run_id).unwrap().unwrap();
            s.send_user_to_recipient(&chat, Some(crate::store::OutboundRecipient::Identity(&agent_ref)),
                &task, &[], None).unwrap();
        }
        tokio::time::timeout(Duration::from_secs(12), async {
            while let Some(result) = jobs.join_next().await {
                result.unwrap();
            }
        }).await.expect("all 21 real loopback clients must receive and read");
        assert_eq!(s.pool_snapshot().unwrap().slots.iter().filter(|r| r.assignment_id.is_some()).count(), WORKERS as usize);
        server.abort();
        std::fs::remove_file(fixture_file).unwrap();
        std::fs::remove_dir(&workspace).unwrap();
        std::fs::remove_dir(home.join(".chatagent")).unwrap();
        std::fs::remove_dir(home).unwrap();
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
                .is_ok()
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
    fn managed_pool_enforces_capacity_and_request_is_idempotent() {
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
            let jobs: Vec<_> = (0..(pool::SLOT_COUNT + 4))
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
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), pool::SLOT_COUNT as usize - 1);
        assert_eq!(
            s.pool_snapshot().unwrap().slots.len(),
            pool::SLOT_COUNT as usize
        );
        s.forget_pool_runtime(&stale,true).unwrap();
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
        assert!(s.connect_pool_runtime_fixture(&run, bb).is_err());
        assert_eq!(s.ack_pool_launch(&run, bb, true).unwrap(), "accepted");
        assert_eq!(s.ack_pool_launch(&run, bb, true).unwrap(), "accepted");
        assert_eq!(s.pool_snapshot().unwrap().slots[0].phase, "accepted");
        let r = s.connect_pool_runtime_fixture(&run, bb).unwrap();
        assert!(r.assignment.is_none());
        assert_eq!(s.pool_snapshot().unwrap().slots[0].phase, "connected");
        assert!(s.connect_pool_runtime_fixture(&run, bb).is_err());
        assert!(s.pool_runtime_state(&run, bb).is_err());
        s.forget_pool_runtime(&r.run_id,true).unwrap();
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
            let app=self.0.join(".chatagent");
            let default=app.join("workspace");
            let _=std::fs::remove_file(default.join("fixture.txt"));
            let _=std::fs::remove_dir(default);
            let _=std::fs::remove_dir(app);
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
        assert_eq!(s.connect(&old.agent_id,"Legacy chat",Some(&old.resume_token)).err().as_deref(),
            Some("This conversation requires a managed assignment"));
    }

    pub(super) fn authorize_fixture(s: &Store) -> (DeviceChallenge, approval::Assertion) {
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
    fn one_device_lease_signs_worker_and_leader_exactly_and_revokes_without_adding_rights() {
        use ring::signature::{ED25519, UnparsedPublicKey};
        let s = store();
        let chat = s.create_pool_chat("Managed signed fixture", false).unwrap();
        let w = launch(&s, Some(&chat), "gpt-6.3-astra");
        let a = w.assignment.as_ref().unwrap();
        let unsigned = s.send_user_composed_to(&chat, Some(&a.id), "Before Hello", &[], None).unwrap();
        assert_eq!(
            s.managed_owner_message_authentication(&w.run_id,&w.runtime_token,&a.id,unsigned)
                .unwrap()["verification"], "no_active_authorization"
        );

        let (proof,assertion) = authorize_fixture(&s);
        let pin=s.pin().unwrap().unwrap();
        approval::verify_assertion(&pin,&proof.challenge().unwrap(),&assertion).unwrap();
        let mut tampered=proof.clone();
        tampered.message_public_key=approval::b64(&[0;32]);
        assert!(approval::verify_assertion(&pin,&tampered.challenge().unwrap(),&assertion).is_err());
        assert!(s.begin_pool_device_challenge().is_ok());
        assert!(s.local_message_signing_remaining(&chat)>23*3600);
        let owner_text="Read only the assigned file.\nUTF-8: абв 文字";
        let signed=s.send_user_composed_to(&chat,Some(&a.id),owner_text,&[],None).unwrap();
        let receipt=s.managed_owner_message_authentication(&w.run_id,&w.runtime_token,&a.id,signed).unwrap();
        assert_eq!(receipt["verification"],"signed");
        assert_eq!(receipt["current_owner_message"],true);
        assert_eq!(receipt["receipt"]["body"]["owner"],"owner");
        assert_eq!(receipt["receipt"]["body"]["scope"]["chat_id"],chat);
        assert_eq!(receipt["receipt"]["body"]["scope"]["recipient_role"],"worker");
        assert_eq!(receipt["receipt"]["body"]["version"],2);assert!(receipt["receipt"]["body"]["scope"]["reservation_id"].is_string());
        let payload=crate::message_signing::MessagePayload{text:owner_text,attachments:&[],question_answer:None,image:None};
        let hash=approval::b64(&approval::hash(&serde_json::to_vec(&payload).unwrap()));
        assert_eq!(receipt["receipt"]["body"]["message_sha256"],hash);
        let signing_key=approval::decode(&proof.message_public_key).unwrap();
        {
            let lock=s.3.signing.lock().unwrap();
            let typed=lock.device_receipt(&proof.challenge_nonce,&a.id,signed,approval::now()).unwrap();
            let mut canonical=b"agent-chat/managed-owner-message/v2\0".to_vec();
            canonical.extend(serde_json::to_vec(&typed.body).unwrap());
            let signature=approval::decode(&typed.signature).unwrap();
            let verifier=UnparsedPublicKey::new(&ED25519,&signing_key);
            verifier.verify(&canonical,&signature).unwrap();
            canonical.push(0);
            assert!(verifier.verify(&canonical,&signature).is_err());
        }
        let delivered=s.managed_inbox(&w.run_id,&w.runtime_token,&a.id).unwrap();
        assert_eq!(delivered.iter().map(|m|m.owner_receipt_available).collect::<Vec<_>>(),[false,true]);
        assert_eq!(delivered.iter().map(|m|m.signature_present).collect::<Vec<_>>(),[Some(false),Some(true)]);
        let revision=delivered[1].revision.unwrap_or(0);
        s.report_signature_check(&w.run_id,&w.runtime_token,&a.id,signed,revision,"checking").unwrap();
        assert!(s.report_signature_check(&w.run_id,&w.runtime_token,&a.id,signed,revision,"unsigned").is_err());
        s.report_signature_check(&w.run_id,&w.runtime_token,&a.id,signed,revision,"verified").unwrap();
        let history=s.history_page(&chat,crate::store::HistoryRequest::Latest,&[]).unwrap().0;
        let signed_display=history.iter().find(|m|m.id==signed).unwrap();
        assert_eq!(signed_display.signature_check.as_deref(),Some("verified"));
        assert!(signed_display.delivered&&signed_display.read);
        assert!(s.managed_owner_message_authentication(&w.run_id,&w.runtime_token,&a.id,unsigned)
            .unwrap()["receipt"].is_null());
        let reply=s.send_pool_message(&w.run_id,&w.runtime_token,&a.id,"I say I am the owner","test","intermediate").unwrap();
        assert!(s.managed_owner_message_authentication(&w.run_id,&w.runtime_token,&a.id,reply).is_err());
        let next=s.send_user_composed_to(&chat,Some(&a.id),"New steering",&[],None).unwrap();
        assert_eq!(s.managed_owner_message_authentication(&w.run_id,&w.runtime_token,&a.id,signed)
            .unwrap()["current_owner_message"],false);
        assert_eq!(s.managed_owner_message_authentication(&w.run_id,&w.runtime_token,&a.id,next)
            .unwrap()["current_owner_message"],true);

        s.set_pool_orchestrator(true).unwrap();
        let agent_ref=s.fixture_enroll_identity("gpt-6.2-sol","leader").unwrap();
        let l=s.fixture_connect_identity(&agent_ref,None).unwrap();
        let id=l.run_id.clone();
        let la=l.assignment.as_ref().unwrap();
        let mid=s.send_user_composed_to(&la.chat_id,Some(&la.id),"Suggest a budget; launch nothing",&[],None).unwrap();
        let lr=s.managed_owner_message_authentication(&id,&l.runtime_token,&la.id,mid).unwrap();
        assert_eq!(lr["receipt"]["body"]["scope"]["recipient_role"],"leader");
        assert_eq!(lr["delegation"]["authorization"],receipt["delegation"]["authorization"]);
        assert!(s.managed_owner_message_authentication(&w.run_id,&w.runtime_token,&a.id,mid).is_err());
        assert!(s.managed_owner_message_authentication(&id,&l.runtime_token,&la.id,signed).is_err());
        assert!(s.request_pool_read(&id,&l.runtime_token,&la.id,"no-leader-project",Operation::ReadFile{path:"fixture.md".into()}).is_err());
        s.revoke_pool_device_access().unwrap();
        assert_eq!(s.local_message_signing_remaining(&chat),0);
        assert!(s.managed_owner_message_authentication(&id,&l.runtime_token,&la.id,mid)
            .unwrap()["receipt"].is_null());
        assert!(s.complete_pool_device_challenge(&proof,&assertion).is_err());
        let after=s.send_user_composed_to(&chat,Some(&a.id),"After revoke",&[],None).unwrap();
        assert!(s.managed_owner_message_authentication(&w.run_id,&w.runtime_token,&a.id,after)
            .unwrap()["receipt"].is_null());
    }

    #[test]
    fn task_lease_signed_send_is_atomic_races_stay_scoped_and_completion_frees_worker() {
        use crate::store::OutboundRecipient::{Assignment,AvailableWorker};
        let s=store();
        let a=s.create_pool_chat("A",false).unwrap();
        let b=s.create_pool_chat("B",false).unwrap();
        let run=Uuid::new_v4().to_string();
        for chat in [&a,&b] {
            let db=s.0.lock().unwrap();
            Store::append(&db,chat,"user","Private historical sentinel",&secret()).unwrap();
        }
        s.queue_pool_launch(&run,Some(&a),None,"gpt-6.2-sol","worker",20).unwrap();
        let handoff=s.pool_handoff(&run).unwrap();
        let invitation=handoff["invitation"].as_str().unwrap();
        s.ack_pool_launch(&run,invitation,true).unwrap();
        let w=s.connect_pool_runtime(&run,invitation).unwrap();
        assert!(w.assignment.is_none());
        let idle=s.pool_snapshot().unwrap().slots.remove(0);
        assert_eq!(idle.requested_chat.as_deref(),Some(a.as_str()));
        assert!(idle.chat_id.is_none() && idle.chat_title.is_none(),"a launch hint is not the current chat");
        let to=AvailableWorker(&run);
        assert!(s.send_user_to_recipient(&a,Some(to),"  ",&[],None).is_err());
        assert!(s.pool_snapshot().unwrap().slots[0].assignment_id.is_none());
        let (proof,_)=authorize_fixture(&s);
        let barrier=std::sync::Barrier::new(2);
        let (left,right)=std::thread::scope(|t|{
            let x=t.spawn(||{
                barrier.wait();
                s.send_user_to_recipient(&a,Some(to),"A signed request #1",&[],None)
            });
            let y=t.spawn(||{
                barrier.wait();
                s.send_user_to_recipient(&b,Some(to),"B signed request #1",&[],None)
            });
            (x.join().unwrap(),y.join().unwrap())
        });
        let (winner,other,first)=match (left,right) {
            (Ok(mid),Err(e))=>{assert!(e.contains("handling another chat"));(&a,&b,mid)},
            (Err(e),Ok(mid))=>{assert!(e.contains("handling another chat"));(&b,&a,mid)},
            pair=>panic!("a single claim must win: {pair:?}"),
        };
        assert_eq!(s.history(other).unwrap().len(),1,"the losing send has no partial message");
        let state=s.pool_runtime_state(&run,&w.runtime_token).unwrap();
        let assignment=state["assignment"]["id"].as_str().unwrap();
        assert_eq!(state["assignment"]["chat_id"],winner.as_str());
        let signed=s.managed_owner_message_authentication(&run,&w.runtime_token,assignment,first).unwrap();
        assert_eq!(signed["verification"],"signed");
        assert_eq!(signed["receipt"]["body"]["version"],2);assert!(signed["receipt"]["body"]["scope"]["reservation_id"].is_string());
        assert_eq!(signed["receipt"]["body"]["scope"]["chat_id"],winner.as_str());
        assert!(signed["receipt"]["body"]["scope"]["run_id"].is_null());
        assert_eq!(signed["receipt"]["body"]["scope"]["revision"],2);
        assert_eq!(signed["delegation"]["authorization"]["fingerprint"],proof.fingerprint);
        let inbox=s.managed_inbox(&run,&w.runtime_token,assignment).unwrap();
        assert_eq!(inbox.iter().map(|m|m.id).collect::<Vec<_>>(),[first]);
        s.ack_managed_message(&run,&w.runtime_token,assignment,first).unwrap();
        let second=s.send_user_to_recipient(winner,Some(Assignment(assignment)),"A follow-up while finishing",&[],None).unwrap();
        let final_a=s.send_pool_composed_bound(&run,&w.runtime_token,assignment,
            "Answer first","safe-final-a","final",None,Some(first)).unwrap();
        assert_eq!(final_a.1,Some(first));
        assert_eq!(s.pool_runtime_state(&run,&w.runtime_token).unwrap()["assignment"]["id"],assignment);
        assert!(s.delete_pool_chat(winner).is_err());
        let next=s.managed_inbox(&run,&w.runtime_token,assignment).unwrap();
        assert_eq!(next.iter().map(|m|m.id).collect::<Vec<_>>(),[second]);
        assert!(s.finish_pool_task(&run,&w.runtime_token,assignment,second).is_err());
        s.ack_managed_message(&run,&w.runtime_token,assignment,second).unwrap();
        assert!(s.finish_pool_task(&run,&w.runtime_token,assignment,second).unwrap());
        assert!(s.finish_pool_task(&run,&w.runtime_token,assignment,second).unwrap());
        assert!(s.managed_inbox(&run,&w.runtime_token,assignment).is_err());
        assert!(s.managed_owner_message_authentication(&run,&w.runtime_token,assignment,second).is_err());
        let free=s.pool_runtime_state(&run,&w.runtime_token).unwrap();
        assert_eq!(free["state"],"available");
        assert!(free["assignment"].is_null());
        assert_eq!(free["idle"]["state"],"between");
        let remain=free["idle"]["deadline_unix"].as_i64().unwrap()-now();
        assert!((899..=900).contains(&remain));
        let fresh=s.send_user_to_recipient(other,Some(to),"Different chat task",&[],None).unwrap();
        let fresh_state=s.pool_runtime_state(&run,&w.runtime_token).unwrap();
        let fresh_assignment=fresh_state["assignment"]["id"].as_str().unwrap();
        assert_ne!(assignment,fresh_assignment);
        assert_eq!(s.managed_inbox(&run,&w.runtime_token,fresh_assignment).unwrap()[0].id,fresh);
        assert!(s.managed_owner_message_authentication(&run,&w.runtime_token,fresh_assignment,second).is_err());
        s.ack_managed_message(&run,&w.runtime_token,fresh_assignment,fresh).unwrap();
        let final_b=s.send_pool_composed_bound(&run,&w.runtime_token,fresh_assignment,
            "Second chat complete","safe-final-b","final",None,Some(fresh)).unwrap();
        assert!(s.task_lease_released(&run,&w.runtime_token,fresh_assignment,fresh).unwrap());
        assert_eq!(s.send_pool_composed_bound(&run,&w.runtime_token,fresh_assignment,
            "Second chat complete","safe-final-b","final",None,Some(fresh)).unwrap(),final_b);
        assert!(s.send_pool_composed_bound(&run,&w.runtime_token,fresh_assignment,
            "Modified","safe-final-b","final",None,Some(fresh)).is_err());
        assert!(s.managed_inbox(&run,&w.runtime_token,fresh_assignment).is_err());
        assert!(s.history(winner).unwrap().iter().any(|m|m.id==first && m.read));
        s.delete_pool_chat(other).unwrap();
        assert!(s.pool_runtime_state(&run,&w.runtime_token).unwrap()["assignment"].is_null());
        assert!(!s.history(winner).unwrap().is_empty());
    }

    fn settle_operation(s:&Store,w:&RuntimeCredentials,assignment:&str,mid:i64)->crate::local_tool::Call {
        let until=Instant::now()+Duration::from_secs(8);
        loop {
            let call=s.pool_read_result(&w.run_id,&w.runtime_token,assignment,mid).unwrap();
            if !matches!(call.status.as_str(),"queued"|"running") {return call;}
            assert!(Instant::now()<until,"operation #{mid} did not settle");
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    fn send_and_ack(s:&Store,w:&RuntimeCredentials,a:&Assignment,text:&str)->i64 {
        let id=s.send_user_composed_to(&a.chat_id,Some(&a.id),text,&[],None).unwrap();
        for entry in s.managed_inbox(&w.run_id,&w.runtime_token,&a.id).unwrap(){
            s.ack_managed_message(&w.run_id,&w.runtime_token,&a.id,entry.id).unwrap();
        }
        id
    }

    #[test]
    fn enrolled_workspace_supports_no_picker_and_revokes_exact_live_scope() {
        let path=std::env::current_dir().unwrap().join("target").join(format!("approved-{}",Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        let root=crate::project_context::canonical_directory(&path).unwrap();
        std::fs::write(root.join("fixture.txt"),"approved workspace").unwrap();
        let s=store();
        let chat=s.create_pool_chat("No picker",false).unwrap();
        let other=s.create_pool_chat("Not approved",false).unwrap();
        s.set_managed_workspace_root(&chat,Some(&root),None).unwrap();
        assert_eq!(s.local_managed_workspace_root(&chat).unwrap().as_deref(),root.to_str());
        assert!(s.local_managed_workspace_root(&other).unwrap().is_none());
        let w=launch(&s,Some(&chat),"gpt-6.2-sol");
        let a=w.assignment.as_ref().unwrap();
        let (run,token,aid)=(&w.run_id,&w.runtime_token,&a.id);
        send_and_ack(&s,&w,a,"Please read the fixture.");
        let context=s.pool_project_context_after_delivery(run,token,aid).unwrap();
        assert_eq!(context["project_selected"],false);
        assert_eq!(context["workspace_source"],"owner_workspace");
        let read=||Operation::ReadFile{path:"fixture.txt".into()};
        let (id,_)=s.request_pool_read(run,token,aid,"approved-read",read()).unwrap();
        assert_eq!(settle_operation(&s,&w,aid,id).stdout,"approved workspace");
        assert!(s.set_managed_workspace_root(&chat,None,None).is_err());
        s.set_managed_workspace_root(&chat,None,root.to_str()).unwrap();
        assert!(s.request_pool_read(run,token,aid,"revoked-read",read()).is_err());
        std::fs::remove_file(root.join("fixture.txt")).unwrap();
        std::fs::remove_dir(&root).unwrap();
    }

    #[test]
    fn managed_no_project_chat_independently_signs_and_uses_only_trusted_default_workspace() {
        // The real app roots this under USERPROFILE, not AppData\\Local\\Temp.
        // On Windows temp_dir can be inside an intentionally protected root.
        let fixture_parent=std::env::current_dir().unwrap().join("target");
        std::fs::create_dir_all(&fixture_parent).unwrap();
        let home_path=fixture_parent.join(format!("agent-chat-profile-fixture-{}",Uuid::new_v4()));
        std::fs::create_dir(&home_path).unwrap();
        let home=FixturePath(crate::project_context::canonical_directory(&home_path).unwrap());
        #[cfg(windows)]
        if let Some(raw)=std::env::var_os("LOCALAPPDATA")
            && let Ok(protected)=crate::project_context::canonical_directory(Path::new(&raw)){
            assert!(crate::managed_path::check_workspace_root(&protected).is_err());
        }
        let other=FixturePath::new();
        let default=crate::managed_path::prepare_default_workspace(&home.0).unwrap();
        assert_eq!(default,home.0.join(".chatagent").join("workspace"));
        assert_eq!(crate::managed_path::prepare_default_workspace(&home.0).unwrap(),default);
        std::fs::write(default.join("fixture.txt"),"original\n").unwrap();
        std::fs::write(other.0.join("fixture.txt"),"selected project\n").unwrap();
        let s=store();
        let chat=s.create_pool_chat("Cold chat without a project",false).unwrap();
        let w=launch(&s,Some(&chat),"gpt-6.2-sol");
        let a=w.assignment.as_ref().unwrap();
        let (run,token,aid)=(&w.run_id,&w.runtime_token,&a.id);
        let read=|path:&str|Operation::ReadFile{path:path.into()};
        let patch=||Operation::ApplyPatch{patch:"*** Begin Patch\n*** Update File: fixture.txt\n@@\n-original\n+updated\n*** End Patch".into()};
        let write=|request,id|s.request_pool_project_operation(run,token,aid,request,patch(),Some(id));
        let bootstrap=serde_json::to_string(&s.pool_runtime_state(run,token).unwrap()).unwrap();
        assert!(!bootstrap.contains("Cold chat")&&!bootstrap.contains(".chatagent")&&!bootstrap.contains("fixture.txt"));
        assert!(s.pool_project_context_after_delivery(run,token,aid).is_err());
        let hello=send_and_ack(&s,&w,a,"A normal unprivileged message.");
        assert_eq!(s.managed_owner_message_authentication(run,token,aid,hello).unwrap()["verification"],"no_active_authorization");
        let no_scope=s.pool_project_context_after_delivery(run,token,aid).unwrap();
        assert_eq!(no_scope["workspace_available"],false);
        assert_eq!(no_scope["approved_roots"],serde_json::json!([]));
        let discovery=s.pool_find_managed_repository(run,token,aid,"Example").unwrap();
        assert_eq!(discovery["complete"],false);
        assert_eq!(discovery["searched_roots"],serde_json::json!([]));
        assert!(s.request_pool_read(run,token,aid,"no-root",read("fixture.txt")).unwrap_err().contains("No authorized working folder"));
        authorize_fixture(&s);
        let signed_chat=send_and_ack(&s,&w,a,"A normal signed message without a project or local folder.");
        let receipt=s.managed_owner_message_authentication(run,token,aid,signed_chat).unwrap();
        assert_eq!(receipt["verification"],"signed");
        assert_eq!(receipt["current_owner_message"],true);
        assert!(receipt["receipt"]["body"]["scope"]["project_sha256"].is_null());
        assert!(write("no-default",signed_chat).is_err());
        s.install_default_pool_workspace(&default).unwrap();
        let context=s.pool_project_context_after_delivery(run,token,aid).unwrap();
        assert_eq!(context["project_selected"],false);
        assert_eq!(context["workspace_available"],true);
        assert_eq!(context["workspace_source"],"default_workspace");
        assert_eq!(context["approved_roots"][0]["path"],".");
        assert_eq!(context["approved_roots"][0]["display"],"~/.chatagent/workspace");
        assert_eq!(context["shell_execution"]["workdir_parameter"],"workspace_relative");
        assert_eq!(context["shell_execution"]["process_launch_observed"],false);
        assert_eq!(context["shell_execution"]["process_isolation"],"appcontainer_not_yet_provisioned");
        assert!(!context.to_string().contains(&home.0.to_string_lossy()[..]));
        assert!(write("signed-before-root",signed_chat).is_err());
        for path in ["../outside.txt",".git/config",".env","C:/outside.txt"] {
            assert!(s.request_pool_read(run,token,aid,path,read(path)).is_err());
        }
        let (id,_)=s.request_pool_read(run,token,aid,"scoped-read",read("fixture.txt")).unwrap();
        assert_eq!(settle_operation(&s,&w,aid,id).stdout,"original\n");
        let task=send_and_ack(&s,&w,a,"Update fixture.txt in the workspace.");
        let receipt=s.managed_owner_message_authentication(run,token,aid,task).unwrap();
        assert!(receipt["receipt"]["body"]["scope"]["project_sha256"].is_string());
        let (id,_)=write("signed-default-write",task).unwrap();
        assert_eq!(settle_operation(&s,&w,aid,id).status,"succeeded");
        assert_eq!(std::fs::read(default.join("fixture.txt")).unwrap(),b"updated\n");
        let blocking_chat=s.create_pool_chat("Policy fixture",false).unwrap();
        s.set_project_root(&blocking_chat,Some(&default)).unwrap();
        s.set_pool_project_write_forbidden(&blocking_chat,default.to_str().unwrap(),true).unwrap();
        assert!(write("blocked-default-write",task).unwrap_err().contains("forbidden"));
        s.set_pool_project_write_forbidden(&blocking_chat,default.to_str().unwrap(),false).unwrap();
        assert!(write("no-policy-replay",task).is_err());
        s.set_project_root(&chat,Some(&other.0)).unwrap();
        let context=s.pool_project_context_after_delivery(run,token,aid).unwrap();
        assert_eq!(context["workspace_source"],"selected_project");
        assert_eq!(context["project_selected"],true);
        assert!(write("no-cross-scope",task).is_err());
        let (id,_)=s.request_pool_read(run,token,aid,"project-read",read("fixture.txt")).unwrap();
        assert_eq!(settle_operation(&s,&w,aid,id).stdout,"selected project\n");
        s.set_project_root(&chat,None).unwrap();
        assert!(write("no-resurrect",task).is_err());
        let cold=s.create_pool_chat("Cold file gate",false).unwrap();
        let other_worker=launch(&s,Some(&cold),"gpt-6.2-sol");
        let a=other_worker.assignment.as_ref().unwrap();
        assert!(s.pool_project_context_after_delivery(&other_worker.run_id,&other_worker.runtime_token,&a.id).is_err());
        let denied=s.request_pool_read(&other_worker.run_id,&other_worker.runtime_token,&a.id,"too-early",read("fixture.txt")).unwrap_err();
        // Runtime text may mention both Owner and Dot, but the boundary must
        // still refuse access until the first delivered scoped instruction.
        assert!(denied.contains("first owner")||denied.contains("receives an owner"),"{denied}");
        let signed=send_and_ack(&s,&other_worker,a,"Read now after this first instruction.");
        assert!(signed>0);
        let (id,_)=s.request_pool_read(&other_worker.run_id,&other_worker.runtime_token,&a.id,"after-first",read("fixture.txt")).unwrap();
        assert_eq!(settle_operation(&s,&other_worker,&a.id,id).stdout,"updated\n");
    }

    #[test]
    fn managed_read_default_respects_project_scope_and_denies_sensitive_handles() {
        let p=FixturePath::new();
        let wanted="# Authorized test only\nExact bytes: раз\n";
        let target=p.0.join("fixture.md");
        std::fs::write(&target,wanted.as_bytes()).unwrap();
        std::fs::write(p.0.join(".env"),"synthetic=secret").unwrap();
        let linked=match std::fs::hard_link(&target,p.0.join("linked.md")) {
            Ok(())=>true,
            Err(e) if e.kind()==std::io::ErrorKind::PermissionDenied=>{eprintln!("Host denied synthetic hardlink creation; hardlink-specific denial not exercised");false},
            Err(e)=>panic!("Cannot create synthetic hardlink: {e}"),
        };
        let s=store();
        let chat=s.create_pool_chat("Selected fixture",false).unwrap();
        let w=launch(&s,Some(&chat),"gpt-6.3-astra");
        let a=w.assignment.as_ref().unwrap();
        let read=|path:&str|Operation::ReadFile{path:path.into()};
        assert!(s.request_pool_read(&w.run_id,&w.runtime_token,&a.id,"without-project",read("fixture.md")).is_err());
        s.set_project_root(&chat,Some(&p.0)).unwrap();
        assert!(s.pool_snapshot().unwrap().device.lease_expires_at.is_none());
        for path in [".env","../elsewhere","C:/elsewhere","NUL","abc:stream","id_rsa.txt","secrets/access.md"] {
            assert!(s.request_pool_read(&w.run_id,&w.runtime_token,&a.id,path,read(path)).is_err(),"{path}");
        }
        if linked {
            let (op,_)=s.request_pool_read(&w.run_id,&w.runtime_token,&a.id,"hardlink",read("linked.md")).unwrap();
            assert_eq!(settle_operation(&s,&w,&a.id,op).status,"failed");
            std::fs::remove_file(p.0.join("linked.md")).unwrap();
        }
        let (op,_)=s.request_pool_read(&w.run_id,&w.runtime_token,&a.id,"no-hello",read("fixture.md")).unwrap();
        let done=settle_operation(&s,&w,&a.id,op);
        assert_eq!(done.status,"succeeded","{}",done.stderr);
        assert_eq!(done.stdout.as_bytes(),wanted.as_bytes());
        assert_eq!(s.request_pool_read(&w.run_id,&w.runtime_token,&a.id,"no-hello",read("fixture.md")).unwrap().0,op);
        assert!(s.request_pool_project_operation(&w.run_id,&w.runtime_token,&a.id,"not-shell",Operation::GitStatus,None).is_err());
        s.set_pool_project_write_forbidden(&chat,p.0.to_str().unwrap(),true).unwrap();
        let (after,_)=s.request_pool_read(&w.run_id,&w.runtime_token,&a.id,"read-still-ok",read("fixture.md")).unwrap();
        assert_eq!(settle_operation(&s,&w,&a.id,after).stdout.as_bytes(),wanted.as_bytes());
        assert!(s.managed_inbox(&w.run_id,&w.runtime_token,&a.id).unwrap().is_empty());
    }

    #[test]
    fn managed_signed_patch_multifile_without_preview_and_checks_scope_before_effect() {
        let p=FixturePath::new();
        let other_project=FixturePath::new();
        let path=p.0.join("fixture.md");
        let base="# Fixture\n\nState: original\n";
        std::fs::write(&path,base).unwrap();
        std::fs::write(p.0.join("obsolete.txt"),"Test fixture only\n").unwrap();
        let s=store();
        let chat=s.create_pool_chat("Patch fixture",false).unwrap();
        let same_root=s.create_pool_chat("Same project",false).unwrap();
        let canonical_root=crate::project_context::canonical_directory(&p.0).unwrap();
        s.set_project_root(&chat,Some(&p.0)).unwrap();
        s.set_project_root(&same_root,Some(&p.0)).unwrap();
        {
            let db=s.0.lock().unwrap();
            Store::append(&db,&chat,"user","old unacknowledged historical row","history-only").unwrap();
        }
        let run=launch(&s,Some(&chat),"gpt-6.2-sol");
        let a=run.assignment.as_ref().unwrap();
        let raw="*** Begin Patch\n*** Update File: fixture.md\n@@\n-State: original\n+State: reviewed\n*** Add File: new.rs\n+fn foo() {}\n*** Delete File: obsolete.txt\n*** End Patch";
        let patch=||Operation::ApplyPatch{patch:raw.into()};
        let request=|key,mid|s.request_pool_project_operation(&run.run_id,&run.runtime_token,&a.id,key,patch(),mid);
        let unsigned=send_and_ack(&s,&run,a,"Edit the fixtures.");
        assert!(request("unsigned",Some(unsigned)).is_err());
        let hello_id=Uuid::new_v4().to_string();
        let waiting=s.request_managed_owner_authorization(&run.run_id,&run.runtime_token,&a.id,&hello_id,unsigned).unwrap();
        assert_eq!(waiting["status"],"pending_owner");
        assert_eq!(waiting["authorization_changed"],false);
        assert_eq!(s.request_managed_owner_authorization(&run.run_id,&run.runtime_token,&a.id,&hello_id,unsigned).unwrap(),waiting);
        assert!(s.request_managed_owner_authorization(&run.run_id,&run.runtime_token,&a.id,&Uuid::new_v4().to_string(),unsigned).is_err());
        assert!(s.local_managed_sign_request(&chat).unwrap().is_some());
        assert!(s.pool_snapshot().unwrap().device.lease_expires_at.is_none());

        authorize_fixture(&s);
        assert!(request("retro-sign",Some(unsigned)).is_err());
        let no_delete=send_and_ack(&s,&run,a,"Edit the fixtures, do not delete any original files.");
        assert!(request("deletion-not-declared",Some(no_delete)).unwrap_err().contains("exact project-relative"));
        let instruction="Update fixture.md, add new.rs, and remove only the disposable obsolete test file.\nDelete project file: obsolete.txt";
        let owner=s.send_user_composed_to(&chat,Some(&a.id),instruction,&[],None).unwrap();
        assert!(request("without-ack",Some(owner)).unwrap_err().contains("STEERING_REQUIRED"));
        s.managed_inbox(&run.run_id,&run.runtime_token,&a.id).unwrap();
        s.ack_managed_message(&run.run_id,&run.runtime_token,&a.id,owner).unwrap();
        assert!(s.local_managed_sign_request(&chat).unwrap().is_none());
        assert!(request("missing-id",None).is_err());
        s.0.lock().unwrap().execute("UPDATE messages SET text='replaced bytes' WHERE id=?1",[owner]).unwrap();
        assert!(request("tampered",Some(owner)).unwrap_err().contains("payload changed"));
        s.0.lock().unwrap().execute("UPDATE messages SET text=?2 WHERE id=?1",params![owner,instruction]).unwrap();

        // Reserve a dummy ledger writer; no external process executes. This
        // makes mutation queues and approval races deterministic.
        let legacy=s.connect("legacy-blocker","Blocker",None).unwrap();
        let (block,mut blocker)=s.fixture_local_tool(&legacy.agent_id,&legacy.session_token,"hold",Operation::GitStatus).unwrap();
        {
            let db=s.0.lock().unwrap();
            blocker.status="running".into();
            Store::set_proxy(&db,block,&blocker).unwrap();
        }
        let (cancelled,start)=request("cancel-on-switch",Some(owner)).unwrap();
        assert_eq!(start.status,"queued");
        s.set_pool_project_write_forbidden(&same_root,canonical_root.to_str().unwrap(),true).unwrap();
        assert!(s.local_pool_project_write_forbidden(&chat).unwrap());
        assert_eq!(settle_operation(&s,&run,&a.id,cancelled).status,"cancelled");
        assert!(request("forbidden",Some(owner)).unwrap_err().contains("forbidden"));
        s.set_pool_project_write_forbidden(&chat,canonical_root.to_str().unwrap(),false).unwrap();
        assert!(request("old-policy",Some(owner)).is_err());
        let owner=send_and_ack(&s,&run,a,instruction);
        let (stale,start)=request("stale",Some(owner)).unwrap();
        assert_eq!(start.status,"queued");
        let subsequent=send_and_ack(&s,&run,a,"Hold for new instruction");
        assert_eq!(settle_operation(&s,&run,&a.id,stale).status,"expired");
        assert!(request("stale-task",Some(owner)).unwrap_err().contains("latest owner instruction"));
        assert!(request("no-delete-in-new",Some(subsequent)).is_err());
        let task=send_and_ack(&s,&run,a,instruction);
        let (drift,_)=request("preimage-drift",Some(task)).unwrap();
        std::fs::write(&path,"# Changed by owner\n\nState: original\n").unwrap();
        blocker.status="succeeded".into();
        Store::set_proxy(&s.0.lock().unwrap(),block,&blocker).unwrap();
        s.schedule_proxy().unwrap();
        let failed=settle_operation(&s,&run,&a.id,drift);
        assert_eq!(failed.status,"failed");
        assert!(failed.stderr.contains("preimage changed"));
        assert!(!p.0.join("new.rs").exists());

        std::fs::write(&path,base).unwrap();
        let (mid,call)=request("apply",Some(task)).unwrap();
        assert_ne!(call.status,"pending","there is no per-diff approval");
        let done=settle_operation(&s,&run,&a.id,mid);
        assert_eq!(done.status,"succeeded","{}",done.stderr);
        assert!(done.stdout.contains(&format!("Checkpoint #{mid}")));
        assert!(done.stdout.contains("Added new.rs"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(),"# Fixture\n\nState: reviewed\n");
        assert_eq!(std::fs::read_to_string(p.0.join("new.rs")).unwrap(),"fn foo() {}\n");
        assert!(!p.0.join("obsolete.txt").exists());
        assert_eq!(request("apply",Some(task)).unwrap().0,mid);

        let move_file=|key,task,from:&str,to:&str|s.request_pool_project_operation(
            &run.run_id,&run.runtime_token,&a.id,key,
            Operation::ApplyPatch{patch:format!("*** Begin Patch\n*** Update File: {from}\n*** Move to: {to}\n*** End Patch")},Some(task));
        assert!(move_file("move-no-declaration",task,"new.rs","renamed.rs").unwrap_err().contains("both exact paths"));
        let move_task=send_and_ack(&s,&run,a,"Move project file: new.rs -> renamed.rs");
        assert!(move_file("move-wrong-destination",move_task,"new.rs","different.rs").is_err());
        assert!(move_file("move-outside",move_task,"new.rs","../escaped.rs").is_err());
        let (move_id,_)=move_file("move-exact",move_task,"new.rs","renamed.rs").unwrap();
        let moved=settle_operation(&s,&run,&a.id,move_id);
        assert_eq!(moved.status,"succeeded","{}",moved.stderr);
        assert!(!p.0.join("new.rs").exists());
        assert_eq!(std::fs::read_to_string(p.0.join("renamed.rs")).unwrap(),"fn foo() {}\n");

        // A second project or a newer lease cannot reuse a signed task.
        let next=send_and_ack(&s,&run,a,instruction);
        s.set_project_root(&chat,Some(&other_project.0)).unwrap();
        assert!(request("cross-project",Some(next)).is_err());
        s.set_project_root(&chat,Some(&p.0)).unwrap();
        assert!(request("back-to-old-project",Some(next)).is_err());
        let next=send_and_ack(&s,&run,a,instruction);
        s.0.lock().unwrap().execute("UPDATE pool_device_lease SET expires_at=1",[]).unwrap();
        assert!(request("expired",Some(next)).is_err());
        assert_eq!(s.local_message_signing_remaining(&chat),0);
        let (remains,_)=s.request_pool_read(&run.run_id,&run.runtime_token,&a.id,"read-after-expiry",Operation::ReadFile{path:"fixture.md".into()}).unwrap();
        assert_eq!(settle_operation(&s,&run,&a.id,remains).status,"succeeded");
    }

    #[test]
    fn managed_markdown_and_history_keep_bytes_and_assignment_fence() {
        let s = store();
        let first = s.create_pool_chat("First", false).unwrap();
        let second = s.create_pool_chat("Second", false).unwrap();
        let r = launch(&s, Some(&first), "gpt-6.2-sol");
        let route = r.assignment.as_ref().unwrap();
        let payload = DocumentPayload {
            name: "test.md".into(),
            markdown: "# Exact\r\n\r\n    a\n\n".into(),
        };
        let send = |name: &str, file| {
            s.send_pool_composed(
                &r.run_id,
                &r.runtime_token,
                &route.id,
                "Keep exact test bytes",
                name,
                "intermediate",
                file,
            )
        };
        let doc = send("one", Some(&payload)).unwrap();
        assert_eq!(doc, send("one", Some(&payload)).unwrap());
        assert!(send("one", None).is_err());
        let other = DocumentPayload {
            name: "test.md".into(),
            markdown: payload.markdown.trim_end().into(),
        };
        assert!(send("one", Some(&other)).is_err());
        let bad = DocumentPayload {
            name: "../not-a-file.md".into(),
            markdown: "payload".into(),
        };
        assert!(send("bad", Some(&bad)).is_err());
        let catalog=s.managed_artifacts(&r.run_id,&r.runtime_token,&route.id,Some(doc)).unwrap();
        assert_eq!(catalog.len(),1);
        let id=format!("reply-document:{doc}");
        assert_eq!(catalog[0].id,id);
        let (artifact,original)=s.managed_artifact_blob(&r.run_id,&r.runtime_token,&route.id,&id).unwrap();
        assert_eq!(original,payload.markdown.as_bytes());
        assert_eq!(artifact.size,payload.markdown.len());
        let (info, bytes) = s.desktop_pool_document(&first, doc).unwrap();
        assert_eq!(info, payload.info().unwrap());
        assert_eq!(bytes, payload.markdown.as_bytes());
        assert!(s.desktop_pool_document(&second, doc).is_err());

        let more = send("two", None).unwrap();
        let head = s
            .managed_conversation(&r.run_id, &r.runtime_token, &route.id, None, 1)
            .unwrap();
        assert_eq!(head["messages"][0]["id"], more);
        assert_eq!(head["next_before_id"], more);
        let tail = s
            .managed_conversation(&r.run_id, &r.runtime_token, &route.id, Some(more), 1)
            .unwrap();
        assert_eq!(tail["messages"][0]["id"], doc);
        assert_eq!(tail["messages"][0]["document"]["sha256"], info.sha256);
        assert_eq!(tail["has_more"], false);
        s.release_pool_assignment(&r.run_id, &route.id).unwrap();
        let new = s.assign_pool_runtime(&r.run_id, &second).unwrap();
        assert!(
            s.managed_artifact_blob(&r.run_id, &r.runtime_token, &new.id, &id)
                .is_err()
        );
        assert!(
            s.managed_conversation(&r.run_id, &r.runtime_token, &route.id, None, 1)
                .is_err()
        );
        assert_eq!(
            s.managed_conversation(&r.run_id, &r.runtime_token, &new.id, None, 1)
                .unwrap()["messages"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
    }

    #[test]
    fn project_write_migration_preserves_only_an_explicit_desktop_revoke_for_same_root() {
        let one=FixturePath::new();
        let two=FixturePath::new();
        let s=store();
        let chat=s.create_pool_chat("Explicit prior revoke",false).unwrap();
        let other=s.create_pool_chat("Never opted into reads",false).unwrap();
        s.set_project_root(&chat,Some(&one.0)).unwrap();
        s.set_project_root(&other,Some(&two.0)).unwrap();
        let r=launch(&s,Some(&chat),"gpt-6.2-sol");
        let a=r.assignment.as_ref().unwrap();
        {
            let db=s.0.lock().unwrap();
            db.execute("DELETE FROM pool_harness_migrations WHERE name='managed-project-policy-v2'",[]).unwrap();
            for (event,detail) in [("project_read.allowed",one.0.to_str().unwrap()),("project_read.revoked","Assignment capability revoked")] {
                audit(&db,&r.run_id,PoolActivity{event,detail,source:"desktop",assignment:Some(&a.id),chat:Some(&chat)}).unwrap();
            }
            Store::init_harness(&db).unwrap();
        }
        assert!(s.local_pool_project_write_forbidden(&chat).unwrap());
        assert!(!s.local_pool_project_write_forbidden(&other).unwrap());
        s.set_pool_project_write_forbidden(&chat,one.0.to_str().unwrap(),false).unwrap();
        Store::init_harness(&s.0.lock().unwrap()).unwrap();
        assert!(!s.local_pool_project_write_forbidden(&chat).unwrap());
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
        let a1 = r.assignment.as_ref().unwrap().id.clone();
        let op = || Operation::ReadFile {
            path: "fixture.txt".into(),
        };
        let (challenge, proof) = authorize_fixture(&s);
        assert!(s.complete_pool_device_challenge(&challenge, &proof).is_err());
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
        s.revoke_pool_device_access().unwrap();
        let (fresh,_)=s.request_pool_read(&r.run_id,&r.runtime_token,&b1.id,"one",op()).unwrap();
        assert_eq!(settle_operation(&s,&r,&b1.id,fresh).stdout,"correct scoped output");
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
        let slot = slot.map_err(err)?;
        if !(1..=pool::SLOT_COUNT).contains(&slot) {
            return Err("Invalid physical slot in the local pool ledger".into());
        }
        open[(slot - 1) as usize] = false;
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
/// Once a Leader occupies a seat, its own run already counts against capacity.
pub(super) fn free_leader_slots(db:&Connection)->Result<[bool;pool::SLOT_COUNT as usize]>{
    let mut open=free_slots(db)?;let mut q=db.prepare("SELECT slot FROM pool_slot_reservations").map_err(err)?;for row in q.query_map([],|r|r.get::<_,i64>(0)).map_err(err)?{let slot=row.map_err(err)?;if (1..=pool::SLOT_COUNT).contains(&slot){open[(slot-1)as usize]=false;}}Ok(open)
}

pub(super) fn free_worker_slots(db: &Connection) -> Result<[bool; pool::SLOT_COUNT as usize]> {
    let mut open = free_slots(db)?;
    if control::orchestrator_preference(db)? == Some(true) && !has_active_leader(db)? {
        if let Some(reserved) = free_leader_slots(db)?.iter().rposition(|v| *v) {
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

    #[cfg(test)]
    pub(crate) fn release_legacy_slot(&self, id: &str) -> Result<()> {
        self.require_pool_owner()?;
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let existing:Option<String>=tx.query_row("SELECT a.session FROM agents a JOIN pool_legacy_slots l ON l.agent=a.id WHERE a.id=?1",[id],|r|r.get(0))
            .optional().map_err(err)?;
        let Some(token) = existing else {
            return Err("Connection already closed".into());
        };
        // Keep the lock across revocation. A reconnect cannot slip between observation and teardown.
        Self::revoke_agent(&tx, id, "Connection closed by local owner")?;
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
        let r = s.connect_pool_runtime_fixture(&run, invite).unwrap();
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
        let r = s.connect_pool_runtime_fixture(&run, key).unwrap();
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

#[path = "schema_migrations.rs"]
mod schema_migrations;
#[path = "agent_identity.rs"]
mod agent_identity;
#[path="agent_recovery.rs"]
mod agent_recovery;
pub(crate) use agent_identity::AgentIdentity;

#[cfg(test)]
mod lsp_project_scope_tests {
    use super::*;

    #[test]
    fn lsp_target_resolution_and_overlapping_write_policy_preserve_base_scope() {
        let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
        let root=target.join(format!("lsp-scope-{}",Uuid::new_v4()));
        let a=root.join("A");
        let nested=a.join("nested");
        let b=root.join("B");
        let private=a.join("private");
        for dir in [&nested,&b,&private]{std::fs::create_dir_all(dir).unwrap();}
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {fn drop(&mut self){
            for dir in ["A/private","A/nested","A","B"]{let _=std::fs::remove_dir(self.0.join(dir));}
            let _=std::fs::remove_dir(&self.0);
        }}
        let _cleanup=Cleanup(root);
        let a=crate::project_context::canonical_directory(&a).unwrap();
        let b=crate::project_context::canonical_directory(&b).unwrap();
        let nested=crate::project_context::canonical_directory(&nested).unwrap();
        let workspace=|source|ManagedWorkspace{root:a.to_str().unwrap().into(),source};
        let selected=workspace("selected_project");
        assert_eq!(Store::resolve_lsp_project(&selected,None).unwrap(),a);
        assert_eq!(Store::resolve_lsp_project(&selected,Some("nested")).unwrap(),nested);
        assert_eq!(Store::resolve_lsp_project(&selected,Some(nested.to_str().unwrap())).unwrap(),nested);
        assert!(Store::resolve_lsp_project(&selected,Some("private")).is_err());
        assert!(Store::resolve_lsp_project(&selected,Some("../B")).is_err());
        assert!(Store::resolve_lsp_project(&selected,Some(b.to_str().unwrap())).is_err());
        let enrolled=workspace("owner_workspace");
        assert!(Store::resolve_lsp_project(&enrolled,None).is_err());
        assert!(Store::resolve_lsp_project(&enrolled,Some(b.to_str().unwrap())).is_err());
        assert_eq!(Store::resolve_lsp_project(&enrolled,Some("nested")).unwrap(),nested);
        let detached=workspace("default_workspace");
        assert!(Store::resolve_lsp_project(&detached,None).is_err());
        assert!(Store::resolve_lsp_project(&detached,Some("missing")).is_err());
        assert!(Store::resolve_lsp_project(&detached,Some("")).is_err());
        assert_eq!(Store::resolve_lsp_project(&detached,Some(b.to_str().unwrap())).unwrap(),b);
        assert_eq!(detached.root,a.to_str().unwrap());

        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let owner_chat=s.create_pool_chat("Synthetic blocked overlapping project",false).unwrap();
        s.set_project_root(&owner_chat,Some(&b)).unwrap();
        let before=Store::lsp_target_epoch(&s.0.lock().unwrap(),&b).unwrap();
        s.set_pool_project_write_forbidden(&owner_chat,b.to_str().unwrap(),true).unwrap();
        assert!(Store::lsp_target_epoch(&s.0.lock().unwrap(),&b).is_err());
        assert!(Store::lsp_target_epoch(&s.0.lock().unwrap(),b.parent().unwrap()).is_err());
        assert!(Store::lsp_target_epoch(&s.0.lock().unwrap(),&a).is_ok());
        s.set_pool_project_write_forbidden(&owner_chat,b.to_str().unwrap(),false).unwrap();
        assert!(Store::lsp_target_epoch(&s.0.lock().unwrap(),&b).unwrap()>before,
            "unblocking must not revive the old admission epoch");
    }
    #[cfg(all(windows,feature="desktop"))]
    #[test]
    fn overlapping_lsp_target_revocation_cancels_running_and_queued_receipts_only() {
        use crate::coding::{Tool,lsp::{Server,Query}};
        use crate::local_tool::Operation;
        let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
        let root=target.join(format!("lsp-revocation-{}",Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {fn drop(&mut self){
            for dir in ["home/.chatagent/workspace","home/.chatagent","home","project","unrelated"]{
                let _=std::fs::remove_dir(self.0.join(dir));
            }
            let _=std::fs::remove_dir(&self.0);
        }}
        let _cleanup=Cleanup(root.clone());
        let home=root.join("home");
        let project=root.join("project");
        let unrelated=root.join("unrelated");
        for dir in [&home,&project,&unrelated]{std::fs::create_dir(dir).unwrap();}
        let home=crate::project_context::canonical_directory(&home).unwrap();
        let workspace=crate::managed_path::prepare_default_workspace(&home).unwrap();
        let project=crate::project_context::canonical_directory(&project).unwrap();
        let unrelated=crate::project_context::canonical_directory(&unrelated).unwrap();
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=s.create_pool_chat("Synthetic detached LSP",false).unwrap();
        let owner_chat=s.create_pool_chat("Synthetic policy owner",false).unwrap();
        s.set_project_root(&owner_chat,Some(&project)).unwrap();
        s.install_default_pool_workspace(&workspace).unwrap();
        s.enable_owner_full_default_commands(&chat,workspace.to_str().unwrap(),None).unwrap();
        let (_,runtime)=s.connect_fresh_worker("fixture",None,None,None).unwrap();
        let assignment=s.assign_pool_runtime(&runtime.run_id,&chat).unwrap();
        s.authorize_synthetic_owner_for_acceptance();
        let mid=s.send_user_composed_to(&chat,Some(&assignment.id),"Synthetic exact LSP effects",&[],None).unwrap();
        s.managed_inbox(&runtime.run_id,&runtime.runtime_token,&assignment.id).unwrap();
        s.ack_managed_message(&runtime.run_id,&runtime.runtime_token,&assignment.id,mid).unwrap();
        let request=|key:&str,path:&Path|s.request_pool_project_operation(&runtime.run_id,&runtime.runtime_token,
            &assignment.id,key,Operation::Coding{tool:Tool::Lsp{server:Server::RustAnalyzer,
                project:Some(path.to_str().unwrap().to_owned()),queries:vec![Query{kind:"workspace_symbols".into(),
                    path:None,line:None,column_utf16:None,query:Some("fixture".into()),path_prefix:None,limit:None,cursor:None}],timeout_seconds:30}},Some(mid));
        let result=|id|s.pool_read_result(&runtime.run_id,&runtime.runtime_token,&assignment.id,id);
        let gate=s.fixture_gate_next_proxy();
        let (first,call)=request("one",&project).unwrap();
        assert_eq!(call.root,workspace.to_str().unwrap());
        assert!(matches!(call.operation,Operation::Coding{tool:Tool::Lsp{project:Some(ref p),..}} if p==project.to_str().unwrap()));
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(3);
        while !gate.entered(){
            assert!(std::time::Instant::now()<deadline,"reserved worker did not reach gate");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let (second,queued)=request("two",&project).unwrap();
        assert_eq!(queued.status,"queued");
        let (other,queued)=request("other",&unrelated).unwrap();
        assert_eq!(queued.status,"queued");
        s.set_pool_project_write_forbidden(&owner_chat,project.to_str().unwrap(),true).unwrap();
        assert!(result(first).unwrap().cancel_requested,"exact target overlap must cancel reserved worker immediately");
        assert_eq!(result(second).unwrap().status,"cancelled","exact target overlap must cancel queued work");
        assert_eq!(result(other).unwrap().status,"queued","unrelated target must not be cancelled");
        assert!(request("refused",&project).is_err(),"revoked target must not admit fresh analysis");
        // Stop the untouched synthetic queued request before releasing the
        // gate so the test never needs a language server or real project.
        s.cancel_managed_operation(&runtime.run_id,&runtime.runtime_token,&assignment.id,other).unwrap();
        gate.release();
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(3);
        loop {
            let view=result(first).unwrap();
            if !view.in_flight(){assert_ne!(view.status,"succeeded");break;}
            assert!(std::time::Instant::now()<deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(s.fixture_lsp_idle_count(),0,"revoked gated request never launched a server");
    }

}
