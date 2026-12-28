//! Explicit managed-chat payloads and assignment-scoped history.
use super::{
    pool_store::{check_assignment, check_runtime, ManagedWorkspace},
    *,
};
use serde::Deserialize;
use serde_json::{Value, json};

const DOCUMENT_BYTES: usize = 64 * 1024;
const PRIOR_CHAT_BYTES:usize=2048;

/// This projection exports visible message text only. Credentials and private
/// attachment metadata embedded in known handoff formats are never replayed.
fn prior_public_text(raw:&[u8],byte_limit:usize)->(String,bool) {
    let mut end=raw.len().min(byte_limit);
    while end<raw.len()&&raw[end]&0xc0==0x80{end-=1;}
    let source=String::from_utf8_lossy(&raw[..end]);
    let mut out=String::new();
    let mut altered=false;
    enum Hidden { Fence(u8,usize), PrivateKey }
    let mut hidden=None;
    for line in source.split_inclusive('\n') {
        let lower=line.to_ascii_lowercase();
        let lower=lower.trim();
        let fence=lower.as_bytes().first().copied().filter(|c|matches!(c,b'`'|b'~'))
            .map(|c|(c,lower.as_bytes().iter().take_while(|x|**x==c).count()));
        if let Some(block)=&hidden {
            let closed=match block{
                Hidden::Fence(c,n)=>fence.is_some_and(|(ch,len)|ch==*c&&len>=*n&&len==lower.len()),
                Hidden::PrivateKey=>lower.starts_with("-----end")&&lower.contains("private key-----"),
            };
            if closed{hidden=None;}
            continue;
        }
        let graphical=fence.filter(|(_,n)|*n>=3&&lower[*n..].trim_start().starts_with("agent-ui"));
        let pkey=lower.contains("-----begin")&&lower.contains("private key-----");
        if let Some((c,n))=graphical{hidden=Some(Hidden::Fence(c,n));}
        if pkey{hidden=Some(Hidden::PrivateKey);}
        let secret=lower.contains("authorization: bearer ")||lower.contains("ac_read_v1_")||
            lower.contains("owner_host_launch")||lower.contains("owner_host_read")||
            ["controller_token","runtime_token","session_token","host_read_token","setup_invitation",
             "change_invitation","invitation","owner_signature","signed_owner_receipt","private_key"].iter()
                .any(|key|lower.contains(&format!("\"{key}\""))||lower.starts_with(&format!("{key}:"))||
                    lower.starts_with(&format!("{key}=")));
        if hidden.is_some()||secret||lower.starts_with("local path:") {
            out.push_str(match hidden{
                Some(Hidden::Fence(..))=>"[interactive block omitted]",
                Some(Hidden::PrivateKey)|None=>"[private content omitted]",
            });
            if line.ends_with('\n'){out.push('\n');}
            altered=true;
            continue;
        }
        let length=out.len();
        out.extend(line.chars().filter(|c|!c.is_control()||matches!(c,'\n'|'\t')));
        altered|=out.len()-length!=line.len();
    }
    (out,altered)
}



// Return a canonical, bounded projection of published static scenes only.
// Historical action/resource handles, inline assets and executable bindings
// are deliberately ineligible; this result can never be used as task authority.
fn prior_static_visuals(raw:&[u8])->Vec<Value>{
    use crate::message_format::{Part,compile_visual};
    use agent_chat_presentation::ui_source::Source;
    const TYPES:&[&str]=&["document","section","text","rich_text","typography","row","column","grid","box",
        "metrics","bars","table","graphics","label","shape","group","rect","block","line","circle","curve","polyline","polygon"];
    fn safe(src:&Source)->bool{
        match src{
            Source::Text(text)=>{
                let lower=text.to_ascii_lowercase();
                !text.contains("{{")&&!lower.contains("://")&&!lower.contains("data:")
                    &&!lower.contains("private")&&!lower.contains("token")&&!lower.contains("secret")
                    &&!lower.contains("signature")&&!lower.contains("invitation")
                    &&!prior_public_text(text.as_bytes(),65536).1
            }
            Source::Array(items)=>items.iter().all(safe),
            Source::Object(fields)=>fields.iter().all(|(key,value)|match key.as_str(){
                "type"=>value.as_str().is_some_and(|kind|TYPES.contains(&kind)),
                "state"|"derived"|"datasets"|"components"|"local_state"|"collections"|
                "on_click"|"on_change"|"simulation"|"timeline"|"selection"|"events"|"actions"=>
                    matches!(value,Source::Object(o) if o.is_empty())||matches!(value,Source::Array(a) if a.is_empty())||matches!(value,Source::Null),
                "var"|"op"|"snapshot_id"|"before_message_id"|"after_message_id"|"url"|"href"|"src"|"path"=>false,
                _=>safe(value),
            }),
            _=>true,
        }
    }
    let Ok(text)=std::str::from_utf8(raw) else{return vec![]};
    let mut budget=32768;
    crate::message_format::parse(text).into_iter().filter_map(|part|{
        let Part::Visual{source,closed:true,top_level:true,..}=part else{return None};
        compile_visual(&source,true,true).ok()?;
        let source=crate::dsl::authoring_source(&source).ok()?;
        if !safe(&source){return None;}
        let size=source.encoded_size().ok()?;
        if size>budget{return None;}
        budget-=size;
        serde_json::to_value(source).ok()
    }).take(4).collect()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DocumentInfo {
    pub name: String,
    pub mime: String,
    pub size_bytes: usize,
    pub sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DocumentPayload {
    pub(crate) name: String,
    pub(crate) markdown: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct DeviceSignRequest {
    pub request_id: String,
    pub assignment_id: String,
    pub source_message_id: i64,
    pub expires_at: i64,
}

impl DocumentPayload {
    pub(super) fn info(&self) -> Result<DocumentInfo> {
        let n = &self.name;
        if n.len() > 128
            || !n.to_ascii_lowercase().ends_with(".md")
            || n.len() <= 3
            || n.starts_with(['.', ' '])
            || n.ends_with(['.', ' '])
            || n.contains(['/', '\\', ':', '<', '>', '|', '?', '*', '"'])
            || n.chars().any(|c| c.is_control())
            || self.markdown.is_empty()
            || self.markdown.len() > DOCUMENT_BYTES
            || self.markdown.as_bytes().contains(&0)
        {
            return Err("Attach a Markdown filename (no path) with 1 to 65536 UTF-8 bytes".into());
        }
        let stem = n
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        if matches!(
            stem.as_str(),
            "CON" | "NUL" | "AUX" | "PRN" | "CONIN$" | "CONOUT$"
        ) || ["COM", "LPT"].iter().any(|p| {
            stem.strip_prefix(p).is_some_and(|s| {
                matches!(
                    s,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        }) {
            return Err("Choose a regular Markdown filename".into());
        }
        let digest = ring::digest::digest(&ring::digest::SHA256, self.markdown.as_bytes());
        let sha256 = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        Ok(DocumentInfo {
            name: n.clone(),
            mime: "text/markdown".into(),
            size_bytes: self.markdown.len(),
            sha256,
        })
    }
}

impl Store {
    pub(super) fn init_harness(db: &Connection) -> Result<()> {
        db.execute_batch(
            "
           CREATE TABLE IF NOT EXISTS pool_chat_documents (
              message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
              info TEXT NOT NULL, object_digest TEXT NOT NULL CHECK(length(object_digest)=64)
           );
           CREATE TABLE IF NOT EXISTS pool_signed_patch_plans (
              operation_id INTEGER PRIMARY KEY REFERENCES proxy_calls(message_id) ON DELETE CASCADE,
              plan_hash TEXT NOT NULL
           );
           CREATE TABLE IF NOT EXISTS pool_project_write_policy (
              root TEXT PRIMARY KEY, forbid INTEGER NOT NULL CHECK(forbid IN (0,1)),
              epoch INTEGER NOT NULL CHECK(epoch>0)
           );
           CREATE TABLE IF NOT EXISTS pool_harness_migrations (name TEXT PRIMARY KEY);
           CREATE TABLE IF NOT EXISTS pool_hello_requests (
              assignment_id TEXT NOT NULL REFERENCES pool_assignments(id) ON DELETE CASCADE,
              request_id TEXT NOT NULL, chat TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
              owner_message_id INTEGER NOT NULL CHECK(owner_message_id>0),
              created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL, dismissed INTEGER NOT NULL DEFAULT 0,
              PRIMARY KEY(assignment_id,request_id)
           );
           CREATE INDEX IF NOT EXISTS pool_hello_request_chat ON pool_hello_requests(chat,created_at DESC);
           CREATE TABLE IF NOT EXISTS pool_operation_patches (
              operation_id INTEGER PRIMARY KEY REFERENCES proxy_calls(message_id) ON DELETE CASCADE,
              source_operation_id INTEGER NOT NULL CHECK(source_operation_id>0),
              patch_digest BLOB NOT NULL CHECK(length(patch_digest)=32),
              source_digest BLOB NOT NULL CHECK(length(source_digest)=32)
           );
           CREATE TABLE IF NOT EXISTS pool_code_replay_safe (
              operation_id INTEGER PRIMARY KEY REFERENCES proxy_calls(message_id) ON DELETE CASCADE
           );
           CREATE TABLE IF NOT EXISTS pool_proxy_owner_tasks (
              operation_id INTEGER PRIMARY KEY REFERENCES proxy_calls(message_id) ON DELETE CASCADE,
              owner_message_id INTEGER NOT NULL CHECK(owner_message_id>0)
           );
           CREATE TABLE IF NOT EXISTS pool_leader_chat (
              singleton INTEGER PRIMARY KEY CHECK(singleton=1),
              chat_id TEXT NOT NULL UNIQUE REFERENCES pool_chats(id) ON DELETE RESTRICT
           );
           CREATE TABLE IF NOT EXISTS pool_leader_advice (
              seq INTEGER PRIMARY KEY, run_id TEXT NOT NULL REFERENCES pool_runs(id),
              assignment_id TEXT NOT NULL REFERENCES pool_assignments(id), request_id TEXT NOT NULL,
              kind TEXT NOT NULL CHECK(kind IN ('budget','task_distribution')),
              detail TEXT NOT NULL, at INTEGER NOT NULL, UNIQUE(assignment_id,request_id)
           );
        ",
        )
        .map_err(err)?;
        // Absence of an old per-assignment read grant is not an explicit
        // prohibition. Only carry forward a desktop revoke whose own previous
        // allowance proves the exact still-selected root; later allowances win.
        db.execute_batch(
            "INSERT OR IGNORE INTO pool_project_write_policy(root,forbid,epoch)
               SELECT DISTINCT cp.root,1,1 FROM pool_events rev
               JOIN chat_projects cp ON cp.agent=rev.chat_id
               JOIN pool_events prior ON prior.id=(
                   SELECT max(p.id) FROM pool_events p WHERE p.assignment_id=rev.assignment_id
                   AND p.event='project_read.allowed' AND p.source='desktop' AND p.id<rev.id)
               WHERE rev.event='project_read.revoked' AND rev.source='desktop' AND cp.root=prior.detail
               AND NOT EXISTS(SELECT 1 FROM pool_events newer WHERE newer.id>rev.id
                   AND newer.event='project_read.allowed' AND newer.source='desktop' AND newer.detail=cp.root)
               AND NOT EXISTS(SELECT 1 FROM pool_harness_migrations WHERE name='managed-project-policy-v2');
             INSERT OR IGNORE INTO pool_harness_migrations(name) VALUES('managed-project-policy-v2');"
        ).map_err(err)
    }

    pub(super) fn project_write_policy(
        db:&Connection, root:&str,
    )->Result<(bool,i64)> {
        Ok(db.query_row("SELECT forbid,epoch FROM pool_project_write_policy WHERE root=?1",
            [root],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)?.unwrap_or((false,0)))
    }

    pub(super) fn managed_workspace_write_policy(
        db:&Connection, workspace:&ManagedWorkspace,
    )->Result<(bool,i64)>{
        if workspace.source=="selected_project" {
            return Self::project_write_policy(db,&workspace.root);
        }
        // A detached scope must never bypass a block by choosing a parent or
        // child of the blocked project. The monotone sum binds signed receipts
        // to every overlapping policy change, including an unblock.
        let root=Path::new(&workspace.root);
        let mut q=db.prepare("SELECT root,forbid,epoch FROM pool_project_write_policy").map_err(err)?;
        let rows=q.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,bool>(1)?,r.get::<_,i64>(2)?))).map_err(err)?;
        let mut forbid=false;
        let mut epoch=0i64;
        for row in rows {
            let (path,block,version)=row.map_err(err)?;
            let other=Path::new(&path);
            if crate::managed_path::path_contains(root,other)||crate::managed_path::path_contains(other,root) {
                forbid|=block;
                epoch=epoch.checked_add(version).ok_or("Working folder policy epoch overflow")?;
            }
        }
        Ok((forbid,epoch))
    }

    pub(crate) fn local_pool_project_write_forbidden(&self, chat:&str)->Result<bool> {
        self.require_pool_owner()?;
        let db=self.0.lock().unwrap();
        let root=Self::project_binding(&db,chat)?.ok_or("Select a project first")?;
        Ok(Self::project_write_policy(&db,&root)?.0)
    }

    pub(crate) fn set_pool_project_write_forbidden(
        &self, chat:&str, expected_root:&str, forbid:bool,
    )->Result<()> {
        self.require_pool_owner()?;
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction().map_err(err)?;
        Self::apply_project_write_policy_in(&tx,chat,expected_root,forbid)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }

    pub(super) fn apply_project_write_policy_in(db:&Connection,chat:&str,expected_root:&str,forbid:bool)->Result<()> {
        if !Self::is_pool_chat(db,chat)? || Self::project_binding(db,chat)?.as_deref()!=Some(expected_root) {
            return Err("Project changed; reopen its access settings".into());
        }
        let (old,_)=Self::project_write_policy(db,expected_root)?;
        if old==forbid {return Ok(());}
        db.execute("INSERT INTO pool_project_write_policy(root,forbid,epoch) VALUES(?1,?2,1)
             ON CONFLICT(root) DO UPDATE SET forbid=excluded.forbid,epoch=pool_project_write_policy.epoch+1",
            params![expected_root,forbid]).map_err(err)?;
        if forbid {Self::cancel_managed_writes(db,Some(expected_root),"Project writes forbidden by the owner")?;}
        Self::audit(db,chat,if forbid{"project.write_blocked"}else{"project.write_unblocked"},
            None,None,"owner_project_policy")?;
        Ok(())
    }

    pub(super) fn cancel_managed_writes(
        db:&Connection, root:Option<&str>, reason:&str,
    )->Result<()> {
        let rows={
            let mut q=db.prepare("SELECT p.message_id,m.text FROM proxy_calls p JOIN messages m ON m.id=p.message_id
              JOIN pool_message_origin o ON o.message_id=m.id AND o.source='managed_proxy'
              WHERE p.status IN ('pending','queued','running')
                AND (?1 IS NULL OR CASE WHEN json_valid(m.text) THEN json_extract(m.text,'$.root')=?1
                    OR json_extract(m.text,'$.operation.tool.name') IN ('lsp','dap') ELSE 0 END)").map_err(err)?;
            q.query_map([root],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?)))
                .map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?
        };
        for (mid,raw) in rows {
            let mut call:crate::local_tool::Call=from_json(&raw)?;
            if call.operation.read_only() {continue;}
            if let Some(blocked)=root
                && call.root!=blocked {
                // A detached LSP host effect has a signed *base* directory
                // and a distinct admitted target. Only that LSP target's
                // exact overlap broadens this cancellation, not generic ops.
                let crate::local_tool::Operation::Coding{tool:crate::coding::Tool::Lsp{project:Some(project),..}|crate::coding::Tool::Dap{project:Some(project),..}}=&call.operation else{continue};
                let target=Path::new(project);
                let blocked=Path::new(blocked);
                if !crate::managed_path::path_contains(target,blocked)&&!crate::managed_path::path_contains(blocked,target){continue;}
            }
            if call.status=="running" {
                // In-flight checkpoint executor rechecks before every effect.
                // Keep its actual receipt, including any earlier applied prefix.
                call.cancel_requested=true;
            }else{
                call.status="cancelled".into();
                call.stderr=reason.into();
                Self::finish_managed_proxy(db,mid,&call.status)?;
            }
            Self::set_proxy(db,mid,&call)?;
        }
        Ok(())
    }


    pub(crate) fn request_managed_owner_authorization(
        &self,run:&str,token:&str,assignment:&str,request_id:&str,mid:i64,
    )->Result<Value>{
        if Uuid::parse_str(request_id).is_err(){return Err("Use a unique request UUID".into());}
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction().map_err(err)?;
        let r=check_runtime(&tx,run,token)?;
        let a=check_assignment(&tx,&r,assignment)?;
        Self::check_pool_outbound(&tx,&a.chat_id,Some(assignment))?;
        let scope=Self::owner_message_scope_for_route(&tx,&a.chat_id,run,assignment,mid)?
            .ok_or("No such owner message for this assignment")?;
        if let Some((old,expires,dismissed))=tx.query_row(
            "SELECT owner_message_id,expires_at,dismissed FROM pool_hello_requests WHERE assignment_id=?1 AND request_id=?2",
            params![assignment,request_id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,bool>(2)?))
        ).optional().map_err(err)?{
            if old!=mid{return Err("Authorization request_id collision".into());}
            let status=if dismissed{"dismissed"}else if expires<=approval::now() as i64{"expired"}
                else if Self::latest_managed_owner_message(&tx,assignment)?!=Some(mid){"superseded"}
                else{"pending_owner"};
            tx.commit().map_err(err)?;
            return Ok(json!({"status":status,"request_id":request_id,"expires_at":expires,"authorization_changed":false}));
        }
        if Self::latest_managed_owner_message(&tx,assignment)?!=Some(mid) {
            return Err("An authorization request must refer to the current conversation message".into());
        }
        let now=approval::now();
        if let Some((epoch,_))=super::pool_store::current_device_lease(&tx)?
            && self.3.signing.lock().unwrap().device_receipt(&epoch,assignment,mid,now)
                .is_some_and(|receipt|receipt.body.scope==scope) {
            return Ok(json!({"status":"already_signed","authorization_changed":false}));
        }
        let rate_limited:bool=tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pool_hello_requests WHERE
             created_at>unixepoch()-30 OR (assignment_id=?1 AND created_at>unixepoch()-180))",
            [assignment],|r|r.get(0),
        ).map_err(err)?;
        if rate_limited{return Err("An authorization request was already shown recently".into());}
        let expires=now as i64+180;
        tx.execute("DELETE FROM pool_hello_requests WHERE expires_at<unixepoch()-3600",[]).map_err(err)?;
        tx.execute("INSERT INTO pool_hello_requests(assignment_id,request_id,chat,owner_message_id,created_at,expires_at)
              VALUES(?1,?2,?3,?4,unixepoch(),?5)",params![assignment,request_id,a.chat_id,mid,expires]).map_err(err)?;
        Self::audit(&tx,&a.chat_id,"owner_authorization.requested",Some(mid),Some(scope.revision),"managed_authentication_request")?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(json!({"status":"pending_owner","request_id":request_id,"expires_at":expires,"authorization_changed":false}))
    }

    pub(crate) fn local_managed_sign_request(&self,chat:&str)->Result<Option<DeviceSignRequest>>{
        let db=self.0.lock().unwrap();
        let request=db.query_row("SELECT b.request_id,b.assignment_id,b.owner_message_id,b.expires_at
              FROM pool_hello_requests b JOIN pool_assignments a ON a.id=b.assignment_id
              JOIN pool_runs r ON r.id=a.run_id WHERE b.chat=?1 AND b.dismissed=0
               AND a.ended_at IS NULL AND r.phase='connected' AND r.lease_expires_at>unixepoch()
               AND b.expires_at>unixepoch() ORDER BY b.created_at DESC LIMIT 1",
              [chat],|r|Ok(DeviceSignRequest{request_id:r.get(0)?,assignment_id:r.get(1)?,
                 source_message_id:r.get(2)?,expires_at:r.get(3)?}),
        ).optional().map_err(err)?;
        let Some(request)=request else{return Ok(None);};
        if Self::latest_managed_owner_message(&db,&request.assignment_id)?!=Some(request.source_message_id) {
            return Ok(None);
        }
        Ok(Some(request))
    }

    pub(crate) fn dismiss_managed_sign_request(&self,chat:&str,request:&DeviceSignRequest)->Result<()> {
        self.require_pool_owner()?;
        let db=self.0.lock().unwrap();
        db.execute("UPDATE pool_hello_requests SET dismissed=1
            WHERE chat=?1 AND assignment_id=?2 AND request_id=?3",
            params![chat,request.assignment_id,request.request_id]).map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }

    pub(super) fn persist_pool_document(
        db: &Connection,
        _chat: &str,
        mid: i64,
        payload: Option<&DocumentPayload>,
        idempotent_reply: bool,
    ) -> Result<()> {
        let prior = db
            .query_row(
                "SELECT info,object_digest FROM pool_chat_documents WHERE message_id=?1",
                [mid],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()
            .map_err(err)?;
        let info = payload.map(DocumentPayload::info).transpose()?;
        if idempotent_reply {
            match (payload, info, prior) {
                (None, None, None) => return Ok(()),
                (Some(p), Some(i), Some((stored, digest)))
                    if i == from_json::<DocumentInfo>(&stored)?
                        && digest==i.sha256
                        && p.markdown.as_bytes() == Self::read_owned_artifact_object(db,&digest,DOCUMENT_BYTES)? =>
                {
                    return Ok(());
                }
                _ => return Err("request_id collision (Markdown attachment)".into()),
            }
        }
        let (Some(payload), Some(info)) = (payload, info) else {
            return Ok(());
        };
        let digest=Self::put_owned_artifact_object(db,payload.markdown.as_bytes())?;
        if digest!=info.sha256{return Err("Invalid Markdown attachment metadata".into());}
        db.execute(
            "INSERT INTO pool_chat_documents(message_id,info,object_digest) VALUES(?1,?2,?3)",
            params![mid, super::json(&info)?, digest],
        ).map_err(err)?;
        Ok(())
    }

    pub(super) fn pool_leader_chat_id(db: &Connection) -> Result<Option<String>> {
        db.query_row(
            "SELECT chat_id FROM pool_leader_chat WHERE singleton=1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)
    }

    pub(super) fn ensure_pool_leader_chat(db: &Connection) -> Result<String> {
        if let Some(id) = Self::pool_leader_chat_id(db)? {
            return Ok(id);
        }
        let id = format!("chat-{}", Uuid::new_v4().simple());
        db.execute(
            "INSERT INTO agents(id,name,resume) VALUES(?1,'Leader',?2)",
            params![id, secret()],
        )
        .map_err(err)?;
        db.execute("INSERT INTO pool_chats(id,is_main) VALUES(?1,0)", [&id])
            .map_err(err)?;
        db.execute("INSERT INTO pool_leader_chat VALUES(1,?1)", [&id])
            .map_err(err)?;
        Ok(id)
    }

    /// The owner may export bytes already present in the selected visible conversation;
    /// this is not an agent path or a filesystem read grant.
    #[cfg(feature = "desktop")]
    pub(crate) fn desktop_pool_document(
        &self,
        chat: &str,
        mid: i64,
    ) -> Result<(DocumentInfo, Vec<u8>)> {
        self.require_pool_owner()?;
        let db = self.0.lock().unwrap();
        let data = db
            .query_row(
                "SELECT d.info,d.object_digest FROM pool_chat_documents d
             JOIN messages m ON m.id=d.message_id JOIN pool_message_origin o ON o.message_id=m.id
             WHERE m.id=?1 AND m.agent=?2 AND m.role='agent' AND o.source='managed_mcp'",
                params![mid, chat],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()
            .map_err(err)?
            .ok_or("Markdown attachment does not belong to this conversation")?;
        Self::read_legacy_document_object(&db,&data.0,&data.1)
    }

    fn read_legacy_document_object(db:&Connection,raw_info:&str,digest:&str)->Result<(DocumentInfo,Vec<u8>)>{
        let info:DocumentInfo=from_json(raw_info)?;
        if info.sha256!=digest||info.size_bytes>DOCUMENT_BYTES{return Err("Invalid stored Markdown metadata".into());}
        let bytes=Self::read_owned_artifact_object(db,digest,DOCUMENT_BYTES)?;
        if bytes.len()!=info.size_bytes{return Err("Invalid stored Markdown size".into());}
        Ok((info,bytes))
    }

    pub(crate) fn managed_conversation(
        &self,
        run: &str,
        token: &str,
        assignment: &str,
        before: Option<i64>,
        limit: usize,
    ) -> Result<Value> {
        if !(1..=16).contains(&limit) || before.is_some_and(|p| p < 1) {
            return Err("Use a positive before_id and a page size from 1 to 16".into());
        }
        let db = self.0.lock().unwrap();
        let r = check_runtime(&db, run, token)?;
        let a = check_assignment(&db, &r, assignment)?;
        let mut q=db.prepare(
            "SELECT m.id,CASE WHEN o.source='dot' THEN 'dot' ELSE m.role END,m.text,
               CASE WHEN o.source='dot' THEN 'dot' ELSE coalesce(k.kind,'final') END,d.info,coalesce(ar.acknowledged,0)
             FROM messages m LEFT JOIN pool_message_origin o ON o.message_id=m.id
             LEFT JOIN message_kinds k ON k.message_id=m.id
             LEFT JOIN pool_chat_documents d ON d.message_id=m.id
             LEFT JOIN agent_receipts ar ON ar.message_id=m.id
             WHERE m.agent=?1 AND m.id<?3
               AND ((m.role='user' AND coalesce(o.source,'')<>'dot' AND EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.assignment_id=?4 AND b.message_id=m.id)) OR (m.role='agent' AND m.id>?2 AND o.assignment_id=?4))
             ORDER BY m.id DESC LIMIT ?5"
        ).map_err(err)?;
        let rows = q
            .query_map(
                params![
                    a.chat_id,
                    a.after_id,
                    before.unwrap_or(i64::MAX),
                    a.id,
                    (limit + 1) as i64
                ],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, bool>(5)?,
                    ))
                },
            )
            .map_err(err)?;
        let mut page = Vec::new();
        let mut bytes = 0;
        let mut more = false;
        let mut cursor = None;
        for row in rows {
            let (id, role, text, kind, document, acknowledged) = row.map_err(err)?;
            let document = document
                .as_deref()
                .map(from_json::<DocumentInfo>)
                .transpose()?;
            let entry = json!({"id":id,"role":role,"text":text,"kind":kind,
                             "document":document,"acknowledged":acknowledged});
            let n = entry.to_string().len();
            if page.len() == limit || (!page.is_empty() && bytes + n > 192 * 1024) {
                more = true;
                break;
            }
            page.push(entry);
            bytes += n;
            cursor = Some(id);
        }
        Ok(
            json!({"assignment_id":a.id,"chat_id":a.chat_id,"messages":page,
           "next_before_id":if more {cursor}else{None},"has_more":more,
           "history_before_assignment_hidden":true,"conveys_authorization":false,"affects_delivery_receipts":false}),
        )
    }

    /// Prior same-chat public context is distinct from the current assignment
    /// transcript, inbox receipts, author signatures, and operation history.
    pub(crate) fn managed_prior_chat_history(
        &self,run:&str,token:&str,assignment:&str,before:Option<i64>,limit:Option<usize>,exact:Option<i64>,include_visuals:bool,include_document:bool,
    )->Result<Value> {
        self.require_app_running()?;
        let limit=limit.unwrap_or(8);
        if !(1..=16).contains(&limit)||before.is_some_and(|id|id<1) {
            return Err("Use a positive before_id and a page size from 1 to 16".into());
        }
        let db=self.0.lock().unwrap();
        let runtime=check_runtime(&db,run,token)?;
        let a=check_assignment(&db,&runtime,assignment)?;
        if runtime.role!=crate::pool::WORKER {
            return Err("Worker prior history requires an active Worker assignment".into());
        }
        Self::check_pool_outbound(&db,&a.chat_id,Some(&a.id))?;
        let mid=Self::latest_managed_owner_message(&db,&a.id)?
            .ok_or("Read and acknowledge the current instruction first")?;
        let read=db.query_row("SELECT EXISTS(
            SELECT 1 FROM pool_effective_owner_routes o JOIN agent_receipts r ON r.message_id=o.message_id
             WHERE o.message_id=?1 AND o.assignment_id=?2 AND o.run_id=?3 AND r.acknowledged=1
               AND NOT EXISTS(SELECT 1 FROM pool_task_leases t WHERE t.assignment_id=o.assignment_id
                 AND t.finished_through>=o.message_id))",params![mid,a.id,run],|r|r.get::<_,bool>(0)).map_err(err)?;
        if !read {return Err("Read and acknowledge the current instruction first".into());}
        let byte_limit=if exact.is_some(){65536}else{PRIOR_CHAT_BYTES};
        let mut stmt=db.prepare("SELECT m.id,m.role,substr(CAST(m.text AS BLOB),1,?5),k.kind,o.source,
                 length(CAST(m.text AS BLOB))>?6
          FROM messages m LEFT JOIN pool_message_origin o ON o.message_id=m.id
            LEFT JOIN message_kinds k ON k.message_id=m.id LEFT JOIN inbox_entries e ON e.message_id=m.id
          WHERE m.agent=?1 AND m.id<=?2 AND m.id<?3 AND (?7 IS NULL OR m.id=?7) AND m.role IN ('user','agent')
            AND (e.kind IS NULL OR e.kind IN ('message','dot'))
            AND NOT EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.assignment_id=?8 AND b.message_id=m.id)
            AND NOT EXISTS(SELECT 1 FROM message_images i WHERE i.message_id=m.id)
          ORDER BY m.id DESC LIMIT ?4").map_err(err)?;
        let mut rows=stmt.query(params![a.chat_id,a.after_id,before.unwrap_or(i64::MAX),(limit+1) as i64,
            (byte_limit+4) as i64,byte_limit as i64,exact,a.id]).map_err(err)?;
        let mut messages=Vec::new();
        let mut cursor=None;
        let mut more=false;
        while let Some(row)=rows.next().map_err(err)? {
            if messages.len()==limit{more=true;break;}
            let id=row.get::<_,i64>(0).map_err(err)?;
            let role=row.get::<_,String>(1).map_err(err)?;
            let raw=row.get::<_,Vec<u8>>(2).map_err(err)?;
            let kind=row.get::<_,Option<String>>(3).map_err(err)?;
            let source=row.get::<_,Option<String>>(4).map_err(err)?;
            let cropped=row.get::<_,bool>(5).map_err(err)?;
            let (text,trimmed)=prior_public_text(&raw,byte_limit);
            let author=if source.as_deref()==Some("dot"){"dot"}else if role=="user"{"owner"}else{"agent"};
            let published=exact.is_some()&&!cropped&&role=="agent"&&source.as_deref()==Some("managed_mcp")
                &&kind.as_deref()==Some("final")&&!text.contains("[private content omitted]");
            let document=if include_document&&published {
                let content:Option<(String,String)>=db.query_row(
                    "SELECT info,object_digest FROM pool_chat_documents WHERE message_id=?1",
                    [id],|r|Ok((r.get(0)?,r.get(1)?)))
                    .optional().map_err(err)?;
                content.and_then(|(info,digest)|{
                    let (meta,bytes)=Self::read_legacy_document_object(&db,&info,&digest).ok()?;
                    let exact=std::str::from_utf8(&bytes).ok()?;
                    let (public,redacted)=prior_public_text(exact.as_bytes(),DOCUMENT_BYTES);
                    if redacted||public!=exact{return None;}
                    Some(json!({"info":meta,"markdown":public}))
                })
            }else{None};
            messages.push(json!({"id":id,"author":author,
              "kind":if kind.as_deref()==Some("intermediate"){"intermediate"}else{"message"},
              "text":text,
              "truncated":cropped,"filtered":trimmed,"authority":"context_only",
              "document":document,"static_visuals":if include_visuals&&published{prior_static_visuals(&raw)}else{Vec::new()}}));
            cursor=Some(id);
        }
        Ok(json!({"view":"prior_public_chat_context","chat_id":a.chat_id,"assignment_id":a.id,
            "messages":messages,"next_before_id":if more{cursor}else{None},"has_more":more,
            "conveys_authorization":false,"affects_delivery_receipts":false}))
    }
    pub(crate) fn verify_pool_leader_assignment(
        &self,
        run: &str,
        token: &str,
        assignment: &str,
    ) -> Result<()> {
        let db = self.0.lock().unwrap();
        let r = check_runtime(&db, run, token)?;
        let a = check_assignment(&db, &r, assignment)?;
        if r.role != crate::pool::LEADER
            || Self::pool_leader_chat_id(&db)?.as_deref() != Some(&a.chat_id)
        {
            return Err("The designated Leader assignment is required".into());
        }
        Ok(())
    }

    pub(crate) fn propose_pool_allocation(
        &self,
        run: &str,
        token: &str,
        assignment: &str,
        key: &str,
        kind: &str,
        detail: &str,
    ) -> Result<Value> {
        if Uuid::parse_str(key).is_err()
            || !matches!(kind, "budget" | "task_distribution")
            || detail.trim().is_empty()
            || detail.len() > 2048
            || detail.contains('\0')
        {
            return Err(
                "Use a unique request UUID, an advisory proposal type and up to 2048 bytes".into(),
            );
        }
        let mut conn = self.0.lock().unwrap();
        let db = conn.transaction().map_err(err)?;
        let r = check_runtime(&db, run, token)?;
        let a = check_assignment(&db, &r, assignment)?;
        if r.role != crate::pool::LEADER
            || Self::pool_leader_chat_id(&db)?.as_deref() != Some(&a.chat_id)
        {
            return Err("The designated Leader assignment is required".into());
        }
        let prior=db.query_row("SELECT seq,kind,detail FROM pool_leader_advice WHERE assignment_id=?1 AND request_id=?2",
            params![assignment,key],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))
        ).optional().map_err(err)?;
        let seq = if let Some((seq, k, d)) = prior {
            if k != kind || d != detail {
                return Err("Advisory proposal request_id collision".into());
            }
            seq
        } else {
            let count: i64 = db
                .query_row(
                    "SELECT count(*) FROM pool_leader_advice WHERE assignment_id=?1",
                    [assignment],
                    |r| r.get(0),
                )
                .map_err(err)?;
            if count >= 64 {
                return Err("Leader advice budget for this assignment reached".into());
            }
            db.execute(
                "INSERT INTO pool_leader_advice(run_id,assignment_id,request_id,kind,detail,at)
                      VALUES(?1,?2,?3,?4,?5,unixepoch())",
                params![run, assignment, key, kind, detail],
            )
            .map_err(err)?;
            db.last_insert_rowid()
        };
        db.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(json!({"seq":seq,"advisory_only":true,"control_request_created":false}))
    }
    pub(super) fn pool_signed_patch_hash(db:&Connection,mid:i64)->Result<Option<String>> {
        db.query_row("SELECT plan_hash FROM pool_signed_patch_plans WHERE operation_id=?1",
            [mid],|r|r.get(0)).optional().map_err(err)
    }
    /// Explicit debug launch only. A fixture credential can never open a real database
    /// or grant a directory besides its freshly created fixture workspace.
    #[cfg(all(debug_assertions, feature = "desktop", windows))]
    pub(crate) fn configure_harness_fixture(
        &self,
        root: std::path::PathBuf,
        writer_chat: String,
        synthetic_identity: bool,
    ) -> Result<()> {
        self.require_pool_owner()?;
        let file: String = self
            .0
            .lock()
            .unwrap()
            .query_row(
                "SELECT file FROM pragma_database_list WHERE name='main'",
                [],
                |r| r.get(0),
            )
            .map_err(err)?;
        if !file.is_empty() || crate::project_context::canonical_directory(&root)? != root {
            return Err("Harness fixture requires a memory database and verified workspace".into());
        }
        self.3
            .harness
            .set((root, writer_chat, synthetic_identity))
            .map_err(|_| "Harness fixture is already configured")?;
        if !synthetic_identity {
            return Ok(());
        }

        use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};
        let rng = ring::rand::SystemRandom::new();
        let k = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng)
            .map_err(|_| "Fixture key generation failed")?;
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, k.as_ref(), &rng)
            .map_err(|_| "Fixture key unreadable")?;
        let pin = Pin {
            device_id: self.device_id().into(),
            credential_id: approval::b64(b"agent-chat-debug-fixture"),
            public_key: approval::b64(key.public_key().as_ref()),
        };
        self.install_pin(&pin)?;
        // This is a signed test assertion from an ephemeral test key, not Windows Hello
        // or a persisted credential from the machine. The workspace fence above is mandatory.
        let (_, challenge) = self.begin_pool_device_challenge_for(900)?;
        let client = approval::client_data("webauthn.get", &challenge.challenge()?);
        let mut data = approval::hash(approval::RP_ID.as_bytes()).to_vec();
        data.extend([5, 0, 0, 0, 0]);
        let mut signed = data.clone();
        signed.extend(approval::hash(&client));
        let signature = key
            .sign(&rng, &signed)
            .map_err(|_| "Fixture signature failed")?;
        let assertion = approval::Assertion {
            credential_id: pin.credential_id,
            authenticator_data: approval::b64(&data),
            client_data_json: approval::b64(&client),
            signature: approval::b64(signature.as_ref()),
        };
        self.complete_pool_device_challenge(&challenge, &assertion)
    }
}


#[cfg(test)]
mod prior_chat_tests {
    use super::*;

    #[test]
    fn published_visual_projection_only_returns_static_source(){
        let plain=crate::message_format::frame_jsx_flow("ui;<Document><Graphics width={340} height={180}><SceneBlock at={[10,10]} size={[140,32]}>Public label</SceneBlock></Graphics></Document>").unwrap();
        assert_eq!(prior_static_visuals(plain.as_bytes()).len(),1);
        let dynamic=crate::message_format::frame_jsx_flow("state show=true;<Document><Graphics width={340} height={180}><SceneBlock at={[10,10]} size={[140,32]} visible={show}>Conditional label</SceneBlock></Graphics></Document>").unwrap();
        assert!(prior_static_visuals(dynamic.as_bytes()).is_empty());
        let marked=crate::message_format::frame_jsx_flow("ui;<Document><Text>Private test marker</Text></Document>").unwrap();
        assert!(prior_static_visuals(marked.as_bytes()).is_empty());
    }
    #[test]
    fn history_projection_uses_distinct_complete_block_delimiters(){
        let text=concat!("first\n", "````agent-ui jsx-flow-v1\n", "```text\n",
            "visual contents\n", "```\n", "````\n", "last\n");
        let (shown,filtered)=prior_public_text(text.as_bytes(),PRIOR_CHAT_BYTES);
        assert!(filtered);
        assert_eq!(shown,"first\n[interactive block omitted]\nlast\n");
        let (shown,filtered)=prior_public_text(b"first\n-----BEGIN PRIVATE KEY-----\nplaceholder\n-----END PRIVATE KEY-----\nlast",PRIOR_CHAT_BYTES);
        assert!(filtered);
        assert_eq!(shown,"first\n[private content omitted]\nlast");
    }

    #[test]
    fn managed_prior_history_requires_current_ack_and_never_promotes_old_authority() {
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=s.create_pool_chat("Synthetic chat",true).unwrap();
        let foreign=s.create_pool_chat("Other synthetic chat",false).unwrap();
        let run=uuid::Uuid::new_v4().to_string();
        let (first,last)={
            let db=s.0.lock().unwrap();
            let seed=|chat:&str,role:&str,key:&str,text:&str|{
                db.execute("INSERT INTO messages(agent,role,request_id,text) VALUES(?1,?2,?3,?4)",
                    params![chat,role,key,text]).unwrap();
                db.last_insert_rowid()
            };
            let first=seed(&chat,"user","old-owner","Earlier ordinary question.");
            seed(&chat,"tool","old-tool","Fixture tool data");
            seed(&foreign,"agent","outside","Cross-chat canary");
            let notice=seed(&chat,"user","past-notice","Fixture private authorization");
            db.execute("UPDATE inbox_entries SET kind='permission_decision' WHERE message_id=?1",[notice]).unwrap();
            let last=seed(&chat,"agent","old-reply",&format!("Public reply\nruntime_token: synthetic secret\n{}\nEnd of long public note","a".repeat(3000)));
            (first,last)
        };
        s.queue_pool_launch(&run,Some(&chat),None,"gpt-6.2-sol","worker",20).unwrap();
        let handoff=s.pool_handoff(&run).unwrap();
        let invitation=handoff["invitation"].as_str().unwrap();
        let connection=s.connect_pool_runtime_with_consent(&run,invitation,"worker").unwrap();
        let auth=&connection.runtime_token;
        assert!(connection.assignment.is_none());
        assert!(s.managed_prior_chat_history(&run,auth,"not-assigned",None,None,None,false,false).is_err(),"an idle reserved Worker cannot read history");
        let assignment=s.assign_pool_runtime(&run,&chat).unwrap();
        let prior=|b,limit|s.managed_prior_chat_history(&run,auth,&assignment.id,b,limit,None,false,false);
        assert!(prior(None,None).is_err(),"assignment without an active task cannot read history");
        let sender=|text|s.send_user_composed_to(&chat,Some(&assignment.id),text,&[],None).unwrap();
        let now=sender("Current exact task");
        assert!(prior(None,None).is_err());
        s.managed_inbox(&run,auth,&assignment.id).unwrap();
        assert!(prior(None,None).is_err(),"delivery is not an ACK");
        s.ack_managed_message(&run,auth,&assignment.id,now).unwrap();
        assert!(s.managed_prior_chat_history(&run,"wrong",&assignment.id,None,None,None,false,false).is_err());
        assert!(s.managed_prior_chat_history(&run,auth,"other-assignment",None,None,None,false,false).is_err());
        let next=prior(None,Some(1)).unwrap();
        assert_eq!(next["messages"][0]["id"],last);
        assert_eq!(next["next_before_id"],last);
        assert_eq!(next["conveys_authorization"],false);
        assert_eq!(next["affects_delivery_receipts"],false);
        assert_eq!(next["messages"][0]["filtered"],true);
        assert_eq!(next["messages"][0]["truncated"],true);
        let all=prior(None,None).unwrap().to_string();
        assert!(all.contains("Earlier ordinary question"));
        assert!(!all.contains("synthetic secret")&&!all.contains("Current exact task")
            &&!all.contains("Fixture tool data")&&!all.contains("Cross-chat canary")&&!all.contains("Fixture private authorization"));
        let exact=|id|s.managed_prior_chat_history(&run,auth,&assignment.id,None,Some(1),Some(id),false,false).unwrap();
        assert_eq!(exact(last)["messages"][0]["id"],last);
        assert!(exact(last)["messages"][0]["text"].as_str().unwrap().ends_with("End of long public note"));
        assert!(!exact(last).to_string().contains("synthetic secret"));
        assert!(exact(now)["messages"].as_array().unwrap().is_empty());
        let tail=prior(Some(last),Some(1)).unwrap();
        assert_eq!(tail["messages"][0]["id"],first);
        assert_eq!(tail["has_more"],false);
        assert_eq!(prior(Some(i64::MAX),None).unwrap()["messages"].as_array().unwrap().len(),2);
        let steer=sender("New exact task revision");
        assert!(prior(None,None).is_err(),"unacknowledged steering prevents another read");
        s.managed_inbox(&run,auth,&assignment.id).unwrap();
        s.ack_managed_message(&run,auth,&assignment.id,steer).unwrap();
        assert!(prior(None,None).is_ok());
    }
}
