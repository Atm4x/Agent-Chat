//! Derived, transactionally maintained invalidation index for the desktop history.
//! Messages and their related tables remain the only source of content.
use super::*;

impl Store {
    pub(super) fn init_history_projection(db: &Connection) -> Result<()> {
        let tx = db.unchecked_transaction().map_err(err)?;
        tx.execute_batch("
            CREATE TABLE IF NOT EXISTS history_versions(
                agent TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,
                epoch BLOB NOT NULL DEFAULT (randomblob(16)),
                revision INTEGER NOT NULL DEFAULT 0,
                reset_revision INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS history_changed_rows(
                message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
                agent TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
                revision INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS history_changed_by_revision ON history_changed_rows(agent,revision);
            CREATE INDEX IF NOT EXISTS proxy_waiting_expiry ON proxy_calls(expires) WHERE status IN ('pending','queued');
            CREATE INDEX IF NOT EXISTS proxy_running_calls ON proxy_calls(message_id) WHERE status='running';
            INSERT OR IGNORE INTO history_versions(agent) SELECT id FROM agents;
            CREATE TRIGGER IF NOT EXISTS history_agent_insert AFTER INSERT ON agents BEGIN
                INSERT INTO history_versions(agent) VALUES(NEW.id);
            END;
            CREATE TRIGGER IF NOT EXISTS history_message_delete BEFORE DELETE ON messages BEGIN
                UPDATE history_versions SET revision=revision+1,reset_revision=revision+1 WHERE agent=OLD.agent;
            END;
            CREATE TRIGGER IF NOT EXISTS history_message_rekey AFTER UPDATE OF id,agent,role ON messages
            WHEN OLD.id IS NOT NEW.id OR OLD.agent IS NOT NEW.agent OR OLD.role IS NOT NEW.role BEGIN
                UPDATE history_versions SET revision=revision+1,reset_revision=revision+1 WHERE agent IN (OLD.agent,NEW.agent);
            END;
        ").map_err(err)?;
        init_tool_previews(&tx)?;
        init_visual_metrics(&tx)?;
        // All dependent rows use the message primary key. Repeated writes to a
        // row coalesce into its latest revision; this is not an event journal.
        fn touch(id: &str) -> String {
            format!("UPDATE history_versions SET revision=revision+1 WHERE agent=(SELECT agent FROM messages WHERE id={id});
                INSERT INTO history_changed_rows(message_id,agent,revision)
                    SELECT m.id,m.agent,v.revision FROM messages m JOIN history_versions v ON v.agent=m.agent WHERE m.id={id}
                    ON CONFLICT(message_id) DO UPDATE SET agent=excluded.agent,revision=excluded.revision;")
        }
        tx.execute_batch(&format!("
            CREATE TRIGGER IF NOT EXISTS history_message_insert AFTER INSERT ON messages BEGIN {} END;
            CREATE TRIGGER IF NOT EXISTS history_message_update AFTER UPDATE OF text ON messages WHEN OLD.text IS NOT NEW.text BEGIN {} END;
        ",touch("NEW.id"),touch("NEW.id"))).map_err(err)?;
        for (table, key, predicate) in [
            ("agent_receipts", "message_id", "OLD.acknowledged IS NOT NEW.acknowledged"),
            ("managed_signature_checks", "message_id", "OLD.state IS NOT NEW.state"),
            ("message_kinds", "message_id", "OLD.kind IS NOT NEW.kind"),
            ("message_images", "message_id", "OLD.info IS NOT NEW.info"),
            ("message_times", "message_id", "OLD.sent_at IS NOT NEW.sent_at"),
            ("inbox_entries", "message_id", "OLD.kind IS NOT NEW.kind"),
            ("message_composer", "message_id", "OLD.attachments IS NOT NEW.attachments OR OLD.question_answer IS NOT NEW.question_answer"),
            ("file_checkpoint_steps", "operation_id", "OLD.state IS NOT NEW.state"),
        ] {
            tx.execute_batch(&format!("
                CREATE TRIGGER IF NOT EXISTS history_{table}_insert AFTER INSERT ON {table} BEGIN {} END;
                CREATE TRIGGER IF NOT EXISTS history_{table}_update AFTER UPDATE ON {table} WHEN {predicate} BEGIN {} END;
                CREATE TRIGGER IF NOT EXISTS history_{table}_delete AFTER DELETE ON {table} BEGIN {} END;
            ",touch(&format!("NEW.{key}")),touch(&format!("NEW.{key}")),touch(&format!("OLD.{key}")))).map_err(err)?;
        }
        tx.commit().map_err(err)
    }
}

/// Display metadata lives in a narrow row; the canonical call and raw capture
/// remain in their existing ledgers. A closed history row never reads the
/// large messages.text cell, even inside SQLite's JSON evaluator.
fn init_tool_previews(db: &Connection) -> Result<()> {
    let present: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='history_tool_previews' AND type='table')",
        [], |r| r.get(0),
    ).map_err(err)?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS history_tool_previews(
        message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
        preview TEXT NOT NULL
    );").map_err(err)?;
    let preview = |source: &str| format!(r#"
        CASE WHEN json_type(CASE WHEN json_valid({source}) THEN {source} ELSE NULL END)='object' THEN
            json_set({source}, '$.stdout','','$.stderr','',
                '$.diagnostics',json(COALESCE((
                    SELECT json_array(json_object(
                        'level', diag.value ->> '$.level',
                        'message', substr(diag.value ->> '$.message', 1, 240),
                        'code', substr(diag.value ->> '$.code', 1, 48)
                    ))
                    FROM json_each({source}, '$.diagnostics') AS diag
                    WHERE diag.type='object' AND diag.value ->> '$.message' IS NOT NULL AND diag.value ->> '$.level' IS NOT NULL
                    ORDER BY CASE WHEN diag.value ->> '$.level' IN ('error','fatal') THEN 0 ELSE 1 END, diag.key
                    LIMIT 1
                ), '[]')),
                '$.operation',json(CASE
                    WHEN {source} ->> '$.operation.kind'='apply_patch' THEN
                        json_set({source} -> '$.operation','$.patch','')
                    WHEN {source} ->> '$.operation.tool.name'='apply_patch' THEN
                        json_set({source} -> '$.operation','$.tool.patch','')
                    WHEN {source} ->> '$.operation.tool.name'='mcp' THEN
                        json_remove({source} -> '$.operation','$.tool.request.arguments')
                    WHEN {source} ->> '$.operation.tool.name'='exec_command' THEN
                        json_set({source} -> '$.operation','$.tool.cmd',substr({source} ->> '$.operation.tool.cmd',1,240))
                    WHEN {source} ->> '$.operation.kind'='terminal' THEN
                        json_set({source} -> '$.operation','$.command',substr({source} ->> '$.operation.command',1,240))
                    ELSE {source} -> '$.operation'
                END),
                '$._tool_projection',json_object(
                    'has_stdout',coalesce({source} ->> '$.stdout'<>'',0),
                    'has_stderr',coalesce({source} ->> '$.stderr'<>'',0),
                    'stdout_head',CASE WHEN {source} ->> '$.operation.tool.name'='mcp' THEN ''
                        ELSE substr(coalesce({source} ->> '$.stdout',''),1,240) END,
                    'stderr_head',CASE WHEN {source} ->> '$.operation.tool.name'='mcp' THEN ''
                        ELSE substr(coalesce({source} ->> '$.stderr',''),1,240) END))
            ELSE '{{}}'
        END
    "#);
    let insert = format!(
        "INSERT INTO history_tool_previews(message_id,preview)
         SELECT NEW.id,{} WHERE NEW.role='tool'
         ON CONFLICT(message_id) DO UPDATE SET preview=excluded.preview;",
        preview("NEW.text"),
    );
    db.execute_batch(&format!(
        "CREATE TRIGGER IF NOT EXISTS history_tool_preview_insert AFTER INSERT ON messages
         WHEN NEW.role='tool' BEGIN {insert} END;
         CREATE TRIGGER IF NOT EXISTS history_tool_preview_update AFTER UPDATE OF id,role,text ON messages
         WHEN (OLD.role='tool' OR NEW.role='tool') AND
             (OLD.id IS NOT NEW.id OR OLD.role IS NOT NEW.role OR OLD.text IS NOT NEW.text)
         BEGIN
            DELETE FROM history_tool_previews WHERE message_id=OLD.id
                AND (NEW.role<>'tool' OR OLD.id IS NOT NEW.id);
            {insert}
         END;"
    )).map_err(err)?;
    if !present {
        // One-time migration in the same transaction. No canonical record changes.
        db.execute_batch(&format!(
            "INSERT INTO history_tool_previews(message_id,preview)
             SELECT id,{} FROM messages WHERE role='tool';", preview("text")
        )).map_err(err)?;
    }
    Ok(())
}

/// Small derived layout metrics, transactionally maintained with non-tool text.
/// Backfill once for existing installations; polling never scans hidden prose.
fn init_visual_metrics(db:&Connection)->Result<()> {
    let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='history_visual_metrics' AND type='table')",[],|r|r.get(0)).map_err(err)?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS history_visual_metrics(message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,byte_count INTEGER NOT NULL,line_count INTEGER NOT NULL);
        CREATE TRIGGER IF NOT EXISTS history_visual_insert AFTER INSERT ON messages WHEN NEW.role<>'tool' BEGIN
            INSERT INTO history_visual_metrics VALUES(NEW.id,octet_length(NEW.text),1+length(NEW.text)-length(replace(NEW.text,char(10),''))) ON CONFLICT(message_id) DO UPDATE SET byte_count=excluded.byte_count,line_count=excluded.line_count;
        END;
        CREATE TRIGGER IF NOT EXISTS history_visual_update AFTER UPDATE OF id,role,text ON messages
          WHEN (OLD.role<>'tool' OR NEW.role<>'tool') AND (OLD.id IS NOT NEW.id OR OLD.role IS NOT NEW.role OR OLD.text IS NOT NEW.text) BEGIN
            DELETE FROM history_visual_metrics WHERE message_id=OLD.id AND (NEW.role='tool' OR OLD.id IS NOT NEW.id);
            INSERT INTO history_visual_metrics SELECT NEW.id,octet_length(NEW.text),1+length(NEW.text)-length(replace(NEW.text,char(10),'')) WHERE NEW.role<>'tool' ON CONFLICT(message_id) DO UPDATE SET byte_count=excluded.byte_count,line_count=excluded.line_count;
        END;").map_err(err)?;
    if !present{db.execute_batch("INSERT INTO history_visual_metrics SELECT id,octet_length(text),1+length(text)-length(replace(text,char(10),'')) FROM messages WHERE role<>'tool';").map_err(err)?;}
    Ok(())
}

#[cfg(test)]
#[test]
fn visual_metrics_backfills_old_database_and_tracks_non_tool_text(){
    let root=std::env::current_dir().unwrap().join("target").join(format!("visual-metrics-{}",uuid::Uuid::new_v4()));std::fs::create_dir(&root).unwrap();let path=root.join("fixture.sqlite3");
    let (mid,tool)={let store=Store::open(&path).unwrap();let a=store.connect("a","A",None).unwrap();let mid=store.send_agent("a",&a.session_token,"a\nb\nc","metrics").unwrap();let tool=store.fixture_history_tool_run("a","{}",1)[0];let db=store.0.lock().unwrap();db.execute_batch("DROP TRIGGER history_visual_insert;DROP TRIGGER history_visual_update;DROP TABLE history_visual_metrics;").unwrap();(mid,tool)};
    {let store=Store::open(&path).unwrap();let db=store.0.lock().unwrap();let read=|id:i64|db.query_row("SELECT byte_count,line_count FROM history_visual_metrics WHERE message_id=?1",[id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).optional().unwrap();assert_eq!(read(mid),Some((5,3)));assert_eq!(read(tool),None);assert_eq!(db.query_row("SELECT text FROM messages WHERE id=?1",[mid],|r|r.get::<_,String>(0)).unwrap(),"a\nb\nc");db.execute("UPDATE messages SET text='longer' WHERE id=?1",[mid]).unwrap();assert_eq!(read(mid),Some((6,1)));db.execute("DELETE FROM messages WHERE id=?1",[mid]).unwrap();assert_eq!(read(mid),None);}
    std::fs::remove_dir_all(root).unwrap();
}
