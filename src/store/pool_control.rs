//! The local controller publishes typed requests and receipts only. This module
//! owns no external network client and never interprets conversation text.
use super::pool_store::{self, check_runtime, free_slots, free_leader_slots, has_active_leader, pool_assignment};
use super::*;
use crate::pool::{self, ControlEvent, OwnerSessionChangeHandoff};
use serde_json::{Value, json};

fn now() -> i64 {
    approval::now() as i64
}
pub(super) fn hash(s: &str) -> String {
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
       CREATE TABLE IF NOT EXISTS pool_change_targets(
           request_id TEXT PRIMARY KEY REFERENCES pool_controls(id) ON DELETE CASCADE,
           assignment_id TEXT REFERENCES pool_assignments(id)
       );
       CREATE TABLE IF NOT EXISTS pool_change_tickets(
           request_id TEXT PRIMARY KEY REFERENCES pool_controls(id) ON DELETE CASCADE,
           secret_hash TEXT NOT NULL,
           revision INTEGER NOT NULL,
           expires_at INTEGER NOT NULL
       );
       DELETE FROM pool_change_tickets;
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
    let has_owner_cancelled:bool=db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('pool_controls') WHERE name='owner_cancelled')",[],|r|r.get(0),
    ).map_err(err)?;
    if !has_owner_cancelled {
        db.execute_batch("ALTER TABLE pool_controls ADD COLUMN owner_cancelled INTEGER NOT NULL DEFAULT 0
            CHECK(owner_cancelled IN (0,1));").map_err(err)?;
    }
    for column in ["claimed_through","finished_through"] {
        let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('pool_worker_idle') WHERE name=?1)",
            [column],|r|r.get(0)).map_err(err)?;
        if !exists {
            db.execute_batch(&format!("ALTER TABLE pool_worker_idle ADD COLUMN {column} INTEGER;")).map_err(err)?;
        }
    }
    db.execute_batch("CREATE TABLE IF NOT EXISTS pool_final_references (
        message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
        requested_through INTEGER, finished_through INTEGER
    );
    CREATE TABLE IF NOT EXISTS pool_reply_references (
        message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
        target_message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
        target_revision INTEGER NOT NULL CHECK(target_revision>=0)
    );").map_err(err)?;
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
            SELECT id,revision,replacement,CASE WHEN owner_cancelled=1 THEN 'cancelled' ELSE state END,
                   ?2,detail,?3 FROM pool_controls WHERE id=?1",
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
            "A fresh local MCP runtime connected. Provider context was not verified",
        )?;
    }
    Ok(())
}

/// Storing an owner message never asserts that a Worker received it or is
/// working. A fresh message refreshes idle timing without consuming/ACKing it.
pub(super) fn record_queued_task(db: &Connection, assignment: &str, mid: i64) -> Result<()> {
    db.execute("DELETE FROM pool_stop_requests WHERE phase='declined' AND run_id=(SELECT run_id FROM pool_assignments WHERE id=?1 AND ended_at IS NULL)",[assignment]).map_err(err)?;
    db.execute(
        "UPDATE pool_worker_idle SET latest_message=?2,
           deadline=CASE state WHEN 'first' THEN ?3 WHEN 'between' THEN ?4 ELSE NULL END
         WHERE run_id=(SELECT run_id FROM pool_assignments WHERE id=?1 AND ended_at IS NULL)",
        params![assignment,mid,now()+pool::FIRST_IDLE_SECONDS,now()+pool::NEXT_IDLE_SECONDS],
    ).map_err(err)?;
    Ok(())
}

pub(super) fn claim_task(db:&Connection,run:&str,mid:i64)->Result<()> {
    db.execute(
        "UPDATE pool_worker_idle SET state='working',deadline=NULL,
           claimed_through=max(coalesce(claimed_through,0),?2)
         WHERE run_id=?1 AND ?2>coalesce(finished_through,0)",
        params![run,mid],
    ).map_err(err)?;
    Ok(())
}

#[derive(Clone,Debug,serde::Serialize)]
pub(crate) struct IdleView {
    pub state: String,
    pub deadline_unix: Option<i64>,
    pub unfinished: bool,
    pub expired: bool,
}

pub(super) fn idle_view(db:&Connection,run:&str,t:i64)->Result<Option<IdleView>> {
    db.query_row("SELECT w.state,w.deadline,(coalesce(w.latest_message,0)>coalesce(w.finished_through,0))
                 OR EXISTS(SELECT 1 FROM pool_assignments a JOIN messages m ON m.agent=a.chat_id
                    LEFT JOIN agent_receipts r ON r.message_id=m.id WHERE a.run_id=w.run_id AND a.ended_at IS NULL
                    AND EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.assignment_id=a.id AND b.message_id=m.id) AND m.role='user' AND (coalesce(r.acknowledged,0)=0 AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=m.id AND d.superseded_by IS NOT NULL)))
                 FROM pool_worker_idle w WHERE w.run_id=?1",
        [run],|r|{
            let state:String=r.get(0)?;
            let deadline:Option<i64>=r.get(1)?;
            let unfinished:bool=r.get(2)?;
            Ok(IdleView {expired:state!="working"&&!unfinished&&deadline.is_some_and(|d|d<=t),
                state,deadline_unix:deadline,unfinished})
        },
    ).optional().map_err(err)
}

pub(super) fn operations_pending(db:&Connection,assignment:&str)->Result<bool> {
    db.query_row("SELECT EXISTS(SELECT 1 FROM proxy_calls pc JOIN pool_message_origin o ON o.message_id=pc.message_id
                 WHERE o.assignment_id=?1 AND pc.status IN ('queued','running'))",
        [assignment],|r|r.get(0)).map_err(err)
}

/// Final replies close only a known ACKed prefix. A new owner message queued
/// concurrently is not part of that prefix and must not be completed/lost.
/// With old clients, infer only a single unambiguous currently ACKed message.
pub(super) fn finish_through(
    db:&Connection,run:&str,a:&pool::Assignment,requested:Option<i64>,compatibility:bool,final_id:Option<i64>,
)->Result<Option<i64>> {
    let Some((state,claimed,finished))=db.query_row(
        "SELECT state,claimed_through,coalesce(finished_through,0) FROM pool_worker_idle WHERE run_id=?1",
        [run],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<i64>>(1)?,r.get::<_,i64>(2)?)),
    ).optional().map_err(err)? else {
        return if requested.is_some(){Err("Only an assigned Worker can finish a task".into())}else{Ok(None)};
    };
    let through = if let Some(mid)=requested {mid} else {
        let Some(mid)=claimed.filter(|m|*m>finished) else{return Ok(None);};
        let count:i64=db.query_row(
            "SELECT count(*) FROM messages m JOIN agent_receipts r ON r.message_id=m.id
             JOIN pool_effective_owner_routes o ON o.message_id=m.id AND o.source='desktop'
             WHERE m.agent=?1 AND m.role='user' AND o.assignment_id=?4 AND m.id>?2 AND m.id<=?3 AND r.acknowledged=1",
            params![a.chat_id,finished,mid,a.id],|r|r.get(0),
        ).map_err(err)?;
        if count!=1 {return Ok(None);}
        mid
    };
    if through<finished {
        return Err("This completed message is not current for the assignment".into());
    }
    let valid=db.query_row(
        "SELECT EXISTS(SELECT 1 FROM messages m JOIN agent_receipts r ON r.message_id=m.id
               JOIN pool_effective_owner_routes o ON o.message_id=m.id AND o.source='desktop'
               WHERE m.id=?1 AND m.agent=?2 AND m.role='user' AND r.acknowledged=1 AND o.assignment_id=?4 AND o.run_id=?5)
           AND NOT EXISTS(SELECT 1 FROM messages m LEFT JOIN agent_receipts r ON r.message_id=m.id
               WHERE m.agent=?2 AND m.role='user' AND m.id>?3 AND m.id<=?1 AND EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.assignment_id=?4 AND b.message_id=m.id) AND (coalesce(r.acknowledged,0)=0 AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=m.id AND d.superseded_by IS NOT NULL)))",
        params![through,a.chat_id,finished,a.id,run],|r|r.get::<_,bool>(0),
    ).map_err(err)?;
    if !valid {
        return if compatibility {Ok(None)}else{Err("Receive and acknowledge the exact task message and its preceding inbox first".into())};
    }
    if through==finished {return Ok(Some(through));}
    if state!="working" || claimed.is_none_or(|c|c<through) || operations_pending(db,&a.id)? {
        return if compatibility {Ok(None)}else{Err("Settle the assigned work and queued operations before marking it finished".into())};
    }
    let remains=claimed.is_some_and(|c|c>through);
    db.execute("UPDATE pool_worker_idle SET finished_through=?2,
            state=CASE WHEN ?3 THEN 'working' ELSE 'between' END,
            deadline=CASE WHEN ?3 THEN NULL ELSE ?4 END
          WHERE run_id=?1",
        params![run,through,remains,now()+pool::NEXT_IDLE_SECONDS],
    ).map_err(err)?;
    db.execute("UPDATE chat_plan_binding SET finished=1
        WHERE chat=?1 AND assignment=?2 AND owner_message_id<=?3",
        params![a.chat_id,a.id,through]).map_err(err)?;
    pool_store::event(db,run,"task.finished","managed_mcp",Some(&a.chat_id),
        "Acknowledged task prefix finished; subsequent messages retained")?;
    db.execute("UPDATE pool_reservation_owner_tasks SET finished_at=coalesce(finished_at,unixepoch()) WHERE assignment_id=?1 AND first_accepted_assignment=?1 AND message_id<=?2",params![a.id,through]).map_err(err)?;
    Store::finish_agent_pass(db,a,run,Some(through),final_id)?;
    let followup=db.query_row(
        "SELECT EXISTS(SELECT 1 FROM messages m JOIN pool_effective_owner_routes o ON o.message_id=m.id
                        WHERE o.assignment_id=?1 AND o.source='desktop' AND m.role='user' AND m.id>?2)",
        params![a.id,through], |r|r.get::<_,bool>(0),
    ).map_err(err)?;
    if !followup && !remains && !has_open_replacement(db,run)? && stop_id(db,run)?.is_none() {
        let lease=db.execute(
            "UPDATE pool_task_leases SET finished_through=?2 WHERE assignment_id=?1 AND finished_through IS NULL",
            params![a.id,through],
        ).map_err(err)?;
        if lease==1 {
            Store::release_pool_db(db,run,&a.id,"Task settled; Worker is available for any chat","managed_mcp")?;
        }
    }
    Ok(Some(through))
}

pub(super) fn finished_task_lease(db:&Connection,run:&str,assignment:&str)->Result<Option<i64>> {
    db.query_row(
        "SELECT t.finished_through FROM pool_task_leases t JOIN pool_assignments a ON a.id=t.assignment_id
         WHERE a.id=?1 AND a.run_id=?2 AND a.ended_at IS NOT NULL AND t.finished_through IS NOT NULL",
        params![assignment,run], |r|r.get(0),
    ).optional().map_err(err)
}

/// A Worker with authenticated continuity can satisfy an unreserved Restore
/// without authorizing any replacement. A reconcile-era request on an idle
/// run may capture its most recent *completed* historical assignment instead
/// of NULL. Match that exact settled target, never another run/chat or an
/// unfinished historical assignment. The caller owns the database transaction.
pub(super) fn confirm_worker_restore_contact(db:&Connection,run:&str,rotated:bool)->Result<()> {
    let active=pool_assignment(db,run)?;
    let historical=if active.is_none(){
        latest_change_assignment(db,run)?.map(|(id,chat,_)|->Result<_>{
            Ok((finished_task_lease(db,run,&id)?.is_some()&&!operations_pending(db,&id)?).then_some((id,chat)))
        }).transpose()?.flatten()
    }else{None};
    let target=active.as_ref().map(|a|(a.id.as_str(),a.chat_id.as_str()));
    let historic=historical.as_ref().map(|(id,chat)|(id.as_str(),chat.as_str()));
    let restores={let mut q=db.prepare("SELECT c.id FROM pool_controls c JOIN pool_change_targets t ON t.request_id=c.id
        WHERE c.run_id=?1 AND c.kind='restore' AND (c.state='pending' OR (?2 AND c.state='accepted'))
          AND c.owner_cancelled=0 AND c.replacement IS NULL
          AND ((t.assignment_id IS ?3 AND c.chat_id IS ?4) OR ( ?5 IS NOT NULL AND t.assignment_id=?5 AND c.chat_id=?6))
          AND NOT EXISTS(SELECT 1 FROM pool_stop_requests s WHERE s.run_id=?1 AND s.phase IN ('pending','accepted'))") .map_err(err)?;
        q.query_map(params![run,rotated,target.map(|v|v.0),target.map(|v|v.1),historic.map(|v|v.0),historic.map(|v|v.1)],|r|r.get::<_,String>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?};
    for id in restores{transition(db,&id,"confirmed","managed_mcp","Authenticated Worker contacted Agent Chat in its exact slot and route; no replacement was reserved and host context is not attested")?;}
    Ok(())
}

pub(super) fn has_open_replacement(db:&Connection,run:&str)->Result<bool>{
    db.query_row("SELECT EXISTS(SELECT 1 FROM pool_controls WHERE run_id=?1 AND kind IN ('restore','reset')
                    AND state IN ('pending','accepted'))",[run],|r|r.get(0)).map_err(err)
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
    #[cfg(test)]
    pub(crate) fn finish_pool_task(
        &self,run:&str,token:&str,assignment:&str,through:i64,
    )->Result<bool> {
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction().map_err(err)?;
        let runtime=check_runtime(&tx,run,token)?;
        if finished_task_lease(&tx,run,assignment)?==Some(through) {
            return Ok(true);
        }
        let a=pool_store::check_assignment(&tx,&runtime,assignment)?;
        finish_through(&tx,run,&a,Some(through),false,None)?;
        let released=finished_task_lease(&tx,run,assignment)?==Some(through);
        tx.commit().map_err(err)?;
        self.bump_agent_pass_generation();
        self.clear_pool_activity(&runtime,Some(assignment));
        self.2.notify_waiters();
        Ok(released)
    }

    pub(crate) fn task_lease_released(&self,run:&str,token:&str,assignment:&str,mid:i64)->Result<bool> {
        let db=self.0.lock().unwrap();
        check_runtime(&db,run,token)?;
        Ok(finished_task_lease(&db,run,assignment)?==Some(mid))
    }

    pub(crate) fn managed_idle_view(&self,run:&str,token:&str)->Result<Option<IdleView>> {
        let db=self.0.lock().unwrap();
        check_runtime(&db,run,token)?;
        idle_view(&db,run,now())
    }

    pub(crate) fn disconnect_managed_runtime(
        &self,run:&str,token:&str,assignment:Option<&str>,reason:&str,
    )->Result<Value> {
        self.disconnect_managed_runtime_at(run,token,assignment,reason,now())
    }

    pub(super) fn disconnect_managed_runtime_at(
        &self,run:&str,token:&str,assignment:Option<&str>,reason:&str,t:i64,
    )->Result<Value> {
        if !matches!(reason,"idle_timeout"|"host_ending"|"stop_turn"){
            return Err("Unknown managed disconnect reason".into());
        }
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction().map_err(err)?;
        let runtime=check_runtime(&tx,run,token)?;
        let current=pool_assignment(&tx,run)?;
        if current.as_ref().map(|a|a.id.as_str())!=assignment {
            return Err("Assignment changed; recheck the route before disconnecting".into());
        }
        let idle=idle_view(&tx,run,t)?;
        let unacknowledged=if let Some(a)=&current{
            tx.query_row("SELECT EXISTS(SELECT 1 FROM messages m LEFT JOIN agent_receipts r ON r.message_id=m.id
                WHERE m.agent=?1 AND m.role='user' AND EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.assignment_id=?2 AND b.message_id=m.id) AND (coalesce(r.acknowledged,0)=0 AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=m.id AND d.superseded_by IS NOT NULL)))",
                params![a.chat_id,a.id],|r|r.get::<_,bool>(0)).map_err(err)?
        }else{false};
        let pending=current.as_ref().map(|a|operations_pending(&tx,&a.id)).transpose()?.unwrap_or(false);
        let logical_open=tx.query_row("SELECT EXISTS(SELECT 1 FROM agent_passes WHERE run=?1 AND ended_ms IS NULL)",[run],|r|r.get::<_,bool>(0)).map_err(err)?;
        let unfinished=unacknowledged || idle.as_ref().is_some_and(|v|v.state=="working"||v.unfinished) || pending || logical_open;
        if reason=="idle_timeout" && unfinished {
            return Err("An owner message or active task is pending; reconnect to the inbox instead of disconnecting".into());
        }
        // A deliberate local stop is not a successful final, host termination,
        // owner ACK, or operation receipt. Retire only this authenticated Worker.
        if runtime.role==pool::WORKER && (reason=="stop_turn" || reason=="host_ending" && unfinished) {
            let a=current.as_ref().ok_or("No assigned Worker turn to stop")?;
            if has_open_replacement(&tx,run)?||stop_id(&tx,run)?.is_some(){
                return Err("Exact owner Stop/Reset/Restore is unresolved; local turn cannot settle it".into());
            }
            Self::stop_agent_pass(&tx,&a.id,run)?;
            tx.execute("INSERT INTO pool_worker_generation_stops(run_id,assignment_id,stopped_at) VALUES(?1,?2,?3)",params![run,a.id,now()]).map_err(err)?;
            // Never fabricate a terminal operation status. Older in-flight work
            // remains queryable; old runtime credential and continuity are revoked.
            tx.execute("UPDATE pool_runs SET phase='reconcile',runtime_hash=NULL,invitation_hash=NULL WHERE id=?1",[run]).map_err(err)?;
            tx.execute("DELETE FROM pool_worker_transport_continuity WHERE run_id=?1",[run]).map_err(err)?;
            pool_store::event(&tx,run,"runtime.turn_stopped","managed_mcp",Some(&a.chat_id),
                "Authenticated Worker ended local turn; previous effects and owner queue retained for reconciliation; host stop not attested")?;
            tx.commit().map_err(err)?;
            self.bump_agent_pass_generation();self.clear_pool_activity(&runtime,assignment);self.2.notify_waiters();
            return Ok(json!({"local_session":"disconnected","logical_turn":"stopped","operations_pending":pending,"host_stopped":false,"host_status":"not_verified","next_action":"Reconnect to exact slot after prior operations settle; do not replay uncertain work"}));
        }
        if unfinished{return Err("An owner message or active task is pending; reconnect to the inbox instead of disconnecting".into());}
        if reason=="idle_timeout" && !idle.as_ref().is_some_and(|v|v.expired){
            return Err("The idle deadline has not expired; return to the inbox".into());
        }
        if let Some(a)=&current {
            Self::release_pool_db(&tx,run,&a.id,"Runtime ended local MCP session; conversation retained","managed_mcp")?;
        }
        let held=has_open_replacement(&tx,run)? || tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_launch_host_claims WHERE run=?1)",
            [run],|r|r.get::<_,bool>(0)).map_err(err)?;
        tx.execute("UPDATE pool_runs SET phase=?2,runtime_hash=NULL,
                     invitation_hash=NULL WHERE id=?1",params![run,if held{"reconcile"}else{"disconnected"}]).map_err(err)?;
        pool_store::event(&tx,run,"runtime.disconnected","managed_mcp",current.as_ref().map(|a|a.chat_id.as_str()),
            "Runtime voluntarily disconnected the local MCP session; host stop not reported")?;
        // Never translate this local receipt to a provider stop confirmation.
        tx.commit().map_err(err)?;
        self.bump_agent_pass_generation();
        self.clear_pool_activity(&runtime,assignment);
        self.2.notify_waiters();
        Ok(json!({"local_session":"disconnected","logical_turn":"none","host_stopped":false,"host_status":"not_verified"}))
    }

    pub(crate) fn tick_pool_idle(&self) -> Result<usize> {
        self.tick_pool_idle_at(now())
    }
    pub(super) fn tick_pool_idle_at(&self, t: i64) -> Result<usize> {
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction().map_err(err)?;
        let runs={
            let mut query=tx.prepare(
                "SELECT r.id FROM pool_worker_idle w JOIN pool_runs r ON r.id=w.run_id
                 WHERE r.role='worker' AND r.phase='connected' AND w.state IN ('first','between') AND w.deadline<=?1
                   AND coalesce(w.latest_message,0)<=coalesce(w.finished_through,0)
                   AND NOT EXISTS(SELECT 1 FROM pool_assignments a JOIN messages m ON m.agent=a.chat_id
                       LEFT JOIN agent_receipts ar ON ar.message_id=m.id WHERE a.run_id=r.id AND a.ended_at IS NULL
                       AND EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.assignment_id=a.id AND b.message_id=m.id) AND m.role='user' AND (coalesce(ar.acknowledged,0)=0 AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=m.id AND d.superseded_by IS NOT NULL)))
                   AND NOT EXISTS(SELECT 1 FROM pool_stop_requests s WHERE s.run_id=r.id AND s.phase IN ('pending','accepted'))
                   AND NOT EXISTS(SELECT 1 FROM pool_controls c WHERE c.run_id=r.id
                       AND c.kind IN ('restore','reset') AND c.state IN ('pending','accepted'))
                 ORDER BY w.deadline,r.slot",
            ).map_err(err)?;
            query.query_map([t-pool::IDLE_DISCONNECT_GRACE_SECONDS],|r|r.get::<_,String>(0))
                .map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?
        };
        let mut n=0usize;
        for run in runs {
            if let Some(a)=pool_assignment(&tx,&run)? {
                if operations_pending(&tx,&a.id)? {continue;}
                Self::release_pool_db(&tx,&run,&a.id,"Idle local route expired without a disconnect receipt","idle_timeout")?;
            }
            tx.execute("UPDATE pool_runs SET phase='reconcile',runtime_hash=NULL WHERE id=?1",[&run]).map_err(err)?;
            pool_store::event(&tx,&run,"idle.reconcile","idle_timeout",None,
                "No graceful local disconnect receipt; host status was not verified")?;
            n+=1;
        }
        tx.commit().map_err(err)?;
        if n>0 {self.2.notify_waiters();}
        Ok(n)
    }
}

pub(super) fn paired(db: &Connection, token: &str) -> Result<()> {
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
            Ok("controller")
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

const CHANGE_TICKET_SECONDS:i64=5*60;

struct ChangeRequest {
    id:String,run:String,kind:String,state:String,revision:i64,chat:Option<String>,
    replacement:Option<String>,slot:i64,model:String,role:String,phase:String,minutes:i64,
    seen:Option<i64>,lease:Option<i64>,
}


fn rotate_replacement_invitation(db:&Connection,change:&ChangeRequest)->Result<Value>{
    let child=change.replacement.as_deref().ok_or("No replacement is reserved")?;
    let invitation=approval::nonce()?;
    let expires=now()+CHANGE_TICKET_SECONDS;
    let issued=db.execute(
        "UPDATE pool_runs SET invitation_hash=?2,invitation_expires_at=?3
          WHERE id=?1 AND phase IN ('pending','accepted') AND runtime_hash IS NULL
            AND slot=?4 AND role=?5 AND model=?6 AND requested_chat IS ?7",
        params![child,hash(&invitation),expires,change.slot,change.role,change.model,change.chat],
    ).map_err(err)?;
    if issued!=1{return Err("The replacement is no longer waiting to connect".into());}
    // An earlier decision bearer cannot report an outcome after the owner
    // switches to re-delivery. Only the exact existing run can receive this code.
    db.execute("DELETE FROM pool_change_tickets WHERE request_id=?1",[&change.id]).map_err(err)?;
    pool_store::event(db,child,"invitation.refreshed","desktop",change.chat.as_deref(),
        "Renewed a private connection invitation for the same replacement; no host command was sent")?;
    Ok(json!({"request_id":change.id,"revision":change.revision,"run_id":child,
        "role":change.role,"model":change.model,"invitation":invitation,"expires_at":expires,
        "host_started":false,"same_reserved_run_only":true}))
}


fn require_host_disposition(previous:&str)->Result<()> {
    if !matches!(previous,"completed"|"stopped"|"absent"){
        return Err("Verify the exact old host ended or is absent; unknown is not a disposition".into());
    }
    Ok(())
}

fn replacement_request(db:&Connection,id:&str)->Result<ChangeRequest>{
    db.query_row("SELECT c.id,c.run_id,c.kind,c.state,c.revision,c.chat_id,c.replacement,
                     r.slot,r.model,r.role,r.phase,r.minutes,r.last_seen,r.lease_expires_at
                  FROM pool_controls c JOIN pool_runs r ON r.id=c.run_id
                 WHERE c.id=?1 AND c.kind IN ('restore','reset')",[id],|r|Ok(ChangeRequest{
        id:r.get(0)?,run:r.get(1)?,kind:r.get(2)?,state:r.get(3)?,revision:r.get(4)?,chat:r.get(5)?,
        replacement:r.get(6)?,slot:r.get(7)?,model:r.get(8)?,role:r.get(9)?,phase:r.get(10)?,
        minutes:r.get(11)?,seen:r.get(12)?,lease:r.get(13)?,
    })).optional().map_err(err)?.ok_or_else(||"Unknown session change".into())
}

fn latest_change_assignment(db:&Connection,run:&str)->Result<Option<(String,String,i64)>>{
    db.query_row("SELECT id,chat_id,started_at FROM pool_assignments WHERE run_id=?1 ORDER BY started_at DESC,rowid DESC LIMIT 1",
        [run],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(err)
}

fn captured_change_target(db:&Connection,id:&str)->Result<Option<Option<String>>>{
    db.query_row("SELECT assignment_id FROM pool_change_targets WHERE request_id=?1",[id],|r|r.get(0))
        .optional().map_err(err)
}

fn ensure_change_target(db:&Connection,change:&ChangeRequest)->Result<Option<String>>{
    if let Some(target)=captured_change_target(db,&change.id)? {return Ok(target);}
    // Compatibility for a pre-upgrade button request: recover only a
    // uniquely matching historical target at that request's original timestamp.
    let at:i64=db.query_row("SELECT at FROM pool_control_log WHERE id=?1 AND revision=1",[&change.id],|r|r.get(0)).map_err(err)?;
    let target=if let Some(chat)=change.chat.as_deref(){
        let mut q=db.prepare("SELECT id FROM pool_assignments WHERE run_id=?1 AND chat_id=?2
               AND started_at<=?3 AND (ended_at IS NULL OR ended_at>=?3) LIMIT 2").map_err(err)?;
        let found=q.query_map(params![change.run,chat,at],|r|r.get::<_,String>(0)).map_err(err)?
            .collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        if found.len()==1 {
            found.into_iter().next()
        }else if found.is_empty()&&change.phase=="reconcile"&&pool_assignment(db,&change.run)?.is_none() {
            // The old protocol was also allowed to queue a Restore after a
            // restart, in which case it captured the last historical chat.
            Some(latest_change_assignment(db,&change.run)?
                .filter(|(_,expected,started)|expected==chat&&*started<=at)
                .map(|(assignment,_,_)|assignment)
                .ok_or("Cannot recover the previous assignment; cancel this request and retry")?)
        }else{
            return Err("Cannot recover a unique assignment for this older request; cancel it and retry".into());
        }
    }else{
        if pool_assignment(db,&change.run)?.is_some()||latest_change_assignment(db,&change.run)?.is_some_and(|(_,_,started)|started>at){
            return Err("Original free run is ambiguous; cancel the older request and retry".into());
        }
        None
    };
    verify_change_target(db,change,target.as_deref())?;
    db.execute("INSERT INTO pool_change_targets(request_id,assignment_id) VALUES(?1,?2)",
        params![change.id,target]).map_err(err)?;
    Ok(target)
}

fn verify_change_target(db:&Connection,change:&ChangeRequest,target:Option<&str>)->Result<()>{
    if !matches!(change.phase.as_str(),"connected"|"reconcile") || stop_id(db,&change.run)?.is_some() {
        return Err("The old local session changed; no other slot or host can be substituted".into());
    }
    let live=pool_assignment(db,&change.run)?;
    let matches=if let Some(active)=live {
        target==Some(active.id.as_str())&&change.chat.as_deref()==Some(active.chat_id.as_str())
    }else if let Some(target)=target{
        change.phase=="reconcile"&&latest_change_assignment(db,&change.run)?
            .is_some_and(|(id,chat,_)|id==target&&change.chat.as_deref()==Some(chat.as_str()))
    }else{change.chat.is_none()};
    if !matches {return Err("The old assignment or intended chat changed; start a new exact request".into());}
    Ok(())
}

fn checked_change_ticket(db:&Connection,id:&str,invite:&str)->Result<(ChangeRequest,i64)>{
    if invite.is_empty()||invite.len()>128{return Err("Invalid or expired session-change handoff".into());}
    let ticket:Option<(i64,i64)>=db.query_row("SELECT revision,expires_at FROM pool_change_tickets
        WHERE request_id=?1 AND secret_hash=?2 AND expires_at>?3",
        params![id,hash(invite),now()],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)?;
    let (revision,expires)=ticket.ok_or("Invalid or expired session-change handoff; copy a new one privately")?;
    let change=replacement_request(db,id)?;
    if revision!=change.revision||!matches!(change.state.as_str(),"pending"|"accepted"){
        return Err("The exact session-change handoff is already settled or was advanced through another route".into());
    }
    Ok((change,expires))
}

fn change_export_view(c:&ChangeRequest,target:Option<&str>,expires:i64)->Value{
    json!({"request_id":c.id,"kind":c.kind,"state":c.state,"revision":c.revision,"expires_at":expires,
        "old_run_id":c.run,"old_assignment_id":target,"old_chat_id":c.chat,"slot":c.slot,
        "model":c.model,"role":c.role,"previous_local_status":c.phase,"replacement_run_id":c.replacement,
        "authority":"one_exact_session_change","external_action_taken":false,"host_verified":false})
}

impl Store {
    pub(crate) fn set_pool_orchestrator(&self, enabled: bool) -> Result<()> {
        self.require_pool_owner()?;
        let mut db = self.0.lock().unwrap();
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(err)?;
        Self::set_pool_orchestrator_in(&tx,enabled)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }

    pub(super) fn set_pool_orchestrator_in(db:&Connection,enabled:bool)->Result<()> {
        let leader = has_active_leader(db)?;
        if !enabled && leader {
            return Err(pool::ORCHESTRATOR_LEADER_OCCUPIED.into());
        }
        if enabled && !leader && !free_leader_slots(db)?.contains(&true) {
            return Err(pool::ORCHESTRATOR_NEEDS_OPEN_SLOT.into());
        }
        db.execute(
            "INSERT INTO pool_orchestrator(singleton,enabled) VALUES(1,?1)
             ON CONFLICT(singleton) DO UPDATE SET enabled=excluded.enabled",
            [enabled],
        )
        .map_err(err)?;
        Ok(())
    }

    pub(crate) fn pool_leader_advice_page(&self, token: &str, after: i64) -> Result<Value> {
        let db = self.0.lock().unwrap();
        paired(&db, token)?;
        let mut q = db
            .prepare(
                "SELECT seq,run_id,request_id,kind,detail,at FROM pool_leader_advice
                             WHERE seq>?1 ORDER BY seq LIMIT 16",
            )
            .map_err(err)?;
        let rows = q
            .query_map([after], |r| {
                Ok(json!({
                    "seq":r.get::<_,i64>(0)?,"run_id":r.get::<_,String>(1)?,
                    "request_id":r.get::<_,String>(2)?,"kind":r.get::<_,String>(3)?,
                    "detail":r.get::<_,String>(4)?,"at":r.get::<_,i64>(5)?,"advisory_only":true,
                }))
            })
            .map_err(err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(err)?;
        let next = rows.last().and_then(|v| v["seq"].as_i64()).unwrap_or(after);
        Ok(json!({"proposals":rows,"next_after_seq":next}))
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
        let result=Self::choose_pool_leader_in(&tx,request_id,model,None)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(result)
    }

    pub(super) fn choose_pool_leader_in(
        tx:&Connection, request_id:&str, model:Option<&str>, slot_hint:Option<i64>,
    )->Result<Value> {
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
        if orchestrator_preference(tx)? != Some(true) {
            return Err("The owner disabled new orchestration requests".into());
        }
        let slot = free_leader_slots(tx)?.iter().enumerate().rev()
            .find(|(i, free)| **free && slot_hint.is_none_or(|slot| slot == *i as i64 + 1))
            .map(|(i, _)| i as i64 + 1)
            .ok_or("No free agent slot for the optional Leader")?;
        tx.execute(
            "INSERT INTO pool_runs(id,slot,model,role,minutes,phase,requested_at) VALUES(?1,?2,?3,'leader',20,'pending',?4)",
            params![request_id,slot,model,now()],
        ).map_err(err)?;
        let id = format!("launch:{request_id}");
        create(
            tx,
            &id,
            request_id,
            "launch",
            None,
            "controller_onboarding",
            "Controller requested the sole optional Leader; not a regular chat agent",
        )?;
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
        let id=Self::queue_pool_replacement_in(&tx,run,kind,None)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(id)
    }

    pub(super) fn queue_pool_replacement_in(tx:&Connection,run:&str,kind:&str,source:Option<&str>)->Result<String>{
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
        let target=if let Some(active)=pool_assignment(&tx,run)? {
            Some((active.id,active.chat_id))
        }else if phase=="reconcile"{
            latest_change_assignment(&tx,run)?.map(|(assignment,chat,_)|(assignment,chat))
        }else{None};
        let chat=target.as_ref().map(|(_,chat)|chat.clone());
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
        let id = Uuid::new_v4().to_string();
        create(
            &tx,
            &id,
            run,
            kind,
            chat.as_deref(),
            source.unwrap_or("desktop_button"),
            if kind == "restore" {
                "Requested a fresh connection for an inactive agent"
            } else {
                "Requested replacement of this session; keep conversation history"
            },
        )?;
        tx.execute("INSERT INTO pool_change_targets(request_id,assignment_id) VALUES(?1,?2)",
            params![id,target.as_ref().map(|(assignment,_)|assignment)]).map_err(err)?;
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
        let (kind, run, old, clock, replacement, owner_cancelled): (String, String, String, i64, Option<String>, bool) =
            tx.query_row(
                "SELECT kind,run_id,state,revision,replacement,owner_cancelled FROM pool_controls WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?,r.get(5)?)),
            )
            .optional()
            .map_err(err)?
            .ok_or("Unknown control request")?;
        if owner_cancelled {return Err("This session-change request was cancelled by the owner".into());}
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
            if let Some(replacement)=replacement.as_deref() {
                // A code for the reserved run may have reached a host without
                // a local handshake. Never free that replacement implicitly.
                tx.execute("UPDATE pool_runs SET phase='reconcile',invitation_hash=NULL,invitation_expires_at=NULL
                    WHERE id=?1 AND phase IN ('pending','accepted')",[replacement]).map_err(err)?;
            }else if kind=="launch" {
                tx.execute("UPDATE pool_runs SET phase=CASE WHEN phase='pending' THEN 'declined' ELSE 'reconcile' END,
                    invitation_hash=NULL,invitation_expires_at=NULL WHERE id=?1 AND phase IN ('pending','accepted')",[&run]).map_err(err)?;
            }
        }
        transition(&tx, id, outcome, actor, detail)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(json!({"state":outcome,"revision":clock+1}))
    }

    pub(crate) fn pool_prepare_replacement(
        &self, token: &str, id: &str, previous: &str,
    ) -> Result<Value> {
        require_host_disposition(previous)?;
        self.require_app_running()?;
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction().map_err(err)?;
        paired(&tx,token)?;
        let change=replacement_request(&tx,id)?;
        if change.state!="accepted" {
            return Err("This exact session change must be accepted first".into());
        }
        if let Some(run)=change.replacement {
            return Ok(json!({"replacement_run_id":run,"fresh":true}));
        }
        let target=ensure_change_target(&tx,&change)?;
        let next=Self::reserve_replacement(&tx,&change,target.as_deref(),"controller")?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(json!({"replacement_run_id":next,"fresh":true,"requested_chat":change.chat}))
    }

    /// The caller already authenticated one owner-issued route and asserted an
    /// exact host disposition. SQLite reserves the old slot/chat and the fresh
    /// runtime atomically. No host API is called here.
    fn reserve_replacement(
        db:&Connection,change:&ChangeRequest,target:Option<&str>,actor:&str,
    )->Result<String>{
        verify_change_target(db,change,target)?;
        if change.kind=="restore"&&change.phase=="connected"&&change.seen.is_some_and(|s|now()-s<=pool::HEARTBEAT_SECONDS)
            && change.lease.is_some_and(|t|t>now()) {
            return Err("The old local runtime contacted Agent Chat again; verify its exact host disposition before retrying".into());
        }
        if let Some(a)=pool_assignment(db,&change.run)? {
            if change.role==pool::WORKER{Self::retire_slot_assignment(db,&change.run,&a)?;}else{Self::release_pool_db(db,&change.run,&a.id,"Reported settlement of the exact old host; reserving a fresh connection",actor)?;}
        }
        if let Some(chat)=change.chat.as_deref() { Self::available_chat(db,chat,Some(&change.run))?; }
        let retired=db.execute(
            "UPDATE pool_runs SET phase='disconnected',runtime_hash=NULL,invitation_hash=NULL
             WHERE id=?1 AND phase IN ('connected','reconcile')",[&change.run],
        ).map_err(err)?;
        if retired!=1 { return Err("Previous local run changed; no replacement was reserved".into()); }
        let next=Uuid::new_v4().to_string();
        db.execute(
            "INSERT INTO pool_runs(id,slot,model,role,minutes,phase,requested_chat,requested_at)
               VALUES(?1,?2,?3,?4,?5,'pending',?6,?7)",
            params![next,change.slot,change.model,change.role,change.minutes,change.chat,now()],
        ).map_err(err)?;
        let changed=db.execute(
            "UPDATE pool_controls SET replacement=?2,revision=revision+1,detail=?3
             WHERE id=?1 AND state='accepted' AND replacement IS NULL AND revision=?4",
            params![change.id,next,"Previous host settlement reported; new local connection is pending",change.revision],
        ).map_err(err)?;
        if changed!=1 {return Err("Session change already advanced; no extra runtime was reserved".into());}
        log(db,&change.id,actor)?;
        Ok(next)
    }


    /// Local owner only; this revokes the exact request, never sends a host stop
    /// or rolls back an earlier confirmed host effect. A possibly launched
    /// replacement stays reserved and requires normal host reconciliation.
    pub(crate) fn cancel_pool_session_change(&self,id:&str,revision:i64)->Result<bool>{
        self.require_pool_owner()?;
        self.require_app_running()?;
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let affected=Self::cancel_pool_session_change_in(&tx,id,revision,"desktop_button")?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(affected)
    }

    pub(super) fn cancel_pool_session_change_in(tx:&Connection,id:&str,revision:i64,source:&str)->Result<bool>{
        let change=replacement_request(tx,id)?;
        if change.revision!=revision || !matches!(change.state.as_str(),"pending"|"accepted") {
            return Err("The session-change request has already changed. Refresh its status.".into());
        }
        let affected=if let Some(child)=change.replacement.as_deref(){
            let kept=tx.execute("UPDATE pool_runs SET phase='reconcile',invitation_hash=NULL,invitation_expires_at=NULL
                WHERE id=?1 AND phase IN ('pending','accepted','reconcile') AND runtime_hash IS NULL",[child]).map_err(err)?;
            if kept!=1{return Err("The replacement already changed. Refresh its status.".into());}
            pool_store::event(tx,child,"replacement.cancelled_locally",source,change.chat.as_deref(),
                "The pending local invitation was revoked; the slot remains reserved for host reconciliation")?;
            true
        }else{false};
        let detail=if affected {
            "Owner cancelled the local request. The replacement needs host reconciliation; no host was stopped."
        }else{
            "Owner cancelled the session-change request. No host was stopped."
        };
        // Preserve the existing SQL state CHECK for upgrades. The explicit local
        // cancellation bit distinguishes this from an external refusal in all views.
        let changed=tx.execute("UPDATE pool_controls SET state='refused',owner_cancelled=1,
            revision=revision+1,detail=?3 WHERE id=?1 AND revision=?2 AND state IN ('pending','accepted')",
            params![id,revision,detail]).map_err(err)?;
        if changed!=1 {return Err("The session-change request has already changed. Refresh its status.".into());}
        tx.execute("DELETE FROM pool_change_tickets WHERE request_id=?1",[id]).map_err(err)?;
        log(tx,id,source)?;
        Ok(affected)
    }

    /// The button uses the concrete request revision rendered by the desktop,
    /// not a stale slot number. Refreshing never creates a second request/run.
    pub(crate) fn refresh_owner_session_change(&self,id:&str,revision:i64)->Result<OwnerSessionChangeHandoff>{
        self.owner_session_change_handoff(id,Some(revision),true)
    }

    #[cfg(test)]
    pub(crate) fn export_pool_session_change(&self,id:&str)->Result<Value>{
        match self.owner_session_change_handoff(id,None,false)? {
            OwnerSessionChangeHandoff::Decision(payload)=>Ok(payload),
            OwnerSessionChangeHandoff::ConnectReserved(_)=>unreachable!("Fixture requested a decision bearer only"),
        }
    }

    fn owner_session_change_handoff(&self,id:&str,revision:Option<i64>,allow_connection:bool)->Result<OwnerSessionChangeHandoff>{
        self.require_pool_owner()?;
        self.require_app_running()?;
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let change=replacement_request(&tx,id)?;
        if revision.is_some_and(|expected|expected!=change.revision)
            || !matches!(change.state.as_str(),"pending"|"accepted") {
            return Err("The session-change request has already changed. Refresh its status.".into());
        }
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_agent_restore_requests WHERE request_id=?1)",[id],|r|r.get::<_,bool>(0)).map_err(err)? {
            return Err(if change.role==pool::LEADER{"Previous Leader route already settled; use the existing special Leader connection"}else{"Previous Worker route already settled; connect directly with ordinary managed_connect"}.into());
        }
        if change.replacement.is_some() {
            if !allow_connection || change.state!="accepted" {
                return Err("This session change is no longer waiting for the old host".into());
            }
            return Err("Historical reserved replacement cannot issue a usable credential; cancel and reconcile its exact host".into());
        }
        // This is a new short bearer, not a new durable Restore/Reset intent.
        let target=ensure_change_target(&tx,&change)?;
        verify_change_target(&tx,&change,target.as_deref())?;
        let invite=approval::nonce()?;
        let expires=now()+CHANGE_TICKET_SECONDS;
        tx.execute("INSERT INTO pool_change_tickets(request_id,secret_hash,revision,expires_at) VALUES(?1,?2,?3,?4)
                    ON CONFLICT(request_id) DO UPDATE SET secret_hash=excluded.secret_hash,revision=excluded.revision,expires_at=excluded.expires_at",
            params![id,hash(&invite),change.revision,expires]).map_err(err)?;
        let owner_read=Self::mint_owner_host_read_in(&tx,change.chat.as_deref())?;
        tx.commit().map_err(err)?;
        let mut result=change_export_view(&change,target.as_deref(),expires);
        result["change_invitation"]=json!(invite);
        result["owner_host_read"]=json!(owner_read);
        result["device_id"]=json!(self.device_id());
        result["broker_app_instance_id"]=json!(self.instance_id());
        self.2.notify_waiters();
        Ok(OwnerSessionChangeHandoff::Decision(result))
    }

    pub(crate) fn pool_session_change_status(&self,id:&str,invite:&str)->Result<Value>{
        self.require_app_running()?;
        let db=self.0.lock().unwrap();
        let (change,expires)=checked_change_ticket(&db,id,invite)?;
        let target=captured_change_target(&db,id)?.ok_or("Session change has no recorded target")?;
        if change.replacement.is_none(){verify_change_target(&db,&change,target.as_deref())?;}
        Ok(change_export_view(&change,target.as_deref(),expires))
    }

    pub(crate) fn pool_session_change_feedback(
        &self,id:&str,invite:&str,revision:i64,outcome:&str,reason:Option<&str>,
    )->Result<Value>{
        self.require_app_running()?;
        let detail=match (outcome,reason) {
            ("accepted",None)=>"Session change accepted; exact previous host disposition is still required",
            ("refused",Some("not_authorized"))=>"Controller declined this session change",
            ("error",Some("old_host_unknown"))=>"Could not verify the exact previous host; no replacement was made",
            ("error",Some("host_route_unavailable"))=>"Could not access a supported host route",
            ("error",Some("fresh_launch_failed"))=>"Reported the fresh launch failed; actual host status may still require reconciliation",
            _=>return Err("Choose an exact session-change disposition and permitted reason".into()),
        };
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction().map_err(err)?;
        let (change,_)=checked_change_ticket(&tx,id,invite)?;
        if revision!=change.revision {return Err("Session change changed; use its current revision".into());}
        if outcome=="accepted"&&(change.state!="pending"||change.replacement.is_some()){
            return Err("The exact session change has already been accepted".into());
        }
        if (change.replacement.is_some()&&reason!=Some("fresh_launch_failed"))
            || (change.replacement.is_none()&&reason==Some("fresh_launch_failed")){
            return Err("Report only an outcome consistent with this request's current phase".into());
        }
        if let Some(child)=change.replacement.as_deref(){
            // A fresh run may have reached its host. Keep its slot reserved
            // after an ambiguous failure, even if it has no local connection.
            tx.execute("UPDATE pool_runs SET phase='reconcile',invitation_hash=NULL
                        WHERE id=?1 AND phase IN ('pending','accepted')",[child]).map_err(err)?;
        }else if outcome=="accepted" {
            let target=captured_change_target(&tx,id)?.ok_or("Session change has no recorded target")?;
            verify_change_target(&tx,&change,target.as_deref())?;
        }
        transition(&tx,id,outcome,"owner_export_handoff",detail)?;
        let revision=revision+1;
        if outcome=="accepted"{
            tx.execute("UPDATE pool_change_tickets SET revision=?2 WHERE request_id=?1",params![id,revision]).map_err(err)?;
        }else{
            tx.execute("DELETE FROM pool_change_tickets WHERE request_id=?1",[id]).map_err(err)?;
        }
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(json!({"state":outcome,"revision":revision,"external_action_taken":false}))
    }

    pub(crate) fn complete_pool_session_change(
        &self,id:&str,invite:&str,revision:i64,previous:&str,old_run:&str,old_assignment:Option<&str>,old_chat:Option<&str>,
    )->Result<Value>{
        self.require_app_running()?;
        require_host_disposition(previous)?;
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction().map_err(err)?;
        let (change,expires)=checked_change_ticket(&tx,id,invite)?;
        if revision!=change.revision||change.state!="accepted"||change.replacement.is_some(){
            return Err("Session change must be accepted at its exact revision; a settled handoff cannot be used twice".into());
        }
        let target=captured_change_target(&tx,id)?.ok_or("Session change has no recorded target")?;
        if change.run!=old_run || target.as_deref()!=old_assignment || change.chat.as_deref()!=old_chat {
            return Err("The reported previous host is not bound to this exact old run/assignment/chat".into());
        }
        verify_change_target(&tx,&change,target.as_deref())?;
        let identity=tx.query_row("SELECT agent_ref FROM pool_agent_runs WHERE run_id=?1",[old_run],|r|r.get::<_,String>(0))
            .optional().map_err(err)?.ok_or("Historical run is not an enrolled identity; owner-approved enrollment is required")?;
        if change.kind=="restore"&&change.phase=="connected"&&change.seen.is_some_and(|s|now()-s<=pool::HEARTBEAT_SECONDS)
            && change.lease.is_some_and(|t|t>now()) {
            return Err("The old local runtime contacted Agent Chat again; verify its exact host disposition before retrying".into());
        }
        if let Some(a)=pool_assignment(&tx,&change.run)? {
            if change.role==pool::WORKER{Self::retire_slot_assignment(&tx,&change.run,&a)?;}else{Self::release_pool_db(&tx,&change.run,&a.id,"Reported exact old host settlement; local route revoked","owner_export_handoff")?;}
        }
        let retired=tx.execute("UPDATE pool_runs SET phase='disconnected',runtime_hash=NULL,invitation_hash=NULL
             WHERE id=?1 AND phase IN ('connected','reconcile')",[old_run]).map_err(err)?;
        if retired!=1{return Err("Previous local run changed; no re-entry was prepared".into());}
        tx.execute("INSERT INTO pool_agent_restore_requests(request_id,agent_ref) VALUES(?1,?2)",params![id,identity]).map_err(err)?;
        let detail=if change.role==pool::LEADER{"Exact old local Leader route settled; waiting for its specially authorized connection"}else{"Exact old local route settled; a fresh Worker can connect directly; no prior task authority is transferred"};
        tx.execute("UPDATE pool_controls SET revision=revision+1,detail=?3 WHERE id=?1 AND state='accepted' AND revision=?2",params![id,revision,detail]).map_err(err)?;
        log(&tx,id,"owner_export_handoff")?;
        tx.execute("DELETE FROM pool_change_tickets WHERE request_id=?1",[id]).map_err(err)?;
        let host_session_ref=Self::host_session_ref_in(&tx,&identity)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(json!({"request_id":id,"revision":revision+1,"state":"accepted","agent_ref":identity,"previous_run_id":old_run,
            "preferred_slot_id":change.slot,"model":change.model,"role":change.role,"agent_name":host_session_ref,"host_started":false,
            "host_report_independently_verified":false,"next_action":if change.role==pool::LEADER{"request_owner_confirmed_transport_recovery"}else{"connect_new_worker"},
            "handoff_expires_at":expires}))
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
        if kind!="stop"{return Err("Only the existing exact stop handoff is supported; enrolled agents connect directly".into());}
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
            Self::prevent_host_claim_reissue(&tx,&actual)?;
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
        Self::delete_pool_chat_in(&tx,chat)?;
        tx.commit().map_err(err)?;
        // Best effort: metadata deletion is already committed and must never
        // be retried as a destructive operation. Startup also collects orphans.
        let _=Self::collect_artifact_objects_in(&db);
        self.2.notify_waiters();
        Ok(())
    }

    pub(super) fn delete_pool_chat_in(tx:&Connection,chat:&str)->Result<()> {
        let is_main=tx.query_row("SELECT is_main FROM pool_chats WHERE id=?1",[chat],
            |r|r.get::<_,bool>(0)).optional().map_err(err)?.ok_or("This chat no longer exists.")?;
        if Self::pool_leader_chat_id(&tx)?.as_deref()==Some(chat) {
            return Err("The Leader chat is reserved and cannot be deleted.".into());
        }
        let deletable=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_chats WHERE id=?1)
            AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats WHERE id=?1)
            AND NOT EXISTS(SELECT 1 FROM pool_leader_chat WHERE chat_id=?1)
            AND NOT EXISTS(SELECT 1 FROM pool_assignments WHERE chat_id=?1 AND ended_at IS NULL)
            AND NOT EXISTS(SELECT 1 FROM pool_runs WHERE requested_chat=?1 AND phase IN ('pending','accepted'))
            AND NOT EXISTS(SELECT 1 FROM pool_controls WHERE chat_id=?1 AND state IN ('pending','accepted'))
            AND NOT EXISTS(SELECT 1 FROM proxy_calls pc JOIN messages m ON m.id=pc.message_id
                 WHERE m.agent=?1 AND pc.status='running')",[chat],|r|r.get::<_,bool>(0)).map_err(err)?;
        if !deletable {
            return Err("This chat still has an assignment or pending operation, or has already been deleted. Finish the task or cancel the request and try again.".into());
        }
        if is_main {
            // Preserve the invariant that Main exists, but never reuse its
            // identity, grants, signature revisions or history.
            let replacement=Uuid::new_v4().to_string();
            let resume=approval::nonce()?;
            tx.execute("UPDATE pool_chats SET is_main=0 WHERE id=?1",[chat]).map_err(err)?;
            tx.execute("INSERT INTO agents(id,name,resume) VALUES(?1,'Main',?2)",params![replacement,resume]).map_err(err)?;
            tx.execute("INSERT INTO pool_chats(id,is_main) VALUES(?1,1)",[&replacement]).map_err(err)?;
            Self::install_new_chat_access_defaults(&tx,&replacement)?;
        }
        tx.execute("DELETE FROM pool_slot_reservations WHERE chat_id=?1",[chat]).map_err(err)?;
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
        // A managed chat is tombstoned rather than physically deleting its
        // agent row. Published originals have no message FK; explicitly purge
        // this exact chat's now-unreachable payloads and cascading chunks.
        tx.execute("DELETE FROM chat_artifacts WHERE chat=?1", [chat]).map_err(err)?;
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
        s.connect_pool_runtime_fixture(&r, &t).unwrap()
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
    fn idle_before_first_task_allows_graceful_disconnect_then_reconciles_silent_hosts() {
        let s=s();
        let (run,secret)=launch(&s,None);
        s.ack_pool_launch(&run,&secret,true).unwrap();
        assert_eq!(row(&s,&run).idle_deadline,None);
        let r=s.connect_pool_runtime_fixture(&run,&secret).unwrap();
        let slot=row(&s,&run);
        let deadline=slot.idle_deadline.unwrap();
        assert_eq!(slot.connected_at.unwrap()+20*60,deadline);
        assert!(s.disconnect_managed_runtime_at(&run,&r.runtime_token,None,"idle_timeout",deadline-1).is_err());
        assert_eq!(s.tick_pool_idle_at(deadline).unwrap(),0);
        assert!(idle_view(&s.0.lock().unwrap(),&run,deadline).unwrap().unwrap().expired);
        s.disconnect_managed_runtime_at(&run,&r.runtime_token,None,"idle_timeout",deadline).unwrap();
        assert!(s.pool_runtime_state(&run,&r.runtime_token).is_err());
        assert!(!s.pool_snapshot().unwrap().slots.iter().any(|r|r.run_id==run));
        assert!(!s.pool_snapshot().unwrap().control.iter().any(|e|e.kind=="stop"));

        let silent=worker(&s,None);
        let deadline=row(&s,&silent.run_id).idle_deadline.unwrap();
        assert_eq!(s.tick_pool_idle_at(deadline+pool::IDLE_DISCONNECT_GRACE_SECONDS-1).unwrap(),0);
        assert_eq!(s.tick_pool_idle_at(deadline+pool::IDLE_DISCONNECT_GRACE_SECONDS).unwrap(),1);
        let slot=row(&s,&silent.run_id);
        assert_eq!(slot.phase,"reconcile");
        assert!(slot.stop_phase.is_none());
        assert!(s.pool_runtime_state(&silent.run_id,&silent.runtime_token).is_err());
        assert!(s.pool_snapshot().unwrap().recent.iter().any(|e|e.event=="idle.reconcile"));
    }

    #[test]
    fn reply_watermark_does_not_eat_concurrent_follow_up_or_actively_working_task() {
        let s=s();
        let chat=s.create_pool_chat("Notebook",false).unwrap();
        let r=worker(&s,Some(&chat));
        let a=r.assignment.as_ref().unwrap();
        let earlier=s.send_user_composed_to(&chat,Some(&a.id),"First message",&[],None).unwrap();
        let queued=row(&s,&r.run_id);
        assert_eq!(queued.worker_state.as_deref(),Some("first"));
        assert_eq!(queued.status(),"Queued");
        assert!(queued.pending_owner_work);
        assert!(!s.history(&chat).unwrap()[0].delivered);
        s.managed_inbox(&r.run_id,&r.runtime_token,&a.id).unwrap();
        assert_eq!(row(&s,&r.run_id).status(),"Waiting to be read");
        s.ack_managed_message(&r.run_id,&r.runtime_token,&a.id,earlier).unwrap();
        assert_eq!(row(&s,&r.run_id).status(),"Working");
        assert_eq!(row(&s,&r.run_id).working_detail(),None);
        s.pool_report_activity(&r.run_id,&r.runtime_token,Some(&a.id),"Checking fixture").unwrap();
        assert_eq!(row(&s,&r.run_id).status(),"Working");
        let later=s.send_user_composed_to(&chat,Some(&a.id),"Follow-up message",&[],None).unwrap();
        assert!(s.disconnect_managed_runtime_at(&r.run_id,&r.runtime_token,Some(&a.id),"idle_timeout",now()+3600).is_err());
        let reply=s.send_pool_composed_bound(&r.run_id,&r.runtime_token,&a.id,
            "First response","first-final","final",None,Some(earlier)).unwrap();
        assert_eq!(reply.1,Some(earlier));
        let between=row(&s,&r.run_id);
        assert_eq!(between.worker_state.as_deref(),Some("between"));
        assert_eq!(between.activity,None);
        assert_ne!(between.status(),"Working");
        assert!(between.pending_owner_work);
        assert!(s.release_pool_assignment(&r.run_id,&a.id).is_err());
        assert!(s.finish_pool_task(&r.run_id,&r.runtime_token,&a.id,later).is_err());
        assert_eq!(s.tick_pool_idle_at(now()+3600).unwrap(),0);
        let poll=s.begin_pool_wait(&r.run_id,&r.runtime_token,&a.id,Instant::now()+Duration::from_secs(30)).unwrap();
        assert_eq!(row(&s,&r.run_id).status(),"Queued");
        assert!(row(&s,&r.run_id).listening);
        let second=s.managed_inbox(&r.run_id,&r.runtime_token,&a.id).unwrap();
        assert_eq!(second.iter().map(|m|m.id).collect::<Vec<_>>(),[later]);
        assert_eq!(row(&s,&r.run_id).status(),"Waiting to be read");
        assert!(row(&s,&r.run_id).listening);
        drop(poll);
        s.ack_managed_message(&r.run_id,&r.runtime_token,&a.id,later).unwrap();
        s.pool_report_activity(&r.run_id,&r.runtime_token,Some(&a.id),"Checking the follow-up").unwrap();
        // An identical old final retry cannot complete the follow-up or clear its report.
        assert_eq!(s.send_pool_composed_bound(&r.run_id,&r.runtime_token,&a.id,
          "First response","first-final","final",None,Some(earlier)).unwrap(),reply);
        assert_eq!(row(&s,&r.run_id).status(),"Working");
        assert!(s.send_pool_composed_bound(&r.run_id,&r.runtime_token,&a.id,
          "First response","first-final","final",None,Some(later)).is_err());
        let before=now();
        assert_eq!(s.send_pool_composed_bound(&r.run_id,&r.runtime_token,&a.id,
          "Second response","second-final","final",None,Some(later)).unwrap().1,Some(later));
        let deadline=row(&s,&r.run_id).idle_deadline.unwrap();
        assert!((before+900..=now()+900).contains(&deadline));
        assert_eq!(s.tick_pool_idle_at(deadline).unwrap(),0);
        s.disconnect_managed_runtime_at(&r.run_id,&r.runtime_token,Some(&a.id),"idle_timeout",deadline).unwrap();
        assert!(s.pool_runtime_state(&r.run_id,&r.runtime_token).is_err());
        assert_eq!(s.history(&chat).unwrap().len(),4);
    }

    #[test]
    fn owner_switch_changes_capacity_without_moving_or_stopping_a_run() {
        let s = s();
        let lead_ref=s.fixture_enroll_identity("gpt-6.2-sol",pool::LEADER).unwrap();
        let queue_worker = || {
            let id=s.fixture_enroll_identity("gpt-6.2-sol",pool::WORKER)?;
            s.fixture_connect_identity(&id,None).map(|c|c.run_id)
        };
        s.set_pool_orchestrator(false).unwrap();
        assert!(s.fixture_connect_identity(&lead_ref,None).is_err());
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
        s.forget_pool_runtime(workers.last().unwrap(),true).unwrap();

        s.set_pool_orchestrator(true).unwrap();
        assert_eq!(
            s.pool_snapshot().unwrap().slots.len(),
            pool::WORKERS_WITH_ORCHESTRATOR
        );
        assert!(queue_worker().is_err());
        let leader=s.fixture_connect_identity(&lead_ref,None).unwrap();
        let id=leader.run_id;
        let assert_preserved = |phase: &str| {
            let before = s.pool_snapshot().unwrap();
            assert_eq!(row(&s, &id).phase, phase);
            assert_eq!(
                s.set_pool_orchestrator(false).unwrap_err(),
                pool::ORCHESTRATOR_LEADER_OCCUPIED
            );
            assert_eq!(s.pool_snapshot().unwrap(), before);
        };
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
    fn idle_reconciliation_visits_every_scaled_worker_after_the_deadline() {
        let s = s();
        for _ in 0..21 {
            worker(&s,None);
        }
        let max_deadline: i64 = s.0.lock().unwrap().query_row(
            "SELECT max(deadline) FROM pool_worker_idle", [], |r| r.get(0)
        ).unwrap();
        assert_eq!(s.tick_pool_idle_at(max_deadline+pool::IDLE_DISCONNECT_GRACE_SECONDS+1).unwrap(),21);
        let snap=s.pool_snapshot().unwrap();
        assert_eq!(snap.slots.len(),21);
        assert!(snap.slots.iter().all(|slot|slot.phase=="reconcile"));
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
        assert_eq!(snap.slots.len(), pool::WORKERS_WITH_ORCHESTRATOR + usize::from(last_worker.is_ok()));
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
            s.forget_pool_runtime(&id,true).unwrap();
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
    fn only_enrolled_leader_receives_controls_and_worker_text_is_not_control() {
        let s = s();
        let token = paired_fixture(&s);
        let lead_ref=s.fixture_enroll_identity("gpt-6.2-sol",pool::LEADER).unwrap();
        let other=s.fixture_enroll_identity("gpt-6.3-astra",pool::LEADER).unwrap();
        assert!(s.fixture_connect_identity("unknown-metadata",None).is_err());
        let leader=s.fixture_connect_identity(&lead_ref,None).unwrap();
        let id=leader.run_id.clone();
        assert!(s.fixture_connect_identity(&other,None).is_err());
        assert!(s.fixture_connect_identity(&lead_ref,None).is_err());
        let dedicated = leader.assignment.as_ref().unwrap();
        assert_eq!(
            s.pool_snapshot().unwrap().leader_chat_id.as_deref(),
            Some(dedicated.chat_id.as_str())
        );
        let before = s.pool_control_page(Some(&token), None, 0).unwrap();
        let message = s
            .send_user_composed_to(
                &dedicated.chat_id,
                Some(&dedicated.id),
                "Planning only",
                &[],
                None,
            )
            .unwrap();
        assert_eq!(
            s.managed_inbox(&id, &leader.runtime_token, &dedicated.id)
                .unwrap()[0]
                .id,
            message
        );
        s.ack_managed_message(&id, &leader.runtime_token, &dedicated.id, message)
            .unwrap();
        s.send_pool_message(
            &id,
            &leader.runtime_token,
            &dedicated.id,
            "Advisory response",
            "leader-chat",
            "intermediate",
        )
        .unwrap();
        let proposal = s
            .propose_pool_allocation(
                &id,
                &leader.runtime_token,
                &dedicated.id,
                &Uuid::new_v4().to_string(),
                "budget",
                "Suggest one worker; owner decides",
            )
            .unwrap();
        assert_eq!(proposal["advisory_only"], true);
        assert_eq!(proposal["control_request_created"], false);
        assert_eq!(
            s.pool_leader_advice_page(&token, 0).unwrap()["proposals"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert!(s.pool_leader_advice_page("not-a-controller", 0).is_err());
        assert_eq!(s.pool_control_page(Some(&token), None, 0).unwrap(), before);
        assert!(s.release_pool_assignment(&id, &dedicated.id).is_err());
        assert!(s.archive_pool_chat(&dedicated.chat_id, true).is_err());
        let own = s.create_pool_chat("Ordinary discussion", false).unwrap();
        assert!(s.assign_pool_runtime(&id, &own).is_err());
        let w = worker(&s, Some(&own));
        let a = w.assignment.as_ref().unwrap();
        let initial = s.pool_control_page(Some(&token), None, 0).unwrap();
        let cursor = initial.last().map_or(0,|e|e.seq);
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
    fn free_slot_requires_explicit_local_only_for_unknown_host_and_revokes_scoped_routes() {
        let s=s();
        let chat=s.create_pool_chat("Synthetic release audit",false).unwrap();
        let worker=worker(&s,Some(&chat));
        let assignment=worker.assignment.as_ref().unwrap();
        let mid=s.send_pool_message(&worker.run_id,&worker.runtime_token,&assignment.id,"History to retain","one","final").unwrap();
        s.0.lock().unwrap().execute("UPDATE pool_runs SET last_seen=0 WHERE id=?1",[&worker.run_id]).unwrap();
        let id=s.queue_pool_replacement(&worker.run_id,"restore").unwrap();
        let handoff=s.export_pool_session_change(&id).unwrap();
        let ticket=handoff["change_invitation"].as_str().unwrap();
        assert!(s.forget_pool_runtime(&worker.run_id,false).unwrap_err().contains("host may still"));
        assert!(s.pool_session_change_status(&id,ticket).is_ok());
        assert_eq!(s.pool_snapshot().unwrap().slots.len(),1);
        s.forget_pool_runtime(&worker.run_id,true).unwrap();
        assert!(s.pool_snapshot().unwrap().slots.is_empty(),"local release does not launch a new host");
        assert!(s.pool_session_change_status(&id,ticket).is_err());
        assert!(s.pool_runtime_state(&worker.run_id,&worker.runtime_token).is_err());
        assert_eq!(s.history(&chat).unwrap()[0].id,mid);
        let snap=s.pool_snapshot().unwrap();
        let release=snap.recent.iter().find(|e|e.event=="runtime.forgotten").unwrap();
        assert!(release.detail.contains("no host stop command"));
        assert_eq!(snap.control.iter().find(|e|e.id==id).unwrap().state,"error");

        let (pending,invite)=launch(&s,Some(&chat));
        s.ack_pool_launch(&pending,&invite,true).unwrap();
        assert!(s.forget_pool_runtime(&pending,false).is_err(),"an accepted launch can still be active");
        let graceful=s.connect_pool_runtime_fixture(&pending,&invite).unwrap();
        s.disconnect_managed_runtime(&graceful.run_id,&graceful.runtime_token,
            Some(&graceful.assignment.as_ref().unwrap().id),"host_ending").unwrap();
        assert!(s.pool_snapshot().unwrap().slots.is_empty());
        s.forget_pool_runtime(&graceful.run_id,false).unwrap();
        assert_eq!(s.history(&chat).unwrap()[0].id,mid);
        assert!(s.pool_snapshot().unwrap().slots.is_empty());
    }

    #[test]
    fn unpaired_restore_ticket_settles_exact_target_once_even_after_old_mcp_leaves() {
        let s=s();
        s.set_pool_orchestrator(false).unwrap();
        let chat=s.create_pool_chat("Restore fixture",false).unwrap();
        let agent_ref=s.fixture_enroll_identity("gpt-6.3-astra",pool::WORKER).unwrap();
        let old=s.fixture_connect_identity(&agent_ref,Some(21)).unwrap();
        let assignment=s.assign_pool_runtime(&old.run_id,&chat).unwrap();
        let mid=s.send_pool_message(&old.run_id,&old.runtime_token,&assignment.id,"Keep fixture history","seed","final").unwrap();
        s.0.lock().unwrap().execute("UPDATE pool_runs SET last_seen=0 WHERE id=?1",[&old.run_id]).unwrap();
        let id=s.queue_pool_replacement(&old.run_id,"restore").unwrap();
        let first=s.export_pool_session_change(&id).unwrap();
        let handoff=s.export_pool_session_change(&id).unwrap();
        let invite=handoff["change_invitation"].as_str().unwrap();
        assert_ne!(first["change_invitation"],invite);
        assert!(s.pool_session_change_status(&id,first["change_invitation"].as_str().unwrap()).is_err());
        assert_eq!(handoff["old_run_id"],old.run_id);
        assert_eq!(handoff["old_assignment_id"],assignment.id);
        assert_eq!(handoff["old_chat_id"],chat);
        assert!(!handoff.to_string().contains("Keep fixture history"));
        assert!(!s.pool_snapshot().unwrap().controller_paired);
        assert!(s.pair_pool_controller(invite).is_err());
        assert!(s.pool_control_page(Some(invite),None,0).is_err());
        assert!(s.pool_control_handoff(invite,&id).is_err());
        assert!(s.release_pool_assignment(&old.run_id,&assignment.id).is_err());
        let complete=|revision,previous,run:&str,assignment:Option<&str>,chat:Option<&str>|
            s.complete_pool_session_change(&id,invite,revision,previous,run,assignment,chat);
        assert!(complete(1,"completed",&old.run_id,Some(&assignment.id),Some(&chat)).is_err());

        let accepted=s.pool_session_change_feedback(&id,invite,1,"accepted",None).unwrap();
        assert_eq!(accepted["revision"],2);
        assert_eq!(row(&s,&old.run_id).replacement_state.as_deref(),Some("accepted"));
        assert!(s.pool_session_change_feedback(&id,invite,1,"accepted",None).is_err());
        assert!(complete(2,"unknown",&old.run_id,Some(&assignment.id),Some(&chat)).is_err());
        assert!(complete(2,"absent","wrong-run",Some(&assignment.id),Some(&chat)).is_err());
        assert!(complete(2,"absent",&old.run_id,Some("wrong-assignment"),Some(&chat)).is_err());
        assert!(complete(2,"absent",&old.run_id,Some(&assignment.id),None).is_err());

        s.disconnect_managed_runtime(&old.run_id,&old.runtime_token,Some(&assignment.id),"host_ending").unwrap();
        assert_eq!(row(&s,&old.run_id).phase,"reconcile");
        assert!(s.queue_pool_launch(&Uuid::new_v4().to_string(),Some(&chat),None,"gpt-6.2-sol","worker",20).is_err());
        let old_slot=row(&s,&old.run_id).slot;
        assert_eq!(old_slot,21);
        assert!(s.queue_pool_launch(&Uuid::new_v4().to_string(),None,Some(old_slot),"gpt-6.2-sol","worker",20).is_err());

        let call=||complete(2,"completed",&old.run_id,Some(&assignment.id),Some(&chat));
        let new=std::thread::scope(|scope|{
            let x=scope.spawn(&call);let y=scope.spawn(&call);
            match (x.join().unwrap(),y.join().unwrap()) {
                (Ok(result),Err(_))|(Err(_),Ok(result))=>result,
                otherwise=>panic!("Expected one fresh invitation: {otherwise:?}"),
            }
        });
        assert_eq!(new["agent_ref"],agent_ref);
        assert_eq!(new["preferred_slot_id"],old_slot);
        assert_eq!(new["model"],"gpt-6.3-astra");
        assert_eq!(new["host_started"],false);
        assert_eq!(new["host_report_independently_verified"],false);
        assert!(new.get("launch").is_none());
        assert!(s.pool_snapshot().unwrap().slots.is_empty(),"no reserved replacement");
        assert!(complete(3,"completed",&old.run_id,Some(&assignment.id),Some(&chat)).is_err());
        assert!(s.export_pool_session_change(&id).is_err());
        let fresh=s.fixture_connect_identity(&agent_ref,Some(old_slot)).unwrap();
        assert_eq!(fresh.slot,old_slot);
        assert!(fresh.assignment.is_none(),"history is not automatically replayed");
        assert!(s.fixture_connect_identity(&agent_ref,None).is_err());
        assert!(s.pool_session_change_status(&id,invite).is_err());
        assert_eq!(s.history(&chat).unwrap()[0].id,mid);
        assert!(s.pool_snapshot().unwrap().control.iter().any(|e|e.id==id&&e.is_current&&e.state=="confirmed"));
    }


    fn decision(h:OwnerSessionChangeHandoff)->Value{
        match h {OwnerSessionChangeHandoff::Decision(v)=>v,_=>panic!("expected a decision bearer")}
    }
    fn connection(h:OwnerSessionChangeHandoff)->Value{
        match h {OwnerSessionChangeHandoff::ConnectReserved(v)=>v,_=>panic!("expected a same-run connection bearer")}
    }
    fn allow_reset(s:&Store,run:&str)->(String,String,i64){
        let id=s.queue_pool_replacement(run,"reset").unwrap();
        let exported=s.export_pool_session_change(&id).unwrap();
        let code=exported["change_invitation"].as_str().unwrap().to_owned();
        let revision=s.pool_session_change_feedback(&id,&code,1,"accepted",None).unwrap()["revision"].as_i64().unwrap();
        (id,code,revision)
    }

    #[test]
    fn durable_change_request_survives_expiry_and_restart_with_exact_binding() {
        struct SessionChangeFixture(std::path::PathBuf);
        impl Drop for SessionChangeFixture {
            fn drop(&mut self){
                for file in ["fixture.sqlite3","fixture.sqlite3-wal","fixture.sqlite3-shm","fixture.sqlite3-journal"] {
                    let _=std::fs::remove_file(self.0.join(file));
                }
                let _=std::fs::remove_dir(&self.0);
            }
        }
        let target=std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target");
        std::fs::create_dir_all(&target).unwrap();
        let fixture=SessionChangeFixture(target.join(format!("session-change-reopen-{}",Uuid::new_v4())));
        std::fs::create_dir(&fixture.0).unwrap();
        let path=fixture.0.join("fixture.sqlite3");
        let store=Store::open_with_desktop(&path,true).unwrap();
        let chat=store.create_pool_chat("Synthetic restart",false).unwrap();
        let worker=worker(&store,Some(&chat));
        let assignment=worker.assignment.as_ref().unwrap();
        let message=store.send_pool_message(&worker.run_id,&worker.runtime_token,&assignment.id,
            "History survives","restart-fixture","final").unwrap();
        let (id,old_code,revision)=allow_reset(&store,&worker.run_id);
        store.lifecycle_test_expire_change_ticket(&id).unwrap();
        assert!(store.pool_session_change_status(&id,&old_code).is_err());
        let shown=row(&store,&worker.run_id);
        assert!(shown.replacement_code_expired && shown.replacement_in_progress);
        assert_eq!(shown.replacement_revision,Some(revision));
        drop(store);
        let reopened=Store::open_with_desktop(&path,true).unwrap();
        let shown=row(&reopened,&worker.run_id);
        assert_eq!(shown.replacement_request_id.as_deref(),Some(id.as_str()));
        assert_eq!(shown.replacement_revision,Some(revision));
        assert_eq!(shown.replacement_state.as_deref(),Some("accepted"));
        assert_eq!(shown.phase,"reconcile");
        assert!(shown.replacement_code_expiry.is_none(),"restart revokes just the temporary bearer");
        let copied=decision(reopened.refresh_owner_session_change(&id,revision).unwrap());
        assert_eq!(copied["request_id"],id);
        assert_eq!(copied["old_assignment_id"],assignment.id);
        assert_eq!(copied["old_chat_id"],chat);
        let current=copied["change_invitation"].as_str().unwrap();
        assert!(reopened.pool_session_change_status(&id,current).is_ok());
        assert!(reopened.cancel_pool_session_change(&id,revision-1).is_err());
        assert!(!reopened.cancel_pool_session_change(&id,revision).unwrap());
        assert!(reopened.pool_session_change_status(&id,current).is_err());
        assert_eq!(row(&reopened,&worker.run_id).replacement_state.as_deref(),Some("cancelled"));
        assert_eq!(reopened.history(&chat).unwrap()[0].id,message);
        drop(reopened);
        let reopened=Store::open_with_desktop(&path,true).unwrap();
        assert_eq!(row(&reopened,&worker.run_id).replacement_state.as_deref(),Some("cancelled"));
        let next=reopened.queue_pool_replacement(&worker.run_id,"restore").unwrap();
        assert_ne!(next,id);
        assert!(reopened.cancel_pool_session_change(&id,revision).is_err());
        assert_eq!(row(&reopened,&worker.run_id).replacement_request_id.as_deref(),Some(next.as_str()));
    }

    #[test]
    fn expired_legacy_target_can_be_cancelled_without_guessing_an_assignment() {
        let s=s();
        let old=worker(&s,None);
        let id=s.queue_pool_replacement(&old.run_id,"reset").unwrap();
        s.0.lock().unwrap().execute("DELETE FROM pool_change_targets WHERE request_id=?1",[&id]).unwrap();
        s.0.lock().unwrap().execute("UPDATE pool_controls SET chat_id='synthetic-unrecoverable-target' WHERE id=?1",[&id]).unwrap();
        assert!(s.refresh_owner_session_change(&id,1).is_err());
        assert!(!s.cancel_pool_session_change(&id,1).unwrap());
        let unchanged=row(&s,&old.run_id);
        assert_eq!(unchanged.phase,"connected");
        assert_eq!(unchanged.replacement_state.as_deref(),Some("cancelled"));
        assert!(s.pool_runtime_state(&old.run_id,&old.runtime_token).is_ok());
    }

    #[test]
    fn same_replacement_refresh_and_cancel_never_spawn_or_free_possible_host() {
        for cancel in [false,true] {
            let s=s();
            let controller=paired_fixture(&s);
            let agent_ref=s.fixture_enroll_identity("gpt-6.2-sol",pool::WORKER).unwrap();
            let old=s.fixture_connect_identity(&agent_ref,None).unwrap();
            let (id,decision_code,revision)=allow_reset(&s,&old.run_id);
            let ticket=s.complete_pool_session_change(&id,&decision_code,revision,"completed",&old.run_id,None,None).unwrap();
            let current=ticket["revision"].as_i64().unwrap();
            assert_eq!(ticket["agent_ref"],agent_ref);
            assert!(ticket.get("launch").is_none());
            assert!(s.pool_snapshot().unwrap().slots.is_empty());
            assert!(s.pool_session_change_status(&id,&decision_code).is_err());
            assert!(s.refresh_owner_session_change(&id,current).is_err(),"no second local credential or launch");
            assert!(s.pool_control_handoff(&controller,&id).is_err());
            if cancel {
                assert!(!s.cancel_pool_session_change(&id,current).unwrap());
                assert!(s.refresh_owner_session_change(&id,current).is_err());
                assert!(s.pool_control_feedback(Some(&controller),None,&id,current+1,"refused","Late feedback").is_err());
                assert!(s.pool_control_page(Some(&controller),None,0).unwrap().iter().any(|e|e.id==id&&e.state=="cancelled"));
                // Local cancellation ends the request, not the durable identity.
                let connected=s.fixture_connect_identity(&agent_ref,None).unwrap();
                assert_ne!(connected.run_id,old.run_id);
                assert!(s.pool_snapshot().unwrap().control.iter().any(|e|e.id==id&&e.is_current&&e.state=="cancelled"));
            }else{
                let connected=s.fixture_connect_identity(&agent_ref,None).unwrap();
                assert_ne!(connected.run_id,old.run_id);
                assert!(s.pool_snapshot().unwrap().control.iter().any(|e|e.id==id&&e.is_current&&e.state=="confirmed"));
                assert!(s.cancel_pool_session_change(&id,current).is_err());
                assert!(s.fixture_connect_identity(&agent_ref,None).is_err());
            }
        }
    }

    #[test]
    fn refresh_or_cancel_racing_complete_never_issues_two_replacements() {
        for cancel in [false,true] {
            let s=s();
            let agent_ref=s.fixture_enroll_identity("gpt-6.2-sol",pool::WORKER).unwrap();
            let old=s.fixture_connect_identity(&agent_ref,None).unwrap();
            let (id,code,revision)=allow_reset(&s,&old.run_id);
            let fence=std::sync::Barrier::new(2);
            let (other,complete)=std::thread::scope(|scope|{
                let a=scope.spawn(||{
                    fence.wait();
                    if cancel {
                        s.cancel_pool_session_change(&id,revision).map(|_|None)
                    }else{
                        s.refresh_owner_session_change(&id,revision).map(Some)
                    }
                });
                let b=scope.spawn(||{
                    fence.wait();
                    s.complete_pool_session_change(&id,&code,revision,"completed",&old.run_id,None,None)
                });
                (a.join().unwrap(),b.join().unwrap())
            });
            assert_ne!(other.is_ok(),complete.is_ok(),"exactly one old-revision operation wins");
            let reserved=match (other,complete){
                (Ok(None),Err(_))=>None,
                (Ok(Some(new)),Err(_))=>{
                    let new=decision(new);
                    Some(s.complete_pool_session_change(&id,new["change_invitation"].as_str().unwrap(),revision,
                        "completed",&old.run_id,None,None).unwrap())
                },
                (Err(_),Ok(result))=>Some(result),
                _=>unreachable!(),
            };
            assert!(s.complete_pool_session_change(&id,&code,revision,"completed",&old.run_id,None,None).is_err());
            let count:i64=s.0.lock().unwrap().query_row("SELECT count(*) FROM pool_runs",[],|r|r.get(0)).unwrap();
            assert_eq!(count,1,"completion does not allocate any new runtime");
            if let Some(result)=reserved {
                assert_eq!(result["agent_ref"],agent_ref);
                assert!(result.get("launch").is_none());
                assert!(s.pool_snapshot().unwrap().slots.is_empty());
            }
        }
    }


    #[test]
    fn cancellation_racing_code_refresh_revokes_every_possible_bearer(){
        let s=s();
        let old=worker(&s,None);
        let id=s.queue_pool_replacement(&old.run_id,"reset").unwrap();
        let original=s.export_pool_session_change(&id).unwrap();
        let before=original["change_invitation"].as_str().unwrap();
        let barrier=std::sync::Barrier::new(2);
        let (refresh,closed)=std::thread::scope(|scope|{
            let x=scope.spawn(||{barrier.wait();s.refresh_owner_session_change(&id,1)});
            let y=scope.spawn(||{barrier.wait();s.cancel_pool_session_change(&id,1)});
            (x.join().unwrap(),y.join().unwrap())
        });
        assert!(!closed.unwrap());
        assert!(s.pool_session_change_status(&id,before).is_err());
        if let Ok(refreshed)=refresh {
            let code=decision(refreshed);
            assert!(s.pool_session_change_status(&id,code["change_invitation"].as_str().unwrap()).is_err());
        }
        assert_eq!(row(&s,&old.run_id).replacement_state.as_deref(),Some("cancelled"));
    }

    #[test]
    fn change_ticket_expiry_stale_revision_and_unknown_host_do_not_grant_replacement() {
        let s=s();
        let old=worker(&s,None);
        let id=s.queue_pool_replacement(&old.run_id,"reset").unwrap();
        let invite=s.export_pool_session_change(&id).unwrap()["change_invitation"].as_str().unwrap().to_owned();
        s.0.lock().unwrap().execute("UPDATE pool_change_tickets SET expires_at=unixepoch() WHERE request_id=?1",[&id]).unwrap();
        assert!(s.pool_session_change_status(&id,&invite).is_err());
        assert_eq!(row(&s,&old.run_id).phase,"connected");
        let another=worker(&s,None);
        let separate=s.queue_pool_replacement(&another.run_id,"reset").unwrap();
        let other=s.export_pool_session_change(&separate).unwrap()["change_invitation"].as_str().unwrap().to_owned();
        assert!(s.pool_session_change_status(&id,&other).is_err());
        let unknown=s.pool_session_change_feedback(&separate,&other,1,"error",Some("old_host_unknown")).unwrap();
        assert_eq!(unknown["state"],"error");
        assert_eq!(row(&s,&another.run_id).replacement_state.as_deref(),Some("error"));
        assert!(s.pool_session_change_status(&separate,&other).is_err());
        let old_export=s.export_pool_session_change(&id).unwrap()["change_invitation"].as_str().unwrap().to_owned();
        let ctl=paired_fixture(&s);
        s.pool_control_feedback(Some(&ctl),None,&id,1,"accepted","Paired Dot accepted").unwrap();
        assert!(s.pool_session_change_status(&id,&old_export).is_err());
        let new_export=s.export_pool_session_change(&id).unwrap();
        assert_eq!(new_export["state"],"accepted");
        assert_eq!(new_export["revision"],2);
        // This is a historical run with no enrolled stable identity. Even an
        // exact accepted ticket must not manufacture a new credential or slot.
        assert!(s.complete_pool_session_change(&id,new_export["change_invitation"].as_str().unwrap(),2,"completed",&old.run_id,None,None).is_err());
        assert_eq!(row(&s,&old.run_id).phase,"connected");
        assert!(s.pool_session_change_status(&id,new_export["change_invitation"].as_str().unwrap()).is_ok());
    }

    #[test]
    fn reset_replaces_session_only_after_correlated_dot_report_and_actual_connect() {
        let s=s();
        let token=paired_fixture(&s);
        let chat=s.create_pool_chat("Chat to keep",false).unwrap();
        let agent_ref=s.fixture_enroll_identity("gpt-6.2-sol",pool::WORKER).unwrap();
        let r=s.fixture_connect_identity(&agent_ref,None).unwrap();
        let a=s.assign_pool_runtime(&r.run_id,&chat).unwrap();
        let msg=s.send_pool_message(&r.run_id,&r.runtime_token,&a.id,"Retain this note","one","final").unwrap();
        let reset=s.queue_pool_replacement(&r.run_id,"reset").unwrap();
        assert_eq!(s.queue_pool_replacement(&r.run_id,"reset").unwrap(),reset);
        assert!(s.pool_control_handoff(&token,&reset).is_err());
        let handoff=s.export_pool_session_change(&reset).unwrap();
        let code=handoff["change_invitation"].as_str().unwrap();
        let complete=|rev|s.complete_pool_session_change(&reset,code,rev,"stopped",&r.run_id,Some(&a.id),Some(&chat));
        assert!(complete(1).is_err());
        let accepted=s.pool_session_change_feedback(&reset,code,1,"accepted",None).unwrap();
        assert!(s.pool_runtime_state(&r.run_id,&r.runtime_token).is_ok());
        let rev=accepted["revision"].as_i64().unwrap();
        let next=complete(rev).unwrap();
        assert!(complete(rev).is_err());
        assert_eq!(next["agent_ref"],agent_ref);
        assert!(next.get("launch").is_none());
        assert!(s.pool_runtime_state(&r.run_id,&r.runtime_token).is_err());
        assert_eq!(s.history(&chat).unwrap()[0].id,msg);
        assert!(s.pool_snapshot().unwrap().slots.is_empty());
        assert!(s.pool_snapshot().unwrap().control.iter().any(|e|e.id==reset&&e.is_current&&e.state=="accepted"));
        let fresh=s.fixture_connect_identity(&agent_ref,None).unwrap();
        assert_ne!(fresh.run_id,r.run_id);
        assert!(fresh.assignment.is_none());
        let event=s.pool_snapshot().unwrap().control.into_iter().find(|e|e.id==reset&&e.is_current).unwrap();
        assert_eq!((event.state.as_str(),event.source.as_str()),("confirmed","managed_mcp"));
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
        s.delete_pool_chat(&pin).unwrap();
        let new_main=s.create_pool_chat("Main",true).unwrap();
        assert_ne!(pin,new_main);
        assert!(s.history(&new_main).unwrap().is_empty());
        assert!(!s.agents().unwrap().iter().any(|a|a.id==pin));
        assert!(s.queue_pool_replacement(&r.run_id, "restore").is_err());
        s.0.lock()
            .unwrap()
            .execute("UPDATE pool_runs SET last_seen=0 WHERE id=?1", [&r.run_id])
            .unwrap();
        assert!(s.queue_pool_replacement(&r.run_id, "restore").is_ok());
        assert!(s.delete_pool_chat(&chat).is_err());
        s.forget_pool_runtime(&r.run_id,true).unwrap();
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
