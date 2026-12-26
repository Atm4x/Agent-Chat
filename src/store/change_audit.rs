use super::*;
use crate::change_capture::{FileChange, ObservedChanges};

#[cfg(feature = "desktop")]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ChangeOperation {
    pub id: i64,
    pub source: String,
    pub status: String,
    pub incomplete: bool,
    pub coverage: String,
    pub files: i64,
    pub workdir: Option<String>,
    pub command: Option<String>,
}

#[cfg(feature = "desktop")]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ChangeFile {
    pub path: String,
    pub before_present: bool,
    pub after_present: bool,
    pub before_mode: Option<u32>,
    pub after_mode: Option<u32>,
    pub state: String,
}

impl Store {
    pub(super) fn init_change_audit(db: &Connection) -> Result<()> {
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS command_change_audit (
                operation_id INTEGER PRIMARY KEY REFERENCES proxy_calls(message_id) ON DELETE CASCADE,
                coverage TEXT NOT NULL, incomplete INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS command_change_file (
                operation_id INTEGER REFERENCES command_change_audit(operation_id) ON DELETE CASCADE,
                path TEXT NOT NULL,
                before_present INTEGER NOT NULL, after_present INTEGER NOT NULL,
                before_bytes BLOB, after_bytes BLOB,
                PRIMARY KEY(operation_id,path));"
        ).map_err(err)
    }
    // Keep an audit storage failure from interfering with command settlement.
    pub(super) fn try_save_command_changes(db: &Connection, mid: i64, changes: &ObservedChanges) {
        if db.execute_batch("SAVEPOINT change_audit").is_err() {
            return;
        }
        if Self::save_command_changes(db, mid, changes).is_err() {
            let _ = db.execute_batch("ROLLBACK TO change_audit");
        }
        let _ = db.execute_batch("RELEASE change_audit");
    }
    pub(super) fn save_command_changes(
        db: &Connection,
        mid: i64,
        changes: &ObservedChanges,
    ) -> Result<()> {
        db.execute(
            "INSERT INTO command_change_audit VALUES(?1,?2,?3)",
            params![mid, changes.coverage, changes.incomplete],
        )
        .map_err(err)?;
        for f in &changes.files {
            db.execute(
                "INSERT INTO command_change_file VALUES(?1,?2,?3,?4,?5,?6)",
                params![
                    mid,
                    f.path,
                    f.before_present,
                    f.after_present,
                    f.before.as_deref(),
                    f.after.as_deref()
                ],
            )
            .map_err(err)?;
        }
        // Every operation's text is bounded to 1 MiB. Retain at most 64 MiB
        // of command change bodies globally; typed patch checkpoints have
        // their own storage and retention rules.
        db.execute("DELETE FROM command_change_audit WHERE operation_id IN
                    (SELECT operation_id FROM command_change_audit ORDER BY operation_id DESC LIMIT -1 OFFSET 64)",[]).map_err(err)?;
        Ok(())
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn desktop_change_operations(&self, chat: &str) -> Result<Vec<ChangeOperation>> {
        self.desktop_change_operations_scoped(chat,None)
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn desktop_pass_change_operations(&self,chat:&str,pass:i64)->Result<Vec<ChangeOperation>> {
        self.desktop_change_operations_scoped(chat,Some(pass))
    }

    #[cfg(feature = "desktop")]
    fn desktop_change_operations_scoped(&self, chat: &str, pass:Option<i64>) -> Result<Vec<ChangeOperation>> {
        let db = self.0.lock().unwrap();
        let mut q=db.prepare(
            "SELECT operation_id, source, status, incomplete, coverage, files, workdir, command FROM (
                SELECT a.operation_id, 'command' AS source, p.status, a.incomplete, a.coverage,
                       (SELECT count(*) FROM command_change_file f WHERE f.operation_id=a.operation_id) AS files,
                       CASE WHEN json_valid(m.text) THEN json_extract(m.text,'$.operation.tool.workdir') END AS workdir,
                       substr(CASE WHEN json_valid(m.text) THEN json_extract(m.text,'$.operation.tool.cmd') END,1,180) AS command
                FROM command_change_audit a JOIN messages m ON m.id=a.operation_id
                     JOIN proxy_calls p ON p.message_id=m.id
                WHERE m.agent=?1 AND (?2 IS NULL OR EXISTS(
                    SELECT 1 FROM agent_pass_members pm JOIN agent_passes ap ON ap.id=pm.pass_id
                    WHERE pm.message_id=m.id AND ap.id=?2 AND ap.chat=?1 AND ap.ended_ms IS NOT NULL))
                UNION ALL
                SELECT p.message_id, 'patch', p.status,
                       EXISTS(SELECT 1 FROM file_checkpoint_steps s WHERE s.operation_id=p.message_id AND state!='applied'),
                       'managed_patch',
                       (SELECT count(*) FROM file_checkpoint_steps s WHERE s.operation_id=p.message_id AND state!='planned'), NULL, NULL
                FROM proxy_calls p JOIN messages m ON m.id=p.message_id
                     JOIN pool_message_origin origin ON origin.message_id=m.id AND origin.source='managed_proxy'
                WHERE m.agent=?1 AND CASE WHEN json_valid(m.text) THEN json_extract(m.text,'$.operation.kind') END='apply_patch'
                  AND EXISTS(SELECT 1 FROM file_checkpoint_steps s WHERE s.operation_id=p.message_id AND state!='planned')
                  AND (?2 IS NULL OR EXISTS(SELECT 1 FROM agent_pass_members pm JOIN agent_passes ap ON ap.id=pm.pass_id
                    WHERE pm.message_id=m.id AND ap.id=?2 AND ap.chat=?1 AND ap.ended_ms IS NOT NULL))
            ) WHERE ?2 IS NULL OR files>0 ORDER BY operation_id DESC LIMIT CASE WHEN ?2 IS NULL THEN 100 ELSE -1 END").map_err(err)?;
        q.query_map(params![chat,pass], |r| {
            Ok(ChangeOperation {
                id: r.get(0)?,
                source: r.get(1)?,
                status: r.get(2)?,
                incomplete: r.get(3)?,
                coverage: r.get(4)?,
                files: r.get(5)?,
                workdir: r.get(6)?,
                command: r
                    .get::<_, Option<String>>(7)?
                    .filter(|s| crate::change_capture::safe_text(s.as_bytes())),
            })
        })
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err)
    }

    /// One metadata-only query for the mounted completed passes. The exact
    /// operation/pass membership is persisted, not inferred from timestamps.
    #[cfg(feature = "desktop")]
    pub(crate) fn desktop_pass_change_summaries(&self,chat:&str,ids:&[i64])->Result<HashMap<i64,usize>> {
        if ids.is_empty(){return Ok(HashMap::new());}
        let db=self.0.lock().unwrap();
        let ids=serde_json::to_string(ids).map_err(|e|e.to_string())?;
        let mut q=db.prepare("WITH wanted AS (
            SELECT ap.id FROM json_each(?2) j JOIN agent_passes ap ON ap.id=j.value
            WHERE ap.chat=?1 AND ap.ended_ms IS NOT NULL
          ), changes AS (
            SELECT pm.pass_id,f.operation_id FROM wanted w JOIN agent_pass_members pm ON pm.pass_id=w.id
              JOIN command_change_file f ON f.operation_id=pm.message_id
            UNION ALL
            SELECT pm.pass_id,f.operation_id FROM wanted w JOIN agent_pass_members pm ON pm.pass_id=w.id
              JOIN file_checkpoint_steps f ON f.operation_id=pm.message_id AND f.state!='planned'
              JOIN messages m ON m.id=f.operation_id AND m.agent=?1
              JOIN pool_message_origin origin ON origin.message_id=m.id AND origin.source='managed_proxy'
              WHERE CASE WHEN json_valid(m.text) THEN json_extract(m.text,'$.operation.kind') END='apply_patch'
          ) SELECT pass_id,count(DISTINCT operation_id) FROM changes GROUP BY pass_id").map_err(err)?;
        q.query_map(params![chat,ids],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)? as usize))).map_err(err)?
            .collect::<rusqlite::Result<HashMap<_,_>>>().map_err(err)
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn desktop_change_files(
        &self,
        chat: &str,
        mid: i64,
        patch: bool,
    ) -> Result<Vec<ChangeFile>> {
        let db = self.0.lock().unwrap();
        let sql = if patch {
            "SELECT s.path,(s.before_bytes IS NOT NULL OR s.before_digest IS NOT NULL),(s.after_bytes IS NOT NULL OR s.after_digest IS NOT NULL),s.before_mode,s.after_mode,s.state
             FROM file_checkpoint_steps s JOIN messages m ON m.id=s.operation_id
             JOIN pool_message_origin origin ON origin.message_id=m.id AND origin.source='managed_proxy'
             WHERE s.operation_id=?1 AND m.agent=?2 AND CASE WHEN json_valid(m.text) THEN json_extract(m.text,'$.operation.kind') END='apply_patch' AND s.state!='planned'
             ORDER BY s.ordinal"
        } else {
            "SELECT f.path,f.before_present,f.after_present,NULL,NULL,'observed'
             FROM command_change_file f JOIN messages m ON m.id=f.operation_id
             WHERE f.operation_id=?1 AND m.agent=?2 ORDER BY f.path"
        };
        let mut q = db.prepare(sql).map_err(err)?;
        q.query_map(params![mid, chat], |r| {
            Ok(ChangeFile {
                path: r.get(0)?,
                before_present: r.get(1)?,
                after_present: r.get(2)?,
                before_mode: r.get(3)?,
                after_mode: r.get(4)?,
                state: r.get(5)?,
            })
        })
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err)
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn desktop_change_images(
        &self,
        chat: &str,
        mid: i64,
        patch: bool,
        path: &str,
    ) -> Result<Option<FileChange>> {
        // Keep the actual byte read separate from loading the operation/file list.
        let db = self.0.lock().unwrap();
        let sql = if patch {
            "SELECT (s.before_bytes IS NOT NULL OR s.before_digest IS NOT NULL),(s.after_bytes IS NOT NULL OR s.after_digest IS NOT NULL),
                   CASE WHEN length(s.before_bytes)<=131072 THEN s.before_bytes END,
                   CASE WHEN length(s.after_bytes)<=131072 THEN s.after_bytes END,
                   s.before_mode,s.after_mode,s.before_digest,s.before_size,s.after_digest,s.after_size
             FROM file_checkpoint_steps s JOIN messages m ON m.id=s.operation_id
             JOIN pool_message_origin origin ON origin.message_id=m.id AND origin.source='managed_proxy'
             WHERE s.operation_id=?1 AND m.agent=?2 AND s.path=?3
               AND CASE WHEN json_valid(m.text) THEN json_extract(m.text,'$.operation.kind') END='apply_patch' AND s.state='applied'"
        } else {
            "SELECT f.before_present,f.after_present,f.before_bytes,f.after_bytes
             FROM command_change_file f JOIN messages m ON m.id=f.operation_id
             WHERE f.operation_id=?1 AND m.agent=?2 AND f.path=?3"
        };
        let result = if patch {
            let raw=db.query_row(sql,params![mid,chat,path],|r|Ok((r.get::<_,bool>(0)?,r.get::<_,bool>(1)?,r.get::<_,Option<Vec<u8>>>(2)?,r.get::<_,Option<Vec<u8>>>(3)?,r.get::<_,Option<u32>>(4)?,r.get::<_,Option<u32>>(5)?,r.get::<_,Option<String>>(6)?,r.get::<_,Option<i64>>(7)?,r.get::<_,Option<String>>(8)?,r.get::<_,Option<i64>>(9)?))).optional().map_err(err)?;
            if let Some((before_present,after_present,b,a,bm,am,bd,bs,ad,asize))=raw{
                let before=if b.is_some()||bd.is_some(){Self::checkpoint_preview_image(&db,b,bm,bd,bs)?}else{None};
                let after=if a.is_some()||ad.is_some(){Self::checkpoint_preview_image(&db,a,am,ad,asize)?}else{None};
                Some(FileChange{path:path.to_owned(),before_present,after_present,before,after})
            }else{None}
        }else{
            db.query_row(sql,params![mid,chat,path],|r|Ok(FileChange{path:path.to_owned(),before_present:r.get(0)?,after_present:r.get(1)?,before:r.get(2)?,after:r.get(3)?})).optional().map_err(err)?
        };
        Ok(result.map(|mut f| {
            if f.before
                .as_deref()
                .is_some_and(|b| !crate::change_capture::safe_text(b))
                || f.after
                    .as_deref()
                    .is_some_and(|b| !crate::change_capture::safe_text(b))
            {
                f.before = None;
                f.after = None;
            }
            f
        }))
    }
}

#[cfg(all(test, feature = "desktop"))]
impl Store {
    pub(crate) fn fixture_pass_audit(&self,mid:i64,path:&str)->Result<()> {
        let db=self.0.lock().unwrap();
        Self::save_command_changes(&db,mid,&ObservedChanges{coverage:"working_directory",incomplete:false,files:vec![FileChange{
            path:path.into(),before_present:true,after_present:true,before:Some(b"before fixture\nstable context\n".to_vec()),after:Some(b"after fixture\ninserted fixture\nstable context\n".to_vec())
        }]})
    }
    pub(crate) fn fixture_command_diff(&self, chat: &str, token: &str) -> Result<i64> {
        let (mid, _) = self.fixture_local_tool(
            chat,
            token,
            "fixture-command-audit",
            crate::local_tool::Operation::GitStatus,
        )?;
        let db = self.0.lock().unwrap();
        Self::save_command_changes(
            &db,
            mid,
            &ObservedChanges {
                coverage: "working_directory",
                incomplete: false,
                files: vec![
                    FileChange {
                        path: "src/chat.rs".into(),
                        before_present: true,
                        after_present: true,
                        before: Some(
                            b"fn example() {\n    let mode = \"before\";\n    start(mode);\n}\n"
                                .to_vec(),
                        ),
                        after: Some(
                            b"fn example() {\n    let mode = \"after\";\n    start(mode);\n}\n"
                                .to_vec(),
                        ),
                    },
                    FileChange {
                        path: "docs/changes.md".into(),
                        before_present: false,
                        after_present: true,
                        before: None,
                        after: Some(b"# Update\n\nDocument the example change.\n".to_vec()),
                    },
                ],
            },
        )?;
        Ok(mid)
    }
}
