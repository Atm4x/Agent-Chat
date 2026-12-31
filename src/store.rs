use crate::approval::{self, Action, Approval, Pin, Proof, Request};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
    path::Path,
    sync::{Arc, Mutex},
};
use uuid::Uuid;
pub type Result<T> = std::result::Result<T, String>;
#[derive(Clone)]
pub struct Store(Arc<Mutex<Connection>>, Arc<Mutex<HashMap<String, Instant>>>, Arc<tokio::sync::Notify>, Arc<OwnerRuntime>, Arc<Mutex<HashMap<String, Activity>>>, Arc<Mutex<HashMap<String,usize>>>, Arc<std::sync::atomic::AtomicU64>);

/// O(1) UI change token. SQLite's connection-local total row changes catches
/// committed and rolled-back writes without scanning any table; generation
/// counters and the runtime revision cover in-memory state that never writes
/// SQLite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UiRevision {
    db_changes: u64,
    runtime: u64,
    plan: u64,
    passes: u64,
    preferences: u64,
}

struct OwnerRuntime {
    bridge: crate::codex_mcp::bridge::Pool,
    lsp: crate::coding::lsp::Pool,
    dap: crate::coding::dap::Pool,
    plan_generation:std::sync::atomic::AtomicU64,
    codex_initialized_at:std::sync::atomic::AtomicU64,
    agent_pass_generation:std::sync::atomic::AtomicU64,
    cells: crate::code_mode::Cells,
    instance: String, device: String, desktop: bool, signing: Mutex<crate::message_signing::Signing>, process_traces: Mutex<HashMap<i64,crate::mcp::status_trace::Trace>>, active_processes: Mutex<HashMap<i64,Arc<crate::local_tool::ProcessRuntime>>>,
    #[cfg(feature="desktop")]
    desktop_preferences:std::sync::OnceLock<std::path::PathBuf>,
    #[cfg(feature="desktop")]
    desktop_sound:std::sync::atomic::AtomicBool,
    #[cfg(feature="desktop")]
    desktop_preferences_generation:std::sync::atomic::AtomicU64,
    #[cfg(all(debug_assertions,feature="desktop"))]
    harness: std::sync::OnceLock<(std::path::PathBuf,String,bool)>,
    #[cfg(test)] fixture_process_timeout_ms_per_second:std::sync::atomic::AtomicU64,
    closing_at: std::sync::OnceLock<Instant>,
    _artifact_root: artifact_store::ArtifactRoot,
}
const SHUTDOWN_DRAIN: Duration=Duration::from_millis(650);
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Activity {
    pub state: String,
    pub detail: String,
    pub source: &'static str,
    pub reported_at_unix: u64,
    #[serde(skip)]
    until: Instant,
}
impl Activity {
    fn current(&self) -> bool { self.until > Instant::now() }
    pub(crate) fn remaining_ms(&self, now: Instant) -> u64 {
        self.until.saturating_duration_since(now).as_millis().min(u64::MAX as u128) as u64
    }
}
fn json<T: serde::Serialize>(value: &T) -> Result<String> { serde_json::to_string(value).map_err(|e|e.to_string()) }
fn from_json<T: serde::de::DeserializeOwned>(value: &str) -> Result<T> { serde_json::from_str(value).map_err(|e|e.to_string()) }

pub struct WaitGuard {
    waiting: Arc<Mutex<HashMap<String, Instant>>>,
    token: String,
    notify: Arc<tokio::sync::Notify>,
    revision: Arc<std::sync::atomic::AtomicU64>,
}
impl Drop for WaitGuard {
    fn drop(&mut self) {
        self.waiting.lock().unwrap().remove(&self.token);
        self.revision.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        self.notify.notify_waiters();
    }
}
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub online: bool,
    pub listening: bool,
    pub unread: i64,
    pub wait_remaining_ms: u64,
    pub activity: Option<Activity>,
    pub project_root: Option<String>,
    pub steering_mode: String,
    pub steering_paused: bool,
    pub pending_inbox: i64,
    pub observation: Observation,
    pub last_contact_age_minutes: Option<u64>,
    pub execution_access: String,
    pub pending_operation_permissions:i64,
    pub pending_questions:i64,
    pub managed:bool,
    pub is_main:bool,
    pub archived:bool,
}
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Message {
    pub id: i64,
    pub role: String,
    pub text: String,
    pub read: bool,
    pub delivered: bool,
    #[serde(skip)]
    pub signature_check: Option<String>,
    pub kind: String,
    #[serde(skip)]
    pub sent_at_local: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<crate::attachments::ImageInfo>,
    pub attachments: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question_answer: Option<composer_store::QuestionAnswer>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<crate::pool::Origin>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document: Option<DocumentInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<(i64,i64)>,
}
#[derive(Serialize)]
pub struct Credentials {
    pub agent_id: String,
    pub resume_token: String,
    pub session_token: String,
}
fn err(e: rusqlite::Error) -> String {
    e.to_string()
}
fn secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}
impl Store {
    #[cfg(feature="desktop")]
    pub(crate) fn running_tool_started(&self, mid: i64, operation: &crate::local_tool::Operation) -> Option<Instant> {
        match operation {
            crate::local_tool::Operation::CodeMode{cell_id,..} => self.3.cells.started(cell_id, mid),
            _ => self.3.active_processes.lock().unwrap().get(&mid).and_then(|runtime| runtime.started),
        }
    }

    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with_desktop(path, false)
    }
    pub fn open_with_desktop(path: &Path, desktop: bool) -> Result<Self> {
        let db = Connection::open(path).map_err(err)?;
        Self::open_connection(db, path, desktop)
    }

    #[cfg(feature="ui-turn-diagnostic-snapshot")]
    pub(crate) fn open_ui_turn_snapshot(path: &Path) -> Result<Self> {
        let path = path.canonicalize().map_err(|e| e.to_string())?;
        #[cfg(windows)]
        let _read_guard = {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_SHARE_READ: reject overlap with an active writable SQLite connection.
            std::fs::OpenOptions::new().read(true).share_mode(1).open(&path).map_err(|e| e.to_string())?
        };
        let mut wal = path.as_os_str().to_os_string();
        wal.push("-wal");
        match std::fs::metadata(wal) {
            Ok(meta) if meta.len() != 0 => return Err("Snapshot refused: close and checkpoint the stock database first".into()),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        let absolute = path.to_str().ok_or("Snapshot path is not representable")?;
        let absolute = absolute.strip_prefix(r"\\?\").unwrap_or(absolute);
        let filename = absolute.replace('\\', "/").replace('%', "%25").replace('#', "%23").replace('?', "%3f");
        let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI;
        // Immutable read of a checkpointed closed file avoids opening or creating SHM/WAL.
        let source = Connection::open_with_flags(format!("file:{filename}?immutable=1"), flags).map_err(err)?;
        let mut snapshot = Connection::open_in_memory().map_err(err)?;
        {
            let backup = rusqlite::backup::Backup::new(&source, &mut snapshot).map_err(err)?;
            // This diagnostic expects a closed stock app and an uncontended snapshot.
            if backup.step(-1).map_err(err)? != rusqlite::backup::StepResult::Done {
                return Err("Diagnostic source busy; no snapshot opened".into());
            }
        }
        drop(source);
        Self::open_connection(snapshot, Path::new(":memory:"), true)
    }

    fn open_connection(db: Connection, path: &Path, desktop: bool) -> Result<Self> {
        let old_schema: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='agents') AND NOT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='owner_config')",[],|r|r.get(0)).map_err(err)?;
        if old_schema && path != Path::new(":memory:") {
            let backup = path.with_extension(format!("pre-v05-{}.sqlite3",Uuid::new_v4()));
            db.execute("VACUUM INTO ?1",[backup.to_str().ok_or("Invalid backup path")?]).map_err(err)?;
        }
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; CREATE TABLE IF NOT EXISTS agents(id TEXT PRIMARY KEY,name TEXT NOT NULL,resume TEXT NOT NULL,session TEXT,seen INTEGER NOT NULL DEFAULT 0); CREATE TABLE IF NOT EXISTS messages(id INTEGER PRIMARY KEY AUTOINCREMENT,agent TEXT NOT NULL REFERENCES agents(id),role TEXT NOT NULL,text TEXT NOT NULL,request_id TEXT NOT NULL,UNIQUE(agent,role,request_id)); CREATE INDEX IF NOT EXISTS inbox ON messages(agent,role,id); CREATE INDEX IF NOT EXISTS timeline_agent_id ON messages(agent,id); CREATE INDEX IF NOT EXISTS timeline_message_id ON messages(agent,id) WHERE role<>'tool'; CREATE TABLE IF NOT EXISTS agent_receipts(message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE, acknowledged INTEGER NOT NULL DEFAULT 0 CHECK(acknowledged IN (0,1))); UPDATE agents SET session=NULL;").map_err(err)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS owner_config(singleton INTEGER PRIMARY KEY CHECK(singleton=1),device TEXT NOT NULL,pin TEXT); CREATE TABLE IF NOT EXISTS owner_approvals(id TEXT PRIMARY KEY,agent TEXT NOT NULL,session_id TEXT NOT NULL,request TEXT NOT NULL,expires INTEGER NOT NULL,status TEXT NOT NULL,proof TEXT,detail TEXT NOT NULL,updated INTEGER NOT NULL); CREATE INDEX IF NOT EXISTS owner_approval_session ON owner_approvals(agent,session_id,status); UPDATE owner_approvals SET status='revoked',proof=NULL,detail='Application restarted',updated=unixepoch() WHERE status IN ('pending','authorized'); UPDATE owner_approvals SET status='unknown',proof=NULL,detail='Interrupted execution; never retried',updated=unixepoch() WHERE status IN ('running','dispatched');").map_err(err)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS owner_identity(id TEXT PRIMARY KEY,agent TEXT NOT NULL,session_id TEXT NOT NULL,audience TEXT NOT NULL,challenge TEXT NOT NULL,request TEXT NOT NULL,expires INTEGER NOT NULL,status TEXT NOT NULL,evidence TEXT,message TEXT,UNIQUE(audience,challenge)); UPDATE owner_identity SET status='revoked',evidence=NULL WHERE status IN ('pending','proof_ready','close_reserved');").map_err(err)?;
        db.execute("INSERT OR IGNORE INTO owner_config(singleton,device) VALUES(1,?1)",[Uuid::new_v4().to_string()]).map_err(err)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS message_kinds(message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE, kind TEXT NOT NULL CHECK(kind IN ('intermediate','final')));").map_err(err)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS visual_state(message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,payload TEXT NOT NULL);").map_err(err)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS message_images(message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE, info TEXT NOT NULL, source_path TEXT NOT NULL, object_digest TEXT NOT NULL CHECK(length(object_digest)=64));").map_err(err)?;
        // Only pre-v16 databases use per-chat shortcut rows. New projects
        // are durable and the binding references the one canonical project root.
        if db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='projects' AND type='table')",[],|r|r.get::<_,bool>(0)).map_err(err)? {
            db.execute_batch("CREATE TABLE IF NOT EXISTS chat_projects(agent TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,root TEXT NOT NULL REFERENCES projects(root) ON UPDATE CASCADE);").map_err(err)?;
        }else{
            db.execute_batch("CREATE TABLE IF NOT EXISTS chat_projects(agent TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE, root TEXT NOT NULL); CREATE TABLE IF NOT EXISTS chat_project_shortcuts(chat TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE, root TEXT NOT NULL, PRIMARY KEY(chat,root));").map_err(err)?;
        }
        db.execute_batch("CREATE TABLE IF NOT EXISTS diff_snapshots(agent TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,snapshot_id TEXT NOT NULL,manifest TEXT NOT NULL,total_bytes INTEGER NOT NULL CHECK(total_bytes>0),PRIMARY KEY(agent,snapshot_id)); CREATE TABLE IF NOT EXISTS diff_snapshot_files(agent TEXT NOT NULL,snapshot_id TEXT NOT NULL,ordinal INTEGER NOT NULL CHECK(ordinal>=0),payload TEXT NOT NULL,PRIMARY KEY(agent,snapshot_id,ordinal),FOREIGN KEY(agent,snapshot_id) REFERENCES diff_snapshots(agent,snapshot_id) ON DELETE CASCADE);").map_err(err)?;
        Self::reset_proxy(&db)?;
        Self::init_steering(&db)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS managed_signature_checks(
            message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
            run_id TEXT NOT NULL, assignment_id TEXT NOT NULL, revision INTEGER NOT NULL,
            state TEXT CHECK(state IN ('checking','verified','unsigned','failed','unavailable')),
            PRIMARY KEY(message_id,run_id,assignment_id,revision));").map_err(err)?;
        Self::init_message_times(&db)?;
        Self::init_execution_access(&db)?;
        Self::init_output(&db)?;
        Self::init_observation(&db)?;
        Self::init_checkpoints(&db)?;
        Self::init_change_audit(&db)?;
        Self::init_composer(&db)?;
        Self::init_history_projection(&db)?;
        let artifact_root=Self::init_artifact_root(&db,path)?;
        Self::init_pool(&db)?;
        Self::init_host_launch(&db)?;
        Self::init_host_read(&db)?;
        Self::init_agent_passes(&db)?;
        Self::init_artifacts(&db)?;
        Self::collect_artifact_objects_in(&db)?;
        Self::init_controller_actions(&db)?;
        if desktop && path != Path::new(":memory:") { Self::migrate_unified_chat_access(&db)?; }
        Self::init_plan(&db)?;
        Self::init_goals(&db)?;
        let device = db.query_row("SELECT device FROM owner_config WHERE singleton=1",[],|r|r.get(0)).map_err(err)?;
        Ok(Self(Arc::new(Mutex::new(db)), Arc::new(Mutex::new(HashMap::new())), Arc::new(tokio::sync::Notify::new()), Arc::new(OwnerRuntime{bridge:Default::default(),lsp:Default::default(),dap:Default::default(),cells:Default::default(),plan_generation:Default::default(),codex_initialized_at:Default::default(),agent_pass_generation:Default::default(),instance:Uuid::new_v4().to_string(),device,desktop,signing:Mutex::new(crate::message_signing::Signing::default()),process_traces:Default::default(),active_processes:Mutex::new(HashMap::new()),
            #[cfg(all(debug_assertions,feature="desktop"))]
            harness:std::sync::OnceLock::new(),
            #[cfg(feature="desktop")]
            desktop_preferences:std::sync::OnceLock::new(),
            #[cfg(feature="desktop")]
            desktop_sound:std::sync::atomic::AtomicBool::new(std::env::var_os("AGENT_CHAT_MUTE").is_none()),
            #[cfg(feature="desktop")]
            desktop_preferences_generation:std::sync::atomic::AtomicU64::new(0),
            #[cfg(test)] fixture_process_timeout_ms_per_second:std::sync::atomic::AtomicU64::new(0),
            closing_at:std::sync::OnceLock::new(),
            _artifact_root:artifact_root,
        }), Arc::new(Mutex::new(HashMap::new())), Arc::new(Mutex::new(HashMap::new())), Arc::new(std::sync::atomic::AtomicU64::new(0))))
    }
    pub(crate) fn ui_revision(&self) -> UiRevision {
        let db_changes = self.0.lock().unwrap().total_changes();
        UiRevision {
            db_changes,
            runtime: self.6.load(std::sync::atomic::Ordering::Acquire),
            plan: self.3.plan_generation.load(std::sync::atomic::Ordering::Acquire),
            passes: self.3.agent_pass_generation.load(std::sync::atomic::Ordering::Acquire),
            preferences: self.3.desktop_preferences_generation.load(std::sync::atomic::Ordering::Acquire),
        }
    }
    pub(crate) fn data_changes(&self) -> u64 {
        self.0.lock().unwrap().total_changes()
    }
    pub(crate) fn bump_ui_runtime(&self) {
        self.6.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }
    /// Next stored-time boundary that can change visible runtime state without
    /// a write. Only called after a real data refresh, never while quiet.
    pub(crate) fn next_ui_deadline_unix(&self) -> Option<u64> {
        let db=self.0.lock().unwrap();
        let now=approval::now() as i64;
        let heartbeat=crate::pool::HEARTBEAT_SECONDS;
        let active=pool_store::ACTIVE;
        let sql=format!("SELECT min(t) FROM (
            SELECT min(expires) AS t FROM owner_approvals WHERE status IN ('pending','authorized','running')
            UNION ALL SELECT min(expires) FROM owner_identity WHERE status IN ('pending','proof_ready','close_reserved')
            UNION ALL SELECT min(expires_at) FROM operation_permissions WHERE status='pending'
            UNION ALL SELECT min(expires) FROM proxy_calls WHERE status IN ('pending','queued') AND expires>?1
            UNION ALL SELECT min(expires_at) FROM pool_device_lease WHERE singleton=1 AND expires_at>?1
            UNION ALL SELECT min(lease_expires_at) FROM pool_runs WHERE phase='connected' AND lease_expires_at>?1
            UNION ALL SELECT min(last_seen+?2) FROM pool_runs WHERE phase='connected' AND last_seen IS NOT NULL AND last_seen+?2>?1
            UNION ALL SELECT min(expires_at) FROM pool_hello_requests WHERE dismissed=0 AND expires_at>?1
            UNION ALL SELECT min(expires_at) FROM pool_runs WHERE phase IN ({active}) AND invitation_expires_at>?1
            UNION ALL SELECT min(expires_at) FROM pool_change_tickets WHERE expires_at>?1
        ) WHERE t IS NOT NULL AND t>?1");
        let next:Option<i64>=db.query_row(&sql,params![now,heartbeat],|r|r.get(0)).map_err(err).ok().flatten();
        next.and_then(|t|u64::try_from(t).ok())
    }
    #[cfg(test)]
    pub(crate) fn fixture_process_timeout_scale(&self,ms_per_second:u64){self.3.fixture_process_timeout_ms_per_second.store(ms_per_second,std::sync::atomic::Ordering::Release);}
    pub(crate) fn note_codex_mcp_initialized(&self){
        self.3.codex_initialized_at.store(approval::now(),std::sync::atomic::Ordering::Release);
    }
    pub(crate) fn codex_mcp_initialized_this_instance(&self)->bool{
        let at=self.3.codex_initialized_at.load(std::sync::atomic::Ordering::Acquire);
        at>0&&approval::now().saturating_sub(at)<900
    }
    pub(crate) fn clear_codex_mcp_observation(&self){
        self.3.codex_initialized_at.store(0,std::sync::atomic::Ordering::Release);
    }

    #[cfg(feature="desktop")]
    pub(crate) fn enable_desktop_preferences(&self,file:std::path::PathBuf)->Result<()> {
        if !self.3.desktop || !file.is_absolute(){return Err("Invalid desktop settings path".into());}
        self.3.desktop_preferences.set(file).map_err(|_|"Desktop settings already configured")?;
        // Import only the selected database's old preference. A previously
        // saved app-level choice always wins, even over another database.
        let file=self.3.desktop_preferences.get().unwrap();
        if crate::desktop_preferences::read(file).map_err(|e|e.to_string())?.is_none()
            && let Some(old)=self.legacy_desktop_language()? {
            crate::desktop_preferences::migrate(file,&old).map_err(|e|e.to_string())?;
        }
        Ok(())
    }
    #[cfg(feature="desktop")]
    pub(crate) fn desktop_preferences_file(&self)->Option<&std::path::Path>{self.3.desktop_preferences.get().map(std::path::PathBuf::as_path)}
    #[cfg(feature="desktop")]
    pub(crate) fn desktop_language(&self) -> Result<Option<String>> {
        self.desktop_language_in(&self.0.lock().unwrap())
    }
    #[cfg(feature="desktop")]
    fn desktop_language_in(&self,db:&Connection) -> Result<Option<String>> {
        if let Some(file)=self.3.desktop_preferences.get()
            && let Some(language)=crate::desktop_preferences::read(file).map_err(|e|e.to_string())? {
            return Ok(Some(language));
        }
        Self::legacy_desktop_language_in(db)
    }
    #[cfg(feature="desktop")]
    pub(crate) fn desktop_locale_default(&self)->&'static str {
        if self.3.desktop_preferences.get().is_some(){crate::desktop_preferences::system_language()}else{"en"}
    }
    #[cfg(feature="desktop")]
    fn legacy_desktop_language(&self)->Result<Option<String>> {
        Self::legacy_desktop_language_in(&self.0.lock().unwrap())
    }
    #[cfg(feature="desktop")]
    fn legacy_desktop_language_in(db:&Connection)->Result<Option<String>> {
        let exists=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='desktop_preferences')",[],|r|r.get::<_,bool>(0)).map_err(err)?;
        if !exists { return Ok(None); }
        db.query_row("SELECT language FROM desktop_preferences WHERE singleton=1",[],|r|r.get(0)).optional().map_err(err)
    }
    #[cfg(feature="desktop")]
    pub(crate) fn set_desktop_language(&self, language:&str) -> Result<()> {
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction().map_err(err)?;
        self.set_desktop_language_in(&tx,language)?;
        tx.commit().map_err(err)?;
        self.notify_desktop_preferences();
        Ok(())
    }
    #[cfg(feature="desktop")]
    fn set_desktop_language_in(&self,db:&Connection,language:&str)->Result<()>{
        if !self.3.desktop || !matches!(language,"ru"|"en") {return Err("Invalid desktop language".into());}
        if let Some(file)=self.3.desktop_preferences.get(){
            return crate::desktop_preferences::write(file,language).map_err(|e|e.to_string());
        }
        db.execute_batch("CREATE TABLE IF NOT EXISTS desktop_preferences(singleton INTEGER PRIMARY KEY CHECK(singleton=1), language TEXT NOT NULL CHECK(language IN ('en','ru')))").map_err(err)?;
        db.execute("INSERT INTO desktop_preferences(singleton,language) VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET language=excluded.language",[language]).map_err(err)?;
        Ok(())
    }
    #[cfg(feature="desktop")]
    pub(crate) fn desktop_sound(&self)->bool {
        self.3.desktop_sound.load(std::sync::atomic::Ordering::Acquire)
    }
    #[cfg(feature="desktop")]
    pub(crate) fn set_desktop_sound(&self,enabled:bool){
        self.3.desktop_sound.store(enabled,std::sync::atomic::Ordering::Release);
        self.notify_desktop_preferences();
    }
    #[cfg(feature="desktop")]
    pub(crate) fn desktop_preferences_generation(&self)->u64 {
        self.3.desktop_preferences_generation.load(std::sync::atomic::Ordering::Acquire)
    }
    #[cfg(feature="desktop")]
    fn notify_desktop_preferences(&self){
        self.3.desktop_preferences_generation.fetch_add(1,std::sync::atomic::Ordering::Release);
        self.2.notify_waiters();
    }
    pub fn connect(&self, id: &str, name: &str, resume: Option<&str>) -> Result<Credentials> {
        if id.is_empty()
            || id.len() > 100
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
            || name.trim().is_empty()
            || name.len() > 160
        {
            return Err("Invalid agent_id or name".into());
        }
        let mut connection = self.0.lock().unwrap();
        let db = connection.transaction().map_err(err)?;
        if Self::is_pool_chat(&db,id)? { return Err("This conversation requires a managed assignment".into()); }
        let old: Option<String> = db
            .query_row("SELECT resume FROM agents WHERE id=?1", [id], |r| r.get(0))
            .optional()
            .map_err(err)?;
        let session = secret();
        let key = match old {
            Some(k) if resume == Some(k.as_str()) => {
                Self::revoke_agent(&db,id,"Session rotated")?;
                Self::revoke_proxy(&db,id)?;Self::expire_connection_permissions(&db,id)?;Self::expire_questions(&db,id)?;
                db.execute("DELETE FROM agent_receipts WHERE acknowledged=0 AND message_id IN (SELECT id FROM messages WHERE agent=?1)",[id]).map_err(err)?;
                self.3.signing.lock().unwrap().stop_agent(id);
                db.execute(
                    "UPDATE agents SET session=?2,name=?3 WHERE id=?1",
                    params![id, session, name],
                )
                .map_err(err)?;
                k
            }
            Some(_) => return Err("Existing agent requires resume_token".into()),
            None => {
                let k = secret();
                db.execute(
                    "INSERT INTO agents(id,name,resume,session) VALUES(?1,?2,?3,?4)",
                    params![id, name, k, session],
                )
                .map_err(err)?;
                k
            }
        };
        Self::reserve_legacy_slot(&db,id)?;
        Self::record_contact(&db,id,"connect_agent")?;
        db.commit().map_err(err)?;
        self.4.lock().unwrap().retain(|_, a| a.current());
        self.2.notify_waiters();
        Ok(Credentials {
            agent_id: id.into(),
            resume_token: key,
            session_token: session,
        })
    }
    pub fn check_session(&self,id:&str,t:&str)->Result<()> {Self::auth(&self.0.lock().unwrap(),id,t)}
    /// Local lifecycle signal; never appended to the owner's conversation.
    pub(crate) fn begin_app_shutdown(&self) {
        if self.3.closing_at.set(Instant::now()).is_ok() { self.2.notify_waiters(); self.3.bridge.shutdown(); self.3.lsp.shutdown(); self.3.dap.shutdown(); }
    }
    #[cfg(all(test,windows))]
    pub(crate) fn fixture_lsp_idle_count(&self)->usize{self.3.lsp.idle_count()}
    #[cfg(all(test,windows))]
    pub(crate) fn fixture_lsp_confirmed_stops(&self)->usize{self.3.lsp.confirmed_stops()}
    pub(crate) fn require_app_running(&self)->Result<()> {
        if self.3.closing_at.get().is_some(){Err("Agent Chat is closing; no operation was started".into())}else{Ok(())}
    }
    pub(crate) fn app_shutdown_signal(&self)->Option<serde_json::Value>{
        self.3.closing_at.get().map(|started|serde_json::json!({
            "messages":[],"message":null,"events":[],"control_events":[],
            "timed_out":false,"time_out":false,"pending":false,
            "server_event":{"kind":"app_closing","version":1,"app_instance_id":self.instance_id(),
             "remaining_ms":SHUTDOWN_DRAIN.saturating_sub(started.elapsed()).as_millis() as u64,
             "source":"local_lifecycle","host_stopped":false,"retry_same_instance":false},
            "next_action":"stop_local_wait"
        }))
    }
    pub(crate) async fn drain_app_shutdown(&self){
        self.begin_app_shutdown();
        if let Some(t)=self.3.closing_at.get(){
            tokio::time::sleep(SHUTDOWN_DRAIN.saturating_sub(t.elapsed())).await;
        }
    }

    fn auth(db: &Connection, id: &str, t: &str) -> Result<()> {
        if db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM agents WHERE id=?1 AND session=?2)",
                params![id, t],
                |r| r.get::<_, bool>(0),
            )
            .map_err(err)?
        {
            Ok(())
        } else {
            Err("Invalid or disconnected session".into())
        }
    }
    pub fn disconnect(&self, id: &str, t: &str) -> Result<()> {
        let mut connection = self.0.lock().unwrap();
        let db = connection.transaction().map_err(err)?;
        Self::auth(&db, id, t)?;
        Self::revoke_agent(&db,id,"Agent disconnected")?;
        Self::revoke_proxy(&db,id)?;Self::expire_connection_permissions(&db,id)?;Self::expire_questions(&db,id)?;
        self.3.signing.lock().unwrap().stop_agent(id);
        db.execute("UPDATE agents SET session=NULL WHERE id=?1", [id]).map_err(err)?;
        db.execute("DELETE FROM pool_legacy_slots WHERE agent=?1",[id]).map_err(err)?;
        db.commit().map_err(err)?;
        self.4.lock().unwrap().remove(t);
        self.2.notify_waiters();
        Ok(())
    }
    pub fn begin_wait(&self, id: &str, t: &str) -> Result<WaitGuard> {
        self.begin_wait_until(id, t, Instant::now() + Duration::from_secs(120))
    }
    pub fn begin_wait_until(&self, id: &str, t: &str, deadline: Instant) -> Result<WaitGuard> {
        let db = self.0.lock().unwrap();
        Self::auth(&db, id, t)?;
        let mut waiting = self.1.lock().unwrap();
        if waiting.contains_key(t) {
            return Err("An active wait already exists for this session".into());
        }
        waiting.insert(t.to_owned(), deadline);
        self.bump_ui_runtime();
        self.2.notify_waiters();
        Ok(WaitGuard { waiting: self.1.clone(), token: t.to_owned(), notify: self.2.clone(), revision: self.6.clone() })
    }
    pub fn notifier(&self) -> Arc<tokio::sync::Notify> { self.2.clone() }
    pub fn presence(&self, id: &str, t: &str) -> Result<bool> {
        let db = self.0.lock().unwrap();
        Self::auth(&db, id, t)?;
        Ok(self.1.lock().unwrap().get(t).is_some_and(|d| *d > Instant::now()))
    }
    pub fn remaining_ms(&self, id: &str, t: &str) -> Result<u64> {
        let db = self.0.lock().unwrap();
        Self::auth(&db, id, t)?;
        Ok(self.1.lock().unwrap().get(t).map(|d| d.saturating_duration_since(Instant::now()).as_millis() as u64).unwrap_or(0))
    }
    pub fn delete_chat(&self, id: &str) -> Result<()> {
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM proxy_calls p JOIN messages m ON m.id=p.message_id WHERE m.agent=?1 AND p.status='running')",[id],|r|r.get::<_,bool>(0)).map_err(err)?{return Err("Wait for the local tool to finish before deleting this chat".into());}
        if Self::is_pool_chat(&tx,id)? { return Err("Managed conversations can be archived without deleting history".into()); }
        Self::revoke_agent(&tx,id,"Conversation deleted by local user")?;
        self.3.signing.lock().unwrap().stop_agent(id);
        tx.execute("UPDATE owner_identity SET evidence=NULL,message=NULL WHERE agent=?1",[id]).map_err(err)?;
        tx.execute("DELETE FROM messages WHERE agent=?1", [id]).map_err(err)?;
        tx.execute("DELETE FROM agents WHERE id=?1", [id]).map_err(err)?;
        tx.commit().map_err(err)?;
        let _=Self::collect_artifact_objects_in(&db);
        self.2.notify_waiters();
        Ok(())
    }
    fn append(db: &Connection, id: &str, role: &str, text: &str, key: &str) -> Result<i64> {
        if text.trim().is_empty() || text.len() > 65536 || key.is_empty() || key.len() > 128 {
            return Err("Invalid message or request_id".into());
        }
        db.execute("INSERT INTO messages(agent,role,text,request_id) VALUES(?1,?2,?3,?4) ON CONFLICT(agent,role,request_id) DO NOTHING",params![id,role,text,key]).map_err(err)?;
        let (mid, prior): (i64, String) = db
            .query_row(
                "SELECT id,text FROM messages WHERE agent=?1 AND role=?2 AND request_id=?3",
                params![id, role, key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(err)?;
        if prior != text {
            return Err("request_id collision".into());
        }
        Ok(mid)
    }
    pub fn send_agent(&self, id: &str, t: &str, text: &str, key: &str) -> Result<i64> {
        self.send_agent_kind(id,t,text,key,"final")
    }
    pub fn send_agent_kind(&self, id: &str, t: &str, text: &str, key: &str, kind: &str) -> Result<i64> {
        if !matches!(kind,"final"|"intermediate") {return Err("Invalid message kind".into());}
        let mut connection = self.0.lock().unwrap();
        let db = connection.transaction().map_err(err)?;
        Self::auth(&db,id,t)?;
        let existed:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE agent=?1 AND role='agent' AND request_id=?2)",params![id,key],|r|r.get(0)).map_err(err)?;
        Self::check_diff_refs(&db,id,text)?;
        Self::check_attachment_refs(&db,id,text)?;
        let mid=Self::append(&db,id,"agent",text,key)?;
        if db.query_row("SELECT EXISTS(SELECT 1 FROM message_images WHERE message_id=?1)",[mid],|r|r.get::<_,bool>(0)).map_err(err)? {return Err("request_id collision (image attachment)".into());}
        if existed {
            let prior:String=db.query_row("SELECT coalesce((SELECT kind FROM message_kinds WHERE message_id=?1),'final')",[mid],|r|r.get(0)).map_err(err)?;
            if prior!=kind {return Err("request_id collision (message kind)".into());}
        } else {
            db.execute("INSERT INTO message_kinds(message_id,kind) VALUES(?1,?2)",params![mid,kind]).map_err(err)?;
        }
        db.commit().map_err(err)?;
        if !existed {
            if kind=="final" {self.4.lock().unwrap().remove(t);}
            self.2.notify_waiters();
        }
        Ok(mid)
    }
    pub fn set_activity(&self,id:&str,t:&str,state:&str,detail:&str,ttl_ms:u64)->Result<()> {
        if !matches!(state,"idle"|"thinking"|"working"|"polling"|"typing") || detail.chars().count()>160 || detail.chars().any(|c|c.is_control()) || !(1000..=120000).contains(&ttl_ms) {return Err("Invalid activity or TTL".into());}
        let db=self.0.lock().unwrap(); Self::auth(&db,id,t)?;
        let mut activities=self.4.lock().unwrap();activities.retain(|_,a|a.current());
        if state=="idle" {activities.remove(t);} else {activities.insert(t.to_owned(),Activity{state:state.into(),detail:detail.into(),source:"agent_report",reported_at_unix:approval::now(),until:Instant::now()+Duration::from_millis(ttl_ms)});}
        drop(activities);
        self.bump_ui_runtime();
        self.2.notify_waiters();Ok(())
    }
    pub fn activity(&self,id:&str,t:&str)->Result<Option<Activity>> {
        let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;
        Ok(self.4.lock().unwrap().get(t).filter(|a|a.current()).cloned())
    }
    pub fn note_poll(&self,id:&str,t:&str)->Result<()> {
        let db=self.0.lock().unwrap(); Self::auth(&db,id,t)?;
        let mut activities=self.4.lock().unwrap();activities.retain(|_,a|a.current());
        if !activities.get(t).is_some_and(|a|a.current() && a.state!="polling") {
            activities.insert(t.to_owned(),Activity{state:"polling".into(),detail:String::new(),source:"observed_poll",reported_at_unix:approval::now(),until:Instant::now()+Duration::from_secs(5)});
            drop(activities);
            self.bump_ui_runtime();
            self.2.notify_waiters();
        }
        Ok(())
    }
    pub fn load_visual(&self,message:i64)->Result<Option<String>> {
        self.0.lock().unwrap().query_row("SELECT payload FROM visual_state WHERE message_id=?1",[message],|r|r.get(0)).optional().map_err(err)
    }
    pub fn save_visual(&self,message:i64,payload:&str)->Result<()> {
        if payload.len()>65536{return Err("Visual state size limit".into());}
        let db=self.0.lock().unwrap();
        if payload=="[]" {db.execute("DELETE FROM visual_state WHERE message_id=?1",[message]).map_err(err)?;}
        else {db.execute("INSERT INTO visual_state(message_id,payload) SELECT ?1,?2 WHERE EXISTS(SELECT 1 FROM messages WHERE id=?1) ON CONFLICT(message_id) DO UPDATE SET payload=excluded.payload",params![message,payload]).map_err(err)?;}
        Ok(())
    }
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn unread_final_reply_count(&self)->Result<i64>{
        self.0.lock().unwrap().query_row("SELECT count(*) FROM agents a JOIN messages m ON m.agent=a.id AND m.id>a.seen
            JOIN message_kinds k ON k.message_id=m.id AND k.kind='final'
            WHERE m.role='agent' AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats d WHERE d.id=a.id)",[],|r|r.get(0)).map_err(err)
    }
    pub fn incoming_head(&self)->Result<i64> {
        self.0.lock().unwrap().query_row("SELECT coalesce(max(id),0) FROM messages WHERE role='agent'",[],|r|r.get(0)).map_err(err)
    }
    pub fn incoming_since(&self,after:i64)->Result<(i64,i64,i64)> {
        // Only a committed final reply is a production end-of-turn signal.
        // The cursor still covers intermediate replies for their animation.
        self.0.lock().unwrap().query_row(
            "SELECT coalesce(max(m.id),?1), count(*), count(CASE WHEN k.kind='final' THEN 1 END)
             FROM messages m LEFT JOIN message_kinds k ON k.message_id=m.id
             WHERE m.role='agent' AND m.id>?1",[after],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))
        ).map_err(err)
    }
    pub fn send_user(&self, id: &str, text: &str) -> Result<i64> {self.send_user_kind(id,text,None)}
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn set_mutations_paused(&self,id:&str,pause:bool)->Result<i64>{self.send_user_kind(id,if pause{"Pause workspace changes. Do not start further mutations until I explicitly resume them."}else{"Resume workspace changes. Re-evaluate the task and submit fresh requests for appropriate mutations."},Some(pause))}
    fn send_user_kind(&self, id: &str, text: &str, pause:Option<bool>) -> Result<i64> {
        let mut conn=self.0.lock().unwrap();
        let db=conn.transaction().map_err(err)?;
        Self::check_pool_outbound(&db,id,None)?;
        let session:Option<String>=db.query_row("SELECT session FROM agents WHERE id=?1",[id],|r|r.get(0)).map_err(err)?;
        let mid=Self::append(&db,id,"user",text,&Uuid::new_v4().to_string())?;
        if let Some(pause)=pause {
            if pause {db.execute("INSERT OR IGNORE INTO inbox_pauses(agent) VALUES(?1)",[id]).map_err(err)?;}else{db.execute("DELETE FROM inbox_pauses WHERE agent=?1",[id]).map_err(err)?;}
            db.execute("UPDATE inbox_entries SET kind=?2 WHERE message_id=?1",params![mid,if pause{"cancel"}else{"instruction"}]).map_err(err)?;
        }
        Self::invalidate_steered_mutations(&db,id)?;
        self.commit_local_message(db,id,session.as_deref(),mid,text)?;
        Ok(mid)
    }
    fn commit_local_message(&self,db:rusqlite::Transaction<'_>,id:&str,session:Option<&str>,mid:i64,text:&str)->Result<()> {
        // One origin-signing path for text, path references, question answers
        // and image snapshots. The DB owns the metadata being signed.
        let lease = pool_store::current_device_lease(&db)?;
        let managed = Self::is_pool_chat(&db,id)?;
        let mut signer=self.3.signing.lock().unwrap();
        let now=approval::now();
        let binding=session.map(approval::session_id);
        let mut receipt=None;
        let mut used_legacy=false;
        let scope=if managed && lease.is_some() {
            let stable=Self::reservation_message_scope(&db,id,mid)?;
            // Legacy migration fixtures must issue real v1 signatures, not
            // erase v2 metadata and claim that the resulting DB is old-format.
            #[cfg(test)]
            let stable=if db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_temp_schema WHERE type='table' AND name='fixture_owner_v1')",[],|r|r.get::<_,bool>(0)).map_err(err)?{None}else{stable};
            if stable.is_some(){stable}else if binding.is_some(){Some(Self::managed_owner_message_scope(&db,id,mid)?.ok_or("Managed message has no current recipient provenance")?)}else{None}
        }else{None};
        let legacy=!managed && binding.as_deref().is_some_and(|b|signer.remaining(id,b,now)>0);
        if scope.is_some() || legacy {
            let (paths,answer,image):(String,Option<String>,Option<String>)=db.query_row("SELECT coalesce((SELECT attachments FROM message_composer WHERE message_id=?1),'[]'),(SELECT question_answer FROM message_composer WHERE message_id=?1),(SELECT info FROM message_images WHERE message_id=?1)",[mid],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(err)?;
            let attachments:Vec<String>=from_json(&paths)?;
            let question_answer:Option<QuestionAnswer>=answer.as_deref().map(from_json).transpose()?;
            let image:Option<crate::attachments::ImageInfo>=image.as_deref().map(from_json).transpose()?;
            let payload=crate::message_signing::MessagePayload{text,attachments:&attachments,question_answer:question_answer.as_ref(),image:image.as_ref()};
            if let (Some(scope),Some((epoch,expires)))=(scope,&lease) {
                let signed=signer.sign_device(epoch,scope,&payload,now)?;
                if let Some(reservation)=signed.body.scope.reservation_id.as_ref(){
                    db.execute("INSERT INTO pool_reservation_owner_tasks(message_id,reservation_id,chat_id,revision,authorization_epoch,expires_at,scope,run_id,assignment_id) VALUES(?1,?2,?3,?4,?5,?6,?7,(SELECT run_id FROM pool_message_origin WHERE message_id=?1),(SELECT assignment_id FROM pool_message_origin WHERE message_id=?1))",params![mid,reservation,id,signed.body.scope.revision,epoch,expires,json(&signed.body.scope)?]).map_err(err)?;
                }
                Self::audit(&db,id,"owner_message.signed",Some(mid),Some(signed.body.scope.revision),"device_message_authorization")?;
                receipt=Some(signed);
            } else if legacy {
                signer.sign(id,binding.as_deref().expect("legacy binding"),mid,&payload,now)?;
                used_legacy=true;
            }
        }
        if managed && receipt.is_none(){Self::audit(&db,id,"owner_message.unsigned",Some(mid),None,"no_signature_created")?;}
        if let Err(e)=db.commit().map_err(err) {if used_legacy {signer.stop_agent(id);} return Err(e);}
        if let Some(receipt)=receipt { signer.record_device_receipt(receipt); }
        self.2.notify_waiters();
        Ok(())
    }
    fn init_message_times(db: &Connection) -> Result<()> {
        let tx = db.unchecked_transaction().map_err(err)?;
        let existed:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='message_times')",[],|r|r.get(0)).map_err(err)?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS message_times(message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE, sent_at INTEGER NOT NULL);
            CREATE TRIGGER IF NOT EXISTS message_time_insert AFTER INSERT ON messages WHEN NEW.role IN ('user','agent') BEGIN
                INSERT INTO message_times(message_id,sent_at) VALUES(NEW.id,unixepoch());
            END;
            CREATE TRIGGER IF NOT EXISTS message_tool_time_insert AFTER INSERT ON messages WHEN NEW.role='tool' BEGIN
                INSERT OR IGNORE INTO message_times(message_id,sent_at) VALUES(NEW.id,unixepoch());
            END;").map_err(err)?;
        if !existed {
            tx.execute("INSERT INTO message_times(message_id,sent_at) SELECT message_id,created_at FROM inbox_entries WHERE created_at IS NOT NULL",[]).map_err(err)?;
        }
        tx.commit().map_err(err)
    }
    fn message(r: &rusqlite::Row<'_>) -> rusqlite::Result<Message> {
        Ok(Message {
            id: r.get(0)?,
            reply_to: match r.as_ref().column_index("pool_reply") {Ok(i)=>r.get::<_,Option<String>>(i)?.map(|s|composer_store::decode(s,i)).transpose()?, Err(_)=>None},
            role: r.get(1)?,
            text: r.get(2)?,
            read: r.get(3)?,
            kind: r.get(4)?,
            delivered: r.get(6)?,
            signature_check: match r.as_ref().column_index("signature_check") {Ok(i)=>r.get(i)?,Err(_)=>None},
            sent_at_local: r.get(9)?,
            origin: match r.as_ref().column_index("pool_origin") {
                Ok(i)=>r.get::<_,Option<String>>(i)?.map(|s|composer_store::decode(s,i)).transpose()?, Err(_)=>None,
            },
            document: match r.as_ref().column_index("pool_document") {
                Ok(i)=>r.get::<_,Option<String>>(i)?.map(|s|composer_store::decode(s,i)).transpose()?, Err(_)=>None,
            },
            attachments: r.get::<_,Option<String>>(7)?.map(|s|composer_store::decode(s,7)).transpose()?.unwrap_or_default(),
            question_answer: r.get::<_,Option<String>>(8)?.map(|s|composer_store::decode(s,8)).transpose()?,
            image: r.get::<_,Option<String>>(5)?.map(|s|serde_json::from_str(&s).map_err(|e|rusqlite::Error::FromSqlConversionFailure(5,rusqlite::types::Type::Text,Box::new(e)))).transpose()?,
        })
    }
    pub fn pull(&self, id: &str, t: &str, after: i64) -> Result<Option<Message>> {
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        Self::auth(&tx, id, t)?;
        let message = tx.query_row("SELECT m.id,m.role,m.text,coalesce(r.acknowledged,0),coalesce((SELECT kind FROM inbox_entries WHERE message_id=m.id AND kind IN ('workspace_change','permission_decision')),'final'),(SELECT info FROM message_images WHERE message_id=m.id),r.message_id IS NOT NULL,(SELECT attachments FROM message_composer WHERE message_id=m.id),(SELECT question_answer FROM message_composer WHERE message_id=m.id),(SELECT strftime('%Y-%m-%d %H:%M',sent_at,'unixepoch','localtime') FROM message_times WHERE message_id=m.id) FROM messages m LEFT JOIN agent_receipts r ON r.message_id=m.id WHERE m.agent=?1 AND m.role='user' AND m.id>?2 ORDER BY m.id DESC LIMIT 1",params![id,after],Self::message).optional().map_err(err)?;
        if let Some(m) = &message {
            tx.execute("INSERT INTO agent_receipts(message_id) VALUES(?1) ON CONFLICT(message_id) DO NOTHING", [m.id]).map_err(err)?;
        }
        tx.commit().map_err(err)?;
        Ok(message)
    }
    pub fn acknowledge(&self, id: &str, t: &str, message_id: i64) -> Result<()> {
        let db = self.0.lock().unwrap();
        Self::auth(&db, id, t)?;
        let count = db.execute("UPDATE agent_receipts SET acknowledged=1 WHERE message_id=?2 AND EXISTS(SELECT 1 FROM messages WHERE id=?2 AND agent=?1 AND role='user')", params![id,message_id]).map_err(err)?;
        if count == 0 { return Err("Message was not returned to this agent".into()); }
        self.2.notify_waiters();
        Ok(())
    }
    pub fn message_status(&self, id: &str, t: &str, message_id: i64) -> Result<bool> {
        let db = self.0.lock().unwrap();
        Self::auth(&db, id, t)?;
        db.query_row("SELECT m.id<=a.seen FROM messages m JOIN agents a ON a.id=m.agent WHERE m.id=?2 AND m.agent=?1 AND m.role='agent'",params![id,message_id],|r|r.get(0)).optional().map_err(err)?.ok_or_else(|| "Unknown outgoing message".into())
    }
    pub fn agents(&self) -> Result<Vec<Agent>> {
        let db = self.0.lock().unwrap();
        let mut q=db.prepare("SELECT id,name,session,(SELECT count(*) FROM messages WHERE agent=agents.id AND role='agent' AND id>seen)  ,(SELECT root FROM chat_projects WHERE agent=agents.id),coalesce((SELECT mode FROM inbox_settings WHERE agent=agents.id),'inline'),EXISTS(SELECT 1 FROM inbox_pauses WHERE agent=agents.id),(SELECT count(*) FROM inbox_entries e LEFT JOIN agent_receipts r ON r.message_id=e.message_id WHERE e.agent=agents.id AND coalesce(r.acknowledged,0)=0), (SELECT at_ms FROM agent_contact WHERE agent=agents.id),(SELECT tool FROM agent_contact WHERE agent=agents.id),(SELECT count(*) FROM proxy_calls p JOIN messages m ON m.id=p.message_id WHERE m.agent=agents.id AND p.status='running'),(SELECT count(*) FROM proxy_calls p JOIN messages m ON m.id=p.message_id WHERE m.agent=agents.id AND p.status IN ('pending','queued') AND p.expires>unixepoch()),coalesce((SELECT mode FROM execution_access WHERE agent=agents.id),'disabled'),(SELECT count(*) FROM operation_permissions WHERE agent=agents.id AND status='pending' AND expires_at>unixepoch())  ,(SELECT count(*) FROM chat_questions WHERE agent=agents.id AND status='pending'),EXISTS(SELECT 1 FROM pool_chats WHERE id=agents.id),coalesce((SELECT is_main FROM pool_chats WHERE id=agents.id),0),coalesce((SELECT archived FROM pool_chats WHERE id=agents.id),0) FROM agents WHERE NOT EXISTS(SELECT 1 FROM pool_deleted_chats WHERE id=agents.id) ORDER BY 17 DESC,name,id").map_err(err)?;
        let waiting = self.1.lock().unwrap();
        let activities = self.4.lock().unwrap();
        let calls=self.5.lock().unwrap();
        q.query_map([], |r| {
            let session: Option<String> = r.get(2)?;
            let remaining = session.as_ref().and_then(|t| waiting.get(t)).map(|d| d.saturating_duration_since(Instant::now()).as_millis() as u64).unwrap_or(0);
            let last_contact:Option<i64>=r.get(8)?;
            Ok(Agent {
                id: r.get(0)?,
                name: r.get(1)?,
                online: session.is_some(),
                listening: remaining > 0,
                wait_remaining_ms: remaining.div_ceil(1000) * 1000,
                unread: r.get(3)?,
                project_root: r.get(4)?,
                steering_mode: r.get(5)?,
                steering_paused: r.get(6)?,
                pending_inbox: r.get(7)?,
                observation:Observation{last_contact_unix_ms:last_contact,last_tool:r.get(9)?,active_rpcs:session.as_ref().and_then(|t|calls.get(t)).copied().unwrap_or(0),active_local_operations:r.get(10)?,pending_local_approvals:0,queued_local_operations:r.get(11)?},
                execution_access:r.get(12)?,pending_operation_permissions:r.get(13)?,pending_questions:r.get(14)?,
                managed:r.get(15)?, is_main:r.get(16)?,archived:r.get(17)?,
                last_contact_age_minutes:last_contact.map(|ms|approval::now().saturating_sub((ms.max(0) as u64)/1000)/60),
                activity: session.as_ref().and_then(|t|activities.get(t)).filter(|a|a.current()).cloned(),
            })
        })
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err)
    }
    pub fn history(&self, id: &str) -> Result<Vec<Message>> {
        let db = self.0.lock().unwrap();
        Self::expire_proxy(&db)?;
        let mut q=db.prepare("SELECT m.id,m.role,m.text,CASE WHEN m.role='user' THEN coalesce(r.acknowledged,0) ELSE m.id<=a.seen END,coalesce((SELECT kind FROM inbox_entries WHERE message_id=m.id AND kind IN ('workspace_change','permission_decision','dot')),k.kind,'final'),(SELECT info FROM message_images WHERE message_id=m.id),r.message_id IS NOT NULL,(SELECT attachments FROM message_composer WHERE message_id=m.id),(SELECT question_answer FROM message_composer WHERE message_id=m.id),(SELECT strftime('%Y-%m-%d %H:%M',sent_at,'unixepoch','localtime') FROM message_times WHERE message_id=m.id), (SELECT json_object('run_id',run_id,'assignment_id',assignment_id,'model',model,'role',role,'source',source) FROM pool_message_origin WHERE message_id=m.id) AS pool_origin, (SELECT info FROM pool_chat_documents WHERE message_id=m.id) AS pool_document, (SELECT json_array(target_message_id,target_revision) FROM pool_reply_references WHERE message_id=m.id) AS pool_reply FROM (SELECT id,role,text,agent FROM messages WHERE agent=?1 ORDER BY id DESC LIMIT 200) m JOIN agents a ON a.id=m.agent LEFT JOIN agent_receipts r ON r.message_id=m.id LEFT JOIN message_kinds k ON k.message_id=m.id ORDER BY m.id").map_err(err)?;
        q.query_map([id], Self::message)
            .map_err(err)?
            .collect::<rusqlite::Result<_>>()
            .map_err(err)
    }
    #[cfg(test)]
    pub fn timeline_history(&self, id: &str, detail_ids: &[i64]) -> Result<(Vec<Message>,bool)> {
        let (rows,bounds)=self.history_page(id,HistoryRequest::Latest,detail_ids)?;
        Ok((rows,bounds.has_older))
    }
    pub fn mark_read(&self, id: &str, through: i64) -> Result<()> {
        self.0
            .lock()
            .unwrap()
            .execute(
                "UPDATE agents SET seen=?2 WHERE id=?1 AND seen<?2",
                params![id, through],
            )
            .map_err(err)?;
        Ok(())
    }
}
mod composer_store;
pub(crate) use pool_store::AgentIdentity;
mod artifact_store;
mod artifact_text_index;
pub(crate) use artifact_store::{ArtifactDraft,ArtifactKind,ArtifactSource,ChatArtifact};
pub(crate) use artifact_text_index::ChatArtifactTextIndex;
mod history_projection;
#[cfg(feature="desktop")]
pub(crate) use composer_store::{merge_paths, OutboundRecipient, QuestionRequest};
pub(crate) use composer_store::QuestionAnswer;
#[cfg(any(feature="desktop",test))]
mod history_store;
#[cfg(any(feature="desktop",test))]
mod history_search;
#[cfg(feature="desktop")]
mod global_search;
#[cfg(feature="desktop")]
pub(crate) use global_search::{GlobalLane, Hit, SearchGroup};
#[cfg(any(feature="desktop",test))]
mod history_search_index;
#[cfg(feature="desktop")]
pub(crate) use history_search::{SearchLane, SearchScope};
mod diff_store;
#[cfg(any(feature="desktop",test))]
pub(crate) use history_store::HistoryRequest;
#[cfg(feature="desktop")]
pub(crate) use history_store::{HistoryMatch, HistoryProjection, HistoryChange, LiveWindowPolicy, HistoryBounds, HistoryEdge, HistorySlide, ToolDetails, DesktopPassSpec, InnerPage, InnerRequest, ToolGroupProjection, INNER_WINDOW_PX, prose_weight, visible_prose_weight, MAX_LIVE_TOOL_DETAILS};
#[cfg(feature="rune-native-history")]
pub(crate) use history_store::HistorySelectionWitness;
mod proxy_store;
mod operation_history;
mod proxy_admission;
mod plan_store;
pub(crate) mod goal_store;
mod agent_pass_store;
#[cfg(any(feature="desktop",test))]
pub(crate) use agent_pass_store::AgentPass;
mod pool_store;
mod host_launch;
mod host_read;
mod pool_control;
mod controller_actions;
mod pool_harness;
pub(crate) use pool_harness::DeviceSignRequest;
pub(crate) use pool_harness::{DocumentInfo,DocumentPayload};
mod execution_access;
mod managed_host_access;
#[cfg(feature="desktop")]
pub(crate) use execution_access::PermissionRequest;
mod output_store;
mod process_observation;
mod mcp_tool_usage;
pub(crate) use mcp_tool_usage::McpToolUsage;
pub(crate) use process_observation::ManagedProcessView;
mod checkpoint_store;
mod change_audit;
#[cfg(feature="desktop")]
pub(crate) use change_audit::{ChangeOperation, ChangeFile};
mod observation_store;
pub use observation_store::Observation;
mod steering_store;
pub(crate) use steering_store::REQUIRED as STEERING_REQUIRED;
#[path="store/project_store.rs"]
mod project_store;
pub(crate) use project_store::Project;
mod owner_store;
mod identity_store;
mod signing_store;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn waiting_guard_is_scoped_to_session() {
        let s=Store::open(Path::new(":memory:")).unwrap();
        let a=s.connect("a","A",None).unwrap();
        let b=s.connect("b","B",None).unwrap();
        assert!(!s.presence("a",&a.session_token).unwrap());
        let guard=s.begin_wait("a",&a.session_token).unwrap();
        assert!(s.presence("a",&a.session_token).unwrap());
        assert!(s.begin_wait("a",&a.session_token).is_err());
        assert!(!s.presence("b",&b.session_token).unwrap());
        assert!(s.agents().unwrap()[0].listening);
        let resumed=s.connect("a","A",Some(&a.resume_token)).unwrap();
        assert!(!s.agents().unwrap()[0].listening);
        let new_guard=s.begin_wait("a",&resumed.session_token).unwrap();
        drop(guard);
        assert!(s.presence("a",&resumed.session_token).unwrap());
        drop(new_guard);
        assert!(!s.presence("a",&resumed.session_token).unwrap());
        s.disconnect("a",&resumed.session_token).unwrap();
        assert!(!s.agents().unwrap()[0].online);
    }
    #[test]
    fn receipts_are_exact_authenticated_and_persistent() {
        let path=std::env::temp_dir().join(format!("agent-chat-{}.sqlite3",Uuid::new_v4()));
        let s=Store::open(&path).unwrap();
        let a=s.connect("a","A",None).unwrap();
        let b=s.connect("b","B",None).unwrap();
        let old=s.send_user("a","superseded").unwrap();
        let latest=s.send_user("a","latest").unwrap();
        assert!(s.acknowledge("a",&a.session_token,latest).is_err());
        assert_eq!(s.pull("a",&a.session_token,0).unwrap().unwrap().id,latest);
        assert!(!s.history("a").unwrap()[1].read);
        assert!(s.acknowledge("a",&a.session_token,old).is_err());
        assert!(s.acknowledge("b",&b.session_token,latest).is_err());
        s.acknowledge("a",&a.session_token,latest).unwrap();
        s.acknowledge("a",&a.session_token,latest).unwrap();
        let outgoing=s.send_agent("a",&a.session_token,"reply","r").unwrap();
        assert!(!s.message_status("a",&a.session_token,outgoing).unwrap());
        assert!(s.message_status("b",&b.session_token,outgoing).is_err());
        s.mark_read("a",outgoing).unwrap();
        assert!(s.message_status("a",&a.session_token,outgoing).unwrap());
        drop(s);
        let s=Store::open(&path).unwrap();
        let a=s.connect("a","A",Some(&a.resume_token)).unwrap();
        assert_eq!(s.history("a").unwrap().iter().map(|m|m.read).collect::<Vec<_>>(),vec![false,true,true]);
        assert!(s.message_status("a",&a.session_token,outgoing).unwrap());
        drop(s);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn message_times_migrate_known_dates_and_remain_immutable() {
        let dir=std::env::temp_dir().join(format!("message-time-{}",Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let path=dir.join("chat.sqlite3");
        let s=Store::open(&path).unwrap();
        let a=s.connect("a","A",None).unwrap();
        let old_user=s.send_user("a","historical user").unwrap();
        let old_agent=s.send_agent("a",&a.session_token,"historical agent","old-agent").unwrap();
        let unknown_user=s.send_user("a","historical without date").unwrap();
        {
            let db=s.0.lock().unwrap();
            db.execute_batch("DROP TRIGGER message_tool_time_insert; DROP TRIGGER message_time_insert; DROP TABLE message_times;").unwrap();
            db.execute("UPDATE inbox_entries SET created_at=1700000000 WHERE message_id=?1",[old_user]).unwrap();
            db.execute("UPDATE inbox_entries SET created_at=NULL WHERE message_id=?1",[unknown_user]).unwrap();
        }
        drop(s);
        let s=Store::open(&path).unwrap();
        let a=s.connect("a","A",Some(&a.resume_token)).unwrap();
        let rows=s.history("a").unwrap();
        let expected:String=s.0.lock().unwrap().query_row("SELECT strftime('%Y-%m-%d %H:%M',1700000000,'unixepoch','localtime')",[],|r|r.get(0)).unwrap();
        assert_eq!(rows.iter().find(|r|r.id==old_user).unwrap().sent_at_local.as_deref(),Some(expected.as_str()));
        assert!(rows.iter().find(|r|r.id==old_agent).unwrap().sent_at_local.is_none());
        assert!(rows.iter().find(|r|r.id==unknown_user).unwrap().sent_at_local.is_none());
        let incoming=s.send_agent("a",&a.session_token,"new reply","new-agent").unwrap();
        let outgoing=s.send_user("a","new request").unwrap();
        let timestamp=|id:i64|s.0.lock().unwrap().query_row("SELECT sent_at FROM message_times WHERE message_id=?1",[id],|r|r.get::<_,i64>(0)).unwrap();
        assert!(timestamp(incoming)>=1700000000);
        // Force a distinct historical second in the disposable fixture: retry
        // must not replace it even if the request completes within one second.
        s.0.lock().unwrap().execute("UPDATE message_times SET sent_at=1700000001 WHERE message_id=?1",[incoming]).unwrap();
        assert_eq!(s.send_agent("a",&a.session_token,"new reply","new-agent").unwrap(),incoming);
        assert_eq!(timestamp(incoming),1700000001);
        let pulled=s.pull("a",&a.session_token,0).unwrap().unwrap();
        assert_eq!(pulled.id,outgoing);
        assert!(pulled.sent_at_local.is_some());
        assert!(serde_json::to_value(&pulled).unwrap().get("sent_at_local").is_none());
        s.acknowledge("a",&a.session_token,outgoing).unwrap();
        let (page,_)=s.history_page("a",HistoryRequest::Latest,&[]).unwrap();
        let shown=page.iter().find(|r|r.id==outgoing).unwrap();
        assert!(shown.read);
        assert_eq!(shown.sent_at_local,pulled.sent_at_local);
        let final_time=timestamp(outgoing);
        drop(s);
        let s=Store::open(&path).unwrap();
        assert_eq!(s.0.lock().unwrap().query_row("SELECT sent_at FROM message_times WHERE message_id=?1",[outgoing],|r|r.get::<_,i64>(0)).unwrap(),final_time);
        assert!(s.history("a").unwrap().iter().find(|r|r.id==old_agent).unwrap().sent_at_local.is_none());
        {let db=s.0.lock().unwrap();db.execute("DELETE FROM messages WHERE id=?1",[incoming]).unwrap();assert_eq!(db.query_row("SELECT count(*) FROM message_times WHERE message_id=?1",[incoming],|r|r.get::<_,i64>(0)).unwrap(),0);}
        drop(s);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn ui_revision_is_o1_for_reads_and_tracks_writes_and_runtime() {
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let a=s.connect("revision","Revision",None).unwrap();
        let base=s.ui_revision();
        assert_eq!(s.ui_revision(),base);
        let _=s.agents().unwrap();
        let _=s.history("revision").unwrap();
        assert_eq!(s.ui_revision(),base,"read-only queries must keep the quiet token");
        let guard=s.begin_wait_until("revision",&a.session_token,Instant::now()+Duration::from_secs(30)).unwrap();
        assert_ne!(s.ui_revision(),base);
        let waiting=s.ui_revision();
        drop(guard);
        assert_ne!(s.ui_revision(),waiting);
        let after_wait=s.ui_revision();
        s.set_activity("revision",&a.session_token,"working","fixture",30_000).unwrap();
        assert_ne!(s.ui_revision(),after_wait);
        let after_activity=s.ui_revision();
        s.send_user("revision","new owner message").unwrap();
        assert_ne!(s.ui_revision(),after_activity);
    }
    #[test]
    fn routing() {
        let s = Store::open(Path::new(":memory:")).unwrap();
        let a = s.connect("a", "A", None).unwrap();
        let b = s.connect("b", "B", None).unwrap();
        assert!(s.connect("a", "Other", None).is_err());
        s.send_user("a", "old").unwrap();
        let y = s.send_user("a", "new").unwrap();
        assert_eq!(s.pull("a", &a.session_token, 0).unwrap().unwrap().id, y);
        assert!(s.pull("a", &a.session_token, y).unwrap().is_none());
        assert!(s.pull("b", &b.session_token, 0).unwrap().is_none());
        assert!(s.pull("a", &b.session_token, 0).is_err());
        let m = s.send_agent("a", &a.session_token, "status", "r1").unwrap();
        assert_eq!(
            m,
            s.send_agent("a", &a.session_token, "status", "r1").unwrap()
        );
        s.disconnect("a", &a.session_token).unwrap();
        assert!(s.pull("a", &a.session_token, 0).is_err());
        let a2 = s.connect("a", "A", Some(&a.resume_token)).unwrap();
        assert_ne!(a.session_token, a2.session_token);
        assert_eq!(s.history("a").unwrap().len(), 3);
        assert_eq!(s.agents().unwrap().len(), 2);
    }
}

#[path="store/image_store.rs"]
mod image_store;
