//! Ordered versioned schema/data migrations under the Store startup transaction.
//! No process lifecycle actions or message rewriting belong in this module.
use super::*;

struct Step {
    version:i64,
    name:&'static str,
    run:fn(&Connection)->Result<()>,
}
const STEPS:&[Step]=&[
    Step{version:1,name:"pending-agent-address-schema",run:pending_address_schema},
    Step{version:2,name:"historical-worker-address-backfill",run:backfill},
    Step{version:3,name:"historical-queue-escrow-schema",run:escrow_schema},
    Step{version:4,name:"historical-queue-escrow-backfill",run:escrow_backfill},
    Step{version:5,name:"prune-unoccupied-historical-addresses",run:prune_unoccupied_addresses},
    Step{version:6,name:"locally-issued-worker-identities",run:local_worker_identities},
    Step{version:7,name:"passive-host-session-reference",run:host_session_reference},
    Step{version:8,name:"remove-signed-dot-administration",run:remove_signed_dot_administration},
    Step{version:9,name:"owner-chat-shell-timeout",run:owner_chat_shell_timeout},
    Step{version:10,name:"transport-bound-agent-recovery",run:transport_bound_agent_recovery},
    Step{version:11,name:"retain-code-mode-input",run:retain_code_mode_input},
    Step{version:12,name:"new-chat-access-defaults",run:new_chat_access_defaults},
    Step{version:13,name:"local-mcp-tool-usage",run:local_mcp_tool_usage},
    Step{version:14,name:"streaming-artifact-chunks",run:Store::upgrade_artifact_chunks},
    Step{version:15,name:"reference-and-owned-artifacts",run:Store::upgrade_artifact_references},
    Step{version:16,name:"persistent-project-catalog",run:persistent_projects},
    Step{version:17,name:"global-command-timeout",run:global_command_timeout},
    Step{version:18,name:"worker-transport-continuity",run:worker_transport_continuity},
    Step{version:19,name:"recovery-message-disposition",run:recovery_message_disposition},
    Step{version:20,name:"streamed-checkpoint-objects",run:streamed_checkpoint_objects},
    Step{version:21,name:"code-source-wire-budget",run:code_source_wire_budget},
    Step{version:22,name:"slot-chat-reservations",run:slot_chat_reservations},
    Step{version:23,name:"reservation-owner-message-v2",run:reservation_owner_message_v2},
    Step{version:24,name:"explicit-worker-generation-stop",run:worker_generation_stop},
];

fn worker_generation_stop(db:&Connection)->Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS pool_worker_generation_stops(
        run_id TEXT PRIMARY KEY REFERENCES pool_runs(id) ON DELETE CASCADE,
        assignment_id TEXT NOT NULL REFERENCES pool_assignments(id) ON DELETE CASCADE,
        stopped_at INTEGER NOT NULL
    );").map_err(err)
}

/// A signed reservation has a unique lifetime independent of its reusable slot.
/// Do not upgrade any legacy receipt; a v2 row can only come from a new owner send.
fn reservation_owner_message_v2(db:&Connection)->Result<()> {
    if !db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('pool_slot_reservations') WHERE name='reservation_id')",[],|r|r.get::<_,bool>(0)).map_err(err)? {
        db.execute_batch("ALTER TABLE pool_slot_reservations ADD COLUMN reservation_id TEXT;
            UPDATE pool_slot_reservations SET reservation_id=lower(hex(randomblob(16))) WHERE reservation_id IS NULL;").map_err(err)?;
    }
    db.execute_batch("CREATE UNIQUE INDEX IF NOT EXISTS pool_reservation_identity ON pool_slot_reservations(reservation_id);
        CREATE TRIGGER IF NOT EXISTS pool_reservation_identity_insert AFTER INSERT ON pool_slot_reservations WHEN NEW.reservation_id IS NULL BEGIN
            UPDATE pool_slot_reservations SET reservation_id=lower(hex(randomblob(16))) WHERE slot=NEW.slot; END;
        CREATE TABLE IF NOT EXISTS pool_reservation_owner_tasks(
          message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
          reservation_id TEXT NOT NULL, chat_id TEXT NOT NULL REFERENCES pool_chats(id),
          revision INTEGER NOT NULL, authorization_epoch TEXT NOT NULL,
          expires_at INTEGER NOT NULL, scope TEXT NOT NULL,
          run_id TEXT, assignment_id TEXT, first_accepted_assignment TEXT, finished_at INTEGER,
          CHECK((run_id IS NULL)=(assignment_id IS NULL)));
        CREATE INDEX IF NOT EXISTS pool_reservation_task_scope ON pool_reservation_owner_tasks(reservation_id,message_id);
        CREATE INDEX IF NOT EXISTS pool_reservation_task_delivery ON pool_reservation_owner_tasks(assignment_id,message_id);
        CREATE VIEW IF NOT EXISTS pool_effective_owner_routes AS
          SELECT o.message_id,o.run_id,o.assignment_id,o.model,o.role,o.source FROM pool_message_origin o
          WHERE NOT EXISTS(SELECT 1 FROM pool_reservation_owner_tasks t WHERE t.message_id=o.message_id)
          UNION ALL SELECT t.message_id,t.run_id,t.assignment_id,r.model,r.role,'desktop' FROM pool_reservation_owner_tasks t
          JOIN pool_runs r ON r.id=t.run_id JOIN pool_assignments a ON a.id=t.assignment_id AND a.run_id=r.id AND a.chat_id=t.chat_id
          JOIN pool_slot_reservations s ON s.reservation_id=t.reservation_id AND s.chat_id=t.chat_id AND s.slot=r.slot
          WHERE a.ended_at IS NULL;
        CREATE VIEW IF NOT EXISTS pool_historical_owner_routes AS
          SELECT o.message_id,o.run_id,o.assignment_id,o.model,o.role,o.source FROM pool_message_origin o
          WHERE NOT EXISTS(SELECT 1 FROM pool_reservation_owner_tasks t WHERE t.message_id=o.message_id AND t.first_accepted_assignment IS NOT NULL)
          UNION ALL SELECT t.message_id,a.run_id,a.id,r.model,r.role,'desktop' FROM pool_reservation_owner_tasks t
          JOIN pool_assignments a ON a.id=t.first_accepted_assignment JOIN pool_runs r ON r.id=a.run_id;
        CREATE VIEW IF NOT EXISTS pool_assignment_inbox_members AS
          SELECT a.id AS assignment_id,a.run_id,m.id AS message_id,a.chat_id FROM pool_assignments a JOIN messages m ON m.agent=a.chat_id AND m.role='user'
          WHERE a.ended_at IS NULL AND ((m.id>a.after_id AND NOT EXISTS(SELECT 1 FROM pool_slot_context c WHERE c.message_id=m.id AND c.reason='offline')
            AND NOT EXISTS(SELECT 1 FROM pool_reservation_owner_tasks t WHERE t.message_id=m.id))
            OR EXISTS(SELECT 1 FROM pool_effective_owner_routes o JOIN pool_reservation_owner_tasks t ON t.message_id=o.message_id WHERE o.message_id=m.id AND o.assignment_id=a.id AND o.run_id=a.run_id));
    ").map_err(err)
}

// A reservation is a conversation-to-seat relationship, not an execution grant.
// Historical owner messages are retained without rewriting their signed origin.
fn slot_chat_reservations(db:&Connection)->Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS pool_slot_reservations(
        slot INTEGER PRIMARY KEY,chat_id TEXT NOT NULL UNIQUE REFERENCES pool_chats(id),anchor_agent_ref TEXT);
        CREATE TABLE IF NOT EXISTS pool_slot_context(
        message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
        chat_id TEXT NOT NULL REFERENCES pool_chats(id),slot INTEGER NOT NULL,
        reason TEXT NOT NULL CHECK(reason IN ('offline','retired_generation')));
        CREATE INDEX IF NOT EXISTS pool_slot_context_chat ON pool_slot_context(chat_id,message_id);
        INSERT OR IGNORE INTO pool_slot_reservations(slot,chat_id,anchor_agent_ref)
        SELECT r.slot,a.chat_id,coalesce((SELECT agent_ref FROM pool_agent_runs WHERE run_id=r.id),(SELECT agent_ref FROM pool_agent_pending_addresses WHERE queue_run_id=r.id)) FROM pool_assignments a JOIN pool_runs r ON r.id=a.run_id
        WHERE a.ended_at IS NULL AND r.role='worker'
        ORDER BY CASE WHEN r.phase IN ('connected','reconcile','pending','accepted') THEN 0 ELSE 1 END,a.started_at DESC,a.rowid DESC;
        INSERT OR IGNORE INTO pool_slot_context(message_id,chat_id,slot,reason)
        SELECT m.id,a.chat_id,r.slot,'retired_generation' FROM pool_assignments a JOIN pool_runs r ON r.id=a.run_id
        JOIN messages m ON m.agent=a.chat_id AND m.role='user' AND m.id>a.after_id
        JOIN pool_message_origin o ON o.message_id=m.id AND o.assignment_id=a.id AND o.run_id=r.id
        LEFT JOIN agent_receipts rec ON rec.message_id=m.id
        WHERE a.ended_at IS NULL AND r.role='worker' AND r.phase='disconnected'
          AND (coalesce(rec.acknowledged,0)=0 OR m.id>coalesce((SELECT finished_through FROM pool_task_leases WHERE assignment_id=a.id),0));
        INSERT INTO pool_events(run_id,assignment_id,chat_id,event,source,detail,at)
        SELECT r.id,a.id,a.chat_id,'assignment.released','migration','Terminal generation retired; original owner queue retained as historical context',unixepoch()
        FROM pool_assignments a JOIN pool_runs r ON r.id=a.run_id WHERE a.ended_at IS NULL AND r.role='worker' AND r.phase='disconnected';
        UPDATE agents SET session=NULL WHERE EXISTS(SELECT 1 FROM pool_assignments a JOIN pool_runs r ON r.id=a.run_id WHERE a.chat_id=agents.id AND a.ended_at IS NULL AND r.role='worker' AND r.phase='disconnected');
        UPDATE pool_assignments SET ended_at=unixepoch() WHERE ended_at IS NULL AND EXISTS(
          SELECT 1 FROM pool_runs r WHERE r.id=pool_assignments.run_id AND r.role='worker' AND r.phase='disconnected');
    ").map_err(err)
}

// Preserve legacy checkpoint BLOBs; new rows reference immutable file images.
fn streamed_checkpoint_objects(db:&Connection)->Result<()> {
    for column in ["before_digest TEXT","before_size INTEGER","after_digest TEXT","after_size INTEGER"] {
        let name=column.split(' ').next().unwrap();
        let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('file_checkpoint_steps') WHERE name=?1)",[name],|r|r.get(0)).map_err(err)?;
        if !present{db.execute_batch(&format!("ALTER TABLE file_checkpoint_steps ADD COLUMN {column}")).map_err(err)?;}
    }
    db.execute_batch("CREATE INDEX IF NOT EXISTS checkpoint_before_digest ON file_checkpoint_steps(before_digest) WHERE before_digest IS NOT NULL;
        CREATE INDEX IF NOT EXISTS checkpoint_after_digest ON file_checkpoint_steps(after_digest) WHERE after_digest IS NOT NULL;").map_err(err)
}

// An unavailable historical signature is neither a verified instruction nor
// an ordinary pending message once a newer trusted owner instruction supersedes it.
fn recovery_message_disposition(db:&Connection)->Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS pool_recovery_messages(
        message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
        run_id TEXT NOT NULL REFERENCES pool_runs(id),
        assignment_id TEXT NOT NULL REFERENCES pool_assignments(id),
        revision INTEGER NOT NULL,
        superseded_by INTEGER,
        CHECK(superseded_by IS NULL OR superseded_by>message_id));
        CREATE INDEX IF NOT EXISTS steering_audit_ack_message ON steering_audit(message_id,created_at_ms) WHERE event='inbox.acknowledged';
        -- Migration of the previous release's exact owner-confirmed handoff.
        -- Its event has second precision: equality is deliberately excluded.
        -- Only provably pre-handoff, still-pending signed desktop rows qualify.
        INSERT OR IGNORE INTO pool_recovery_messages(message_id,run_id,assignment_id,revision)
        SELECT m.id,o.run_id,o.assignment_id,e.revision
        FROM messages m JOIN pool_message_origin o ON o.message_id=m.id
        JOIN pool_assignments a ON a.id=o.assignment_id AND a.run_id=o.run_id
        JOIN inbox_entries e ON e.message_id=m.id
        LEFT JOIN agent_receipts r ON r.message_id=m.id
        WHERE o.source='desktop' AND m.role='user' AND m.agent=a.chat_id
          AND a.ended_at IS NULL AND m.id>a.after_id AND coalesce(r.acknowledged,0)=0
          AND EXISTS(SELECT 1 FROM steering_audit sa WHERE sa.message_id=m.id AND sa.revision=e.revision AND sa.event='owner_message.signed')
          AND EXISTS(SELECT 1 FROM pool_events pe WHERE pe.run_id=o.run_id AND pe.chat_id=a.chat_id
            AND pe.event='runtime.owner_handoff' AND pe.source='desktop'
            AND pe.at>=a.started_at AND e.created_at<pe.at);").map_err(err)
}

fn worker_transport_continuity(db:&Connection)->Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS pool_worker_transport_continuity(
        run_id TEXT PRIMARY KEY REFERENCES pool_runs(id) ON DELETE CASCADE,
        session_hash BLOB NOT NULL UNIQUE CHECK(length(session_hash)=32),
        expires_at INTEGER NOT NULL);
        CREATE TRIGGER IF NOT EXISTS pool_worker_continuity_terminal AFTER UPDATE OF phase ON pool_runs
        WHEN NEW.phase IN ('disconnected','declined','cancelled') BEGIN
            DELETE FROM pool_worker_transport_continuity WHERE run_id=NEW.id;
        END;").map_err(err)
}

fn global_command_timeout(db:&Connection)->Result<()> {
    // The existing application preference is now authoritative for every chat.
    // No particular old chat's override should silently change all other chats.
    db.execute_batch("DROP TABLE IF EXISTS pool_chat_shell_timeout;").map_err(err)
}

fn persistent_projects(db:&Connection)->Result<()> {
    // One project per previously known directory; never canonicalize or drop
    // inaccessible historic paths during upgrade. A folder may be offline.
    if !db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='projects' AND type='table')",[],|r|r.get::<_,bool>(0)).map_err(err)? {
        db.execute_batch("CREATE TABLE projects(id TEXT PRIMARY KEY,root TEXT NOT NULL UNIQUE,title TEXT NOT NULL);").map_err(err)?;
        let roots={let mut q=db.prepare("SELECT root FROM chat_projects UNION SELECT root FROM chat_project_shortcuts ORDER BY root").map_err(err)?;
            q.query_map([],|r|r.get::<_,String>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?};
        for root in roots{
            let title=Store::project_default_title(&root);
            db.execute("INSERT INTO projects(id,root,title) VALUES(?1,?2,?3)",params![Uuid::new_v4().simple().to_string(),root,title]).map_err(err)?;
        }
        db.execute_batch("ALTER TABLE chat_projects RENAME TO migration_v16_chat_projects;
          CREATE TABLE chat_projects(agent TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,root TEXT NOT NULL REFERENCES projects(root) ON UPDATE CASCADE);
          INSERT INTO chat_projects SELECT agent,root FROM migration_v16_chat_projects;
          DROP TABLE migration_v16_chat_projects;
          DROP TABLE chat_project_shortcuts;").map_err(err)?;
    }
    db.execute_batch("CREATE TABLE IF NOT EXISTS chat_title_suggestions(chat TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE);
        CREATE TABLE IF NOT EXISTS chat_title_receipts(chat TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,assignment TEXT NOT NULL,request_id TEXT NOT NULL,title TEXT NOT NULL,PRIMARY KEY(chat,assignment,request_id));").map_err(err)
}

fn local_mcp_tool_usage(db:&Connection)->Result<()> {
    // Aggregate from actual invocations only. Older operation history cannot
    // reconstruct all MCP calls or distinguish retries from nested invocations.
    db.execute_batch("CREATE TABLE IF NOT EXISTS local_mcp_tool_usage(
        name TEXT PRIMARY KEY NOT NULL CHECK(length(name) BETWEEN 1 AND 128),
        calls INTEGER NOT NULL CHECK(calls>=0),
        nested_calls INTEGER NOT NULL CHECK(nested_calls BETWEEN 0 AND calls),
        completed INTEGER NOT NULL CHECK(completed>=0),
        errors INTEGER NOT NULL CHECK(errors>=0 AND completed+errors<=calls),
        last_used_at INTEGER NOT NULL CHECK(last_used_at>=0));").map_err(err)
}

fn new_chat_access_defaults(db:&Connection)->Result<()> {
    // Preserve all explicit per-chat timeout rows. Zero is a deliberately
    // selected no-local-deadline value, not an implicit access grant.
    db.execute_batch("ALTER TABLE pool_chat_shell_timeout RENAME TO migration_v12_timeout;
        CREATE TABLE pool_chat_shell_timeout(
            chat TEXT PRIMARY KEY NOT NULL REFERENCES pool_chats(id) ON DELETE CASCADE,
            max_seconds INTEGER NOT NULL CHECK(max_seconds IN (0,600,1800,3600,7200,14400)));
        INSERT INTO pool_chat_shell_timeout SELECT chat,max_seconds FROM migration_v12_timeout;
        DROP TABLE migration_v12_timeout;
        CREATE TABLE IF NOT EXISTS pool_chat_access_defaults(
            singleton INTEGER PRIMARY KEY CHECK(singleton=1),
            profile TEXT NOT NULL CHECK(profile IN ('restricted','full')),
            max_seconds INTEGER NOT NULL CHECK(max_seconds IN (0,600,1800,3600,7200,14400)));
        INSERT OR IGNORE INTO pool_chat_access_defaults VALUES(1,'restricted',1800);").map_err(err)
}

fn retain_code_mode_input(db:&Connection)->Result<()> {
    // Exact caller source is local owner-only presentation data. Old calls
    // did not retain it; never invent code from their output or byte count.
    db.execute_batch("CREATE TABLE IF NOT EXISTS proxy_code_sources(
        message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
        source TEXT NOT NULL CHECK(length(CAST(source AS BLOB))<=262144)
    );").map_err(err)
}

fn code_source_wire_budget(db:&Connection)->Result<()> {
    // Existing rows retain exact caller source; the transaction either replaces
    // the table with the current request budget or rolls back in full.
    db.execute_batch("CREATE TABLE proxy_code_sources_v21(message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE, source TEXT NOT NULL CHECK(length(CAST(source AS BLOB))<=4194304));
       INSERT INTO proxy_code_sources_v21 SELECT message_id,source FROM proxy_code_sources;
       DROP TABLE proxy_code_sources; ALTER TABLE proxy_code_sources_v21 RENAME TO proxy_code_sources;").map_err(err)
}

fn transport_bound_agent_recovery(db:&Connection)->Result<()> {
    // The durable identity is now routing metadata only. Never copy old hashes
    // to the replacement or turn them into a new bearer credential.
    let has_hash:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('pool_agent_identities') WHERE name='credential_hash')",[],|r|r.get(0)).map_err(err)?;
    if has_hash {db.execute_batch("ALTER TABLE pool_agent_identities DROP COLUMN credential_hash;").map_err(err)?;}
    Ok(())
}

fn owner_chat_shell_timeout(db:&Connection)->Result<()> {
    db.execute_batch("CREATE TABLE pool_chat_shell_timeout(
        chat TEXT PRIMARY KEY NOT NULL REFERENCES pool_chats(id) ON DELETE CASCADE,
        max_seconds INTEGER NOT NULL CHECK(max_seconds IN (600,1800,3600))
    ); CREATE TABLE IF NOT EXISTS proxy_process_timeouts(
        message_id INTEGER PRIMARY KEY REFERENCES proxy_calls(message_id) ON DELETE CASCADE
    );").map_err(err)
}

fn host_session_reference(db:&Connection)->Result<()> {
    db.execute_batch("CREATE TABLE pool_host_session_refs(
        agent_ref TEXT PRIMARY KEY REFERENCES pool_agent_identities(agent_ref) ON DELETE CASCADE,
        host_session_ref TEXT NOT NULL
    );
    CREATE TABLE pool_slot_last_identity(
        slot INTEGER PRIMARY KEY,
        run_id TEXT NOT NULL REFERENCES pool_agent_runs(run_id) ON DELETE CASCADE
    );
    INSERT INTO pool_slot_last_identity(slot,run_id)
        SELECT slot,id FROM(
            SELECT r.slot,r.id,row_number() OVER(PARTITION BY r.slot ORDER BY r.connected_at DESC,r.rowid DESC) AS position
            FROM pool_runs r JOIN pool_agent_runs ar ON ar.run_id=r.id WHERE r.connected_at IS NOT NULL
        ) WHERE position=1;").map_err(err)
}

pub(super) fn apply(db:&Connection)->Result<()> {
    apply_steps(db,STEPS)
}

fn apply_steps(db:&Connection,steps:&[Step])->Result<()> {
    // Caller owns the private startup transaction; schema, data and each
    // ledger receipt roll back together on any failure.
    db.execute_batch("CREATE TABLE IF NOT EXISTS schema_migrations(
        version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at INTEGER NOT NULL
    )").map_err(err)?;
    let records={
        let mut stmt=db.prepare("SELECT version,name FROM schema_migrations ORDER BY version").map_err(err)?;
        let rows=stmt.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        rows
    };
    if records.len()>steps.len() || records.iter().zip(steps).any(|((version,name),step)|*version!=step.version || name!=step.name){
        return Err("Unsupported or inconsistent database migration ledger".into());
    }
    for step in &steps[records.len()..]{
        (step.run)(db)?;
        db.execute("INSERT INTO schema_migrations(version,name,applied_at) VALUES(?1,?2,unixepoch())",
            params![step.version,step.name]).map_err(err)?;
    }
    Ok(())
}

fn pending_address_schema(db:&Connection)->Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS pool_agent_pending_addresses(
        agent_ref TEXT PRIMARY KEY, previous_run_id TEXT NOT NULL UNIQUE REFERENCES pool_runs(id),
        queue_run_id TEXT UNIQUE REFERENCES pool_runs(id)
    )").map_err(err)
}

fn escrow_schema(db:&Connection)->Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS pool_historical_escrows(
        run_id TEXT PRIMARY KEY REFERENCES pool_runs(id), assignment_id TEXT NOT NULL UNIQUE REFERENCES pool_assignments(id),
        consumed_at INTEGER
    )").map_err(err)
}

fn escrow_backfill(db:&Connection)->Result<()> {
    // Preserve the exact old assignment only for a provably undelivered
    // desktop message and no unaccepted foreign/sender route in that inbox.
    // Already ended assignments are never reactivated.
    db.execute_batch("INSERT INTO pool_historical_escrows(run_id,assignment_id)
        SELECT p.previous_run_id,a.id FROM pool_agent_pending_addresses p
        JOIN pool_runs r ON r.id=p.previous_run_id
        JOIN pool_assignments a ON a.run_id=r.id AND a.ended_at IS NULL
        JOIN pool_chats c ON c.id=a.chat_id AND c.archived=0
        WHERE p.queue_run_id IS NULL AND r.phase IN ('connected','reconcile')
          AND EXISTS(SELECT 1 FROM messages m JOIN pool_message_origin o ON o.message_id=m.id
              WHERE m.agent=a.chat_id AND m.role='user' AND m.id>a.after_id
                AND o.run_id=r.id AND o.assignment_id=a.id AND o.source='desktop'
                AND NOT EXISTS(SELECT 1 FROM agent_receipts rec WHERE rec.message_id=m.id))
          AND NOT EXISTS(SELECT 1 FROM messages m
              WHERE m.agent=a.chat_id AND m.role='user' AND m.id>a.after_id
              AND NOT EXISTS(SELECT 1 FROM agent_receipts rec WHERE rec.message_id=m.id AND rec.acknowledged=1)
              AND NOT EXISTS(SELECT 1 FROM pool_message_origin o WHERE o.message_id=m.id
                  AND o.run_id=r.id AND o.assignment_id=a.id AND o.source='desktop'));
        UPDATE pool_agent_pending_addresses SET queue_run_id=previous_run_id
          WHERE queue_run_id IS NULL AND EXISTS(SELECT 1 FROM pool_historical_escrows e
              WHERE e.run_id=previous_run_id AND e.consumed_at IS NULL);").map_err(err)?;
    let chats={
        let mut stmt=db.prepare("SELECT a.chat_id FROM pool_historical_escrows e JOIN pool_assignments a ON a.id=e.assignment_id").map_err(err)?;
        let rows=stmt.query_map([],|r|r.get::<_,String>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        rows
    };
    for chat in chats {Store::revoke_managed_assignment_execution(db,&chat)?;}
    Ok(())
}

fn stable_address(device:&str,run:&str)->String{
    // UUIDv8 uses a specified domain-separated SHA256 mapping. No host routing
    // identifier is exposed. Device ID keeps the address installation-scoped.
    let digest=approval::hash(format!("agent-chat/offline-address/v1\0{device}\0{run}").as_bytes());
    let mut bytes=[0u8;16];bytes.copy_from_slice(&digest[..16]);
    bytes[6]=(bytes[6]&0x0f)|0x80;
    bytes[8]=(bytes[8]&0x3f)|0x80;
    Uuid::from_bytes(bytes).to_string()
}

fn local_worker_identities(db:&Connection)->Result<()> {
    // Drop/recreate only the two referencing tables, retaining their exact
    // rows. Identities are local and carry no administration grant.
    db.execute_batch("
        CREATE TEMP TABLE migration_v6_runs AS SELECT * FROM pool_agent_runs;
        CREATE TEMP TABLE migration_v6_restores AS SELECT * FROM pool_agent_restore_requests;
        DROP TABLE pool_agent_runs;
        DROP TABLE pool_agent_restore_requests;
        ALTER TABLE pool_agent_identities RENAME TO migration_v6_identities;
        CREATE TABLE pool_agent_identities(
            agent_ref TEXT PRIMARY KEY, credential_hash TEXT NOT NULL,
            role TEXT NOT NULL CHECK(role IN ('worker','leader')), model TEXT NOT NULL);
        INSERT INTO pool_agent_identities(agent_ref,credential_hash,role,model)
            SELECT agent_ref,credential_hash,role,model FROM migration_v6_identities;
        CREATE TABLE pool_agent_runs(
            run_id TEXT PRIMARY KEY REFERENCES pool_runs(id),
            agent_ref TEXT NOT NULL REFERENCES pool_agent_identities(agent_ref));
        CREATE INDEX pool_agent_run_by_identity ON pool_agent_runs(agent_ref);
        INSERT INTO pool_agent_runs SELECT * FROM migration_v6_runs;
        CREATE TABLE pool_agent_restore_requests(
            request_id TEXT PRIMARY KEY, agent_ref TEXT NOT NULL REFERENCES pool_agent_identities(agent_ref));
        INSERT INTO pool_agent_restore_requests SELECT * FROM migration_v6_restores;
        DROP TABLE migration_v6_identities;
        DROP TABLE migration_v6_runs;
        DROP TABLE migration_v6_restores;
    ").map_err(err)
}

fn remove_signed_dot_administration(db:&Connection)->Result<()> {
    // Signed administration grants and their Dot senders/lifecycle state are
    // removed. Historical delegated messages remain readable as neutral Dot
    // rows without any signature or authority meaning.
    db.execute_batch("
        UPDATE inbox_entries SET kind='dot' WHERE kind='dot_delegated';
        UPDATE pool_message_origin SET source='dot' WHERE source='dot_delegated';
        DROP VIEW IF EXISTS pool_dot_access_grants_live;
        DROP VIEW IF EXISTS pool_dot_access_trusted;
        DROP VIEW IF EXISTS pool_dot_grants_live;
        DROP VIEW IF EXISTS pool_dot_controller_credentials;
        DROP VIEW IF EXISTS pool_dot_suppressed;
        DROP VIEW IF EXISTS pool_any_dot_messages;
        DROP VIEW IF EXISTS pool_any_dot_task_scope;
        DROP VIEW IF EXISTS pool_host_dot_live;
        DROP VIEW IF EXISTS pool_active_dot_task_grants;
        DROP TRIGGER IF EXISTS pool_dot_access_archive_revoke;
        DROP TRIGGER IF EXISTS pool_dot_access_workspace_change;
        DROP TRIGGER IF EXISTS pool_dot_access_workspace_add;
        DROP TRIGGER IF EXISTS pool_dot_access_workspace_remove;
        DROP TRIGGER IF EXISTS pool_dot_archive_revoke;
        DROP TABLE IF EXISTS pool_dot_task_scope;
        DROP TABLE IF EXISTS pool_app_dot_task_scope;
        DROP TABLE IF EXISTS pool_host_dot_messages;
        DROP TABLE IF EXISTS pool_app_dot_messages;
        DROP TABLE IF EXISTS pool_host_dot_senders;
        DROP TABLE IF EXISTS pool_dot_lifecycle_actions;
        DROP TABLE IF EXISTS pool_dot_lifecycle_runs;
        DROP TABLE IF EXISTS pool_dot_lifecycle;
        DROP TABLE IF EXISTS pool_native_dot_runs;
        DROP TABLE IF EXISTS pool_admin_dot_senders;
        DROP TABLE IF EXISTS pool_native_dot_chats;
        DROP TABLE IF EXISTS pool_native_dot_requests;
        DROP TABLE IF EXISTS pool_dot_queue;
        DROP TABLE IF EXISTS pool_dot_access_content_revoked;
        DROP TABLE IF EXISTS pool_dot_access_requests;
        DROP TABLE IF EXISTS pool_dot_access_nonces;
        DROP TABLE IF EXISTS pool_dot_admin_approvals;
        DROP TABLE IF EXISTS pool_dot_app_admin;
    ").map_err(err)?;
    let legacy_grant:bool=db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('pool_agent_identities') WHERE name='grant_id')",
        [],|r|r.get(0),
    ).map_err(err)?;
    if legacy_grant {
        db.execute_batch("
            CREATE TEMP TABLE migration_v8_identities AS
                SELECT agent_ref,credential_hash,role,model FROM pool_agent_identities;
            CREATE TEMP TABLE migration_v8_runs AS SELECT * FROM pool_agent_runs;
            CREATE TEMP TABLE migration_v8_restores AS SELECT * FROM pool_agent_restore_requests;
            CREATE TEMP TABLE migration_v8_host_refs AS SELECT * FROM pool_host_session_refs;
            CREATE TEMP TABLE migration_v8_last_identity AS SELECT * FROM pool_slot_last_identity;
            DROP TABLE pool_slot_last_identity;
            DROP TABLE pool_host_session_refs;
            DROP TABLE pool_agent_restore_requests;
            DROP TABLE pool_agent_runs;
            DROP TABLE pool_agent_identities;
            CREATE TABLE pool_agent_identities(
                agent_ref TEXT PRIMARY KEY, credential_hash TEXT NOT NULL,
                role TEXT NOT NULL CHECK(role IN ('worker','leader')), model TEXT NOT NULL);
            INSERT INTO pool_agent_identities(agent_ref,credential_hash,role,model)
                SELECT agent_ref,credential_hash,role,model FROM migration_v8_identities;
            CREATE TABLE pool_agent_runs(
                run_id TEXT PRIMARY KEY REFERENCES pool_runs(id),
                agent_ref TEXT NOT NULL REFERENCES pool_agent_identities(agent_ref));
            CREATE INDEX pool_agent_run_by_identity ON pool_agent_runs(agent_ref);
            INSERT INTO pool_agent_runs SELECT run_id,agent_ref FROM migration_v8_runs;
            CREATE TABLE pool_agent_restore_requests(
                request_id TEXT PRIMARY KEY, agent_ref TEXT NOT NULL REFERENCES pool_agent_identities(agent_ref));
            INSERT INTO pool_agent_restore_requests SELECT request_id,agent_ref FROM migration_v8_restores;
            CREATE TABLE pool_host_session_refs(
                agent_ref TEXT PRIMARY KEY REFERENCES pool_agent_identities(agent_ref) ON DELETE CASCADE,
                host_session_ref TEXT NOT NULL);
            INSERT INTO pool_host_session_refs SELECT agent_ref,host_session_ref FROM migration_v8_host_refs;
            CREATE TABLE pool_slot_last_identity(
                slot INTEGER PRIMARY KEY,
                run_id TEXT NOT NULL REFERENCES pool_agent_runs(run_id) ON DELETE CASCADE);
            INSERT INTO pool_slot_last_identity SELECT slot,run_id FROM migration_v8_last_identity;
            DROP TABLE migration_v8_identities;
            DROP TABLE migration_v8_runs;
            DROP TABLE migration_v8_restores;
            DROP TABLE migration_v8_host_refs;
            DROP TABLE migration_v8_last_identity;
        ").map_err(err)?;
    }
    db.execute_batch("
        DROP TABLE IF EXISTS pool_dot_grants;
        DROP TABLE IF EXISTS pool_dot_controller;
        DROP TABLE IF EXISTS pool_dot_access_grants;
    ").map_err(err)
}

fn prune_unoccupied_addresses(db:&Connection)->Result<()> {
    // The slot snapshot includes only the active pool phases (including
    // reconcile). A past execution is not a recipient just because it had a
    // slot number. Preserve exact pending queues, even when their old slot is
    // vacant or has another occupant; they are not shown in the picker.
    let active=pool_store::ACTIVE;
    db.execute_batch(&format!("
        DELETE FROM chat_recipient_selection
         WHERE NOT EXISTS(
            SELECT 1 FROM pool_runs r
            WHERE r.role='worker' AND r.phase IN ({active}) AND (
                EXISTS(SELECT 1 FROM pool_agent_runs ar
                    WHERE ar.run_id=r.id AND ar.agent_ref=chat_recipient_selection.agent_ref)
                OR EXISTS(SELECT 1 FROM pool_agent_pending_addresses p
                    WHERE p.previous_run_id=r.id AND p.agent_ref=chat_recipient_selection.agent_ref)
            ));
        DELETE FROM pool_agent_pending_addresses AS p
         WHERE NOT EXISTS(SELECT 1 FROM pool_runs r
                   WHERE r.id=p.previous_run_id AND r.phase IN ({active}))
           AND NOT EXISTS(SELECT 1 FROM pool_assignments a
                   WHERE a.run_id IN (p.queue_run_id,p.previous_run_id) AND a.ended_at IS NULL)
           AND NOT EXISTS(SELECT 1 FROM pool_message_origin o
                   JOIN messages m ON m.id=o.message_id AND m.role='user'
                   WHERE o.run_id IN (p.queue_run_id,p.previous_run_id)
                   AND NOT EXISTS(SELECT 1 FROM agent_receipts rec
                           WHERE rec.message_id=m.id AND rec.acknowledged=1));"
    )).map_err(err)
}

fn backfill(db:&Connection)->Result<()> {
    let device:String=db.query_row("SELECT device FROM owner_config WHERE singleton=1",[],|r|r.get(0)).map_err(err)?;
    let mut stmt=db.prepare("SELECT r.id FROM pool_runs r
        WHERE r.role='worker'
          AND NOT EXISTS(SELECT 1 FROM pool_agent_runs ar WHERE ar.run_id=r.id)
          AND NOT EXISTS(SELECT 1 FROM pool_agent_pending_addresses p WHERE p.previous_run_id=r.id OR p.queue_run_id=r.id)
          AND (r.phase IN ('connected','reconcile') OR (r.phase='disconnected' AND r.connected_at IS NOT NULL AND NOT EXISTS(
              SELECT 1 FROM pool_runs newer WHERE newer.slot=r.slot
                AND (newer.phase IN ('pending','accepted','connected','reconcile')
                     OR (newer.connected_at IS NOT NULL AND newer.rowid>r.rowid))
          ))) ORDER BY r.slot,r.rowid").map_err(err)?;
    let rows=stmt.query_map([],|r|r.get::<_,String>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
    for run in rows{
        let id=stable_address(&device,&run);
        if db.query_row("SELECT EXISTS(SELECT 1 FROM pool_agent_identities WHERE agent_ref=?1)",[&id],|r|r.get::<_,bool>(0)).map_err(err)?{
            return Err("Offline-address identity collision; no migration was applied".into());
        }
        db.execute("INSERT INTO pool_agent_pending_addresses(agent_ref,previous_run_id) VALUES(?1,?2)",params![id,run]).map_err(err)?;
    }
    Ok(())
}

#[cfg(test)]
fn synthetic_fixture(db:&Connection)->Result<()> {
    let path=db.path().unwrap_or("");
    if path.is_empty() || path==":memory:"{return Ok(());}
    let target=std::env::current_dir().map_err(|e|e.to_string())?.join("target").canonicalize().map_err(|e|e.to_string())?;
    let actual=std::path::Path::new(path).canonicalize().map_err(|e|e.to_string())?;
    if !actual.starts_with(target){return Err("Offline migration fixture requires an isolated target database".into());}
    Ok(())
}
#[cfg(test)]
impl Store {
    pub(crate) fn fixture_use_legacy_owner_v1(&self)->Result<()> {
        let db=self.0.lock().unwrap();synthetic_fixture(&db)?;
        db.execute_batch("CREATE TEMP TABLE IF NOT EXISTS fixture_owner_v1 (fixture_only INTEGER)").map_err(err)
    }
    pub(crate) fn fixture_refresh_slot_reservations(&self)->Result<()> {
        let db=self.0.lock().unwrap();synthetic_fixture(&db)?;slot_chat_reservations(&db)
    }
    pub(crate) fn fixture_rewind_offline_migration(&self)->Result<()> {
        let mut db=self.0.lock().unwrap();
        synthetic_fixture(&db)?;
        let tx=db.transaction().map_err(err)?;
        tx.execute_batch("ALTER TABLE pool_agent_identities ADD COLUMN credential_hash TEXT NOT NULL DEFAULT 'retired-fixture'; DROP TABLE local_mcp_tool_usage; DROP TABLE pool_chat_access_defaults; DROP TABLE IF EXISTS pool_chat_shell_timeout; DROP TABLE pool_slot_last_identity; DROP TABLE pool_host_session_refs; DROP TABLE pool_historical_escrows; DROP TABLE pool_agent_pending_addresses; DROP TABLE schema_migrations;").map_err(err)?;
        tx.commit().map_err(err)
    }
    pub(crate) fn fixture_apply_offline_migration(&self)->Result<()> {
        let mut db=self.0.lock().unwrap();
        synthetic_fixture(&db)?;
        let tx=db.transaction().map_err(err)?;
        apply(&tx)?;
        tx.commit().map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn v11_old_code_mode_receipt_has_no_invented_source(){
        let path=std::env::current_dir().unwrap().join("target").join(format!("code-source-v11-{}.sqlite3",Uuid::new_v4()));
        let mid={let s=Store::open_with_desktop(&path,true).unwrap();
            s.connect("a","Synthetic old receipt",None).unwrap();
            let call=crate::local_tool::Call{operation:crate::local_tool::Operation::CodeMode{cell_id:"old".into(),code_bytes:42},root:"fixture".into(),status:"succeeded".into(),expires_at:0,stdout:"old output".into(),stderr:String::new(),exit_code:None,elapsed_ms:Some(1),output:None,cancel_requested:false,trace:None,diagnostics:vec![]};
            let mid=s.fixture_history_tool_run("a",&json(&call).unwrap(),1)[0];
            let db=s.0.lock().unwrap();owner_chat_shell_timeout(&db).unwrap();db.execute_batch("DROP TABLE proxy_code_sources; DELETE FROM schema_migrations WHERE version>=11;").unwrap();mid};
        for _ in 0..2{let s=Store::open_with_desktop(&path,true).unwrap();
            assert_eq!(s.owner_code_mode_source("a",mid).unwrap(),None);
            assert_eq!(s.history("a").unwrap()[0].id,mid);
            assert_eq!(s.0.lock().unwrap().query_row("SELECT count(*) FROM schema_migrations WHERE version=11",[],|r|r.get::<_,i64>(0)).unwrap(),1);
        }
        let _=std::fs::remove_file(path);
    }

    #[test]
    fn v10_retires_durable_identity_secret_without_losing_metadata_or_queue(){
        let path=std::env::current_dir().unwrap().join("target").join(format!("recovery-v10-{}.sqlite3",Uuid::new_v4()));
        let s=Store::open_with_desktop(&path,true).unwrap();s.authorize_synthetic_owner_for_acceptance();
        let chat=s.create_pool_chat("Migration v10 queue fixture",true).unwrap();
        let id=s.fixture_enroll_identity("gpt-6.2-sol","worker").unwrap();
        let mid=s.fixture_legacy_offline_message(&chat,&id,"Migration queue").unwrap();
        {let db=s.0.lock().unwrap();owner_chat_shell_timeout(&db).unwrap();db.execute_batch("ALTER TABLE pool_agent_identities ADD COLUMN credential_hash TEXT NOT NULL DEFAULT 'synthetic-old-retired-hash'; DROP TABLE proxy_code_sources; DELETE FROM schema_migrations WHERE version>=10").unwrap();}
        drop(s);
        for _ in 0..2{
            let s=Store::open_with_desktop(&path,true).unwrap();
            assert_eq!(s.list_agent_identities().unwrap().iter().find(|i|i.agent_ref==id).unwrap().model,"gpt-6.2-sol");
            assert_eq!(s.history(&chat).unwrap()[0].id,mid);assert!(!s.history(&chat).unwrap()[0].delivered);
            let db=s.0.lock().unwrap();
            assert_eq!(db.query_row("SELECT count(*) FROM pragma_table_info('pool_agent_identities') WHERE name='credential_hash'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
            assert_eq!(db.query_row("SELECT count(*) FROM schema_migrations WHERE version=10",[],|r|r.get::<_,i64>(0)).unwrap(),1);
            assert_eq!(db.query_row("PRAGMA foreign_key_check",[],|r|r.get::<_,String>(0)).optional().unwrap(),None);
        }
        let _=std::fs::remove_file(path);
    }

    #[test]
    fn v9_upgrade_reaches_global_timeout_and_persists_on_reopen(){
        let path=std::env::current_dir().unwrap().join("target").join(format!("chat-timeout-v9-{}.sqlite3",Uuid::new_v4()));
        let store=Store::open_with_desktop(&path,true).unwrap();
        let chat=store.create_pool_chat("Timeout migration fixture",false).unwrap();
        {let db=store.0.lock().unwrap();db.execute_batch("DROP TABLE IF EXISTS pool_chat_shell_timeout; DROP TABLE pool_chat_access_defaults; DELETE FROM schema_migrations WHERE version>=9").unwrap();}
        drop(store);
        let store=Store::open_with_desktop(&path,true).unwrap();
        assert_eq!(store.local_managed_host_access(&chat).unwrap().max_shell_timeout_seconds,1800);
        store.set_global_shell_timeout(3600).unwrap();drop(store);
        let store=Store::open_with_desktop(&path,true).unwrap();
        assert_eq!(store.local_managed_host_access(&chat).unwrap().max_shell_timeout_seconds,3600);
        assert_eq!(store.0.lock().unwrap().query_row("SELECT count(*) FROM schema_migrations WHERE version=9",[],|r|r.get::<_,i64>(0)).unwrap(),1);
        drop(store);
        let server=Store::open_with_desktop(&path,false).unwrap();
        assert!(server.set_global_shell_timeout(600).is_err());drop(server);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn v17_retires_per_chat_overrides_and_uses_existing_global_value(){
        let path=std::env::current_dir().unwrap().join("target").join(format!("chat-global-v17-{}.sqlite3",Uuid::new_v4()));
        let store=Store::open_with_desktop(&path,true).unwrap();
        let old=store.create_pool_chat("Old explicit ten",false).unwrap();
        let other=store.create_pool_chat("Old unlimited",false).unwrap();
        store.set_global_shell_timeout(7200).unwrap();
        {let db=store.0.lock().unwrap();
            // Exactly reproduce the v16 per-chat rows with conflicting values.
            db.execute_batch("CREATE TABLE pool_chat_shell_timeout(chat TEXT PRIMARY KEY NOT NULL REFERENCES pool_chats(id) ON DELETE CASCADE,
                    max_seconds INTEGER NOT NULL CHECK(max_seconds IN (0,600,1800,3600,7200,14400))); DELETE FROM schema_migrations WHERE version>=17;").unwrap();
            db.execute("INSERT INTO pool_chat_shell_timeout VALUES(?1,600)",[&old]).unwrap();
            db.execute("INSERT INTO pool_chat_shell_timeout VALUES(?1,0)",[&other]).unwrap();
        }
        drop(store);
        let store=Store::open_with_desktop(&path,true).unwrap();
        assert_eq!(store.default_chat_access().unwrap(),("restricted".into(),7200));
        for chat in [&old,&other]{assert_eq!(store.local_managed_host_access(chat).unwrap().max_shell_timeout_seconds,7200);}
        store.set_global_shell_timeout(0).unwrap();let new=store.create_pool_chat("New unlimited",false).unwrap();drop(store);
        let store=Store::open_with_desktop(&path,true).unwrap();
        for chat in [&old,&other,&new]{assert_eq!(store.local_managed_host_access(chat).unwrap().max_shell_timeout_seconds,0);}
        {let db=store.0.lock().unwrap();assert_eq!(db.query_row("SELECT count(*) FROM schema_migrations WHERE version=17",[],|r|r.get::<_,i64>(0)).unwrap(),1);
        assert!(!db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='pool_chat_shell_timeout')",[],|r|r.get::<_,bool>(0)).unwrap());}
        drop(store);std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn v5_prunes_detached_addresses_and_selections_but_retains_exact_orphan_mail_on_reopen(){
        let path=std::env::current_dir().unwrap().join("target").join(format!("slot-picker-v5-{}.sqlite3",Uuid::new_v4()));
        let store=Store::open_with_desktop(&path,true).unwrap();
        store.authorize_synthetic_owner_for_acceptance();
        let chat=store.create_pool_chat("Synthetic old slot queue",true).unwrap();
        let other_chat=store.create_pool_chat("Synthetic stale selection",false).unwrap();
        let current_chat=store.create_pool_chat("Synthetic current selection",false).unwrap();
        let launch=|slot| {
            let run=store.queue_pool_launch(&Uuid::new_v4().to_string(),None,Some(slot),"gpt-6.2-sol","worker",20).unwrap();
            let ticket=store.pool_handoff(&run).unwrap();
            store.connect_pool_runtime_with_consent(&run,ticket["invitation"].as_str().unwrap(),"worker").unwrap();
            run
        };
        let retire=|run:&str| {
            store.0.lock().unwrap().execute("UPDATE pool_runs SET phase='disconnected',runtime_hash=NULL WHERE id=?1",[run]).unwrap();
        };
        let removed=launch(2);
        retire(&removed);
        let orphan=launch(3);
        retire(&orphan);
        let earlier=launch(1);
        retire(&earlier);
        let current=launch(1);
        store.fixture_rewind_offline_migration().unwrap();
        {
            let mut db=store.0.lock().unwrap();
            let tx=db.transaction().unwrap();
            apply_steps(&tx,&STEPS[..4]).unwrap();
            tx.commit().unwrap();
        }
        let removed_ref=store.pending_historical_agent_ref(&removed).unwrap().unwrap();
        let orphan_ref=store.pending_historical_agent_ref(&orphan).unwrap().unwrap();
        let current_ref=store.pending_historical_agent_ref(&current).unwrap().unwrap();
        {
            // Construct a v4 fixture without calling the modern picker, which
            // joins v7 metadata that this synthetic database does not have yet.
            let db=store.0.lock().unwrap();
            for (chat,agent) in [(&chat,&orphan_ref),(&other_chat,&removed_ref),(&current_chat,&current_ref)] {
                db.execute("INSERT INTO chat_recipient_selection(chat_id,agent_ref) VALUES(?1,?2)",
                    params![chat,agent]).unwrap();
            }
        }
        let mid=store.fixture_legacy_offline_message(&chat,&orphan_ref,"Synthetic detached queue").unwrap();
        let provenance=|s:&Store|s.0.lock().unwrap().query_row(
            "SELECT run_id,assignment_id,source FROM pool_message_origin WHERE message_id=?1",[mid],
            |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).unwrap();
        let original=provenance(&store);
        let unrelated=store.fixture_enroll_identity("gpt-6.2-sol","worker").unwrap();
        {
            let mut db=store.0.lock().unwrap();
            db.execute_batch("CREATE TRIGGER synthetic_v5_abort BEFORE DELETE ON pool_agent_pending_addresses
                              BEGIN SELECT raise(ABORT,'synthetic v5 failure'); END;").unwrap();
            {
                let tx=db.transaction().unwrap();
                assert!(apply(&tx).unwrap_err().contains("synthetic v5 failure"));
            }
            assert_eq!(db.query_row("SELECT count(*) FROM chat_recipient_selection",[],|r|r.get::<_,i64>(0)).unwrap(),3);
            assert_eq!(db.query_row("SELECT max(version) FROM schema_migrations",[],|r|r.get::<_,i64>(0)).unwrap(),4);
            db.execute_batch("DROP TRIGGER synthetic_v5_abort").unwrap();
        }
        drop(store);
        for _ in 0..2 {
            let store=Store::open_with_desktop(&path,true).unwrap();
            assert!(store.pending_historical_agent_ref(&removed).unwrap().is_none());
            assert!(store.pending_historical_agent_ref(&earlier).unwrap().is_none());
            assert_eq!(store.pending_historical_agent_ref(&current).unwrap().as_deref(),Some(current_ref.as_str()));
            assert_eq!(store.pending_historical_agent_ref(&orphan).unwrap().as_deref(),Some(orphan_ref.as_str()));
            assert_eq!(store.chat_recipient_selections().unwrap(),[(current_chat.clone(),current_ref.clone())].into_iter().collect());
            let snapshot=store.pool_snapshot().unwrap();
            assert_eq!(snapshot.slots.len(),1);
            assert_eq!(snapshot.slots[0].run_id,current);
            assert_eq!(provenance(&store),original);
            assert_eq!(store.history(&chat).unwrap().iter().map(|m|(m.id,m.delivered)).collect::<Vec<_>>(),vec![(mid,false)]);
            assert_eq!(store.0.lock().unwrap().query_row("SELECT version FROM schema_migrations ORDER BY version DESC LIMIT 1",[],|r|r.get::<_,i64>(0)).unwrap(),STEPS.len() as i64);
        }
        let store=Store::open_with_desktop(&path,true).unwrap();
        let (_,unrelated_connected)=store.connect_fresh_worker("gpt-6.2-sol",None,None,Some(&unrelated)).unwrap();
        assert!(unrelated_connected.assignment.is_none());
        {
            let mut db=store.0.lock().unwrap();
            let tx=db.transaction().unwrap();
            Store::adopt_pending_agent_metadata_in(&tx,&orphan_ref,&orphan,"completed").unwrap();
            tx.commit().unwrap();
        }
        let exact=store.fixture_connect_identity(&orphan_ref,None).unwrap();
        assert_ne!(exact.run_id,original.0);
        let assignment=exact.assignment.unwrap();
        assert_ne!(assignment.id,original.1);assert_eq!(provenance(&store),original);
        assert!(store.managed_inbox(&exact.run_id,&exact.runtime_token,&assignment.id).unwrap().is_empty());
        let context=store.reserved_historical_context(&exact.run_id,&exact.runtime_token,&assignment.id).unwrap();assert_eq!(context[0]["message_id"],mid);assert_eq!(context[0]["effective_authority"],false);
    }

    #[test]
    fn migration_conflict_rolls_back_schema_and_data_and_rejects_inconsistent_ledger(){
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let run=store.queue_pool_launch(&Uuid::new_v4().to_string(),None,Some(1),"gpt-6.2-sol","worker",20).unwrap();
        let ticket=store.pool_handoff(&run).unwrap();
        store.connect_pool_runtime_with_consent(&run,ticket["invitation"].as_str().unwrap(),"worker").unwrap();
        let id=store.fixture_enroll_identity("gpt-6.2-sol","worker").unwrap();
        store.fixture_rewind_offline_migration().unwrap();
        {
            let mut db=store.0.lock().unwrap();
            let device=db.query_row("SELECT device FROM owner_config WHERE singleton=1",[],|r|r.get::<_,String>(0)).unwrap();
            let collision=stable_address(&device,&run);
            db.execute("UPDATE pool_agent_identities SET agent_ref=?2 WHERE agent_ref=?1",params![id,collision]).unwrap();
            {
                let tx=db.transaction().unwrap();
                assert!(apply(&tx).unwrap_err().contains("collision"));
                // Drop without commit: DDL and recorded v1 must roll back together.
            }
            assert_eq!(db.query_row("SELECT count(*) FROM sqlite_schema WHERE name='pool_agent_pending_addresses'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
            assert_eq!(db.query_row("SELECT count(*) FROM sqlite_schema WHERE name='schema_migrations'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
            assert_eq!(db.query_row("SELECT count(*) FROM pool_runs WHERE id=?1",[&run],|r|r.get::<_,i64>(0)).unwrap(),1);
            assert_eq!(db.query_row("SELECT count(*) FROM pool_agent_identities WHERE agent_ref=?1",[collision],|r|r.get::<_,i64>(0)).unwrap(),1);
            db.execute_batch("CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY,name TEXT NOT NULL,applied_at INTEGER NOT NULL)").unwrap();
            for (version,name) in [(7,"future unknown"),(1,"wrong name"),(2,"historical-worker-address-backfill")]{
                db.execute("INSERT INTO schema_migrations VALUES(?1,?2,unixepoch())",params![version,name]).unwrap();
                {
                    let tx=db.transaction().unwrap();
                    assert!(apply(&tx).unwrap_err().contains("migration ledger"));
                }
                assert_eq!(db.query_row("SELECT count(*) FROM schema_migrations",[],|r|r.get::<_,i64>(0)).unwrap(),1);
                db.execute("DELETE FROM schema_migrations WHERE version=?1",[version]).unwrap();
            }
        }
    }

    #[test]
    fn old_format_backfill_is_versioned_stable_and_preserves_prior_message_provenance(){
        let path=std::env::current_dir().unwrap().join("target").join(format!("offline-migration-{}.sqlite3",Uuid::new_v4()));
        let store=Store::open_with_desktop(&path,true).unwrap();
        store.authorize_synthetic_owner_for_acceptance();
        let chat=store.create_pool_chat("Synthetic historical conversation",true).unwrap();
        let run=store.queue_pool_launch(&Uuid::new_v4().to_string(),None,Some(1),"gpt-6.2-sol","worker",20).unwrap();
        let ticket=store.pool_handoff(&run).unwrap();
        let old=store.connect_pool_runtime_with_consent(&run,ticket["invitation"].as_str().unwrap(),"worker").unwrap();
        let mid=store.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::AvailableWorker(&run)),"Synthetic old pending text",&[],None).unwrap();
        let origin={
            let db=store.0.lock().unwrap();
            db.query_row("SELECT run_id,assignment_id,source FROM pool_message_origin WHERE message_id=?1",[mid],
                |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).unwrap()
        };
        store.fixture_rewind_offline_migration().unwrap();
        drop(store);
        let store=Store::open_with_desktop(&path,true).unwrap();
        let id=store.pending_historical_agent_ref(&run).unwrap().unwrap();
        assert_eq!(Uuid::parse_str(&id).unwrap().get_version_num(),8);
        assert!(store.pool_runtime_state(&run,&old.runtime_token).is_err());
        let history=store.history(&chat).unwrap();
        let row=history.iter().find(|r|r.id==mid).unwrap();
        assert_eq!(row.text,"Synthetic old pending text");
        assert!(!row.delivered);
        {
            let db=store.0.lock().unwrap();
            let saved=db.query_row("SELECT run_id,assignment_id,source FROM pool_message_origin WHERE message_id=?1",[mid],
                |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).unwrap();
            assert_eq!(saved,origin);
            assert_eq!(db.query_row("SELECT count(*) FROM steering_audit WHERE message_id=?1 AND event='owner_message.signed'",[mid],|r|r.get::<_,i64>(0)).unwrap(),1);
            let records=db.query_row("SELECT count(*) FROM schema_migrations",[],|r|r.get::<_,i64>(0)).unwrap();
            assert_eq!(records,STEPS.len() as i64);
            let expected=stable_address(&db.query_row("SELECT device FROM owner_config WHERE singleton=1",[],|r|r.get::<_,String>(0)).unwrap(),&run);
            assert_eq!(id,expected);
        }
        store.fixture_apply_offline_migration().unwrap();
        assert_eq!(store.pending_historical_agent_ref(&run).unwrap().as_deref(),Some(id.as_str()));
        drop(store);
        let store=Store::open_with_desktop(&path,true).unwrap();
        assert_eq!(store.pending_historical_agent_ref(&run).unwrap().as_deref(),Some(id.as_str()));
        let row=store.history(&chat).unwrap().into_iter().find(|r|r.id==mid).unwrap();
        assert_eq!(row.text,"Synthetic old pending text");
        assert!(!row.delivered);
        let other=store.fixture_enroll_identity("gpt-6.2-sol","worker").unwrap();
        assert!(store.fixture_connect_identity(&other,None).unwrap().assignment.is_none());
        {
            let mut db=store.0.lock().unwrap();
            let tx=db.transaction().unwrap();
            Store::adopt_pending_agent_metadata_in(&tx,&id,&run,"completed").unwrap();
            tx.commit().unwrap();
        }
        // Adoption itself does not deliver. An intervening restart preserves
        // the canonical escrow until the matching identity connects.
        drop(store);
        let store=Store::open_with_desktop(&path,true).unwrap();
        assert!(store.fixture_connect_identity("unknown-metadata",None).is_err());
        // Direct Store fixture checks that the historical queue still exists
        // under its exact original assignment; ordinary Worker MCP connect
        // never admits this historical identity or forwards that queue.
        let actual=store.fixture_connect_identity(&id,None).unwrap();
        assert_eq!(actual.run_id,origin.0);
        let assignment=actual.assignment.unwrap();
        assert_eq!(assignment.id,origin.1);
        assert!(store.pool_runtime_state(&run,&old.runtime_token).is_err());
        let rows=store.managed_inbox(&actual.run_id,&actual.runtime_token,&assignment.id).unwrap();
        assert_eq!(rows.len(),1);assert_eq!(rows[0].id,mid);
        assert_eq!(rows[0].signature_present,Some(true));
        assert!(!rows[0].owner_receipt_available);
        let rev=rows[0].revision.unwrap_or(0);
        store.report_signature_check(&actual.run_id,&actual.runtime_token,&assignment.id,mid,rev,"checking").unwrap();
        assert!(store.report_signature_check(&actual.run_id,&actual.runtime_token,&assignment.id,mid,rev,"unsigned").is_err());
        store.report_signature_check(&actual.run_id,&actual.runtime_token,&assignment.id,mid,rev,"unavailable").unwrap();
        assert!(!store.history(&chat).unwrap().iter().find(|r|r.id==mid).unwrap().read);
        assert!(store.history(&chat).unwrap().iter().find(|r|r.id==mid).unwrap().delivered);
        let db=store.0.lock().unwrap();
        let same=db.query_row("SELECT run_id,assignment_id,source FROM pool_message_origin WHERE message_id=?1",[mid],
            |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).unwrap();
        assert_eq!(same,origin);
        assert_eq!(db.query_row("SELECT consumed_at IS NOT NULL FROM pool_historical_escrows WHERE run_id=?1",[&run],|r|r.get::<_,bool>(0)).unwrap(),true);
        drop(db);
        drop(store);
        let _=std::fs::remove_file(path);
    }

    #[test]
    fn v8_removes_signed_dot_administration_and_preserves_local_identity_rows(){
        let path=std::env::current_dir().unwrap().join("target").join(format!("signed-dot-admin-v8-{}.sqlite3",Uuid::new_v4()));
        let store=Store::open_with_desktop(&path,true).unwrap();
        store.authorize_synthetic_owner_for_acceptance();
        let chat=store.create_pool_chat("Legacy Dot history",true).unwrap();
        let agent_ref=store.fixture_enroll_identity("gpt-6.2-sol","worker").unwrap();
        let first=store.fixture_legacy_offline_message(&chat,&agent_ref,"Legacy Dot message one").unwrap();
        let second=store.fixture_legacy_offline_message(&chat,&agent_ref,"Legacy Dot message two").unwrap();
        let grant="legacy-access-grant";
        let restore_request=Uuid::new_v4().to_string();
        let host_session_ref="legacy-host-session-ref";
        let credential_hash=hashed("synthetic-retired-v8-hash-material");
        let (run,assignment,slot):(String,String,i64)={
            let db=store.0.lock().unwrap();
            db.query_row("SELECT ar.run_id,a.id,r.slot FROM pool_agent_runs ar
                JOIN pool_assignments a ON a.run_id=ar.run_id JOIN pool_runs r ON r.id=ar.run_id
                WHERE ar.agent_ref=?1 LIMIT 1",[&agent_ref],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap()
        };
        let identity_row:Vec<(String,String,String)>={
            let db=store.0.lock().unwrap();
            let mut stmt=db.prepare("SELECT agent_ref,role,model FROM pool_agent_identities WHERE agent_ref=?1").unwrap();
            stmt.query_map([&agent_ref],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()
        };
        {
            let mut db=store.0.lock().unwrap();
            db.execute("DELETE FROM schema_migrations WHERE version>=8",[]).unwrap();
            db.execute_batch("DROP TABLE IF EXISTS pool_chat_shell_timeout").unwrap();
            db.execute_batch(&format!(r#"
                DROP TABLE pool_slot_last_identity;
                DROP TABLE pool_host_session_refs;
                DROP TABLE pool_agent_restore_requests;
                DROP TABLE pool_agent_runs;
                DROP TABLE pool_agent_identities;
                CREATE TABLE pool_dot_access_grants(
                    id TEXT PRIMARY KEY,public_key TEXT NOT NULL,fingerprint TEXT NOT NULL,
                    chat TEXT REFERENCES pool_chats(id) ON DELETE CASCADE,workspace_root TEXT,
                    issued_at INTEGER NOT NULL,expires_at INTEGER NOT NULL,revoked_at INTEGER);
                INSERT INTO pool_dot_access_grants VALUES('{grant}','public-key','fingerprint','{chat}',NULL,unixepoch()-100,unixepoch()+3600,NULL);
                CREATE TABLE pool_agent_identities(
                    agent_ref TEXT PRIMARY KEY, credential_hash TEXT NOT NULL,
                    role TEXT NOT NULL CHECK(role IN ('worker','leader')), model TEXT NOT NULL,
                    grant_id TEXT REFERENCES pool_dot_access_grants(id),
                    CHECK(role='worker' OR grant_id IS NOT NULL));
                INSERT INTO pool_agent_identities(agent_ref,credential_hash,role,model)
                    VALUES('{agent_ref}','{credential_hash}','worker','gpt-6.2-sol');
                CREATE TABLE pool_agent_runs(
                    run_id TEXT PRIMARY KEY REFERENCES pool_runs(id),
                    agent_ref TEXT NOT NULL REFERENCES pool_agent_identities(agent_ref));
                CREATE INDEX pool_agent_run_by_identity ON pool_agent_runs(agent_ref);
                INSERT INTO pool_agent_runs SELECT '{run}','{agent_ref}';
                CREATE TABLE pool_agent_restore_requests(
                    request_id TEXT PRIMARY KEY, agent_ref TEXT NOT NULL REFERENCES pool_agent_identities(agent_ref));
                INSERT INTO pool_agent_restore_requests VALUES('{restore_request}','{agent_ref}');
                CREATE TABLE pool_host_session_refs(
                    agent_ref TEXT PRIMARY KEY REFERENCES pool_agent_identities(agent_ref) ON DELETE CASCADE,
                    host_session_ref TEXT NOT NULL);
                INSERT INTO pool_host_session_refs VALUES('{agent_ref}','{host_session_ref}');
                CREATE TABLE pool_slot_last_identity(
                    slot INTEGER PRIMARY KEY,
                    run_id TEXT NOT NULL REFERENCES pool_agent_runs(run_id) ON DELETE CASCADE);
                INSERT INTO pool_slot_last_identity VALUES({slot},'{run}');
                CREATE TABLE pool_dot_app_admin(id TEXT PRIMARY KEY REFERENCES pool_dot_access_grants(id) ON DELETE CASCADE);
                INSERT INTO pool_dot_app_admin VALUES('{grant}');
                CREATE TABLE pool_dot_admin_approvals(id TEXT PRIMARY KEY REFERENCES pool_dot_access_grants(id),approved_at INTEGER NOT NULL);
                INSERT INTO pool_dot_admin_approvals VALUES('{grant}',unixepoch());
                CREATE TABLE pool_dot_access_requests(
                    id TEXT PRIMARY KEY,public_key TEXT NOT NULL,fingerprint TEXT NOT NULL,challenge TEXT NOT NULL,
                    created_at INTEGER NOT NULL,expires_at INTEGER NOT NULL,
                    state TEXT NOT NULL CHECK(state IN ('challenge','pending','approved','denied','expired')),
                    result_grant TEXT REFERENCES pool_dot_access_grants(id) ON DELETE SET NULL);
                INSERT INTO pool_dot_access_requests VALUES('legacy-request','public-key','fingerprint','challenge',1,9999999999,'approved','{grant}');
                CREATE TABLE pool_dot_access_nonces(authority_id TEXT NOT NULL,nonce TEXT NOT NULL,expires_at INTEGER NOT NULL,PRIMARY KEY(authority_id,nonce));
                INSERT INTO pool_dot_access_nonces VALUES('{grant}','legacy-nonce',9999999999);
                CREATE TABLE pool_dot_access_content_revoked(id TEXT PRIMARY KEY REFERENCES pool_dot_access_grants(id) ON DELETE CASCADE);
                INSERT INTO pool_dot_access_content_revoked VALUES('{grant}');
            "#)).unwrap();
            db.execute("UPDATE pool_agent_identities SET role='worker',grant_id=?1 WHERE agent_ref=?2",params![grant,&agent_ref]).unwrap();
            db.execute_batch(&format!(r#"
                DROP VIEW IF EXISTS pool_dot_access_grants_live;
                DROP VIEW IF EXISTS pool_dot_access_trusted;
                CREATE VIEW pool_dot_access_trusted AS SELECT * FROM pool_dot_access_grants WHERE revoked_at IS NULL;
                CREATE VIEW pool_dot_access_grants_live AS SELECT * FROM pool_dot_access_trusted WHERE expires_at>unixepoch();
                CREATE TRIGGER pool_dot_access_archive_revoke AFTER UPDATE OF archived ON pool_chats
                    WHEN NEW.archived=1 BEGIN INSERT OR IGNORE INTO pool_dot_access_content_revoked(id)
                        SELECT id FROM pool_dot_access_grants WHERE chat=NEW.id AND revoked_at IS NULL; END;
                CREATE TRIGGER pool_dot_access_workspace_change AFTER UPDATE OF root ON chat_projects
                    WHEN OLD.root IS NOT NEW.root BEGIN INSERT OR IGNORE INTO pool_dot_access_content_revoked(id)
                        SELECT id FROM pool_dot_access_grants WHERE chat=NEW.agent AND revoked_at IS NULL; END;
                CREATE TRIGGER pool_dot_access_workspace_add AFTER INSERT ON chat_projects
                    BEGIN INSERT OR IGNORE INTO pool_dot_access_content_revoked(id)
                        SELECT id FROM pool_dot_access_grants WHERE chat=NEW.agent AND workspace_root IS NULL AND revoked_at IS NULL; END;
                CREATE TRIGGER pool_dot_access_workspace_remove AFTER DELETE ON chat_projects
                    BEGIN INSERT OR IGNORE INTO pool_dot_access_content_revoked(id)
                        SELECT id FROM pool_dot_access_grants WHERE chat=OLD.agent AND workspace_root IS NOT NULL AND revoked_at IS NULL; END;
                CREATE TABLE pool_dot_controller(
                    singleton INTEGER PRIMARY KEY CHECK(singleton=1),invitation_hash TEXT,invitation_expires INTEGER,
                    token_hash TEXT,token_expires INTEGER);
                INSERT INTO pool_dot_controller VALUES(1,'invite',9999999999,'token',9999999999);
                CREATE VIEW pool_dot_controller_credentials AS
                    SELECT token_hash, token_expires, 1 AS priority FROM pool_dot_controller WHERE token_expires>unixepoch()
                    UNION ALL SELECT token_hash, token_expires, 0 AS priority FROM pool_control_pair WHERE token_expires>unixepoch();
                CREATE TABLE pool_dot_grants(
                    id TEXT PRIMARY KEY,chat TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
                    run TEXT NOT NULL REFERENCES pool_runs(id),pair_hash TEXT NOT NULL,
                    granted_at INTEGER NOT NULL,expires_at INTEGER NOT NULL,revoked_at INTEGER,
                    restore_id TEXT REFERENCES pool_controls(id));
                INSERT INTO pool_dot_grants VALUES('legacy-dot-grant','{chat}','{run}','pair',unixepoch()-100,unixepoch()+3600,NULL,NULL);
                CREATE UNIQUE INDEX pool_dot_grant_active ON pool_dot_grants(chat) WHERE revoked_at IS NULL;
                CREATE TABLE pool_dot_queue(
                    seq INTEGER PRIMARY KEY,grant_id TEXT NOT NULL REFERENCES pool_dot_grants(id) ON DELETE CASCADE,
                    request_id TEXT NOT NULL,body TEXT NOT NULL,message_id INTEGER REFERENCES messages(id) ON DELETE CASCADE,
                    UNIQUE(grant_id,request_id));
                INSERT INTO pool_dot_queue VALUES(1,'legacy-dot-grant','legacy-queue-request','body','{first}');
                CREATE VIEW pool_dot_grants_live AS SELECT g.* FROM pool_dot_grants g
                    JOIN pool_dot_controller_credentials p ON p.token_hash=g.pair_hash
                    JOIN pool_chats c ON c.id=g.chat AND c.archived=0
                    WHERE g.revoked_at IS NULL AND g.expires_at>unixepoch() AND p.token_expires>unixepoch();
                CREATE VIEW pool_dot_suppressed AS SELECT q.message_id FROM pool_dot_queue q
                    WHERE q.message_id IS NOT NULL AND NOT EXISTS(SELECT 1 FROM pool_dot_grants_live g WHERE g.id=q.grant_id)
                    AND NOT EXISTS(SELECT 1 FROM agent_receipts r WHERE r.message_id=q.message_id);
                CREATE TRIGGER pool_dot_archive_revoke AFTER UPDATE OF archived ON pool_chats
                    WHEN NEW.archived=1 BEGIN UPDATE pool_dot_grants SET revoked_at=unixepoch()
                        WHERE chat=NEW.id AND revoked_at IS NULL; END;
                CREATE TABLE pool_dot_lifecycle(
                    grant_id TEXT PRIMARY KEY REFERENCES pool_dot_grants(id) ON DELETE CASCADE,
                    current_run TEXT NOT NULL REFERENCES pool_runs(id),slot INTEGER NOT NULL,model TEXT NOT NULL);
                INSERT INTO pool_dot_lifecycle VALUES('legacy-dot-grant','{run}',{slot},'gpt-6.2-sol');
                CREATE TABLE pool_dot_lifecycle_runs(
                    run TEXT PRIMARY KEY REFERENCES pool_runs(id),grant_id TEXT NOT NULL REFERENCES pool_dot_lifecycle(grant_id) ON DELETE CASCADE,
                    issue_id TEXT,host_ref TEXT,host_state TEXT NOT NULL DEFAULT 'not_reported',restore_requested INTEGER NOT NULL DEFAULT 0);
                INSERT INTO pool_dot_lifecycle_runs VALUES('{run}','legacy-dot-grant','issue','host','completed',0);
                CREATE INDEX pool_dot_lifecycle_host_ref ON pool_dot_lifecycle_runs(host_ref) WHERE host_ref IS NOT NULL;
                CREATE TABLE pool_dot_lifecycle_actions(
                    grant_id TEXT NOT NULL REFERENCES pool_dot_lifecycle(grant_id) ON DELETE CASCADE,
                    request_id TEXT NOT NULL,fingerprint TEXT NOT NULL,result TEXT NOT NULL,at INTEGER NOT NULL,
                    PRIMARY KEY(grant_id,request_id));
                INSERT INTO pool_dot_lifecycle_actions VALUES('legacy-dot-grant','legacy-action','fingerprint','{{}}',unixepoch());
                CREATE TABLE pool_native_dot_runs(
                    run TEXT PRIMARY KEY REFERENCES pool_runs(id),grant_id TEXT NOT NULL REFERENCES pool_dot_access_grants(id),
                    claim_id TEXT NOT NULL,host_hash TEXT,host_state TEXT NOT NULL DEFAULT 'not_reported',
                    old_run TEXT UNIQUE REFERENCES pool_native_dot_runs(run));
                INSERT INTO pool_native_dot_runs VALUES('{run}','{grant}','claim',NULL,'not_reported',NULL);
                CREATE TABLE pool_admin_dot_senders(
                    run TEXT PRIMARY KEY REFERENCES pool_runs(id),chat TEXT NOT NULL REFERENCES pool_chats(id),
                    grant_id TEXT NOT NULL REFERENCES pool_dot_access_grants(id),claim_id TEXT NOT NULL);
                INSERT INTO pool_admin_dot_senders VALUES('{run}','{chat}','{grant}','claim');
                CREATE TABLE pool_native_dot_chats(chat TEXT PRIMARY KEY REFERENCES pool_chats(id),grant_id TEXT NOT NULL REFERENCES pool_dot_access_grants(id));
                INSERT INTO pool_native_dot_chats VALUES('{chat}','{grant}');
                CREATE TABLE pool_native_dot_requests(
                    grant_id TEXT NOT NULL REFERENCES pool_dot_access_grants(id),request_id TEXT NOT NULL,
                    digest TEXT NOT NULL,receipt TEXT NOT NULL,PRIMARY KEY(grant_id,request_id));
                INSERT INTO pool_native_dot_requests VALUES('{grant}','legacy-native-request','digest','receipt');
                INSERT INTO pool_launch_host_claims(run,invitation_hash,claim_id,expires_at,claimed_at)
                    VALUES('{run}','invite','claim',9999999999,unixepoch());
                CREATE TABLE pool_host_dot_senders(
                    run TEXT PRIMARY KEY REFERENCES pool_launch_host_claims(run),chat TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
                    claim_id TEXT NOT NULL,public_key TEXT NOT NULL,expires_at INTEGER NOT NULL);
                INSERT INTO pool_host_dot_senders VALUES('{run}','{chat}','claim','public-key',9999999999);
                CREATE TABLE pool_host_dot_messages(
                    message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,run TEXT NOT NULL REFERENCES pool_host_dot_senders(run),
                    request_id TEXT NOT NULL,nonce TEXT NOT NULL,public_key TEXT NOT NULL,envelope TEXT NOT NULL,signature TEXT NOT NULL,
                    UNIQUE(run,request_id),UNIQUE(run,nonce));
                INSERT INTO pool_host_dot_messages VALUES('{first}','{run}','legacy-host-request','legacy-host-nonce','public-key','{{}}','signature');
                CREATE TABLE pool_dot_task_scope(
                    message_id INTEGER PRIMARY KEY REFERENCES pool_host_dot_messages(message_id) ON DELETE CASCADE,
                    grant_id TEXT NOT NULL REFERENCES pool_dot_access_grants(id),assignment TEXT NOT NULL REFERENCES pool_assignments(id),
                    root TEXT NOT NULL,execution_epoch INTEGER NOT NULL,write_epoch INTEGER NOT NULL,revision INTEGER NOT NULL,
                    accepted_at INTEGER NOT NULL);
                INSERT INTO pool_dot_task_scope VALUES('{first}','{grant}','{assignment}','/legacy',1,1,1,unixepoch());
                CREATE TABLE pool_app_dot_messages(
                    message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
                    run TEXT NOT NULL REFERENCES pool_runs(id),request_id TEXT NOT NULL,nonce TEXT NOT NULL,
                    public_key TEXT NOT NULL,envelope TEXT NOT NULL,signature TEXT NOT NULL,
                    UNIQUE(run,request_id),UNIQUE(run,nonce));
                INSERT INTO pool_app_dot_messages VALUES('{second}','{run}','legacy-app-request','legacy-app-nonce','public-key','{{}}','signature');
                CREATE TABLE pool_app_dot_task_scope(
                    message_id INTEGER PRIMARY KEY REFERENCES pool_app_dot_messages(message_id) ON DELETE CASCADE,
                    grant_id TEXT NOT NULL REFERENCES pool_dot_access_grants(id),assignment TEXT NOT NULL REFERENCES pool_assignments(id),
                    root TEXT NOT NULL,execution_epoch INTEGER NOT NULL,write_epoch INTEGER NOT NULL,revision INTEGER NOT NULL,
                    accepted_at INTEGER NOT NULL);
                INSERT INTO pool_app_dot_task_scope VALUES('{second}','{grant}','{assignment}','/legacy',1,1,1,unixepoch());
                CREATE VIEW pool_any_dot_messages AS SELECT * FROM pool_host_dot_messages UNION ALL SELECT * FROM pool_app_dot_messages;
                CREATE VIEW pool_any_dot_task_scope AS SELECT * FROM pool_dot_task_scope UNION ALL SELECT * FROM pool_app_dot_task_scope;
                CREATE VIEW pool_host_dot_live AS SELECT s.* FROM pool_host_dot_senders s JOIN pool_chats c ON c.id=s.chat WHERE c.archived=0;
                CREATE VIEW pool_active_dot_task_grants AS SELECT s.run,s.claim_id,n.grant_id FROM pool_host_dot_live s JOIN pool_native_dot_runs n ON n.run=s.run AND n.claim_id=s.claim_id;
                UPDATE inbox_entries SET kind='dot_delegated' WHERE message_id IN('{first}','{second}');
                UPDATE pool_message_origin SET source='dot_delegated' WHERE message_id IN('{first}','{second}');
            "#)).unwrap();
            let legacy_objects:i64=db.query_row("SELECT count(*) FROM sqlite_schema WHERE (type='table' OR type='view' OR type='trigger') AND (name LIKE 'pool_dot_%' OR name='pool_native_dot_runs' OR name='pool_native_dot_chats' OR name='pool_native_dot_requests' OR name='pool_admin_dot_senders' OR name='pool_any_dot_messages' OR name='pool_any_dot_task_scope' OR name='pool_host_dot_live' OR name='pool_active_dot_task_grants')",[],|r|r.get(0)).unwrap();
            assert!(legacy_objects>10,"fixture must populate the legacy signed Dot schema");
            let tx=db.transaction().unwrap();
            apply(&tx).unwrap();
            tx.commit().unwrap();
            let leftovers:i64=db.query_row("SELECT count(*) FROM sqlite_schema WHERE (type='table' OR type='view' OR type='trigger') AND (name LIKE 'pool_dot_%' OR name='pool_native_dot_runs' OR name='pool_native_dot_chats' OR name='pool_native_dot_requests' OR name='pool_admin_dot_senders' OR name='pool_any_dot_messages' OR name='pool_any_dot_task_scope' OR name='pool_host_dot_live' OR name='pool_active_dot_task_grants')",[],|r|r.get(0)).unwrap();
            assert_eq!(leftovers,0,"legacy signed Dot schema objects must be removed");
            assert_eq!(db.query_row("SELECT count(*) FROM pragma_table_info('pool_agent_identities') WHERE name='grant_id'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
            let rows:Vec<(String,String,String)>={let mut stmt=db.prepare("SELECT agent_ref,role,model FROM pool_agent_identities").unwrap();stmt.query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()};
            assert_eq!(rows,identity_row);
            assert_eq!(db.query_row("SELECT count(*) FROM pragma_table_info('pool_agent_identities') WHERE name='credential_hash'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
            assert_eq!(db.query_row("SELECT count(*) FROM pool_agent_runs WHERE run_id=?1 AND agent_ref=?2",params![run,&agent_ref],|r|r.get::<_,i64>(0)).unwrap(),1);
            assert_eq!(db.query_row("SELECT count(*) FROM pool_agent_restore_requests WHERE request_id=?1 AND agent_ref=?2",params![restore_request,&agent_ref],|r|r.get::<_,i64>(0)).unwrap(),1);
            assert_eq!(db.query_row("SELECT host_session_ref FROM pool_host_session_refs WHERE agent_ref=?1",[&agent_ref],|r|r.get::<_,String>(0)).unwrap(),host_session_ref);
            assert_eq!(db.query_row("SELECT run_id FROM pool_slot_last_identity WHERE slot=?1",[slot],|r|r.get::<_,String>(0)).unwrap(),run);
            let kinds:Vec<(String,String)>={let mut stmt=db.prepare("SELECT e.kind,o.source FROM messages m JOIN inbox_entries e ON e.message_id=m.id JOIN pool_message_origin o ON o.message_id=m.id WHERE m.id IN(?1,?2) ORDER BY m.id").unwrap();stmt.query_map(params![first,second],|r|Ok((r.get(0)?,r.get(1)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()};
            assert_eq!(kinds,vec![("dot".into(),"dot".into()),("dot".into(),"dot".into())]);
            assert_eq!(db.query_row("PRAGMA foreign_key_check",[],|r|r.get::<_,String>(0)).optional().unwrap(),None);
            assert_eq!(db.query_row("SELECT max(version) FROM schema_migrations",[],|r|r.get::<_,i64>(0)).unwrap(),STEPS.len() as i64);
        }
        drop(store);
        let reopened=Store::open_with_desktop(&path,true).unwrap();
        let history=reopened.history(&chat).unwrap();
        assert!(history.iter().any(|m|m.id==first&&m.text=="Legacy Dot message one"));
        assert!(history.iter().any(|m|m.id==second&&m.text=="Legacy Dot message two"));
        let version:i64=reopened.0.lock().unwrap().query_row("SELECT count(*) FROM schema_migrations WHERE version=8",[],|r|r.get(0)).unwrap();
        assert_eq!(version,1);
        drop(reopened);
        let _=std::fs::remove_file(path);
    }
}
