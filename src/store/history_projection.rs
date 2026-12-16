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
