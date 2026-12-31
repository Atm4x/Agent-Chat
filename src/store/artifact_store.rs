//! One typed artifact catalogue over immutable attachment bytes. Historical
//! image and reply-document rows remain their original backing, never copied
//! into another attachment record.
use super::*;
use std::{io::{Read,Write,Seek,SeekFrom}, path::{Path,PathBuf}};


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
    pub storage: &'static str,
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
enum DraftData { Owned(std::sync::Arc<[u8]>), Reference{path:PathBuf,stamp:String,hashes:Vec<String>} }
pub(super) struct ArtifactRoot { path:PathBuf, ephemeral:bool }
impl Drop for ArtifactRoot{
    fn drop(&mut self){
        if self.ephemeral{
            if let Ok(entries)=std::fs::read_dir(&self.path){for entry in entries.flatten(){if entry.file_type().is_ok_and(|t|t.is_file()){let _=std::fs::remove_file(entry.path());}}}
            let _=std::fs::remove_dir(&self.path);
        }
    }
}
fn hex_digest(digest:&[u8])->String{digest.iter().map(|b|format!("{b:02x}")).collect()}
fn object_id_valid(digest:&str)->bool{digest.len()==64&&digest.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'a'..=b'f'))}
fn root_for_database(path:&Path)->Result<PathBuf>{
    let absolute=std::path::absolute(path).map_err(|e|e.to_string())?;
    let parent=absolute.parent().ok_or("Database requires a parent directory")?;
    let parent=crate::project_context::canonical_directory(parent)?;
    let mut name=absolute.file_name().ok_or("Database filename missing")?.to_os_string();name.push(".artifacts");
    Ok(parent.join(name))
}
pub(super) fn object_root(db:&Connection)->Result<PathBuf>{
    let filename:String=db.query_row("SELECT file FROM pragma_database_list WHERE name='main'",[],|r|r.get(0)).map_err(err)?;
    let root=if filename.is_empty(){
        PathBuf::from(db.query_row("SELECT path FROM temp.agent_chat_artifact_root",[],|r|r.get::<_,String>(0)).map_err(err)?)
    }else{root_for_database(Path::new(&filename))?};
    let meta=std::fs::symlink_metadata(&root).map_err(|_|"Artifact object directory unavailable")?;
    if !meta.is_dir()||crate::managed_path::is_link(&meta)||crate::project_context::canonical_directory(&root)?!=root {
        return Err("Artifact object directory is not a canonical local directory".into());
    }
    Ok(root)
}
fn object_path(db:&Connection,id:&str)->Result<PathBuf>{
    if !object_id_valid(id){return Err("Invalid owned artifact digest".into());}
    Ok(object_root(db)?.join(format!("{id}.blob")))
}
fn file_stamp(file:&std::fs::File)->Result<String>{
    let m=file.metadata().map_err(|_|"Artifact source is missing or unavailable")?;
    if !m.is_file(){return Err("Artifact source is missing or unavailable".into());}
    let modified=m.modified().map_err(|_|"Artifact source timestamp unavailable")?;
    let since=modified.duration_since(std::time::UNIX_EPOCH);
    Ok(match since{Ok(d)=>format!("{}:{}:{}",m.len(),d.as_secs(),d.subsec_nanos()),Err(e)=>format!("{}:-{}:{}",m.len(),e.duration().as_secs(),e.duration().subsec_nanos())})
}
fn checked_reference(path:&Path,size:usize,stamp:&str)->Result<std::fs::File>{
    let m=std::fs::symlink_metadata(path).map_err(|_|"Artifact source is missing or unavailable")?;
    if !m.is_file()||crate::managed_path::is_link(&m)||crate::project_context::canonical_existing(path).ok().as_deref()!=Some(path){
        return Err("Artifact source is missing or unavailable".into());
    }
    let file=crate::managed_path::checked_open(path).map_err(|_|"Artifact source is missing or unavailable")?;
    if file.metadata().map_err(|_|"Artifact source is missing or unavailable")?.len()!=size as u64||file_stamp(&file)?!=stamp{
        return Err("Artifact source changed since it was attached".into());
    }
    Ok(file)
}
fn write_owned_stream(db:&Connection,expected:&str,mut write:impl FnMut(&mut std::fs::File,&mut ring::digest::Context,&mut Vec<String>)->Result<()>)->Result<Vec<String>>{
    let final_path=object_path(db,expected)?;
    let root=final_path.parent().ok_or("Artifact object root unavailable")?;
    let temp=root.join(format!("{}.part",Uuid::new_v4()));
    let mut opts=std::fs::OpenOptions::new();opts.write(true).create_new(true);
    #[cfg(unix)] {use std::os::unix::fs::OpenOptionsExt;opts.mode(0o600);}
    let mut file=opts.open(&temp).map_err(|e|e.to_string())?;
    let outcome=(||->Result<Vec<String>>{
        let mut hash=ring::digest::Context::new(&ring::digest::SHA256);let mut hashes=Vec::new();
        write(&mut file,&mut hash,&mut hashes)?;
        if hex_digest(hash.finish().as_ref())!=expected{return Err("Stored artifact failed integrity check".into());}
        file.sync_all().map_err(|e|e.to_string())?;
        Ok(hashes)
    })();drop(file);
    match outcome{
        Ok(hashes)=>{
            if final_path.exists(){
                let result=crate::managed_path::checked_open(&final_path).and_then(|file|scan_file(file,None))
                    .and_then(|(digest,_,_,_)|if digest==expected{Ok(())}else{Err("Existing owned artifact failed integrity check".into())});
                let removed=std::fs::remove_file(&temp).map_err(|e|e.to_string());
                result?;removed?;
            }else if let Err(e)=std::fs::rename(&temp,&final_path){let _=std::fs::remove_file(&temp);return Err(e.to_string());}
            Ok(hashes)
        },
        Err(e)=>{let _=std::fs::remove_file(&temp);Err(e)}
    }
}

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
    if crate::file_io::opaque_text_header(bytes){return None;}
    Some(text_name_kind(name))
}
fn text_name_kind(name:&str)->(ArtifactKind,&'static str) {
    // Markdown is a rendering hint. Otherwise any validated text is plain text.
    if name.rsplit_once('.').is_some_and(|(_,ext)|matches!(ext.to_ascii_lowercase().as_str(),"md"|"markdown")) {
        (ArtifactKind::Markdown,"text/markdown")
    }else{(ArtifactKind::Text,"text/plain")}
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
fn scan_file(mut file:std::fs::File,name:Option<&str>)->Result<(String,Vec<String>,usize,Option<(ArtifactKind,&'static str)>)>{
    let initial=file_stamp(&file)?;
    let expected_size=usize::try_from(file.metadata().map_err(|e|e.to_string())?.len()).map_err(|_|"File too large for this platform")?;
    let mut hash=ring::digest::Context::new(&ring::digest::SHA256);
    let mut chunk_hashes=Vec::new();let mut buf=vec![0;CHUNK_BYTES];let mut carry=Vec::new();
    let mut valid_text=name.is_some();
    let mut sample=if name.is_some()&&expected_size<=PREVIEW_BYTES{Some(Vec::with_capacity(expected_size))}else{None};
    let mut size=0usize;
    loop {
        let mut n=0;while n<buf.len(){let read=file.read(&mut buf[n..]).map_err(|e|e.to_string())?;if read==0{break;}n+=read;}
        if n==0{break;}
        size=size.checked_add(n).ok_or("Artifact size exceeds address space")?;
        hash.update(&buf[..n]);chunk_hashes.push(digest(&buf[..n]));
        if let Some(sample)=&mut sample{if size<=PREVIEW_BYTES{sample.extend_from_slice(&buf[..n]);}else{return Err("Artifact source changed since it was attached".into());}}
        if valid_text{valid_text=!(size==n&&crate::file_io::opaque_text_header(&buf[..n]))&&valid_text_chunk(&mut carry,&buf[..n]);}
    }
    if size!=expected_size||file_stamp(&file)?!=initial{return Err("Artifact source changed since it was attached".into());}
    let kind=name.map(|name|if let Some(sample)=sample{classify(name,&sample)}else if valid_text&&carry.is_empty(){text_name_kind(name)}else{(ArtifactKind::Opaque,"application/octet-stream")});
    Ok((hex_digest(hash.finish().as_ref()),chunk_hashes,size,kind))
}
impl ArtifactDraft {
    pub(crate) fn new(name: &str, bytes: Vec<u8>) -> Result<Self> {
        safe_filename(name)?;
        let (kind,mime)=classify(name,&bytes);
        Ok(Self{name:name.into(),kind,mime,digest:digest(&bytes),size:bytes.len(),data:DraftData::Owned(bytes.into())})
    }
    pub(crate) fn from_path(path: &Path) -> Result<Self> {
        let name=path.file_name().and_then(|v|v.to_str()).ok_or("Expected a UTF-8 file name")?;
        safe_filename(name)?;
        let path=crate::project_context::canonical_existing(path)?;
        let file=crate::managed_path::checked_open(&path)?;
        Self::from_file(name,file,path)
    }
    fn from_file(name:&str,file:std::fs::File,path:PathBuf)->Result<Self>{
        safe_filename(name)?;
        let stamp=file_stamp(&file)?;
        let (digest,hashes,size,kind)=scan_file(file,Some(name))?;
        let (kind,mime)=kind.unwrap();
        Ok(Self{name:name.into(),kind,mime,size,digest,data:DraftData::Reference{path,stamp,hashes}})
    }
    pub(crate) fn size(&self)->usize {self.size}
    pub(crate) fn kind(&self)->ArtifactKind {self.kind}
    pub(crate) fn is_reference(&self)->bool{matches!(self.data,DraftData::Reference{..})}
    pub(super) fn record(&self)->ChatArtifact {
        Artifact{id:Uuid::new_v4().to_string(),name:self.name.clone(),kind:self.kind,
            source:ArtifactSource::AttachedFile,mime:self.mime.into(),size:self.size(),
            sha256:self.digest.clone(),message_id:None,storage:if self.is_reference(){"reference"}else{"owned"}}
    }
}

const FIELDS:&str="id,name,kind,source,mime,size,sha256,message_id,storage";
const SNAPSHOT_SCHEMA:&str="CREATE TABLE chat_artifacts(
    id TEXT PRIMARY KEY, chat TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    name TEXT NOT NULL, kind TEXT NOT NULL CHECK(kind IN ('image','markdown','text','opaque')),
    mime TEXT NOT NULL, size INTEGER NOT NULL CHECK(size>=0), sha256 TEXT NOT NULL,
    bytes BLOB CHECK(bytes IS NULL OR length(bytes)=size),
    message_id INTEGER REFERENCES messages(id) ON DELETE CASCADE,
    publisher_run TEXT, publisher_assignment TEXT,
    CHECK((message_id IS NOT NULL AND publisher_run IS NULL AND publisher_assignment IS NULL)
        OR (message_id IS NULL AND publisher_run IS NOT NULL AND publisher_assignment IS NOT NULL)))";
const V14_CATALOG_SCHEMA:&str="CREATE VIEW IF NOT EXISTS artifact_catalog AS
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

const REFERENCE_SCHEMA:&str="CREATE TABLE chat_artifacts(
    id TEXT PRIMARY KEY, chat TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    name TEXT NOT NULL, kind TEXT NOT NULL CHECK(kind IN ('image','markdown','text','opaque')),
    mime TEXT NOT NULL, size INTEGER NOT NULL CHECK(size>=0), sha256 TEXT NOT NULL,
    storage TEXT NOT NULL CHECK(storage IN ('reference','owned')), reference_path TEXT, reference_stamp TEXT,
    message_id INTEGER REFERENCES messages(id) ON DELETE CASCADE,
    publisher_run TEXT, publisher_assignment TEXT,
    CHECK((storage='reference' AND reference_path IS NOT NULL AND reference_stamp IS NOT NULL)
        OR (storage='owned' AND reference_path IS NULL AND reference_stamp IS NULL)),
    CHECK((message_id IS NOT NULL AND publisher_run IS NULL AND publisher_assignment IS NULL)
        OR (message_id IS NULL AND publisher_run IS NOT NULL AND publisher_assignment IS NOT NULL)))";
const CATALOG_SCHEMA:&str="CREATE VIEW IF NOT EXISTS artifact_catalog AS
    SELECT id,chat,name,kind,CASE WHEN message_id IS NULL THEN 'assistant_publish' ELSE 'attached_file' END AS source,
        mime,size,sha256,message_id,storage,publisher_run,publisher_assignment,
        CASE WHEN message_id IS NULL THEN 'agent' ELSE 'user' END AS author,rowid AS sort_key FROM chat_artifacts
    UNION ALL SELECT 'reply-document:'||m.id,m.agent,json_extract(d.info,'$.name'),'markdown','assistant_document',
        json_extract(d.info,'$.mime'),json_extract(d.info,'$.size_bytes'),json_extract(d.info,'$.sha256'),m.id,'owned',
        o.run_id,o.assignment_id,m.role,m.id FROM pool_chat_documents d JOIN messages m ON m.id=d.message_id
        JOIN pool_message_origin o ON o.message_id=m.id WHERE m.role='agent' AND o.source='managed_mcp' AND json_valid(d.info)
    UNION ALL SELECT 'message-image:'||m.id,m.agent,json_extract(i.info,'$.name'),'image','message_image',
        json_extract(i.info,'$.mime'),json_extract(i.info,'$.size_bytes'),json_extract(i.info,'$.sha256'),m.id,'owned',
        o.run_id,o.assignment_id,m.role,m.id FROM message_images i JOIN messages m ON m.id=i.message_id
        LEFT JOIN pool_message_origin o ON o.message_id=m.id AND o.source='managed_mcp'
        WHERE m.role IN ('user','agent') AND json_valid(i.info)";

// Sender-side reads remain limited to the exact live assignment. Historic
// owner files become visible on actual delivery; a neighbouring assignment
// or a guessed artifact ID cannot make the byte data visible.
const MANAGED_VISIBLE:&str="(a.message_id IS NULL OR a.message_id>(SELECT after_id FROM pool_assignments WHERE id=?3) OR EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.assignment_id=?3 AND b.message_id=a.message_id))
 AND ((a.author='agent' AND a.publisher_run=?2 AND a.publisher_assignment=?3)
 OR (a.author='user' AND EXISTS (SELECT 1 FROM managed_signature_checks r
    WHERE r.message_id=a.message_id AND r.run_id=?2 AND r.assignment_id=?3)))";

const INBOX_MESSAGE_CURRENT:&str="EXISTS (
    SELECT 1 FROM messages m JOIN agent_receipts r ON r.message_id=m.id
    LEFT JOIN inbox_entries e ON e.message_id=m.id WHERE m.id=?4 AND m.agent=?1 AND m.role='user'
    AND EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.assignment_id=?3 AND b.message_id=m.id AND b.run_id=?2) AND e.revision IS ?5 AND r.acknowledged=0 AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=m.id AND d.superseded_by IS NOT NULL)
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
    Ok(Artifact{id,name,kind,source,mime,size:usize::try_from(r.get::<_,i64>(5)?).map_err(|_|rusqlite::Error::InvalidQuery)?,sha256:r.get(6)?,message_id,storage:if r.get::<_,String>(8)?=="reference"{"reference"}else{"owned"}})
}
fn integrity((a,bytes):(ChatArtifact,Vec<u8>))->Result<(ChatArtifact,Vec<u8>)>{
    if bytes.len()!=a.size || digest(&bytes)!=a.sha256{return Err("Stored artifact failed its integrity check".into());}
    Ok((a,bytes))
}

fn backing(db:&Connection,chat:&str,artifact:&ChatArtifact)->Result<(std::fs::File,PathBuf,bool)>{
    if let Some((kind,reference,stamp))=db.query_row("SELECT storage,reference_path,reference_stamp FROM chat_artifacts WHERE chat=?1 AND id=?2",
        params![chat,artifact.id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,Option<String>>(2)?))).optional().map_err(err)?{
        if kind=="reference"{
            let path=PathBuf::from(reference.ok_or("Artifact source is missing or unavailable")?);
            let f=checked_reference(&path,artifact.size,stamp.as_deref().ok_or("Artifact source stamp unavailable")?)?;
            return Ok((f,path,true));
        }
        let path=object_path(db,&artifact.sha256)?;
        let file=crate::managed_path::checked_open(&path).map_err(|_|"Owned artifact object unavailable")?;
        if file.metadata().map_err(|e|e.to_string())?.len()!=artifact.size as u64{return Err("Stored artifact failed integrity check".into());}
        return Ok((file,path,false));
    }
    // Historical document/image handles keep their exact IDs and metadata.
    let (table,prefix)=if artifact.id.starts_with("reply-document:"){("pool_chat_documents","reply-document:")}else{("message_images","message-image:")};
    let mid=artifact.id.strip_prefix(prefix).and_then(|v|v.parse::<i64>().ok()).ok_or("Artifact unavailable")?;
    let hash:String=db.query_row(&format!("SELECT x.object_digest FROM {table} x JOIN messages m ON m.id=x.message_id WHERE m.agent=?1 AND m.id=?2"),params![chat,mid],|r|r.get(0)).map_err(err)?;
    let path=object_path(db,&hash)?;let file=crate::managed_path::checked_open(&path).map_err(|_|"Owned artifact object unavailable")?;
    Ok((file,path,false))
}
fn read_page_in(db:&Connection,chat:&str,artifact:&ChatArtifact,offset:usize,max:usize)->Result<Vec<u8>> {
    if offset>artifact.size{return Err("byte_offset is beyond the original artifact".into());}
    let end=offset.saturating_add(max).min(artifact.size);
    let (mut file,_,reference)=backing(db,chat,artifact)?;
    if end==offset{return Ok(Vec::new());}
    let modern:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM chat_artifacts WHERE chat=?1 AND id=?2)",params![chat,artifact.id],|r|r.get(0)).map_err(err)?;
    if !modern{
        // Historical image/document inputs retain their original bounded size.
        if artifact.size>PREVIEW_BYTES{return Err("Historical artifact exceeds bounded preview".into());}
        let mut bytes=Vec::new();file.take((PREVIEW_BYTES+1) as u64).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
        if bytes.len()!=artifact.size||digest(&bytes)!=artifact.sha256{return Err("Stored artifact failed its integrity check".into());}
        return Ok(bytes[offset..end].to_vec());
    }
    let failure=if reference{"Artifact source changed since it was attached"}else{"Stored artifact chunk failed its integrity check"};
    let mut result=Vec::with_capacity(end-offset);
    let mut q=db.prepare("SELECT sha256 FROM artifact_chunk_hashes WHERE artifact_id=?1 AND ordinal=?2").map_err(err)?;
    for index in offset/CHUNK_BYTES..=(end-1)/CHUNK_BYTES{
        let hash:String=q.query_row(params![artifact.id,index as i64],|r|r.get(0)).map_err(err)?;
        let base=index*CHUNK_BYTES;
        let mut bytes=vec![0;CHUNK_BYTES.min(artifact.size-base)];
        file.seek(SeekFrom::Start(base as u64)).map_err(|_|failure)?;
        file.read_exact(&mut bytes).map_err(|_|failure)?;
        if digest(&bytes)!=hash{return Err(failure.into());}
        result.extend_from_slice(&bytes[offset.saturating_sub(base)..(end-base).min(bytes.len())]);
    }
    if result.len()!=end-offset{return Err(failure.into());}
    Ok(result)
}
fn whole_preview(db:&Connection,chat:&str,artifact:ChatArtifact)->Result<(ChatArtifact,Vec<u8>)>{
    if artifact.size>PREVIEW_BYTES{return Err("Artifact exceeds the bounded in-memory preview; use paged read or export".into());}
    let bytes=read_page_in(db,chat,&artifact,0,artifact.size)?;
    integrity((artifact,bytes))
}

impl Store {
    pub(super) fn init_artifact_root(db:&Connection,path:&Path)->Result<ArtifactRoot>{
        let ephemeral=path==Path::new(":memory:");
        let root=if ephemeral{crate::project_context::canonical_directory(&std::env::temp_dir())?.join(format!("agent-chat-artifacts-{}",Uuid::new_v4()))}
            else{root_for_database(path)?};
        match std::fs::create_dir(&root){Ok(())=>{},Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists&&!ephemeral=>{},Err(e)=>return Err(e.to_string())}
        db.execute_batch("CREATE TEMP TABLE agent_chat_artifact_root(path TEXT NOT NULL)").map_err(err)?;
        db.execute("INSERT INTO temp.agent_chat_artifact_root VALUES(?1)",[root.to_str().ok_or("Artifact directory must be UTF-8")?]).map_err(err)?;
        object_root(db)?;
        Ok(ArtifactRoot{path:root,ephemeral})
    }
    pub(super) fn put_owned_artifact_object(db:&Connection,bytes:&[u8])->Result<String>{
        let id=digest(bytes);
        let existing=object_path(db,&id)?;
        if existing.exists(){
            let file=crate::managed_path::checked_open(&existing)?;let (actual,_,size,_)=scan_file(file,None)?;
            if actual!=id||size!=bytes.len(){return Err("Existing owned artifact failed integrity check".into());}return Ok(id);
        }
        write_owned_stream(db,&id,|file,hash,parts|{
            for chunk in bytes.chunks(CHUNK_BYTES){file.write_all(chunk).map_err(|e|e.to_string())?;hash.update(chunk);parts.push(digest(chunk));}Ok(())
        })?;
        Ok(id)
    }
    pub(super) fn read_owned_artifact_object(db:&Connection,id:&str,max:usize)->Result<Vec<u8>>{
        let file=crate::managed_path::checked_open(&object_path(db,id)?).map_err(|_|"Owned artifact object unavailable")?;
        if file.metadata().map_err(|e|e.to_string())?.len()>max as u64{return Err("Owned artifact exceeds bounded read".into());}
        let mut bytes=Vec::new();file.take(max.saturating_add(1) as u64).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
        if bytes.len()>max||digest(&bytes)!=id{return Err("Owned artifact failed integrity check".into());}Ok(bytes)
    }
    pub(super) fn init_artifacts(db:&Connection)->Result<()> {
        Self::upgrade_artifact_chunks(db)?;
        Self::upgrade_artifact_references(db)?;
        Ok(())
    }
    pub(super) fn upgrade_artifact_chunks(db:&Connection)->Result<()> {
        let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='chat_artifacts' AND type='table')",[],|r|r.get(0)).map_err(err)?;
        if !exists{return Ok(());}
        let current:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('chat_artifacts') WHERE name='storage')",[],|r|r.get(0)).map_err(err)?;
        if current{return Ok(());}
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
            {V14_CATALOG_SCHEMA};")).map_err(err)
    }
    pub(super) fn upgrade_artifact_references(db:&Connection)->Result<()> {
        let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='chat_artifacts' AND type='table')",[],|r|r.get(0)).map_err(err)?;
        let modern:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('chat_artifacts') WHERE name='storage')",[],|r|r.get(0)).map_err(err)?;
        if modern {
            let needs_legacy:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('message_images') WHERE name='bytes')
                OR EXISTS(SELECT 1 FROM pragma_table_info('pool_chat_documents') WHERE name='content')
                OR NOT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='artifact_catalog' AND type='view')",[],|r|r.get(0)).map_err(err)?;
            if !needs_legacy{return Ok(());}
            db.execute_batch("SAVEPOINT legacy_reference_upgrade; DROP VIEW IF EXISTS artifact_catalog;").map_err(err)?;
            let result=Self::upgrade_legacy_artifact_payloads(db).and_then(|()|db.execute_batch(CATALOG_SCHEMA).map_err(err));
            if result.is_err(){let _=db.execute_batch("ROLLBACK TO legacy_reference_upgrade; RELEASE legacy_reference_upgrade;");}else{db.execute_batch("RELEASE legacy_reference_upgrade;").map_err(err)?;}
            return result;
        }
        db.execute_batch("SAVEPOINT reference_artifact_upgrade; DROP VIEW IF EXISTS artifact_catalog;").map_err(err)?;
        let result=(||->Result<()>{
            Self::upgrade_legacy_artifact_payloads(db)?;
            if exists{
                db.execute_batch("CREATE TEMP TABLE artifact_v15_links AS SELECT * FROM artifact_reply_links; DROP TABLE artifact_reply_links;
                    ALTER TABLE chat_artifacts RENAME TO artifact_v15_old;").map_err(err)?;
            }
            db.execute_batch(&format!("{REFERENCE_SCHEMA};
                CREATE TABLE artifact_chunk_hashes(artifact_id TEXT NOT NULL REFERENCES chat_artifacts(id) ON DELETE CASCADE,
                    ordinal INTEGER NOT NULL CHECK(ordinal>=0),sha256 TEXT NOT NULL,PRIMARY KEY(artifact_id,ordinal));
                CREATE TABLE artifact_reply_links(message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                    artifact_id TEXT NOT NULL REFERENCES chat_artifacts(id) ON DELETE CASCADE,ordinal INTEGER NOT NULL CHECK(ordinal>=0),
                    PRIMARY KEY(message_id,artifact_id),UNIQUE(message_id,ordinal));")).map_err(err)?;
            if exists {
                let mut ids=db.prepare("SELECT id,size,sha256,bytes IS NOT NULL FROM artifact_v15_old ORDER BY rowid").map_err(err)?;
                let mut rows=ids.query([]).map_err(err)?;
                while let Some(row)=rows.next().map_err(err)?{
                    let id:String=row.get(0).map_err(err)?;let size:i64=row.get(1).map_err(err)?;let hash:String=row.get(2).map_err(err)?;let inline:bool=row.get(3).map_err(err)?;
                    let hashes=write_owned_stream(db,&hash,|out,acc,parts|{
                        let mut observed=0i64;
                        if inline{
                            let bytes:Vec<u8>=db.query_row("SELECT bytes FROM artifact_v15_old WHERE id=?1",[&id],|r|r.get(0)).map_err(err)?;
                            for chunk in bytes.chunks(CHUNK_BYTES){out.write_all(chunk).map_err(|e|e.to_string())?;acc.update(chunk);parts.push(digest(chunk));observed+=chunk.len() as i64;}
                        }else{
                            let mut q=db.prepare("SELECT bytes,sha256 FROM artifact_chunks WHERE artifact_id=?1 ORDER BY ordinal").map_err(err)?;
                            let mut chunks=q.query([&id]).map_err(err)?;
                            while let Some(c)=chunks.next().map_err(err)?{
                                let bytes:Vec<u8>=c.get(0).map_err(err)?;let prior:String=c.get(1).map_err(err)?;
                                if digest(&bytes)!=prior{return Err("Pre-v15 stored artifact failed chunk integrity check".into());}
                                out.write_all(&bytes).map_err(|e|e.to_string())?;acc.update(&bytes);parts.push(prior);observed+=bytes.len() as i64;
                            }
                        }
                        if observed!=size{return Err("Pre-v15 stored artifact size mismatch".into());}Ok(())
                    })?;
                    db.execute("INSERT INTO chat_artifacts(id,chat,name,kind,mime,size,sha256,storage,message_id,publisher_run,publisher_assignment)
                        SELECT id,chat,name,kind,mime,size,sha256,'owned',message_id,publisher_run,publisher_assignment FROM artifact_v15_old WHERE id=?1",[&id]).map_err(err)?;
                    for (n,hash) in hashes.iter().enumerate(){db.execute("INSERT INTO artifact_chunk_hashes VALUES(?1,?2,?3)",params![id,n as i64,hash]).map_err(err)?;}
                }
                drop(rows);drop(ids);
                db.execute_batch("INSERT INTO artifact_reply_links SELECT * FROM artifact_v15_links; DROP TABLE artifact_v15_links;
                    DROP TABLE artifact_chunks; DROP TABLE artifact_v15_old;").map_err(err)?;
            }
            db.execute_batch(&format!("CREATE INDEX IF NOT EXISTS chat_artifacts_chat ON chat_artifacts(chat,message_id);
                CREATE INDEX IF NOT EXISTS artifact_reply_by_artifact ON artifact_reply_links(artifact_id,message_id);
                {CATALOG_SCHEMA};")).map_err(err)?;
            Ok(())
        })();
        if result.is_err(){let _=db.execute_batch("ROLLBACK TO reference_artifact_upgrade; RELEASE reference_artifact_upgrade;");}else{db.execute_batch("RELEASE reference_artifact_upgrade;").map_err(err)?;}
        result
    }
    pub(super) fn collect_artifact_objects_in(db:&Connection)->Result<()> {
        let root=object_root(db)?;
        for entry in std::fs::read_dir(root).map_err(|e|e.to_string())?{
            let entry=entry.map_err(|e|e.to_string())?;let path=entry.path();
            let Some(name)=path.file_name().and_then(|v|v.to_str())else{continue;};
            if let Some(part)=name.strip_suffix(".checkpoint.part").or_else(||name.strip_suffix(".part")){
                if Uuid::parse_str(part).is_ok()&&entry.file_type().map_err(|e|e.to_string())?.is_file(){std::fs::remove_file(path).map_err(|e|e.to_string())?;}
                continue;
            }
            if let Some(hash)=name.strip_suffix(".checkpoint"){
                if object_id_valid(hash)&&entry.file_type().map_err(|e|e.to_string())?.is_file(){
                    let used:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM file_checkpoint_steps WHERE before_digest=?1 OR after_digest=?1)",[hash],|r|r.get(0)).map_err(err)?;
                    if !used{std::fs::remove_file(path).map_err(|e|e.to_string())?;}
                }continue;
            }
            let Some(hash)=name.strip_suffix(".blob")else{continue;};
            if !object_id_valid(hash)||!entry.file_type().map_err(|e|e.to_string())?.is_file(){continue;}
            let used:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM chat_artifacts WHERE storage='owned' AND sha256=?1)
                OR EXISTS(SELECT 1 FROM message_images WHERE object_digest=?1) OR EXISTS(SELECT 1 FROM pool_chat_documents WHERE object_digest=?1)",[hash],|r|r.get(0)).map_err(err)?;
            if !used{std::fs::remove_file(path).map_err(|e|e.to_string())?;}
        }Ok(())
    }
    pub(super) fn insert_chat_artifact(db:&Connection,chat:&str,artifact:&ChatArtifact,draft:&ArtifactDraft,
        publisher:Option<(&str,&str)>)->Result<()> {
        let (storage,path,stamp,hashes)=match &draft.data{
            DraftData::Reference{path,stamp,hashes}=>{
                checked_reference(path,draft.size,stamp)?;
                ("reference",Some(path.to_str().ok_or("Artifact source path must be UTF-8")?),Some(stamp.as_str()),hashes.clone())
            }
            DraftData::Owned(bytes)=>{
                Self::put_owned_artifact_object(db,bytes)?;
                ("owned",None,None,bytes.chunks(CHUNK_BYTES).map(digest).collect())
            }
        };
        db.execute("INSERT INTO chat_artifacts(id,chat,name,kind,mime,size,sha256,storage,reference_path,reference_stamp,message_id,publisher_run,publisher_assignment)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",params![artifact.id,chat,artifact.name,artifact.kind.as_str(),
            artifact.mime,i64::try_from(artifact.size).map_err(|e|e.to_string())?,artifact.sha256,storage,path,stamp,artifact.message_id,
            publisher.map(|v|v.0),publisher.map(|v|v.1)]).map_err(err)?;
        let mut q=db.prepare("INSERT INTO artifact_chunk_hashes VALUES(?1,?2,?3)").map_err(err)?;
        for (i,digest) in hashes.iter().enumerate(){q.execute(params![artifact.id,i as i64,digest]).map_err(err)?;}
        Ok(())
    }
    pub(super) fn artifact_message_rows(db:&Connection,chat:&str,mid:i64)->Result<Vec<ChatArtifact>>{
        let mut q=db.prepare(&format!("SELECT {FIELDS} FROM artifact_catalog WHERE chat=?1 AND message_id=?2
            UNION ALL SELECT a.id,a.name,a.kind,a.source,a.mime,a.size,a.sha256,r.message_id,a.storage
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
    /// One query serves both the message attachment references and the
    /// artifact browser's deduplicated list on the same revision.
    pub(crate) fn list_chat_artifact_views(&self,chat:&str)->Result<(Vec<ChatArtifact>,Vec<ChatArtifact>)>{
        let db=self.0.lock().unwrap();
        let mut q=db.prepare("SELECT a.id,a.name,a.kind,a.source,a.mime,a.size,a.sha256,coalesce(l.message_id,a.message_id),a.storage
            FROM artifact_catalog a LEFT JOIN artifact_reply_links l ON l.artifact_id=a.id
            WHERE a.chat=?1 ORDER BY CASE a.source WHEN 'attached_file' THEN 0 WHEN 'assistant_publish' THEN 0 ELSE 1 END,
                a.sort_key DESC,l.message_id DESC").map_err(err)?;
        let mut refs=q.query_map([chat],row).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        let mut seen=std::collections::HashSet::new();
        refs.retain(|a|a.message_id.is_none()||
            seen.insert((a.message_id,a.name.clone(),a.mime.clone(),a.size,a.sha256.clone())));
        let mut artifacts=refs.clone();
        let mut unique=std::collections::HashSet::new();
        artifacts.retain(|a|unique.insert((a.name.clone(),a.mime.clone(),a.size,a.sha256.clone())));
        Ok((artifacts,refs))
    }
    pub(crate) fn list_chat_artifact_references(&self,chat:&str)->Result<Vec<ChatArtifact>>{
        self.list_chat_artifact_views(chat).map(|(_,refs)|refs)
    }
    pub(crate) fn list_chat_artifacts(&self,chat:&str)->Result<Vec<ChatArtifact>>{
        self.list_chat_artifact_views(chat).map(|(artifacts,_)|artifacts)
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
    pub(super) fn artifact_search_bytes(db:&Connection,chat:&str,id:&str,max:usize)->Result<Vec<u8>>{
        let meta=db.query_row(&format!("SELECT {FIELDS} FROM artifact_catalog WHERE chat=?1 AND id=?2"),params![chat,id],row).optional().map_err(err)?.ok_or("Artifact unavailable")?;
        if meta.size>max{return Err("Artifact exceeds search preview budget".into());}
        read_page_in(db,chat,&meta,0,meta.size)
    }
    pub(crate) fn chat_artifact_local_path(&self,chat:&str,id:&str)->Result<PathBuf>{
        let db=self.0.lock().unwrap();
        let meta=db.query_row(&format!("SELECT {FIELDS} FROM artifact_catalog WHERE chat=?1 AND id=?2"),params![chat,id],row).optional().map_err(err)?.ok_or("Artifact unavailable")?;
        let (file,path,reference)=backing(&db,chat,&meta)?;
        drop(db);
        let (digest,_,size,_)=scan_file(file,None)?;
        if digest!=meta.sha256||size!=meta.size{return Err(if reference{"Artifact source changed since it was attached"}else{"Owned artifact failed integrity check"}.into());}
        Ok(path)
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
        let mut q=db.prepare(&format!("SELECT a.id,a.name,a.kind,a.source,a.mime,a.size,a.sha256,coalesce(a.message_id,?4),a.storage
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
            if !stmt.query_row(params![bound.chat_id,run,assignment,mid,revision],|r|r.get::<_,bool>(0)).map_err(err)? {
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
        let (file,scope,target)=self.open_managed_artifact_source(run,token,assignment,path)?;
        let draft=ArtifactDraft::from_file(name,file,target)?;
        self.publish_artifact_draft(run,token,assignment,draft,Some(scope))
    }
    fn publish_artifact_draft(&self,run:&str,token:&str,assignment:&str,draft:ArtifactDraft,scope:Option<(i64,i64,String,bool)>)->Result<ChatArtifact>{
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction().map_err(err)?;
        let r=pool_store::check_runtime(&tx,run,token)?;
        let bound=pool_store::check_assignment(&tx,&r,assignment)?;
        if let Some(scope)=scope.as_ref(){self.revalidate_managed_artifact_source(&tx,run,token,assignment,scope)?;}
        let prior=tx.query_row(&format!("SELECT {FIELDS} FROM artifact_catalog WHERE chat=?1 AND publisher_run=?2
            AND publisher_assignment=?3 AND name=?4 AND sha256=?5 AND source='assistant_publish'
            AND id IN (SELECT id FROM chat_artifacts WHERE storage=?6 AND reference_path IS ?7 AND reference_stamp IS ?8)"),
            params![bound.chat_id,run,assignment,draft.name,draft.digest,if draft.is_reference(){"reference"}else{"owned"},
                match &draft.data{DraftData::Reference{path,..}=>path.to_str(),_=>None},
                match &draft.data{DraftData::Reference{stamp,..}=>Some(stamp.as_str()),_=>None}],row).optional().map_err(err)?;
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
        items.push(ArtifactDraft::new("same.txt",vec![b'a']).unwrap());
        let (_,worker)=s.connect_fresh_worker("gpt-6.2-sol",None,None,None).unwrap();
        let assigned=s.assign_pool_runtime(&worker.run_id,&chat).unwrap();
        let mid=s.send_user_composed_with_artifacts(&chat,Some(&assigned.id),"Synthetic many files",&[],None,&items).unwrap();
        let rows=s.list_message_artifacts(&chat,mid).unwrap();
        assert_eq!(rows.len(),14);
        let first=rows.iter().find(|r|r.name=="small-0.txt").unwrap();
        let duplicate=rows.iter().find(|r|r.name=="same.txt").unwrap();
        let object=s.chat_artifact_local_path(&chat,&first.id).unwrap();
        assert_eq!(s.chat_artifact_local_path(&chat,&duplicate.id).unwrap(),object);
        let big=rows.iter().find(|r|r.name=="big.bin").unwrap();
        let (_meta,page)=s.chat_artifact_page(&chat,&big.id,CHUNK_BYTES-17,40).unwrap();
        assert_eq!(page,bytes[CHUNK_BYTES-17..CHUNK_BYTES+23]);
        assert!(s.chat_artifact_page(&other,&big.id,0,1).is_err());
        s.export_chat_artifact(&chat,&big.id,&out).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(),bytes);
        assert!(s.export_chat_artifact(&chat,&big.id,&out).is_err());std::fs::remove_file(out).unwrap();
        let db=s.0.lock().unwrap();
        let n:i64=db.query_row("SELECT count(*) FROM artifact_chunk_hashes WHERE artifact_id=?1",[&big.id],|r|r.get(0)).unwrap();
        assert_eq!(n,10);
        db.execute("DELETE FROM chat_artifacts WHERE id=?1",[&big.id]).unwrap();
        assert_eq!(db.query_row("SELECT count(*) FROM artifact_chunk_hashes WHERE artifact_id=?1",[&big.id],|r|r.get::<_,i64>(0)).unwrap(),0);
        db.execute("DELETE FROM chat_artifacts WHERE id=?1",[&first.id]).unwrap();Store::collect_artifact_objects_in(&db).unwrap();assert!(object.exists());
        db.execute("DELETE FROM chat_artifacts WHERE id=?1",[&duplicate.id]).unwrap();Store::collect_artifact_objects_in(&db).unwrap();assert!(!object.exists());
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
        // A link intentionally retains its original source, not a byte snapshot.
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
        {
            let s=Store::open(&path).unwrap();
            let (artifact,original)=s.chat_artifact_blob(&chat,&id).unwrap();
            assert_eq!(artifact.message_id,Some(mid));
            assert_eq!(artifact.kind,ArtifactKind::Opaque);
            assert_eq!(artifact.source,ArtifactSource::AttachedFile);
            assert_eq!(artifact.mime,"application/octet-stream");
            assert_eq!(original,contents);
            assert_eq!(artifact.sha256,digest(contents));
            assert_eq!(artifact.storage,"reference");
            assert_eq!(s.chat_artifact_local_path(&chat,&id).unwrap(),crate::project_context::canonical_existing(&source).unwrap());
            std::fs::write(&source,b"Changed source").unwrap();
            assert!(s.chat_artifact_blob(&chat,&id).unwrap_err().contains("source changed"));
            std::fs::remove_file(&source).unwrap();
            assert!(s.chat_artifact_blob(&chat,&id).unwrap_err().contains("source is missing"));
            assert!(s.chat_artifact_blob(&other,&id).is_err());
            assert!(s.list_chat_artifacts(&other).unwrap().is_empty());
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn artifact_text_content_and_streamed_reference_are_suffix_neutral(){
        for name in ["Architecture.lean","README","source.unusual","text.bin"]{assert_eq!(ArtifactDraft::new(name,b"valid source\n".to_vec()).unwrap().kind,ArtifactKind::Text);}
        for name in ["binary.lean","binary.unknown"]{assert_eq!(ArtifactDraft::new(name,vec![0,255]).unwrap().kind,ArtifactKind::Opaque);}
        assert_eq!(ArtifactDraft::new("report.unusual",b"%PDF-1.6\n".to_vec()).unwrap().kind,ArtifactKind::Opaque);
        let dir=std::env::current_dir().unwrap().join("target").join(format!("artifact-content-{}",Uuid::new_v4()));std::fs::create_dir(&dir).unwrap();let file=dir.join("README");
        let text="line of valid text\n".repeat(PREVIEW_BYTES/19+20);assert!(text.len()>PREVIEW_BYTES);std::fs::write(&file,text).unwrap();assert_eq!(ArtifactDraft::from_path(&file).unwrap().kind,ArtifactKind::Text);std::fs::remove_dir_all(dir).unwrap();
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
    fn version15_upgrade_keeps_old_inline_original_and_reply_link(){
        let path=std::env::current_dir().unwrap().join("target").join(format!("artifact-v15-{}.sqlite3",Uuid::new_v4()));
        let large_bytes=vec![42u8;2*CHUNK_BYTES+17];
        let (chat,mid,id,large_id)={
            let s=Store::open_with_desktop(&path,true).unwrap();
            let chat=s.create_pool_chat("Artifact v14 fixture",false).unwrap();
            let (_,worker)=s.connect_fresh_worker("gpt-6.2-sol",None,None,None).unwrap();
            let assignment=s.assign_pool_runtime(&worker.run_id,&chat).unwrap();
            let artifact=s.publish_managed_artifact(&worker.run_id,&worker.runtime_token,&assignment.id,"old.txt",b"old exact".to_vec()).unwrap();
            let large=s.publish_managed_artifact(&worker.run_id,&worker.runtime_token,&assignment.id,"chunked.bin",large_bytes.clone()).unwrap();
            let mid=s.send_pool_composed_bound(&worker.run_id,&worker.runtime_token,&assignment.id,"old reply","v14-artifact-fixture","intermediate",None,None).unwrap().0;
            let db=s.0.lock().unwrap();
            db.execute("INSERT INTO artifact_reply_links VALUES(?1,?2,0)",params![mid,artifact.id]).unwrap();
            db.execute_batch("CREATE TEMP TABLE saved_artifacts AS SELECT id,chat,name,kind,mime,size,sha256,message_id,publisher_run,publisher_assignment FROM chat_artifacts;
                CREATE TEMP TABLE saved_links AS SELECT * FROM artifact_reply_links;
                DROP VIEW artifact_catalog; DROP TABLE artifact_reply_links; DROP TABLE artifact_chunk_hashes; DROP TABLE chat_artifacts;").unwrap();
            db.execute_batch(SNAPSHOT_SCHEMA).unwrap();
            db.execute("INSERT INTO chat_artifacts(id,chat,name,kind,mime,size,sha256,bytes,message_id,publisher_run,publisher_assignment)
                SELECT id,chat,name,kind,mime,size,sha256,CASE WHEN id=?2 THEN ?1 ELSE NULL END,message_id,publisher_run,publisher_assignment FROM saved_artifacts",params![&b"old exact"[..],artifact.id]).unwrap();
            db.execute_batch("CREATE TABLE artifact_reply_links(message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                    artifact_id TEXT NOT NULL REFERENCES chat_artifacts(id) ON DELETE CASCADE,
                    ordinal INTEGER NOT NULL CHECK(ordinal>=0), PRIMARY KEY(message_id,artifact_id),UNIQUE(message_id,ordinal));
                INSERT INTO artifact_reply_links SELECT * FROM saved_links;
                DROP TABLE saved_links; DROP TABLE saved_artifacts;
                CREATE TABLE artifact_chunks(artifact_id TEXT NOT NULL REFERENCES chat_artifacts(id) ON DELETE CASCADE,ordinal INTEGER NOT NULL,bytes BLOB NOT NULL,sha256 TEXT NOT NULL,PRIMARY KEY(artifact_id,ordinal));
                DELETE FROM schema_migrations WHERE version>=15;").unwrap();
            for (i,chunk) in large_bytes.chunks(CHUNK_BYTES).enumerate(){
                db.execute("INSERT INTO artifact_chunks VALUES(?1,?2,?3,?4)",params![large.id,i as i64,chunk,digest(chunk)]).unwrap();
            }
            std::fs::remove_file(object_path(&db,&artifact.sha256).unwrap()).unwrap();
            std::fs::remove_file(object_path(&db,&large.sha256).unwrap()).unwrap();
            drop(db);
            (chat,mid,artifact.id,large.id)
        };
        for _ in 0..2 {
            let s=Store::open_with_desktop(&path,true).unwrap();
            assert_eq!(s.chat_artifact_blob(&chat,&id).unwrap().1,b"old exact");
            assert_eq!(s.chat_artifact_blob(&chat,&large_id).unwrap().1,large_bytes);
            assert!(s.list_chat_artifact_references(&chat).unwrap().iter().any(|a|a.id==id&&a.message_id==Some(mid)));
            let db=s.0.lock().unwrap();
            assert_eq!(db.query_row("SELECT count(*) FROM schema_migrations WHERE version=15",[],|r|r.get::<_,i64>(0)).unwrap(),1);
            assert_eq!(db.query_row("SELECT count(*) FROM pragma_foreign_key_check",[],|r|r.get::<_,i64>(0)).unwrap(),0);
            assert_eq!(db.query_row("SELECT count(*) FROM pragma_table_info('chat_artifacts') WHERE name='bytes'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        }
        let _=std::fs::remove_file(&path);
    }

    #[test]
    fn artifact_migration_preserves_ids_and_originals() {
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=s.create_pool_chat("Artifact migration",false).unwrap();
        {
            let db=s.0.lock().unwrap();
            db.execute_batch("DROP VIEW artifact_catalog; DROP TABLE artifact_reply_links; DROP TABLE artifact_chunk_hashes; DROP TABLE chat_artifacts;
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
