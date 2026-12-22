//! Proof-of-possession enrollment for one owner-approved Agent Chat route.
use super::{Connection,OptionalExtension,Result,Store,err,params};
use serde::Serialize;
use serde_json::{Value,json};
use std::sync::Mutex;

const CHALLENGE_TTL:i64=120;
const REQUEST_TTL:i64=300;
const GRANT_TTL:i64=3600;
const SIGNATURE_WINDOW:i64=45;
const INVALID:&str="Invalid or expired Dot access proof";
// Do not take this while holding the SQLite mutex. Serializes approval/revoke
// against the full effect while allowing that effect to use normal Store APIs.
static EFFECT_GATE:Mutex<()>=Mutex::new(());

#[derive(Clone,Debug,Serialize,PartialEq,Eq)]
pub(crate) struct ControllerAccessScope{
    pub(crate) grant_id:String,
    pub(crate) chat_id:Option<String>,
    pub(crate) workspace_root:Option<String>,
    pub(crate) public_key:String,
    pub(crate) expires_at:i64,
}

fn now()->i64{crate::approval::now() as i64}
fn canonical_key(value:&str)->Result<Vec<u8>>{
    if value.len()!=43{return Err(INVALID.into());}
    let bytes=crate::approval::decode(value).map_err(|_|INVALID)?;
    if bytes.len()!=32||crate::approval::b64(&bytes)!=value{return Err(INVALID.into());}
    Ok(bytes)
}
fn verify(key:&str,encoded:&str,payload:&[u8])->Result<()>{
    let key=canonical_key(key)?;
    if encoded.len()!=86{return Err(INVALID.into());}
    let sig=crate::approval::decode(encoded).map_err(|_|INVALID)?;
    if sig.len()!=64||crate::approval::b64(&sig)!=encoded{return Err(INVALID.into());}
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519,key)
        .verify(payload,&sig).map_err(|_|INVALID.into())
}
fn valid_id(id:&str)->bool{
    uuid::Uuid::parse_str(id).is_ok_and(|parsed|parsed.to_string()==id)
}
fn valid_nonce(nonce:&str)->bool{
    (22..=128).contains(&nonce.len())&&nonce.bytes().all(|c|c.is_ascii_alphanumeric()||matches!(c,b'-'|b'_'))
}

fn encode_canonical(value:&Value,out:&mut Vec<u8>,depth:usize)->Result<()>{
    if depth>16 || out.len()>65_536{return Err("Dot access proof exceeds canonical input limits".into());}
    match value{
        Value::Object(object)=>{
            out.push(b'{');
            let mut keys=object.keys().collect::<Vec<_>>();
            keys.sort_unstable();
            for (index,key) in keys.into_iter().enumerate(){
                if index!=0{out.push(b',');}
                serde_json::to_writer(&mut *out,key).map_err(|_|"Invalid canonical object key")?;
                out.push(b':');
                encode_canonical(&object[key],out,depth+1)?;
            }
            out.push(b'}');
        }
        Value::Array(array)=>{
            out.push(b'[');
            for (index,entry) in array.iter().enumerate(){
                if index!=0{out.push(b',');}
                encode_canonical(entry,out,depth+1)?;
            }
            out.push(b']');
        }
        Value::Number(number) if !number.is_i64()&&!number.is_u64()=>{
            return Err("Dot access calls sign only integer JSON numbers".into());
        }
        primitive=>serde_json::to_writer(out,primitive).map_err(|_|"Invalid canonical field")?,
    }
    Ok(())
}
fn canonical(value:&Value)->Result<Vec<u8>>{
    let mut result=Vec::new();
    encode_canonical(value,&mut result,0)?;
    if result.len()>65_536 {return Err("Dot access proof exceeds canonical byte limit".into());}
    Ok(result)
}
pub(crate) fn controller_action_bytes(device_id:&str,audience:&str,authority_id:&str,issued_at:i64,nonce:&str,action:&str,parameters:&Value)->Result<Vec<u8>>{
    if !valid_id(authority_id)||!valid_nonce(nonce)||action.is_empty()||action.len()>48||
            !action.bytes().all(|c|c.is_ascii_lowercase()||c==b'_')||!parameters.is_object(){
        return Err(INVALID.into());
    }
    canonical(&json!({"action":action,"audience":audience,"authority_id":authority_id,"device_id":device_id,"issued_at":issued_at,"nonce":nonce,
        "parameters":parameters,"purpose":"agent-chat/dot-access-action/v1"}))
}
fn challenge_bytes(device:&str,audience:&str,request_id:&str,public_key:&str,challenge:&str,expires_at:i64)->Result<Vec<u8>>{
    canonical(&json!({"purpose":"agent-chat/dot-access-enroll/v1","device_id":device,"audience":audience,
        "request_id":request_id,"public_key":public_key,"challenge":challenge,"expires_at":expires_at}))
}

fn consume_proof(db:&Connection,device:&str,audience:&str,key:&str,id:&str,issued_at:i64,nonce:&str,action:&str,parameters:&Value,sig:&str)->Result<()>{
    let t=now();
    if issued_at<t-SIGNATURE_WINDOW||issued_at>t+SIGNATURE_WINDOW{return Err(INVALID.into());}
    let proof=controller_action_bytes(device,audience,id,issued_at,nonce,action,parameters)?;
    verify(key,sig,&proof)?;
    db.execute("DELETE FROM pool_dot_access_nonces WHERE expires_at<=?1",[t]).map_err(err)?;
    let changed=db.execute("INSERT OR IGNORE INTO pool_dot_access_nonces(authority_id,nonce,expires_at)
        VALUES(?1,?2,?3)",params![id,nonce,issued_at+SIGNATURE_WINDOW+1]).map_err(err)?;
    if changed!=1{return Err("Dot access proof has already been used".into());}
    Ok(())
}

impl Store{
    pub(super) fn init_controller_grant_schema(db:&Connection)->Result<()> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS pool_dot_access_grants(
            id TEXT PRIMARY KEY,public_key TEXT NOT NULL,fingerprint TEXT NOT NULL,
            chat TEXT REFERENCES pool_chats(id) ON DELETE CASCADE,workspace_root TEXT,
            issued_at INTEGER NOT NULL,expires_at INTEGER NOT NULL,revoked_at INTEGER);").map_err(err)
    }

    pub(super) fn init_controller_access(db:&Connection)->Result<()>{
        Self::detach_controller_admin_grants(db)?;
        Self::init_controller_grant_schema(db)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS pool_dot_app_admin(id TEXT PRIMARY KEY REFERENCES pool_dot_access_grants(id) ON DELETE CASCADE);
          CREATE TABLE IF NOT EXISTS pool_dot_admin_approvals(id TEXT PRIMARY KEY REFERENCES pool_dot_access_grants(id),approved_at INTEGER NOT NULL);
          CREATE INDEX IF NOT EXISTS pool_dot_access_grants_chat ON pool_dot_access_grants(chat,expires_at);
          CREATE TABLE IF NOT EXISTS pool_dot_access_requests(
            id TEXT PRIMARY KEY,public_key TEXT NOT NULL,fingerprint TEXT NOT NULL,challenge TEXT NOT NULL,
            created_at INTEGER NOT NULL,expires_at INTEGER NOT NULL,
            state TEXT NOT NULL CHECK(state IN ('challenge','pending','approved','denied','expired')),
            result_grant TEXT REFERENCES pool_dot_access_grants(id) ON DELETE SET NULL);
          CREATE INDEX IF NOT EXISTS pool_dot_access_open ON pool_dot_access_requests(state,expires_at);
          CREATE INDEX IF NOT EXISTS pool_dot_access_fingerprint ON pool_dot_access_requests(fingerprint,created_at);
          CREATE TABLE IF NOT EXISTS pool_dot_access_nonces(
            authority_id TEXT NOT NULL,nonce TEXT NOT NULL,expires_at INTEGER NOT NULL,PRIMARY KEY(authority_id,nonce));
          CREATE INDEX IF NOT EXISTS pool_dot_access_nonce_expiry ON pool_dot_access_nonces(expires_at);
          CREATE TABLE IF NOT EXISTS pool_dot_access_content_revoked(id TEXT PRIMARY KEY REFERENCES pool_dot_access_grants(id) ON DELETE CASCADE);
          DROP VIEW IF EXISTS pool_dot_access_grants_live;
          DROP VIEW IF EXISTS pool_dot_access_trusted;
          CREATE VIEW pool_dot_access_trusted AS SELECT g.* FROM pool_dot_access_grants g
            LEFT JOIN pool_chats c ON c.id=g.chat
            LEFT JOIN chat_projects p ON p.agent=g.chat
            WHERE g.revoked_at IS NULL AND
                (EXISTS(SELECT 1 FROM pool_dot_app_admin admin WHERE admin.id=g.id)
                 OR (c.archived=0 AND p.root IS g.workspace_root
                     AND NOT EXISTS(SELECT 1 FROM pool_dot_access_content_revoked x WHERE x.id=g.id)
                     AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats d WHERE d.id=g.chat)));
          DROP VIEW IF EXISTS pool_dot_access_grants_live;
          CREATE VIEW pool_dot_access_grants_live AS SELECT * FROM pool_dot_access_trusted WHERE expires_at>unixepoch();
          DROP TRIGGER IF EXISTS pool_dot_access_archive_revoke;
          CREATE TRIGGER pool_dot_access_archive_revoke AFTER UPDATE OF archived ON pool_chats
            WHEN NEW.archived=1 BEGIN INSERT OR IGNORE INTO pool_dot_access_content_revoked(id) SELECT id FROM pool_dot_access_grants
                WHERE chat=NEW.id AND revoked_at IS NULL; END;
          DROP TRIGGER IF EXISTS pool_dot_access_workspace_change;
          CREATE TRIGGER pool_dot_access_workspace_change AFTER UPDATE OF root ON chat_projects
            WHEN OLD.root IS NOT NEW.root BEGIN INSERT OR IGNORE INTO pool_dot_access_content_revoked(id) SELECT id FROM pool_dot_access_grants
                WHERE chat=NEW.agent AND revoked_at IS NULL; END;
          DROP TRIGGER IF EXISTS pool_dot_access_workspace_add;
          CREATE TRIGGER pool_dot_access_workspace_add AFTER INSERT ON chat_projects
            BEGIN INSERT OR IGNORE INTO pool_dot_access_content_revoked(id) SELECT id FROM pool_dot_access_grants
                WHERE chat=NEW.agent AND workspace_root IS NULL AND revoked_at IS NULL; END;
          DROP TRIGGER IF EXISTS pool_dot_access_workspace_remove;
          CREATE TRIGGER pool_dot_access_workspace_remove AFTER DELETE ON chat_projects
            BEGIN INSERT OR IGNORE INTO pool_dot_access_content_revoked(id) SELECT id FROM pool_dot_access_grants
                WHERE chat=OLD.agent AND workspace_root IS NOT NULL AND revoked_at IS NULL; END;
          UPDATE pool_dot_access_requests SET state='expired' WHERE state IN ('challenge','pending');
          DELETE FROM pool_dot_access_nonces;").map_err(err)
    }
    fn detach_controller_admin_grants(db:&Connection)->Result<()>{
        let old=db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('pool_dot_access_grants') WHERE name='chat' AND [notnull]=1)",
            [],|r|r.get::<_,bool>(0)).map_err(err)?;
        if !old{return Ok(());}
        // Keep dependent run/invitation/task FKs on the original table name.
        // This runs only on the private opening connection, before Store is shared.
        let fks:bool=db.pragma_query_value(None,"foreign_keys",|r|r.get(0)).map_err(err)?;
        let rename:bool=db.pragma_query_value(None,"legacy_alter_table",|r|r.get(0)).map_err(err)?;
        db.pragma_update(None,"foreign_keys",false).map_err(err)?;
        let migrated=(|| {
            db.pragma_update(None,"legacy_alter_table",true).map_err(err)?;
            let tx=rusqlite::Transaction::new_unchecked(db,rusqlite::TransactionBehavior::Immediate).map_err(err)?;
            tx.execute_batch("CREATE TABLE IF NOT EXISTS pool_dot_app_admin(id TEXT PRIMARY KEY REFERENCES pool_dot_access_grants(id) ON DELETE CASCADE);
                CREATE TABLE pool_dot_access_grants_new(
                 id TEXT PRIMARY KEY,public_key TEXT NOT NULL,fingerprint TEXT NOT NULL,
                 chat TEXT REFERENCES pool_chats(id) ON DELETE CASCADE,workspace_root TEXT,
                 issued_at INTEGER NOT NULL,expires_at INTEGER NOT NULL,revoked_at INTEGER);
                INSERT INTO pool_dot_access_grants_new
                SELECT g.id,g.public_key,g.fingerprint,
                 CASE WHEN a.id IS NULL THEN g.chat END,CASE WHEN a.id IS NULL THEN g.workspace_root END,
                 g.issued_at,g.expires_at,g.revoked_at FROM pool_dot_access_grants g LEFT JOIN pool_dot_app_admin a ON a.id=g.id;
                DROP TABLE pool_dot_access_grants;
                ALTER TABLE pool_dot_access_grants_new RENAME TO pool_dot_access_grants;").map_err(err)?;
            if tx.query_row("PRAGMA foreign_key_check",[],|r|r.get::<_,String>(0)).optional().map_err(err)?.is_some(){
                return Err("Dot administrator migration would break database references".into());
            }
            tx.commit().map_err(err)
        })();
        let restore_rename=db.pragma_update(None,"legacy_alter_table",rename).map_err(err);
        let restore_fks=db.pragma_update(None,"foreign_keys",fks).map_err(err);
        migrated.and(restore_rename).and(restore_fks)
    }
    pub(crate) fn request_controller_key_challenge(&self,public_key:&str)->Result<Value>{
        self.require_app_running()?;
        let key=canonical_key(public_key)?;
        let fingerprint=crate::approval::b64(&crate::approval::hash(&key));
        let challenge=crate::approval::nonce()?;
        let id=uuid::Uuid::new_v4().to_string();
        let t=now();
        let expires=t+CHALLENGE_TTL;
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        // A challenge never appears in the UI. Limit anonymous in-flight
        // attempts without giving the requester chat or owner information.
        tx.execute("DELETE FROM pool_dot_access_requests WHERE state='challenge' AND expires_at<=?1",[t]).map_err(err)?;
        let allowed:bool=tx.query_row("SELECT
            (SELECT count(*) FROM pool_dot_access_requests WHERE state='challenge')<32
            AND NOT EXISTS(SELECT 1 FROM pool_dot_access_requests WHERE fingerprint=?1 AND
                ((state IN ('challenge','pending') AND expires_at>?2) OR created_at>?2-15))",
            params![fingerprint,t],|r|r.get(0)).map_err(err)?;
        if !allowed{return Err("Dot access enrollment is temporarily rate-limited".into());}
        tx.execute("INSERT INTO pool_dot_access_requests(id,public_key,fingerprint,challenge,created_at,expires_at,state)
            VALUES(?1,?2,?3,?4,?5,?6,'challenge')",params![id,public_key,fingerprint,challenge,t,expires]).map_err(err)?;
        let payload=challenge_bytes(self.device_id(),self.instance_id(),&id,public_key,&challenge,expires)?;
        tx.commit().map_err(err)?;
        Ok(json!({"request_id":id,"challenge_payload":crate::approval::b64(&payload),
            "fingerprint":fingerprint,"expires_at":expires,"algorithm":"ed25519",
            "device_id":self.device_id(),"audience":self.instance_id()}))
    }
    pub(crate) fn submit_controller_key_proof(&self,request_id:&str,signature:&str)->Result<Value>{
        self.require_app_running()?;
        if !valid_id(request_id){return Err(INVALID.into());}
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let t=now();
        let (key,challenge,expires):(String,String,i64)=tx.query_row("SELECT public_key,challenge,expires_at
            FROM pool_dot_access_requests WHERE id=?1 AND state='challenge' AND expires_at>?2",
            params![request_id,t],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(err)?.ok_or(INVALID)?;
        let payload=challenge_bytes(self.device_id(),self.instance_id(),request_id,&key,&challenge,expires)?;
        verify(&key,signature,&payload)?;
        // Configure binds the key until revoked. Every expired action lease
        // requires a fresh proof of possession, with no change to the scope.
        let prior=tx.query_row("SELECT id,chat,workspace_root,expires_at
            FROM pool_dot_access_grants WHERE revoked_at IS NULL AND public_key=?1 ORDER BY chat IS NULL DESC,issued_at DESC LIMIT 1",[&key],|r|
            Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,Option<String>>(2)?,r.get::<_,i64>(3)?)))
            .optional().map_err(err)?;
        if let Some((grant_id,chat_id,workspace_root,expires_at))=prior{
            let expires_at=if expires_at<=t {
                let renewed=t+GRANT_TTL;
                tx.execute("UPDATE pool_dot_access_grants SET expires_at=?2 WHERE id=?1",params![grant_id,renewed]).map_err(err)?;
                tx.execute("UPDATE pool_host_dot_senders SET expires_at=?2 WHERE run IN
                    (SELECT run FROM pool_native_dot_runs WHERE grant_id=?1)",params![grant_id,renewed]).map_err(err)?;
                renewed
            }else{expires_at};

            tx.execute("UPDATE pool_dot_access_requests SET state='approved',challenge='',result_grant=?2,expires_at=?3 WHERE id=?1",
                params![request_id,grant_id,expires_at]).map_err(err)?;
            tx.commit().map_err(err)?;
            return Ok(json!({"request_id":request_id,"state":"approved","grant_id":grant_id,
                "chat_id":chat_id,"workspace_root":workspace_root,"expires_at":expires_at,"requires_signed_action":true,
                "authority_scope":if chat_id.is_none(){"application_admin"}else{"chat"}}));
        }
        let open:i64=tx.query_row("SELECT count(*) FROM pool_dot_access_requests WHERE state='pending' AND expires_at>?1",
            [t],|r|r.get(0)).map_err(err)?;
        if open>=3{return Err("The owner already has pending Dot access requests".into());}
        let expires=t+REQUEST_TTL;
        tx.execute("UPDATE pool_dot_access_requests SET state='pending',challenge='',expires_at=?2 WHERE id=?1",
            params![request_id,expires]).map_err(err)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(json!({"request_id":request_id,"state":"pending","expires_at":expires}))
    }
    pub(crate) fn signed_controller_access_status(&self,request_id:&str,issued_at:i64,nonce:&str,signature:&str)->Result<Value>{
        self.require_app_running()?;
        if !valid_id(request_id){return Err(INVALID.into());}
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let (key,state,expires,grant):(String,String,i64,Option<String>)=tx.query_row(
            "SELECT public_key,state,expires_at,result_grant FROM pool_dot_access_requests WHERE id=?1",[request_id],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional().map_err(err)?.ok_or(INVALID)?;
        consume_proof(&tx,self.device_id(),self.instance_id(),&key,request_id,issued_at,nonce,"access_status",&json!({}),signature)?;
        let approval=grant.as_ref().map(|id|tx.query_row(
            "SELECT g.chat,g.workspace_root,g.expires_at,EXISTS(SELECT 1 FROM pool_dot_app_admin d WHERE d.id=g.id) FROM pool_dot_access_grants g WHERE g.id=?1 AND revoked_at IS NULL AND expires_at>unixepoch()",[id],
            |r|Ok((r.get::<_,Option<String>>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,i64>(2)?,r.get::<_,bool>(3)?))).optional())
            .transpose().map_err(err)?.flatten();
        let output=if let Some((chat,workspace,grant_expires,app_admin))=approval{
            json!({"request_id":request_id,"state":"approved","grant_id":grant,"chat_id":chat,
                "workspace_root":workspace,"expires_at":grant_expires,"requires_signed_action":true,"authority_scope":if app_admin{"application_admin"}else{"chat"}})
        }else{
            let state=if state=="denied"{"denied"}else if expires<=now()||matches!(state.as_str(),"expired"|"approved"){"expired"}else{state.as_str()};
            json!({"request_id":request_id,"state":state})
        };
        tx.commit().map_err(err)?;
        Ok(output)
    }
    pub(crate) fn desktop_controller_access_pending(&self)->Result<Vec<Value>>{
        self.require_pool_owner()?;
        let db=self.0.lock().unwrap();
        let mut stmt=db.prepare("SELECT id,fingerprint,expires_at FROM pool_dot_access_requests
            WHERE state='pending' AND expires_at>unixepoch() ORDER BY created_at,id LIMIT 3").map_err(err)?;
        stmt.query_map([],|r|Ok(json!({"request_id":r.get::<_,String>(0)?,
            "fingerprint":r.get::<_,String>(1)?,"expires_at":r.get::<_,i64>(2)?})))
            .map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)
    }
    #[cfg(test)]
    pub(crate) fn desktop_controller_access_grants(&self,chat:&str)->Result<Vec<Value>>{
        self.require_pool_owner()?;
        let db=self.0.lock().unwrap();
        let mut stmt=db.prepare("SELECT g.id,g.fingerprint,g.expires_at,g.workspace_root IS NOT NULL,
            EXISTS(SELECT 1 FROM pool_dot_app_admin d WHERE d.id=g.id)
            FROM pool_dot_access_grants_live g WHERE g.chat=?1 OR EXISTS(SELECT 1 FROM pool_dot_app_admin d WHERE d.id=g.id)
            ORDER BY g.issued_at,g.id").map_err(err)?;
        stmt.query_map([chat],|r|Ok(json!({"grant_id":r.get::<_,String>(0)?,"fingerprint":r.get::<_,String>(1)?,
            "expires_at":r.get::<_,i64>(2)?,"workspace_available":r.get::<_,bool>(3)?,"app_admin":r.get::<_,bool>(4)?})))
            .map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)
    }
    /// Called only from the owner's explicit, scoped desktop Configure flow.
    pub(crate) fn desktop_controller_access_decide(&self,request_id:&str,chat:Option<&str>,approve:bool)->Result<Value>{
        if approve && !cfg!(test){return Err("Configure must verify the exact displayed Dot fingerprint and workspace".into());}
        self.desktop_controller_access_decide_impl(request_id,chat,approve,None,false)
    }
    #[cfg(test)]
    pub(crate) fn desktop_controller_access_decide_exact(&self,request_id:&str,chat:&str,expected_fingerprint:&str,
        expected_workspace:Option<&str>)->Result<Value>{
        self.desktop_controller_access_decide_impl(request_id,Some(chat),true,Some((expected_fingerprint,expected_workspace)),false)
    }
    pub(crate) fn desktop_controller_configure_app_admin(&self,request_id:&str,expected_fingerprint:&str)->Result<Value>{
        self.desktop_controller_access_decide_impl(request_id,None,true,Some((expected_fingerprint,None)),true)
    }

    pub(crate) fn desktop_controller_admin_state(&self)->Result<Option<(String,bool)>> {
        self.require_pool_owner()?;
        let db=self.0.lock().unwrap();
        db.query_row("SELECT g.fingerprint,g.expires_at>unixepoch() FROM pool_dot_app_admin a
             JOIN pool_dot_access_grants g ON g.id=a.id WHERE g.revoked_at IS NULL AND g.chat IS NULL
             ORDER BY g.issued_at DESC,g.id DESC LIMIT 1",[],|r|Ok((r.get(0)?,r.get(1)?)))
             .optional().map_err(err)
    }
    #[cfg(test)]
    pub(crate) fn fixture_expire_controller_admin(&self)->Result<()> {
        // Simulate the end of the originally issued hour, not a second
        // enrollment attempt within the production challenge rate limit.
        self.0.lock().unwrap().execute_batch("UPDATE pool_dot_access_grants SET expires_at=unixepoch()-1
            WHERE id IN (SELECT id FROM pool_dot_app_admin);
            UPDATE pool_dot_access_requests SET created_at=unixepoch()-3601 WHERE state='approved'
            AND result_grant IN (SELECT id FROM pool_dot_app_admin);").map_err(err)
    }
    fn controller_admin_candidate_in(db:&Connection)->Result<Option<(String,String)>> {
        let mut stmt=db.prepare("SELECT g.id,g.fingerprint FROM pool_dot_access_trusted g
            WHERE g.chat IS NOT NULL AND NOT EXISTS(SELECT 1 FROM pool_dot_app_admin a
                JOIN pool_dot_access_grants other ON other.id=a.id WHERE other.revoked_at IS NULL)
            ORDER BY g.issued_at DESC,g.id DESC LIMIT 2").map_err(err)?;
        let matches:Vec<(String,String)>=stmt.query_map([],|r|Ok((r.get(0)?,r.get(1)?)))
            .map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        Ok(match matches.as_slice() {[only]=>Some(only.clone()),_=>None})
    }
    pub(crate) fn desktop_controller_admin_candidate(&self)->Result<Option<(String,String)>> {
        self.require_pool_owner()?;
        Self::controller_admin_candidate_in(&self.0.lock().unwrap())
    }
    pub(crate) fn desktop_controller_promote_existing_app_admin(&self,id:&str,fingerprint:&str)->Result<()> {
        self.require_pool_owner()?;self.require_app_running()?;
        let _gate=EFFECT_GATE.lock().map_err(|_|"Dot access state unavailable")?;
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        if Self::controller_admin_candidate_in(&tx)?.as_ref().is_none_or(|(candidate,shown)|candidate!=id||shown!=fingerprint)
            ||tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_dot_access_requests WHERE state='pending' AND expires_at>unixepoch())",
                [],|r|r.get::<_,bool>(0)).map_err(err)? {
            return Err("The Dot access request changed. Check the fingerprint before configuring.".into());
        }
        tx.execute("UPDATE pool_dot_access_grants SET chat=NULL,workspace_root=NULL WHERE id=?1",[id]).map_err(err)?;
        tx.execute("INSERT INTO pool_dot_app_admin VALUES(?1)",[id]).map_err(err)?;
        tx.execute("INSERT INTO pool_dot_admin_approvals VALUES(?1,unixepoch())",[id]).map_err(err)?;
        tx.commit().map_err(err)
    }
    fn desktop_controller_access_decide_impl(&self,request_id:&str,chat:Option<&str>,approve:bool,
        expected:Option<(&str,Option<&str>)>,app_admin:bool)->Result<Value>{
        self.require_pool_owner()?;self.require_app_running()?;
        if !valid_id(request_id){return Err(INVALID.into());}
        let _gate=EFFECT_GATE.lock().map_err(|_|"Dot access state unavailable")?;
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let t=now();
        let (key,fingerprint):(String,String)=tx.query_row("SELECT public_key,fingerprint
            FROM pool_dot_access_requests WHERE id=?1 AND state='pending' AND expires_at>?2",
            params![request_id,t],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)?.ok_or(INVALID)?;
        let output=if approve{
            if expected.is_some()&&tx.query_row("SELECT count(*) FROM pool_dot_access_requests WHERE state='pending' AND expires_at>?1",
                [t],|r|r.get::<_,i64>(0)).map_err(err)?!=1 {
                return Err("The Dot access request changed. Check the fingerprint before configuring.".into());
            }
            let (chat,workspace)=if app_admin{(None,None)}else{
                let chat=chat.ok_or("Choose the exact active chat to grant Dot access")?;
            let workspace:Option<String>=tx.query_row("SELECT p.root FROM pool_chats c
                LEFT JOIN chat_projects p ON p.agent=c.id
                WHERE c.id=?1 AND c.archived=0 AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats d WHERE d.id=c.id)
                AND NOT EXISTS(SELECT 1 FROM pool_leader_chat l WHERE l.chat_id=c.id)",
                [chat],|r|r.get(0)).optional().map_err(err)?.ok_or("Choose the exact active regular chat to grant Dot access")?;
                (Some(chat),workspace)
            };
            if expected.is_some_and(|(shown_fingerprint,shown_workspace)|
                shown_fingerprint!=fingerprint || shown_workspace!=workspace.as_deref()){
                return Err("The Dot fingerprint or approved workspace changed; review Configure again".into());
            }
            let id=uuid::Uuid::new_v4().to_string();
            let expires_at=t+GRANT_TTL;
            // The local Configure switch owns one application-wide identity.
            if app_admin{
                tx.execute("UPDATE pool_dot_access_grants SET revoked_at=?1 WHERE revoked_at IS NULL
                    AND id IN (SELECT id FROM pool_dot_app_admin)",[t]).map_err(err)?;
            }
            // Do not create two active identities for one authorized chat.
            tx.execute("UPDATE pool_dot_access_grants SET revoked_at=?2
                WHERE (chat=?1 OR public_key=?3) AND revoked_at IS NULL",params![chat,t,key]).map_err(err)?;
            tx.execute("INSERT INTO pool_dot_access_grants(id,public_key,fingerprint,chat,workspace_root,issued_at,expires_at)
                VALUES(?1,?2,?3,?4,?5,?6,?7)",params![id,key,fingerprint,chat,workspace,t,expires_at]).map_err(err)?;
            if app_admin{
                tx.execute("INSERT INTO pool_dot_app_admin VALUES(?1)",[&id]).map_err(err)?;
                tx.execute("INSERT INTO pool_dot_admin_approvals VALUES(?1,?2)",params![id,t]).map_err(err)?;
            }
            tx.execute("UPDATE pool_dot_access_requests SET state='approved',result_grant=?2 WHERE id=?1",
                params![request_id,id]).map_err(err)?;
            json!({"state":"approved","grant_id":id,"chat_id":chat,"expires_at":expires_at,
                "workspace_available":workspace.is_some()})
        }else{
            if chat.is_some(){return Err("Deny does not require a chat scope".into());}
            tx.execute("UPDATE pool_dot_access_requests SET state='denied' WHERE id=?1",[request_id]).map_err(err)?;
            json!({"state":"denied"})
        };
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(output)
    }
    pub(crate) fn desktop_controller_access_revoke_all(&self)->Result<()>{
        self.require_pool_owner()?;self.require_app_running()?;
        let _gate=EFFECT_GATE.lock().map_err(|_|"Dot access state unavailable")?;
        let db=self.0.lock().unwrap();
        db.execute_batch("BEGIN IMMEDIATE;
          UPDATE pool_dot_access_grants SET revoked_at=unixepoch() WHERE revoked_at IS NULL;
          UPDATE pool_dot_access_requests SET state='denied' WHERE state IN ('challenge','pending');
          COMMIT;").map_err(err)?;
        self.2.notify_waiters();Ok(())
    }
    pub(crate) fn desktop_dot_access_revoke(&self,grant_id:&str)->Result<()>{
        self.require_pool_owner()?;self.require_app_running()?;
        if !valid_id(grant_id){return Err(INVALID.into());}
        let _gate=EFFECT_GATE.lock().map_err(|_|"Dot access state unavailable")?;
        let db=self.0.lock().unwrap();
        if db.execute("UPDATE pool_dot_access_grants SET revoked_at=unixepoch() WHERE id=?1 AND revoked_at IS NULL",
            [grant_id]).map_err(err)?!=1{return Err("No active Dot access grant to revoke".into());}
        self.2.notify_waiters();
        Ok(())
    }
    pub(crate) fn apply_signed_controller_action<T>(&self,grant_id:&str,issued_at:i64,nonce:&str,action:&str,parameters:&Value,signature:&str,
        effect:impl FnOnce(&ControllerAccessScope)->Result<T>)->Result<T>{
        self.require_app_running()?;
        if !valid_id(grant_id)||action=="access_status"{return Err(INVALID.into());}
        let _gate=EFFECT_GATE.lock().map_err(|_|"Dot access state unavailable")?;
        let scope={
            let mut db=self.0.lock().unwrap();
            let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
            let lifecycle=matches!(action,"record_host"|"stop"|"settle"|"restore");
            let sql=if lifecycle {"SELECT chat,workspace_root,public_key,expires_at FROM pool_dot_access_grants WHERE id=?1 AND revoked_at IS NULL AND expires_at>unixepoch()"}else{"SELECT chat,workspace_root,public_key,expires_at FROM pool_dot_access_grants_live WHERE id=?1"};
            let scope=tx.query_row(sql,
                [grant_id],|r|Ok(ControllerAccessScope{grant_id:grant_id.into(),chat_id:r.get(0)?,workspace_root:r.get(1)?,
                    public_key:r.get(2)?,expires_at:r.get(3)?})).optional().map_err(err)?.ok_or(INVALID)?;
            consume_proof(&tx,self.device_id(),self.instance_id(),&scope.public_key,grant_id,issued_at,nonce,action,parameters,signature)?;
            tx.commit().map_err(err)?;
            scope
        };
        // Do not release EFFECT_GATE: desktop revoke/replace waits for an
        // already accepted call and blocks every later one.
        self.require_app_running()?;
        if now()>=scope.expires_at{return Err(INVALID.into());}
        effect(&scope)
    }
}


#[cfg(test)]
mod tests{
    use super::*;
    use ring::signature::{Ed25519KeyPair,KeyPair};
    use std::path::Path;
    fn key()->Ed25519KeyPair{
        let px=Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap();
        Ed25519KeyPair::from_pkcs8(px.as_ref()).unwrap()
    }
    fn encode_proof(key:&Ed25519KeyPair,proof:&[u8])->String{
        crate::approval::b64(key.sign(proof).as_ref())
    }
    fn enroll(s:&Store,key:&Ed25519KeyPair)->Value{
        let reply=s.request_controller_key_challenge(&crate::approval::b64(key.public_key().as_ref())).unwrap();
        let data=crate::approval::decode(reply["challenge_payload"].as_str().unwrap()).unwrap();
        let signature=encode_proof(key,&data);
        assert!(s.desktop_controller_access_pending().unwrap().is_empty(),"anonymous challenge never prompts");
        let id=reply["request_id"].as_str().unwrap();
        assert_eq!(s.submit_controller_key_proof(id,&signature).unwrap()["state"],"pending");
        assert!(s.submit_controller_key_proof(id,&signature).is_err(),"used possession proof is one-time");
        reply
    }
    fn action(s:&Store,key:&Ed25519KeyPair,id:&str,t:i64,nonce:&str,name:&str,parameters:&Value)->String{
        encode_proof(key,&controller_action_bytes(s.device_id(),s.instance_id(),id,t,nonce,name,parameters).unwrap())
    }

    #[test]
    fn dot_admin_migration_preserves_exact_grant_references_and_removes_chat_dependency(){
        let db=Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA foreign_keys=ON;
            CREATE TABLE pool_chats(id TEXT PRIMARY KEY,archived INTEGER NOT NULL);
            CREATE TABLE chat_projects(agent TEXT PRIMARY KEY,root TEXT);
            CREATE TABLE pool_deleted_chats(id TEXT PRIMARY KEY);
            CREATE TABLE pool_dot_access_grants(
                id TEXT PRIMARY KEY,public_key TEXT NOT NULL,fingerprint TEXT NOT NULL,
                chat TEXT NOT NULL REFERENCES pool_chats(id) ON DELETE CASCADE,workspace_root TEXT,
                issued_at INTEGER NOT NULL,expires_at INTEGER NOT NULL,revoked_at INTEGER);
            CREATE TABLE pool_dot_app_admin(id TEXT PRIMARY KEY REFERENCES pool_dot_access_grants(id) ON DELETE CASCADE);
            CREATE TABLE existing_signed_run(grant_id TEXT PRIMARY KEY REFERENCES pool_dot_access_grants(id));
            CREATE VIEW pool_dot_access_trusted AS SELECT * FROM pool_dot_access_grants;
            CREATE VIEW pool_dot_access_grants_live AS SELECT * FROM pool_dot_access_trusted;
            CREATE VIEW existing_run_access AS SELECT a.* FROM existing_signed_run a JOIN pool_dot_access_grants_live g ON g.id=a.grant_id;
            INSERT INTO pool_chats VALUES('previous',0),('only',0);
            INSERT INTO pool_dot_access_grants VALUES('admin','admin-key','admin-pin','previous','root',1,unixepoch()+100,NULL),
                ('scoped','scoped-key','scoped-pin','only',NULL,2,unixepoch()+100,NULL);
            INSERT INTO pool_dot_app_admin VALUES('admin');
            INSERT INTO existing_signed_run VALUES('admin');").unwrap();
        Store::init_controller_access(&db).unwrap();
        db.execute("DELETE FROM pool_chats WHERE id='previous'",[]).unwrap();
        assert_eq!(db.query_row("SELECT grant_id FROM existing_run_access",[],|r|r.get::<_,String>(0)).unwrap(),"admin");
        assert!(db.query_row("SELECT chat IS NULL AND workspace_root IS NULL FROM pool_dot_access_grants WHERE id='admin'",
            [],|r|r.get::<_,bool>(0)).unwrap());
        assert_eq!(db.query_row("SELECT chat FROM pool_dot_access_grants_live WHERE id='scoped'",[],|r|r.get::<_,String>(0)).unwrap(),"only");
        assert!(db.pragma_query_value(None,"foreign_keys",|r|r.get::<_,bool>(0)).unwrap());
    }

    #[test]
    fn dot_access_possession_approval_scope_freshness_and_replay(){
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=s.create_pool_chat("Synthetic owner active chat",false).unwrap();
        let other=s.create_pool_chat("Synthetic other chat",false).unwrap();
        let signer=key();
        let stranger=key();
        let pending=enroll(&s,&signer);
        let id=pending["request_id"].as_str().unwrap();
        let t=now();
        let status_nonce="status-pending-0000000000";
        let status=action(&s,&signer,id,t,status_nonce,"access_status",&json!({}));
        assert_eq!(s.signed_controller_access_status(id,t,status_nonce,&status).unwrap()["state"],"pending");
        assert!(s.signed_controller_access_status(id,t,status_nonce,&status).is_err());
        let fingerprint=pending["fingerprint"].as_str().unwrap();
        assert!(s.desktop_controller_access_decide_exact(id,&chat,"wrong-display",None).is_err());
        assert!(s.desktop_controller_access_decide_exact(id,&chat,fingerprint,Some("old working folder")).is_err());
        let approved=s.desktop_controller_access_decide_exact(id,&chat,fingerprint,None).unwrap();
        assert_eq!(approved["chat_id"],chat);
        assert_eq!(approved["workspace_available"],false);
        assert!(approved["controller_token"].is_null());
        let grant=approved["grant_id"].as_str().unwrap();
        let nonce="status-approved-0000000000";
        let v=s.signed_controller_access_status(id,t,nonce,&action(&s,&signer,id,t,nonce,"access_status",&json!({}))).unwrap();
        assert_eq!(v["grant_id"],grant);
        assert_eq!(v["workspace_root"],Value::Null);
        let params=json!({"chat_id":chat,"nested":{"a":[1,2],"z":"value"}});
        let nonce="effect-history-000000000000";
        let sig=action(&s,&signer,grant,t,nonce,"history",&params);
        let wrong_key=action(&s,&stranger,grant,t,nonce,"history",&params);
        let bad_audience=encode_proof(&signer,&controller_action_bytes(s.device_id(),"another_boot",grant,t,nonce,"history",&params).unwrap());
        for attempt in [&wrong_key,&bad_audience]{
            assert!(s.apply_signed_controller_action(grant,t,nonce,"history",&params,attempt,|_| -> Result<()> {panic!("wrong key reached effect")}).is_err());
        }
        let changed=json!({"chat_id":other,"nested":{"a":[1,2],"z":"value"}});
        assert!(s.apply_signed_controller_action(grant,t,nonce,"history",&changed,&sig,|_| -> Result<()> {panic!("tampering reached effect")}).is_err());
        assert!(s.apply_signed_controller_action(grant,t,nonce,"snapshot",&params,&sig,|_| -> Result<()> {panic!("different action reached effect")}).is_err());
        let claimed=s.apply_signed_controller_action(grant,t,nonce,"history",&params,&sig,|scope|Ok(scope.clone())).unwrap();
        assert_eq!(claimed.chat_id.as_deref(),Some(chat.as_str()));
        assert_eq!(claimed.public_key,pending_public_key(&signer));
        assert!(s.apply_signed_controller_action(grant,t,nonce,"history",&params,&sig,|_| -> Result<()> {panic!("replay reached effect")}).is_err());
        let stale=t-SIGNATURE_WINDOW-3;
        let old_nonce="effect-history-stale-00000";
        let old=action(&s,&signer,grant,stale,old_nonce,"history",&params);
        assert!(s.apply_signed_controller_action(grant,stale,old_nonce,"history",&params,&old,|_| -> Result<()> {panic!("stale proof reached effect")}).is_err());
        s.desktop_dot_access_revoke(grant).unwrap();
        let fresh_nonce="effect-after-revoke-000000";
        let fresh=action(&s,&signer,grant,t,fresh_nonce,"history",&params);
        assert!(s.apply_signed_controller_action(grant,t,fresh_nonce,"history",&params,&fresh,|_| -> Result<()> {panic!("revoked proof reached effect")}).is_err());
    }
    fn pending_public_key(key:&Ed25519KeyPair)->String{crate::approval::b64(key.public_key().as_ref())}

    #[test]
    fn dot_access_denial_and_boot_audience_prevent_replay(){
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=s.create_pool_chat("Synthetic owner chat",false).unwrap();
        let refused=key();
        let req=enroll(&s,&refused);
        let id=req["request_id"].as_str().unwrap();
        s.desktop_controller_access_decide(id,None,false).unwrap();
        let t=now();
        let nonce="denied-status-00000000000";
        let proof=action(&s,&refused,id,t,nonce,"access_status",&json!({}));
        assert_eq!(s.signed_controller_access_status(id,t,nonce,&proof).unwrap()["state"],"denied");
        assert!(s.desktop_controller_access_decide(id,Some(&chat),true).is_err());
        let allowed=key();
        let req=enroll(&s,&allowed);
        let id=req["request_id"].as_str().unwrap();
        let approval=s.desktop_controller_access_decide(id,Some(&chat),true).unwrap();
        let grant=approval["grant_id"].as_str().unwrap();
        let old_nonce="previous-boot-proof-00000000";
        let old=encode_proof(&allowed,&controller_action_bytes(s.device_id(),"previous_boot",grant,t,old_nonce,"history",&json!({})).unwrap());
        {
            let db=s.0.lock().unwrap();
            Store::init_controller_access(&db).unwrap();
            db.execute("UPDATE pool_dot_access_requests SET created_at=unixepoch()-20 WHERE id=?1",[id]).unwrap();
        }
        assert!(s.apply_signed_controller_action(grant,t,old_nonce,"history",&json!({}),&old,|_:&ControllerAccessScope| -> Result<()> {panic!("old boot proof used")}).is_err());
        let next=s.request_controller_key_challenge(&pending_public_key(&allowed)).unwrap();
        let data=crate::approval::decode(next["challenge_payload"].as_str().unwrap()).unwrap();
        let proven=s.submit_controller_key_proof(next["request_id"].as_str().unwrap(),&encode_proof(&allowed,&data)).unwrap();
        assert_eq!(proven["state"],"approved");
        assert_eq!(proven["grant_id"],grant);
        assert_eq!(proven["chat_id"],chat);
        assert_eq!(proven["expires_at"],approval["expires_at"]);
        let id=approval["grant_id"].as_str().unwrap();
        {
            let conn=s.0.lock().unwrap();
            conn.execute("UPDATE pool_dot_access_grants SET expires_at=unixepoch()-1 WHERE id=?1",[id]).unwrap();
            conn.execute("UPDATE pool_dot_access_requests SET created_at=unixepoch()-30",[]).unwrap();
        }
        let refresh=s.request_controller_key_challenge(&pending_public_key(&allowed)).unwrap();
        let data=crate::approval::decode(refresh["challenge_payload"].as_str().unwrap()).unwrap();
        let renewed=s.submit_controller_key_proof(refresh["request_id"].as_str().unwrap(),&encode_proof(&allowed,&data)).unwrap();
        assert_eq!(renewed["grant_id"],id);
        assert!(renewed["expires_at"].as_i64().unwrap()>now());

        assert!(s.desktop_controller_access_pending().unwrap().is_empty());
        let nonce="new-boot-proof-00000000000000";
        let proof=action(&s,&allowed,grant,t,nonce,"history",&json!({}));
        assert!(s.apply_signed_controller_action(grant,t,nonce,"history",&json!({}),&proof,|_|Ok(())).is_ok());
    }
}
