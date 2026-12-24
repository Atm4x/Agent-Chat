//! One typed artifact catalogue over immutable attachment bytes. Historical
//! image and reply-document rows remain their original backing, never copied
//! into another attachment record.
use super::*;
use std::{io::{Read,Write}, path::{Path,PathBuf}};

const INLINE_BYTES: usize = 256 * 1024;
const CHUNK_BYTES: usize = 1024 * 1024;
const PREVIEW_BYTES: usize = crate::attachments::MAX_BYTES;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all="snake_case")]
pub(crate) enum ArtifactKind { Image, Markdown, Text, Opaque }
impl ArtifactKind {
    fn as_str(self)->&'static str {
        match self { Self::Image=>"image",Self::Markdown=>"markdown",Self::Text=>"text",Self::Opaque=>"opaque" }
    }
    fn parse(value:&str)->Option<Self> {
        Some(match value { "image"=>Self::Image,"markdown"=>Self::Markdown,"text"=>Self::Text,
            "opaque"=>Self::Opaque,_=>return None })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all="snake_case")]
pub(crate) enum ArtifactSource { AttachedFile, MessageImage, AssistantDocument, AssistantPublish }
impl ArtifactSource {
    fn parse(value:&str)->Option<Self> {
        Some(match value { "attached_file"=>Self::AttachedFile,"message_image"=>Self::MessageImage,
            "assistant_document"=>Self::AssistantDocument,"assistant_publish"=>Self::AssistantPublish,_=>return None })
    }
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Artifact {
    pub id: String,
    pub name: String,
    pub kind: ArtifactKind,
    pub source: ArtifactSource,
    pub mime: String,
    pub size: usize,
    pub sha256: String,
    pub message_id: Option<i64>,
}
pub(crate) type ChatArtifact = Artifact;

#[derive(Clone)]
pub(crate) struct ArtifactDraft {
    pub name: String,
    kind: ArtifactKind,
    mime: &'static str,
    data: DraftData,
    size: usize,
    digest: String,
}

#[derive(Clone)]
enum DraftData { Inline(std::sync::Arc<[u8]>), Staged(std::sync::Arc<StagedFile>) }
struct StagedFile(PathBuf);
impl Drop for StagedFile { fn drop(&mut self){let _=std::fs::remove_file(&self.0);} }
impl DraftData {
    fn reader(&self)->Result<Box<dyn Read>> {
        match self {
            Self::Inline(bytes)=>Ok(Box::new(std::io::Cursor::new(bytes.clone()))),
            Self::Staged(file)=>Ok(Box::new(std::fs::File::open(&file.0).map_err(|e|e.to_string())?)),
        }
    }
}
fn hex_digest(digest:&[u8])->String{digest.iter().map(|b|format!("{b:02x}")).collect()}

fn safe_filename(name: &str)->Result<()> {
    if name.is_empty() || name.len() > 200 || name.ends_with(['.',' ']) ||
        name.chars().any(|c| c.is_control() || matches!(c,'/'|'\\'|':'|'<'|'>'|'|'|'?'|'*'|'"')) {
        return Err("Supply a file name, not a path (max 200 bytes)".into());
    }
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    if matches!(stem.as_str(),"CON"|"PRN"|"AUX"|"NUL"|"CONIN$"|"CONOUT$") ||
        ["COM","LPT"].iter().any(|prefix| stem.strip_prefix(prefix).is_some_and(|tail|
            matches!(tail,"0"|"1"|"2"|"3"|"4"|"5"|"6"|"7"|"8"|"9"|"¹"|"²"|"³"))) {
        return Err("Reserved device name".into());
    }
    Ok(())
}

fn text_kind(name:&str,bytes:&[u8])->Option<(ArtifactKind,&'static str)> {
    let utf8=std::str::from_utf8(bytes).ok()?;
    if utf8.chars().any(|c|c.is_control()&&!matches!(c,'\t'|'\n'|'\r')){return None;}
    text_name_kind(name)
}
fn text_name_kind(name:&str)->Option<(ArtifactKind,&'static str)> {
    // Extension controls presentation, never admission.
    let ext=name.rsplit_once('.')?.1.to_ascii_lowercase();
    match ext.as_str() {
        "md"|"markdown"=>Some((ArtifactKind::Markdown,"text/markdown")),
        "txt"|"csv"|"tsv"|"json"|"jsonl"|"log"|"toml"|"yaml"|"yml"|"rs"|"py"|"js"|"ts"|"c"|"h"|"cpp"
        |"cs"|"ini"|"conf"|"rtf"|"rst"|"tex"|"sql"|"xml"|"diff"|"patch"=>Some((ArtifactKind::Text,"text/plain")),
        _=>None,
    }
}

fn digest(bytes: &[u8]) -> String {
    approval::hash(bytes).iter().map(|b|format!("{b:02x}")).collect()
}

fn classify(name:&str,bytes:&[u8])->(ArtifactKind,&'static str){
    match image::guess_format(bytes) {
        Ok(image::ImageFormat::Png|image::ImageFormat::Jpeg|image::ImageFormat::WebP)=>{
            if bytes.len()<=PREVIEW_BYTES && let Ok(decoded)=crate::attachments::decode(name,bytes.to_vec()){
                let mime=match decoded.info.mime.as_str(){
                    "image/png"=>"image/png","image/jpeg"=>"image/jpeg","image/webp"=>"image/webp",
                    _=>unreachable!("validated image format list"),
                };
                (ArtifactKind::Image,mime)
            }else{(ArtifactKind::Opaque,"application/octet-stream")}
        }
        _=>text_kind(name,bytes).unwrap_or((ArtifactKind::Opaque,"application/octet-stream")),
    }
}
// Incrementally validate UTF-8/control characters across chunk boundaries.
fn valid_text_chunk(carry:&mut Vec<u8>,bytes:&[u8])->bool {
    carry.extend_from_slice(bytes);
    let valid=match std::str::from_utf8(carry){
        Ok(_)=>carry.len(),
        Err(e) if e.error_len().is_none()=>e.valid_up_to(),
        Err(_)=>return false,
    };
    if std::str::from_utf8(&carry[..valid]).unwrap().chars().any(|c|c.is_control()&&!matches!(c,'\t'|'\n'|'\r')){return false;}
    carry.drain(..valid);true
}
impl ArtifactDraft {
    pub(crate) fn new(name: &str, bytes: Vec<u8>) -> Result<Self> {
        safe_filename(name)?;
        let (kind,mime)=classify(name,&bytes);
        Ok(Self{name:name.into(),kind,mime,digest:digest(&bytes),size:bytes.len(),data:DraftData::Inline(bytes.into())})
    }
    pub(crate) fn from_path(path: &Path) -> Result<Self> {
        let name=path.file_name().and_then(|v|v.to_str()).ok_or("Expected a UTF-8 file name")?;
        safe_filename(name)?;
        let path=path.canonicalize().map_err(|e|e.to_string())?;
        let file=std::fs::File::open(path).map_err(|e|e.to_string())?;
        Self::from_file(name,file)
    }
    fn from_file(name:&str,mut file:std::fs::File)->Result<Self>{
        safe_filename(name)?;
        if !file.metadata().map_err(|e|e.to_string())?.is_file(){return Err("Select a regular file".into());}
        // Snapshot to a private per-draft file, not to RAM. It is removed when
        // the final clone is committed/cancelled or the draft is replaced.
        let stage_path=std::env::temp_dir().join(format!("agent-chat-artifact-{}.tmp",Uuid::new_v4()));
        let mut opts=std::fs::OpenOptions::new();opts.write(true).create_new(true);
        #[cfg(unix)] {use std::os::unix::fs::OpenOptionsExt;opts.mode(0o600);}
        let mut out=opts.open(&stage_path).map_err(|e|e.to_string())?;
        let staged=StagedFile(stage_path);
        let mut hash=ring::digest::Context::new(&ring::digest::SHA256);
        let mut buf=vec![0;CHUNK_BYTES];let mut carry=Vec::new();
        let mut valid_text=text_name_kind(name).is_some();
        let mut size=0usize;
        loop {
            let n=file.read(&mut buf).map_err(|e|e.to_string())?;if n==0{break;}
            size=size.checked_add(n).ok_or("Artifact size exceeds address space")?;
            hash.update(&buf[..n]);out.write_all(&buf[..n]).map_err(|e|e.to_string())?;
            if valid_text{valid_text=valid_text_chunk(&mut carry,&buf[..n]);}
        }
        out.sync_all().map_err(|e|e.to_string())?;drop(out);
        let digest=hex_digest(hash.finish().as_ref());
        if size<=INLINE_BYTES{
            let bytes=std::fs::read(&staged.0).map_err(|e|e.to_string())?;return Self::new(name,bytes);
        }
        let (kind,mime)=if size<=PREVIEW_BYTES{
            let bytes=std::fs::read(&staged.0).map_err(|e|e.to_string())?;classify(name,&bytes)
        }else if valid_text&&carry.is_empty(){text_name_kind(name).unwrap()}else{(ArtifactKind::Opaque,"application/octet-stream")};
        Ok(Self{name:name.into(),kind,mime,size,digest,data:DraftData::Staged(std::sync::Arc::new(staged))})
    }
    pub(crate) fn size(&self)->usize {self.size}
    pub(crate) fn kind(&self)->ArtifactKind {self.kind}
    pub(super) fn record(&self)->ChatArtifact {
        Artifact{id:Uuid::new_v4().to_string(),name:self.name.clone(),kind:self.kind,
            source:ArtifactSource::AttachedFile,mime:self.mime.into(),size:self.size(),
            sha256:self.digest.clone(),message_id:None}
    }
}

const FIELDS:&str="id,name,kind,source,mime,size,sha256,message_id";
const SNAPSHOT_SCHEMA:&str="CREATE TABLE chat_artifacts(
    id TEXT PRIMARY KEY, chat TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    name TEXT NOT NULL, kind TEXT NOT NULL CHECK(kind IN ('image','markdown','text','opaque')),
    mime TEXT NOT NULL, size INTEGER NOT NULL CHECK(size>=0), sha256 TEXT NOT NULL,
    bytes BLOB CHECK(bytes IS NULL OR length(bytes)=size),
    message_id INTEGER REFERENCES messages(id) ON DELETE CASCADE,
    publisher_run TEXT, publisher_assignment TEXT,
    CHECK((message_id IS NOT NULL AND publisher_run IS NULL AND publisher_assignment IS NULL)
        OR (message_id IS NULL AND publisher_run IS NOT NULL AND publisher_assignment IS NOT NULL)))";
const CATALOG_SCHEMA:&str="CREATE VIEW IF NOT EXISTS artifact_catalog AS
    SELECT id,chat,name,kind,
        CASE WHEN message_id IS NULL THEN 'assistant_publish' ELSE 'attached_file' END AS source,
        mime,size,sha256,message_id,bytes,publisher_run,publisher_assignment,
        CASE WHEN message_id IS NULL THEN 'agent' ELSE 'user' END AS author,rowid AS sort_key
        FROM chat_artifacts
    UNION ALL SELECT 'reply-document:'||m.id,m.agent,json_extract(d.info,'$.name'),'markdown','assistant_document',
        json_extract(d.info,'$.mime'),length(d.content),json_extract(d.info,'$.sha256'),m.id,d.content,
        o.run_id,o.assignment_id,m.role,m.id
        FROM pool_chat_documents d JOIN messages m ON m.id=d.message_id
        JOIN pool_message_origin o ON o.message_id=m.id
        WHERE m.role='agent' AND o.source='managed_mcp' AND json_valid(d.info)
    UNION ALL SELECT 'message-image:'||m.id,m.agent,json_extract(i.info,'$.name'),'image','message_image',
        json_extract(i.info,'$.mime'),length(i.bytes),json_extract(i.info,'$.sha256'),m.id,i.bytes,
        o.run_id,o.assignment_id,m.role,m.id
        FROM message_images i JOIN messages m ON m.id=i.message_id
        LEFT JOIN pool_message_origin o ON o.message_id=m.id AND o.source='managed_mcp'
        WHERE m.role IN ('user','agent') AND json_valid(i.info)";

// Sender-side reads remain limited to the exact live assignment. Historic
// owner files become visible on actual delivery; a neighbouring assignment
// or a guessed artifact ID cannot make the byte data visible.
const MANAGED_VISIBLE:&str="(a.message_id IS NULL OR a.message_id>(SELECT after_id FROM pool_assignments WHERE id=?3))
 AND ((a.author='agent' AND a.publisher_run=?2 AND a.publisher_assignment=?3)
 OR (a.author='user' AND EXISTS (SELECT 1 FROM managed_signature_checks r
    WHERE r.message_id=a.message_id AND r.run_id=?2 AND r.assignment_id=?3)))";

const INBOX_MESSAGE_CURRENT:&str="EXISTS (
    SELECT 1 FROM messages m JOIN agent_receipts r ON r.message_id=m.id
    LEFT JOIN inbox_entries e ON e.message_id=m.id WHERE m.id=?4 AND m.agent=?1 AND m.role='user'
    AND e.revision IS ?5 AND r.acknowledged=0
    AND EXISTS (SELECT 1 FROM managed_signature_checks sc WHERE sc.message_id=m.id
        AND sc.run_id=?2 AND sc.assignment_id=?3 AND sc.revision=coalesce(?5,0)))";

fn row(r:&rusqlite::Row<'_>)->rusqlite::Result<ChatArtifact>{
    let id:String=r.get(0)?;
    let raw_name:Option<String>=r.get(1)?;
    let kind=ArtifactKind::parse(&r.get::<_,String>(2)?).ok_or(rusqlite::Error::InvalidQuery)?;
    let source=ArtifactSource::parse(&r.get::<_,String>(3)?).ok_or(rusqlite::Error::InvalidQuery)?;
    let mime:String=r.get(4)?;
    let message_id:Option<i64>=r.get(7)?;
    let name=raw_name.filter(|v|safe_filename(v).is_ok()).unwrap_or_else(||{
        let ext=match mime.as_str(){
            "image/png"=>"png","image/jpeg"=>"jpg","image/webp"=>"webp","text/markdown"=>"md",_=>"bin",
        };
        format!("attachment-{}.{ext}",message_id.unwrap_or(0))
    });
    Ok(Artifact{id,name,kind,source,mime,size:usize::try_from(r.get::<_,i64>(5)?).map_err(|_|rusqlite::Error::InvalidQuery)?,sha256:r.get(6)?,message_id})
}
fn integrity((a,bytes):(ChatArtifact,Vec<u8>))->Result<(ChatArtifact,Vec<u8>)>{
    if bytes.len()!=a.size || digest(&bytes)!=a.sha256{return Err("Stored artifact failed its integrity check".into());}
    Ok((a,bytes))
}

fn read_page_in(db:&Connection,chat:&str,artifact:&ChatArtifact,offset:usize,max:usize)->Result<Vec<u8>> {
    if offset>artifact.size{return Err("byte_offset is beyond the original artifact".into());}
    let end=offset.saturating_add(max).min(artifact.size);
    if end==offset{return Ok(Vec::new());}
    let inline=db.query_row("SELECT bytes IS NOT NULL FROM artifact_catalog WHERE chat=?1 AND id=?2",
        params![chat,artifact.id],|r|r.get::<_,bool>(0)).map_err(err)?;
    if inline{
        // Historic inline values were bounded. Verify the immutable original
        // before slicing; newly imported larger originals are chunk-backed.
        let bytes:Vec<u8>=db.query_row("SELECT bytes FROM artifact_catalog WHERE chat=?1 AND id=?2",
            params![chat,artifact.id],|r|r.get(0)).map_err(err)?;
        if bytes.len()!=artifact.size||digest(&bytes)!=artifact.sha256{return Err("Stored artifact failed its integrity check".into());}
        return Ok(bytes[offset..end].to_vec());
    }
    let mut result=Vec::with_capacity(end-offset);
    let mut q=db.prepare("SELECT bytes,sha256 FROM artifact_chunks WHERE artifact_id=?1 AND ordinal=?2").map_err(err)?;
    for index in offset/CHUNK_BYTES..=(end-1)/CHUNK_BYTES{
        let (bytes,hash):(Vec<u8>,String)=q.query_row(params![artifact.id,index as i64],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;
        let base=index*CHUNK_BYTES;
        if bytes.len()!=CHUNK_BYTES.min(artifact.size-base)||digest(&bytes)!=hash{return Err("Stored artifact chunk failed its integrity check".into());}
        result.extend_from_slice(&bytes[offset.saturating_sub(base)..(end-base).min(bytes.len())]);
    }
    if result.len()!=end-offset{return Err("Stored artifact page is incomplete".into());}
    Ok(result)
}
fn whole_preview(db:&Connection,chat:&str,artifact:ChatArtifact)->Result<(ChatArtifact,Vec<u8>)>{
    if artifact.size>PREVIEW_BYTES{return Err("Artifact exceeds the bounded in-memory preview; use paged read or export".into());}
    let bytes=read_page_in(db,chat,&artifact,0,artifact.size)?;
    integrity((artifact,bytes))
}

impl Store {
    pub(super) fn init_artifacts(db:&Connection)->Result<()> {
        // The schema runner owns v14 for established databases. This path also
        // initializes new standalone fixtures and earlier untyped imports.
        let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='chat_artifacts' AND type='table')",[],|r|r.get(0)).map_err(err)?;
        if !exists{db.execute_batch(SNAPSHOT_SCHEMA).map_err(err)?;}
        Self::upgrade_artifact_chunks(db)?;
        Ok(())
    }
    pub(super) fn upgrade_artifact_chunks(db:&Connection)->Result<()> {
        let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='chat_artifacts' AND type='table')",[],|r|r.get(0)).map_err(err)?;
        if !exists{return Ok(());}
        let old:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('chat_artifacts') WHERE name='bytes' AND [notnull]=1)",[],|r|r.get(0)).map_err(err)?;
        let typed:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('chat_artifacts') WHERE name='kind')",[],|r|r.get(0)).map_err(err)?;
        if old||!typed{
            let has_links:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='artifact_reply_links' AND type='table')",[],|r|r.get(0)).map_err(err)?;
            let result=(||->Result<()>{
                db.execute_batch("SAVEPOINT artifact_chunks_upgrade; DROP VIEW IF EXISTS artifact_catalog;").map_err(err)?;
                let has_chunks:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='artifact_chunks' AND type='table')",[],|r|r.get(0)).map_err(err)?;
                if has_chunks{
                    let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM artifact_chunks)",[],|r|r.get(0)).map_err(err)?;
                    if present{return Err("Unexpected chunks in pre-streaming artifact schema".into());}
                    db.execute_batch("DROP TABLE artifact_chunks;").map_err(err)?;
                }
                if has_links{db.execute_batch("CREATE TEMP TABLE artifact_v14_saved_links AS SELECT * FROM artifact_reply_links; DROP TABLE artifact_reply_links;").map_err(err)?;}
                db.execute_batch(&format!("ALTER TABLE chat_artifacts RENAME TO artifact_v14_old; {SNAPSHOT_SCHEMA};")).map_err(err)?;
                let kind=if typed {"kind"}else{"CASE mime WHEN 'image/png' THEN 'image' WHEN 'text/markdown' THEN 'markdown' WHEN 'text/plain' THEN 'text' ELSE 'opaque' END"};
                db.execute_batch(&format!("INSERT INTO chat_artifacts(id,chat,name,kind,mime,size,sha256,bytes,message_id,publisher_run,publisher_assignment)
                    SELECT id,chat,name,{kind},mime,size,sha256,bytes,message_id,publisher_run,publisher_assignment FROM artifact_v14_old ORDER BY rowid;
                    DROP TABLE artifact_v14_old;
                    CREATE TABLE artifact_reply_links(message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                    artifact_id TEXT NOT NULL REFERENCES chat_artifacts(id) ON DELETE CASCADE,ordinal INTEGER NOT NULL CHECK(ordinal>=0),
                    PRIMARY KEY(message_id,artifact_id),UNIQUE(message_id,ordinal));")).map_err(err)?;
                if has_links{db.execute_batch("INSERT INTO artifact_reply_links SELECT * FROM artifact_v14_saved_links; DROP TABLE artifact_v14_saved_links;").map_err(err)?;}
                db.execute_batch("RELEASE artifact_chunks_upgrade;").map_err(err)
            })();
            if result.is_err(){let _=db.execute_batch("ROLLBACK TO artifact_chunks_upgrade; RELEASE artifact_chunks_upgrade;");}
            result?;
        }
        db.execute_batch(&format!("CREATE INDEX IF NOT EXISTS chat_artifacts_chat ON chat_artifacts(chat,message_id);
            CREATE TABLE IF NOT EXISTS artifact_reply_links(
                message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                artifact_id TEXT NOT NULL REFERENCES chat_artifacts(id) ON DELETE CASCADE,
                ordinal INTEGER NOT NULL CHECK(ordinal>=0),
                PRIMARY KEY(message_id,artifact_id),UNIQUE(message_id,ordinal));
            CREATE INDEX IF NOT EXISTS artifact_reply_by_artifact ON artifact_reply_links(artifact_id,message_id);
            CREATE TABLE IF NOT EXISTS artifact_chunks(
                artifact_id TEXT NOT NULL REFERENCES chat_artifacts(id) ON DELETE CASCADE,
                ordinal INTEGER NOT NULL CHECK(ordinal>=0),
                bytes BLOB NOT NULL CHECK(length(bytes)>0 AND length(bytes)<=1048576),sha256 TEXT NOT NULL,
                PRIMARY KEY(artifact_id,ordinal));
            {CATALOG_SCHEMA};")).map_err(err)
    }
    pub(super) fn insert_chat_artifact(db:&Connection,chat:&str,artifact:&ChatArtifact,draft:&ArtifactDraft,
        publisher:Option<(&str,&str)>)->Result<()> {
        let mut input=draft.data.reader()?;
        let inline=if draft.size<=INLINE_BYTES{
            let mut bytes=Vec::with_capacity(draft.size);input.read_to_end(&mut bytes).map_err(|e|e.to_string())?;
            if bytes.len()!=draft.size||digest(&bytes)!=draft.digest{return Err("Staged artifact changed".into());}
            Some(bytes)
        }else{None};
        db.execute("INSERT INTO chat_artifacts(id,chat,name,kind,mime,size,sha256,bytes,message_id,publisher_run,publisher_assignment)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",params![artifact.id,chat,artifact.name,artifact.kind.as_str(),
            artifact.mime,i64::try_from(artifact.size).map_err(|e|e.to_string())?,artifact.sha256,inline,artifact.message_id,
            publisher.map(|v|v.0),publisher.map(|v|v.1)]).map_err(err)?;
        if draft.size>INLINE_BYTES{
            let mut buf=vec![0;CHUNK_BYTES];let mut size=0usize;let mut ordinal=0i64;
            let mut hash=ring::digest::Context::new(&ring::digest::SHA256);
            let mut insert=db.prepare("INSERT INTO artifact_chunks(artifact_id,ordinal,bytes,sha256) VALUES(?1,?2,?3,?4)").map_err(err)?;
            loop{
                let mut n=0;while n<buf.len(){let read=input.read(&mut buf[n..]).map_err(|e|e.to_string())?;if read==0{break;}n+=read;}
                if n==0{break;}
                hash.update(&buf[..n]);size=size.checked_add(n).ok_or("Artifact size exceeds address space")?;
                insert.execute(params![artifact.id,ordinal,&buf[..n],digest(&buf[..n])]).map_err(err)?;ordinal+=1;
            }
            if size!=draft.size||hex_digest(hash.finish().as_ref())!=draft.digest{return Err("Staged artifact changed".into());}
        }
        Ok(())
    }
    pub(super) fn artifact_message_rows(db:&Connection,chat:&str,mid:i64)->Result<Vec<ChatArtifact>>{
        let mut q=db.prepare(&format!("SELECT {FIELDS} FROM artifact_catalog WHERE chat=?1 AND message_id=?2
            UNION ALL SELECT a.id,a.name,a.kind,a.source,a.mime,a.size,a.sha256,r.message_id
              FROM artifact_reply_links r JOIN artifact_catalog a ON a.id=r.artifact_id
              WHERE a.chat=?1 AND r.message_id=?2")).map_err(err)?;
        q.query_map(params![chat,mid],row).map_err(err)?.collect::<rusqlite::Result<_>>().map_err(err)
    }
    /// The signed manifest names only artifact IDs written by the file
    /// composer, never images or reply documents from the other source kinds.
    pub(crate) fn list_message_artifacts(&self,chat:&str,mid:i64)->Result<Vec<ChatArtifact>>{
        let db=self.0.lock().unwrap();
        let mut q=db.prepare(&format!("SELECT {FIELDS} FROM artifact_catalog WHERE chat=?1 AND message_id=?2
            AND source='attached_file' ORDER BY sort_key")).map_err(err)?;
        q.query_map(params![chat,mid],row).map_err(err)?.collect::<rusqlite::Result<_>>().map_err(err)
    }
    pub(crate) fn list_chat_artifact_references(&self,chat:&str)->Result<Vec<ChatArtifact>>{
        let db=self.0.lock().unwrap();
        let mut q=db.prepare("SELECT a.id,a.name,a.kind,a.source,a.mime,a.size,a.sha256,coalesce(l.message_id,a.message_id)
            FROM artifact_catalog a LEFT JOIN artifact_reply_links l ON l.artifact_id=a.id
            WHERE a.chat=?1 ORDER BY CASE a.source WHEN 'attached_file' THEN 0 WHEN 'assistant_publish' THEN 0 ELSE 1 END,
                a.sort_key DESC,l.message_id DESC").map_err(err)?;
        let mut rows=q.query_map([chat],row).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        let mut seen=std::collections::HashSet::new();
        rows.retain(|a|a.message_id.is_none()||
            seen.insert((a.message_id,a.name.clone(),a.mime.clone(),a.size,a.sha256.clone())));
        Ok(rows)
    }
    pub(crate) fn list_chat_artifacts(&self,chat:&str)->Result<Vec<ChatArtifact>>{
        let mut artifacts=self.list_chat_artifact_references(chat)?;
        let mut seen=std::collections::HashSet::new();
        artifacts.retain(|a|seen.insert((a.name.clone(),a.mime.clone(),a.size,a.sha256.clone())));
        Ok(artifacts)
    }
    pub(crate) fn chat_artifact_metadata(&self,chat:&str,id:&str)->Result<ChatArtifact>{
        self.0.lock().unwrap().query_row(&format!("SELECT {FIELDS} FROM artifact_catalog WHERE chat=?1 AND id=?2"),params![chat,id],row)
            .optional().map_err(err)?.ok_or("Artifact is not available in this chat".into())
    }
    pub(crate) fn chat_artifact_page(&self,chat:&str,id:&str,offset:usize,max:usize)->Result<(ChatArtifact,Vec<u8>)>{
        if max>PREVIEW_BYTES{return Err("Artifact page exceeds bounded read".into());}
        let db=self.0.lock().unwrap();
        let meta=db.query_row(&format!("SELECT {FIELDS} FROM artifact_catalog WHERE chat=?1 AND id=?2"),params![chat,id],row)
            .optional().map_err(err)?.ok_or("Artifact is not available in this chat")?;
        let bytes=read_page_in(&db,chat,&meta,offset,max)?;Ok((meta,bytes))
    }
    pub(crate) fn chat_artifact_blob(&self,chat:&str,id:&str)->Result<(ChatArtifact,Vec<u8>)>{
        let db=self.0.lock().unwrap();
        let meta=db.query_row(&format!("SELECT {FIELDS} FROM artifact_catalog WHERE chat=?1 AND id=?2"),params![chat,id],row)
            .optional().map_err(err)?.ok_or("Artifact is not available in this chat")?;
        whole_preview(&db,chat,meta)
    }
    pub(crate) fn export_chat_artifact(&self,chat:&str,id:&str,path:&Path)->Result<()> {
        let meta=self.chat_artifact_metadata(chat,id)?;
        let mut file=std::fs::OpenOptions::new().create_new(true).write(true).open(path).map_err(|e|e.to_string())?;
        let result=(||->Result<()>{
            let mut offset=0;let mut hash=ring::digest::Context::new(&ring::digest::SHA256);
            while offset<meta.size{
                let (current,page)=self.chat_artifact_page(chat,id,offset,CHUNK_BYTES)?;
                if current.sha256!=meta.sha256||current.size!=meta.size||page.is_empty(){return Err("Artifact changed during export".into());}
                file.write_all(&page).map_err(|e|e.to_string())?;hash.update(&page);offset+=page.len();
            }
            if hex_digest(hash.finish().as_ref())!=meta.sha256{return Err("Exported artifact failed integrity check".into());}
            file.sync_all().map_err(|e|e.to_string())?;Ok(())
        })();
        drop(file);if result.is_err(){let _=std::fs::remove_file(path);}result
    }
    pub(crate) fn chat_artifact_png(&self,chat:&str,id:&str)->Result<Vec<u8>>{
        let (meta,bytes)=self.chat_artifact_blob(chat,id)?;
        if meta.kind!=ArtifactKind::Image || meta.mime!="image/png"{return Err("Artifact is not a PNG".into());}
        Ok(bytes)
    }
    pub(crate) fn managed_artifacts(&self,run:&str,token:&str,assignment:&str,message_id:Option<i64>)->Result<Vec<ChatArtifact>>{
        let db=self.0.lock().unwrap();
        let r=pool_store::check_runtime(&db,run,token)?;
        let bound=pool_store::check_assignment(&db,&r,assignment)?;
        let mut q=db.prepare(&format!("SELECT a.id,a.name,a.kind,a.source,a.mime,a.size,a.sha256,coalesce(a.message_id,?4)
            FROM artifact_catalog a WHERE a.chat=?1 AND {MANAGED_VISIBLE} AND (?4 IS NULL OR a.message_id=?4 OR EXISTS
            (SELECT 1 FROM artifact_reply_links l WHERE l.artifact_id=a.id AND l.message_id=?4))
            ORDER BY a.sort_key DESC")).map_err(err)?;
        q.query_map(params![bound.chat_id,run,assignment,message_id],row).map_err(err)?.collect::<rusqlite::Result<_>>().map_err(err)
    }
    pub(super) fn persist_reply_artifacts(db:&Connection,chat:&str,mid:i64,run:&str,assignment:&str,
        ids:&[String],existed:bool)->Result<()> {
        if ids.iter().any(|id|Uuid::parse_str(id).ok().is_none_or(|u|u.to_string()!=*id))
            || ids.iter().collect::<std::collections::HashSet<_>>().len()!=ids.len() {
            return Err("Supply distinct artifact UUIDs".into());
        }
        if existed {
            let mut query=db.prepare("SELECT artifact_id FROM artifact_reply_links WHERE message_id=?1 ORDER BY ordinal").map_err(err)?;
            let prior=query.query_map([mid],|r|r.get::<_,String>(0)).map_err(err)?
                .collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
            if prior.as_slice()!=ids{return Err("request_id collision (reply artifacts)".into());}
            return Ok(());
        }
        for (ordinal,id) in ids.iter().enumerate() {
            let affected=db.execute("INSERT INTO artifact_reply_links(message_id,artifact_id,ordinal)
                SELECT ?1,a.id,?2 FROM chat_artifacts a
                WHERE a.id=?3 AND a.chat=?4 AND a.message_id IS NULL AND a.publisher_run=?5 AND a.publisher_assignment=?6",
                params![mid,ordinal as i64,id,chat,run,assignment]).map_err(err)?;
            if affected!=1{return Err("Reply artifact was not published by this assignment".into());}
        }
        Ok(())
    }
    pub(super) fn guard_managed_artifact_images(db:&Connection,chat:&str,run:&str,assignment:&str,text:&str)->Result<()> {
        let ids=crate::message_format::artifact_image_references(text)?;
        if ids.is_empty(){return Ok(());}
        let mut check=db.prepare(&format!("SELECT EXISTS (SELECT 1 FROM artifact_catalog a
            WHERE a.chat=?1 AND {MANAGED_VISIBLE} AND a.id=?4 AND a.kind='image' AND a.mime='image/png')")).map_err(err)?;
        for id in ids {
            if !check.query_row(params![chat,run,assignment,id],|row|row.get::<_,bool>(0)).map_err(err)? {
                return Err("Reply references a PNG artifact outside this assignment".into());
            }
        }
        Ok(())
    }
    /// Recheck delivered, unacknowledged message and exactly the same revision/run before
    /// serving in-band attachment bytes. This is intentionally narrower than history reads.
    pub(crate) fn managed_inbox_artifact(
        &self,run:&str,token:&str,assignment:&str,mid:i64,revision:Option<i64>,id:&str,max_bytes:usize,
    )->Result<Option<(ChatArtifact,Option<Vec<u8>>)>>{
        let db=self.0.lock().unwrap();
        let runtime=pool_store::check_runtime(&db,run,token)?;
        let bound=pool_store::check_assignment(&db,&runtime,assignment)?;
        if mid<=bound.after_id{return Ok(None);}
        let data=db.query_row(&format!("SELECT {FIELDS}
            FROM artifact_catalog a WHERE a.chat=?1 AND a.author='user' AND a.message_id=?4 AND a.id=?6
            AND {INBOX_MESSAGE_CURRENT}"),
            params![bound.chat_id,run,assignment,mid,revision,id],row).optional().map_err(err)?;
        // Corrupt stored bytes can still be described, never inlined.
        Ok(data.map(|meta|{
            let bytes=if meta.size<=max_bytes.min(PREVIEW_BYTES){read_page_in(&db,&bound.chat_id,&meta,0,meta.size).ok()
                .filter(|b|b.len()==meta.size&&digest(b)==meta.sha256)}else{None};
            (meta,bytes)
        }))
    }
    pub(crate) fn managed_inbox_artifacts_current(
        &self,run:&str,token:&str,assignment:&str,entries:&[(i64,Option<i64>)],
    )->Result<bool>{
        let db=self.0.lock().unwrap();
        let runtime=pool_store::check_runtime(&db,run,token)?;
        let bound=pool_store::check_assignment(&db,&runtime,assignment)?;
        let mut stmt=db.prepare(&format!("SELECT {INBOX_MESSAGE_CURRENT}")).map_err(err)?;
        for &(mid,revision) in entries {
            if mid<=bound.after_id || !stmt.query_row(params![bound.chat_id,run,assignment,mid,revision],|r|r.get::<_,bool>(0)).map_err(err)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
    fn managed_artifact_metadata_in(&self,db:&Connection,run:&str,token:&str,assignment:&str,id:&str)->Result<(String,ChatArtifact)>{
        let r=pool_store::check_runtime(db,run,token)?;
        let bound=pool_store::check_assignment(db,&r,assignment)?;
        let meta=db.query_row(&format!("SELECT {FIELDS} FROM artifact_catalog a WHERE a.chat=?1 AND {MANAGED_VISIBLE} AND a.id=?4"),
            params![bound.chat_id,run,assignment,id],row).optional().map_err(err)?.ok_or("Artifact is not available to this assignment")?;
        Ok((bound.chat_id,meta))
    }
    pub(crate) fn managed_artifact_metadata(&self,run:&str,token:&str,assignment:&str,id:&str)->Result<ChatArtifact>{
        let db=self.0.lock().unwrap();Ok(self.managed_artifact_metadata_in(&db,run,token,assignment,id)?.1)
    }
    pub(crate) fn managed_artifact_page(&self,run:&str,token:&str,assignment:&str,id:&str,offset:usize,max:usize)->Result<(ChatArtifact,Vec<u8>)>{
        if max>PREVIEW_BYTES{return Err("Artifact page exceeds bounded read".into());}
        let db=self.0.lock().unwrap();let (chat,meta)=self.managed_artifact_metadata_in(&db,run,token,assignment,id)?;
        let bytes=read_page_in(&db,&chat,&meta,offset,max)?;Ok((meta,bytes))
    }
    pub(crate) fn managed_artifact_blob(&self,run:&str,token:&str,assignment:&str,id:&str)->Result<(ChatArtifact,Vec<u8>)>{
        let db=self.0.lock().unwrap();let (chat,meta)=self.managed_artifact_metadata_in(&db,run,token,assignment,id)?;
        whole_preview(&db,&chat,meta)
    }
    pub(crate) fn publish_managed_artifact(&self,run:&str,token:&str,assignment:&str,name:&str,bytes:Vec<u8>)->Result<ChatArtifact>{
        self.publish_artifact_draft(run,token,assignment,ArtifactDraft::new(name,bytes)?,None)
    }
    pub(crate) fn publish_managed_artifact_path(&self,run:&str,token:&str,assignment:&str,name:&str,path:&Path)->Result<ChatArtifact>{
        let (file,scope)=self.open_managed_artifact_source(run,token,assignment,path)?;
        let draft=ArtifactDraft::from_file(name,file)?;
        self.publish_artifact_draft(run,token,assignment,draft,Some(scope))
    }
    fn publish_artifact_draft(&self,run:&str,token:&str,assignment:&str,draft:ArtifactDraft,scope:Option<(i64,i64,String,bool)>)->Result<ChatArtifact>{
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction().map_err(err)?;
        let r=pool_store::check_runtime(&tx,run,token)?;
        let bound=pool_store::check_assignment(&tx,&r,assignment)?;
        if let Some(scope)=scope.as_ref(){self.revalidate_managed_artifact_source(&tx,run,token,assignment,scope)?;}
        let prior=tx.query_row(&format!("SELECT {FIELDS} FROM artifact_catalog WHERE chat=?1 AND publisher_run=?2
            AND publisher_assignment=?3 AND name=?4 AND sha256=?5 AND source='assistant_publish'"),
            params![bound.chat_id,run,assignment,draft.name,draft.digest],row).optional().map_err(err)?;
        if let Some(prior)=prior{return Ok(prior);}
        let mut meta=draft.record();
        meta.source=ArtifactSource::AssistantPublish;
        Self::insert_chat_artifact(&tx,&bound.chat_id,&meta,&draft,Some((run,assignment)))?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(meta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunked_owner_artifacts_no_count_cap_bounded_read_export_delete(){
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=s.create_pool_chat("Synthetic chunks",false).unwrap();
        let other=s.create_pool_chat("Other fixture",false).unwrap();
        let root=std::env::current_dir().unwrap().join("target");
        let out=root.join(format!("artifact-export-fixture-{}.bin",Uuid::new_v4()));
        let mut items=(0..12).map(|i|ArtifactDraft::new(&format!("small-{i}.txt"),vec![b'a'+i]).unwrap()).collect::<Vec<_>>();
        let bytes=(0..10*1024*1024).map(|i|(i%251) as u8).collect::<Vec<_>>();
        items.push(ArtifactDraft::new("big.bin",bytes.clone()).unwrap());
        let (_,worker)=s.connect_fresh_worker("gpt-6.2-sol",None,None,None).unwrap();
        let assigned=s.assign_pool_runtime(&worker.run_id,&chat).unwrap();
        let mid=s.send_user_composed_with_artifacts(&chat,Some(&assigned.id),"Synthetic many files",&[],None,&items).unwrap();
        let rows=s.list_message_artifacts(&chat,mid).unwrap();
        assert_eq!(rows.len(),13);
        let big=rows.iter().find(|r|r.name=="big.bin").unwrap();
        let (_meta,page)=s.chat_artifact_page(&chat,&big.id,CHUNK_BYTES-17,40).unwrap();
        assert_eq!(page,bytes[CHUNK_BYTES-17..CHUNK_BYTES+23]);
        assert!(s.chat_artifact_page(&other,&big.id,0,1).is_err());
        s.export_chat_artifact(&chat,&big.id,&out).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(),bytes);
        assert!(s.export_chat_artifact(&chat,&big.id,&out).is_err());std::fs::remove_file(out).unwrap();
        let db=s.0.lock().unwrap();
        let n:i64=db.query_row("SELECT count(*) FROM artifact_chunks WHERE artifact_id=?1",[&big.id],|r|r.get(0)).unwrap();
        assert_eq!(n,10);
        db.execute("DELETE FROM chat_artifacts WHERE id=?1",[&big.id]).unwrap();
        assert_eq!(db.query_row("SELECT count(*) FROM artifact_chunks WHERE artifact_id=?1",[&big.id],|r|r.get::<_,i64>(0)).unwrap(),0);
    }

    #[test]
    fn artifact_native_agent_image_projects_stored_bytes_without_a_source_path() {
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=s.create_pool_chat("Artifact image",false).unwrap();
        let other=s.create_pool_chat("Artifact isolation",false).unwrap();
        let image=crate::attachments::fixture();
        let mid={
            let db=s.0.lock().unwrap();
            let mid=Store::append(&db,&chat,"agent","Synthetic historical output","fixture-image").unwrap();
            Store::insert_image(&db,mid,"no-such-source",&image).unwrap();
            mid
        };
        let a=s.list_chat_artifacts(&chat).unwrap().pop().unwrap();
        assert_eq!(a.message_id,Some(mid));
        assert_eq!(a.id,format!("message-image:{mid}"));
        assert_eq!(s.chat_artifact_blob(&chat,&a.id).unwrap().1,image.bytes);
        assert!(s.chat_artifact_blob(&other,&a.id).is_err());
        assert!(!serde_json::to_string(&a).unwrap().contains("no-such-source"));
    }

    #[test]
    fn artifact_snapshot_reopens_after_source_removal_and_denies_another_chat() {
        let fixture=std::env::current_dir().unwrap().join("target").join(format!("artifact-reopen-{}",Uuid::new_v4()));
        std::fs::create_dir(&fixture).unwrap();
        let source=fixture.join("opaque-fixture.blob");
        let path=fixture.join("fixture.sqlite3");
        let contents=b"\x00fixture\r\n\xffopaque\x91";
        std::fs::write(&source,contents).unwrap();
        let staged=ArtifactDraft::from_path(&source).unwrap();
        // Changes to the file after the initial attachment cannot affect what is sent.
        std::fs::write(&source,b"Changed source").unwrap();
        let (chat,other,id,mid)={
            let s=Store::open_with_desktop(&path,true).unwrap();
            let chat=s.create_pool_chat("Artifact reopen",false).unwrap();
            let other=s.create_pool_chat("Artifact isolation",false).unwrap();
            let run=Uuid::new_v4().to_string();
            s.queue_pool_launch(&run,Some(&chat),None,"gpt-6.2-sol","worker",20).unwrap();
            let handoff=s.pool_handoff(&run).unwrap();
            let invitation=handoff["invitation"].as_str().unwrap();
            s.ack_pool_launch(&run,invitation,true).unwrap();
            let worker=s.connect_pool_runtime_fixture(&run,invitation).unwrap();
            let assignment=worker.assignment.as_ref().unwrap();
            let mid=s.send_user_composed_with_artifacts(&chat,Some(&assignment.id),"Fixture",&[],None,&[staged]).unwrap();
            let a=s.list_chat_artifacts(&chat).unwrap().pop().unwrap();
            assert_eq!(a.message_id,Some(mid));
            let stored=s.history(&chat).unwrap().pop().unwrap();
            assert!(stored.text.contains(&a.id) && stored.text.contains(&a.sha256));
            (chat,other,a.id,mid)
        };
        std::fs::remove_file(source).unwrap();
        {
            let s=Store::open(&path).unwrap();
            let (artifact,original)=s.chat_artifact_blob(&chat,&id).unwrap();
            assert_eq!(artifact.message_id,Some(mid));
            assert_eq!(artifact.kind,ArtifactKind::Opaque);
            assert_eq!(artifact.source,ArtifactSource::AttachedFile);
            assert_eq!(artifact.mime,"application/octet-stream");
            assert_eq!(original,contents);
            assert_eq!(artifact.sha256,digest(contents));
            assert!(s.chat_artifact_blob(&other,&id).is_err());
            assert!(s.list_chat_artifacts(&other).unwrap().is_empty());
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn artifact_opaque_fallback_is_not_suffix_based_and_names_are_safe() {
        for bad in ["../secret.txt","CON.txt","LPT¹.md","snapshot.png:other.txt"] {
            assert!(ArtifactDraft::new(bad,b"fixture".to_vec()).is_err(),"{bad}");
        }
        let unknown=ArtifactDraft::new("a.pdf",b"\x00fixture".to_vec()).unwrap();
        assert_eq!(unknown.kind,ArtifactKind::Opaque);
        assert_eq!(unknown.size(),8);
        let disguised=ArtifactDraft::new("not-png.png",b"\x89PNG\x0d\x0a\x1a\x0a".to_vec()).unwrap();
        assert_eq!(disguised.kind,ArtifactKind::Opaque);
        assert_eq!(ArtifactDraft::new("not-utf8.md",vec![0xff]).unwrap().kind,ArtifactKind::Opaque);
        let png=crate::attachments::fixture();
        assert_eq!(ArtifactDraft::new("elsewhere.blob",png.bytes).unwrap().kind,ArtifactKind::Image);
        assert_eq!(ArtifactDraft::new("empty.ext",vec![]).unwrap().size(),0);
    }

    #[test]
    fn version14_upgrade_keeps_old_inline_original_and_reply_link(){
        let path=std::env::current_dir().unwrap().join("target").join(format!("artifact-v14-{}.sqlite3",Uuid::new_v4()));
        let (chat,mid,id)={
            let s=Store::open_with_desktop(&path,true).unwrap();
            let chat=s.create_pool_chat("Artifact v13 fixture",false).unwrap();
            let (_,worker)=s.connect_fresh_worker("gpt-6.2-sol",None,None,None).unwrap();
            let assignment=s.assign_pool_runtime(&worker.run_id,&chat).unwrap();
            let artifact=s.publish_managed_artifact(&worker.run_id,&worker.runtime_token,&assignment.id,"old.txt",b"old exact".to_vec()).unwrap();
            let mid=s.send_pool_composed_bound(&worker.run_id,&worker.runtime_token,&assignment.id,"old reply","v13-artifact-fixture","intermediate",None,None).unwrap().0;
            let db=s.0.lock().unwrap();
            db.execute("INSERT INTO artifact_reply_links VALUES(?1,?2,0)",params![mid,artifact.id]).unwrap();
            // Re-create the actual v13 table constraints while preserving rows.
            db.execute_batch("CREATE TEMP TABLE saved_artifacts AS SELECT * FROM chat_artifacts;
                CREATE TEMP TABLE saved_links AS SELECT * FROM artifact_reply_links;
                DROP VIEW artifact_catalog; DROP TABLE artifact_reply_links; DROP TABLE artifact_chunks; DROP TABLE chat_artifacts;
                CREATE TABLE chat_artifacts(id TEXT PRIMARY KEY,chat TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
                    name TEXT NOT NULL,kind TEXT NOT NULL CHECK(kind IN ('image','markdown','text','opaque')),mime TEXT NOT NULL,
                    size INTEGER NOT NULL CHECK(size>=0),sha256 TEXT NOT NULL,bytes BLOB NOT NULL CHECK(length(bytes)=size),
                    message_id INTEGER REFERENCES messages(id) ON DELETE CASCADE,publisher_run TEXT,publisher_assignment TEXT,
                    CHECK((message_id IS NOT NULL AND publisher_run IS NULL AND publisher_assignment IS NULL)
                    OR (message_id IS NULL AND publisher_run IS NOT NULL AND publisher_assignment IS NOT NULL)));
                INSERT INTO chat_artifacts SELECT * FROM saved_artifacts;
                CREATE TABLE artifact_reply_links(message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                    artifact_id TEXT NOT NULL REFERENCES chat_artifacts(id) ON DELETE CASCADE,
                    ordinal INTEGER NOT NULL CHECK(ordinal>=0 AND ordinal<8), PRIMARY KEY(message_id,artifact_id),UNIQUE(message_id,ordinal));
                INSERT INTO artifact_reply_links SELECT * FROM saved_links;
                DROP TABLE saved_links; DROP TABLE saved_artifacts;
                DELETE FROM schema_migrations WHERE version=14;").unwrap();
            drop(db);
            (chat,mid,artifact.id)
        };
        for _ in 0..2 {
            let s=Store::open_with_desktop(&path,true).unwrap();
            assert_eq!(s.chat_artifact_blob(&chat,&id).unwrap().1,b"old exact");
            assert!(s.list_chat_artifact_references(&chat).unwrap().iter().any(|a|a.id==id&&a.message_id==Some(mid)));
            let db=s.0.lock().unwrap();
            assert_eq!(db.query_row("SELECT count(*) FROM schema_migrations WHERE version=14",[],|r|r.get::<_,i64>(0)).unwrap(),1);
            assert_eq!(db.query_row("SELECT count(*) FROM pragma_foreign_key_check",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        }
        let _=std::fs::remove_file(&path);
    }

    #[test]
    fn artifact_migration_preserves_ids_and_originals() {
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=s.create_pool_chat("Artifact migration",false).unwrap();
        {
            let db=s.0.lock().unwrap();
            db.execute_batch("DROP VIEW artifact_catalog; DROP TABLE artifact_reply_links; DROP TABLE chat_artifacts;
                CREATE TABLE chat_artifacts(id TEXT PRIMARY KEY,chat TEXT NOT NULL,name TEXT NOT NULL,
                    mime TEXT NOT NULL CHECK(mime IN ('image/png','text/plain','text/markdown')),
                    size INTEGER NOT NULL CHECK(size>0),sha256 TEXT NOT NULL,bytes BLOB NOT NULL,
                    message_id INTEGER,publisher_run TEXT,publisher_assignment TEXT);").unwrap();
            db.execute("INSERT INTO chat_artifacts VALUES(?1,?2,?3,?4,4,?5,?6,NULL,'run','assignment')",
                params!["old-id",chat,"old.txt","text/plain",digest(b"old\n"),&b"old\n"[..]]).unwrap();
            Store::init_artifacts(&db).unwrap();
            Store::init_artifacts(&db).unwrap();
        }
        let (old,bytes)=s.chat_artifact_blob(&chat,"old-id").unwrap();
        assert_eq!((old.kind,old.source),(ArtifactKind::Text,ArtifactSource::AssistantPublish));
        assert_eq!(bytes,b"old\n");
    }
}
