//! Native chat-scoped artifact browser. Preview and export read the stored
//! snapshot, never the source path or an externally supplied URI.
use crate::ui::action_style::{ChromeControl,HoverSkin};
use super::*;
use crate::store::{ArtifactDraft, ArtifactKind, ChatArtifact};
use rune_kit::{headless::Popover, popover, Placement};
use std::{io::{Read,Write}, path::PathBuf, sync::mpsc};

/// Drop only the exact machine-generated manifest from the *view*. This
/// never changes signed text, and a forged same-looking fence remains prose.
pub(super) fn owner_display_text<'a>(store:&Store,chat:&str,mid:i64,body:&'a str)->&'a str {
    const MARKER:&str="\n\n```agent-chat-artifacts\n";
    let Some(fenced)=body.strip_suffix("\n```") else { return body; };
    if !fenced.ends_with(']'){return body;}
    // The exact canonical manifest determines its own size; don't assume
    // eight files or scan through an arbitrarily large owner's prose.
    let Ok(bound)=store.list_message_artifacts(chat,mid) else{return body;};
    if bound.is_empty(){return body;}
    let canonical=bound.iter().map(|a|serde_json::json!({"id":a.id,"sha256":a.sha256})).collect::<Vec<_>>();
    let Ok(canonical)=serde_json::to_string(&canonical) else{return body;};
    let Some(marker)=fenced.len().checked_sub(MARKER.len()+canonical.len()) else{return body;};
    if !fenced.is_char_boundary(marker)||!fenced[marker..].starts_with(MARKER){return body;}
    let (display,trailer)=(&fenced[..marker],&fenced[marker+MARKER.len()..]);
    if canonical==trailer{display}else{body}
}

enum Preview {
    Image(rune::Image),
    Text { text: String, pages: usize, page: usize },
    Opaque,
}

#[derive(Default)]
pub(super) struct Artifacts {
    owner: Option<String>,
    cached: Vec<ChatArtifact>,
    message_refs: Vec<ChatArtifact>,
    cached_chat: Option<String>,
    last_refresh: Option<std::time::Instant>,
    preview: Option<(ChatArtifact, Preview)>,
    tabs: HashMap<String,(ChatArtifact,usize)>,
    menu: Option<String>,
    materialized: Materialized,
    io_job: Option<mpsc::Receiver<(Materialized,Result<Option<(String,PathBuf)>,String>)>>,
    thumbnails: HashMap<String, rune::Image>,
    drafts: HashMap<String, Vec<ArtifactDraft>>,
    job: Option<(String, mpsc::Receiver<crate::store::Result<Vec<ArtifactDraft>>>)>,
}

impl Artifacts {
    pub fn close(&mut self) {
        self.close_browser();
        self.preview = None;
        self.tabs.clear();
    }

    fn close_browser(&mut self) {
        self.owner = None;
        self.menu = None;
        self.thumbnails.clear();
    }

    pub fn for_message(&self, chat: &str, message: i64) -> impl Iterator<Item = &ChatArtifact> {
        let current = self.cached_chat.as_deref() == Some(chat);
        self.message_refs.iter().filter(move |a| current && a.message_id == Some(message))
    }

    pub fn invalidate(&mut self) { self.last_refresh = None; }

    pub fn draft(&self, chat: &str) -> &[ArtifactDraft] {
        self.drafts.get(chat).map_or(&[], Vec::as_slice)
    }

    pub fn clear_draft(&mut self, chat: &str) {
        self.drafts.remove(chat);
    }

    pub fn unsaved(&self) -> bool {
        self.job.is_some() || self.io_job.is_some() || !self.drafts.is_empty()
    }

    pub fn importing(&self, chat: &str) -> bool {
        self.job.as_ref().is_some_and(|(owner, _)| owner == chat)
    }
}

impl State {
    pub(super) fn pick_artifact_files(&mut self, tx: &mut rune::Tx) {
        if self.image_pick_open { return; }
        let Some(chat) = self.active.clone() else { return; };
        self.image_pick_open = true;
        tx.open_files(rune::FileDialogOptions {
            title: tr("Attach files").into(), ..Default::default()
        }.add_to_recent(false),
            move |s: &mut State, result, _| {
                s.image_pick_open = false;
                if s.active.as_deref() != Some(&chat) { return; }
                match result {
                    Ok(Some(paths)) => s.attach_artifact_files(&paths),
                    Ok(None) => {}
                    Err(e) => s.error = e.to_string(),
                }
            });
    }

    pub(super) fn attach_artifact_files(&mut self, paths: &[PathBuf]) {
        self.drop_over = false;
        let paths = paths.to_vec();
        self.stage_artifact_import(paths.len(), move || paths.into_iter().map(|p| ArtifactDraft::from_path(&p)));
    }

    pub(super) fn attach_artifact_clipboard_png(&mut self, bytes: Vec<u8>) {
        self.stage_artifact_import(1, move || std::iter::once_with(|| {
            if image::guess_format(&bytes).ok() != Some(image::ImageFormat::Png) {
                return Err("Clipboard image is not a valid PNG".into());
            }
            let draft = ArtifactDraft::new("Clipboard image.png", bytes)?;
            if draft.kind() != ArtifactKind::Image {
                return Err("Clipboard image is not a valid PNG".into());
            }
            Ok(draft)
        }));
    }

    fn stage_artifact_import<I>(&mut self, count: usize, build: impl FnOnce() -> I + Send + 'static)
    where I: Iterator<Item=crate::store::Result<ArtifactDraft>> {
        let Some(chat) = self.active.clone() else { return; };
        if count == 0 || !self.agents.iter().any(|a| a.id == chat && !a.archived) { return; }
        if self.artifacts.job.is_some() {
            self.error = tr("An attachment is being prepared").into();
            return;
        }
        self.capture_pool_draft_target();
        let (send, receive) = mpsc::channel();
        match std::thread::Builder::new().name("artifact-import".into()).spawn(move || {
            let result = build().collect();
            let _ = send.send(result);
        }) {
            Ok(_) => { self.artifacts.job = Some((chat, receive)); self.error.clear(); }
            Err(e) => self.error = e.to_string(),
        }
    }

    pub(super) fn poll_artifact_import(&mut self) -> bool {
        let Some((chat, receive)) = self.artifacts.job.as_ref() else { return false; };
        let result = match receive.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err("Artifact import worker stopped".into()),
        };
        let chat = chat.clone();
        self.artifacts.job = None;
        match result {
            Ok(files) if self.agents.iter().any(|a| a.id == chat && !a.archived) => {
                self.artifacts.drafts.entry(chat).or_default().extend(files);
            }
            Ok(_) => self.error = tr("Chat is no longer available for attachments").into(),
            Err(e) => self.error = tr(&e).into(),
        }
        true
    }

    pub(super) fn refresh_artifact_browser(&mut self) -> bool {
        let now = std::time::Instant::now();
        if self.artifacts.last_refresh.is_some_and(|last| now.duration_since(last)<Duration::from_secs(1)) {
            return false;
        }
        self.artifacts.last_refresh = Some(now);
        let Some(chat) = self.active.as_deref() else { return false; };
        match self.store.list_chat_artifacts(chat).and_then(|rows|
            self.store.list_chat_artifact_references(chat).map(|refs|(rows,refs))) {
            Ok((rows,refs)) => {
                let new_chat=self.artifacts.cached_chat.as_deref() != Some(chat);
                let changed = new_chat
                    || !self.artifacts.cached.iter().map(|a| (&a.id,a.message_id)).eq(rows.iter().map(|a| (&a.id,a.message_id)))
                    || !self.artifacts.message_refs.iter().map(|a| (&a.id,a.message_id)).eq(refs.iter().map(|a| (&a.id,a.message_id)));
                if changed {
                    if new_chat { self.artifacts.thumbnails.clear(); }
                    self.artifacts.cached_chat = Some(chat.into());
                    self.artifacts.cached = rows;
                    self.artifacts.message_refs = refs;
                }
                changed
            }
            Err(e) => { self.error = e; true }
        }
    }
}

pub(super) fn draft_strip(chat: &str, drafts: &[ArtifactDraft]) -> El {
    row().w_full().gap(6.).items_start().flex_wrap().children(drafts.iter().enumerate().map(|(i, file)| {
        let chat = chat.to_owned();
        row().key(format!("draft-artifact-{i}")).w(218.).min_w(0.).gap(6.)
            .padding(6.).items_center().radius(8.).fill(c(SURFACE))
            .child(Icon::File.draw(18., MUTED))
            .child(col().grow(1.).min_w(0.)
                .child(l(&file.name, 12.5, 550., INK).truncate())
                .child(l(format!("{} · {}", tr("Snapshot"), size_label(file.size() as u64)), 10.5, 450., MUTED)))
            .child(Icon::Close.button(tr("Remove attachment")).key(format!("remove-draft-artifact-{i}"))
                .on_press(move |s: &mut State| {
                    if s.active.as_deref() != Some(&chat) { return; }
                    let Some(files) = s.artifacts.drafts.get_mut(&chat) else { return; };
                    if i < files.len() { files.remove(i); }
                    if files.is_empty() { s.artifacts.clear_draft(&chat); }
                }))
    }))
}

fn size_label(size: u64) -> String {
    if size < 1024 { format!("{size} {}", tr("bytes")) }
    else if size < 1024 * 1024 { format!("{:.1} KiB", size as f64 / 1024.) }
    else { format!("{:.1} MiB", size as f64 / (1024. * 1024.)) }
}

pub(super) fn reveal_searched_artifact(s: &mut State, chat: &str, id: &str) {
    if s.active.as_deref() != Some(chat) { return; }
    s.close_controls();
    goal_plan::close(s);
    open_preview(s, chat, id);
}

pub(super) fn open_preview(s:&mut State,chat:&str,id:&str){
    if s.active.as_deref()!=Some(chat){return;}
    if !activate_preview(s,id){return;}
    let name=s.artifacts.tabs[id].0.name.clone();
    s.artifacts.close_browser();
    super::changes::open_artifact(s,id,&name);
}

/// Restore the selected exact artifact. Inactive tabs retain only metadata
/// and text page, not decoded pixel surfaces or 4 MiB strings.
pub(super) fn activate_preview(s:&mut State,id:&str)->bool{
    let Some(chat)=s.active.clone() else{return false;};
    if s.artifacts.preview.as_ref().is_some_and(|(current,_)|current.id==id){return true;}
    if !s.artifacts.tabs.contains_key(id)&&s.artifacts.tabs.len()>=256{
        s.error=tr("Close an artifact tab before opening another").into();
        return false;
    }
    let previous_page=s.artifacts.tabs.get(id).map_or(0,|(_,n)|*n);
    let load=s.store.chat_artifact_metadata(&chat,id).and_then(|info|{
        let content=match info.kind{
            ArtifactKind::Image if info.size<=IMAGE_PREVIEW_BYTES=>Preview::Image(crate::inline_image::attachment_preview(s.store.chat_artifact_blob(&chat,id)?.1)),
            ArtifactKind::Image|ArtifactKind::Opaque=>Preview::Opaque,
            ArtifactKind::Markdown|ArtifactKind::Text=>read_text_page(&s.store,&chat,&info,previous_page)?,
        };
        Ok((info,content))
    });
    match load{
        Ok((info,preview))=>{
            s.artifacts.tabs.entry(id.into()).or_insert_with(||(info.clone(),0));
            s.artifacts.preview=Some((info,preview));
            s.error.clear();
            true
        }
        Err(e)=>{s.error=e;false}
    }
}

const PAGE_BYTES:usize=8192;
const IMAGE_PREVIEW_BYTES:usize=4*1024*1024;

/// Non-overlapping windows whose edges round forward to a UTF-8 lead byte.
/// Read 4 extra bytes so a split codepoint is always attributed to the
/// preceding page. No full text allocation or cumulative offset table.
fn utf8_window(bytes:&[u8],nominal:usize)->Result<&str,String>{
    let continuation=|b:u8|b&0xc0==0x80;
    let start=bytes.iter().position(|&b|!continuation(b)).unwrap_or(bytes.len());
    let mut end=nominal.min(bytes.len());
    while end<bytes.len()&&continuation(bytes[end]){end+=1;}
    std::str::from_utf8(&bytes[start.min(end)..end]).map_err(|_|"Artifact page is not UTF-8".into())
}
fn read_text_page(store:&Store,chat:&str,info:&ChatArtifact,page:usize)->Result<Preview,String>{
    let pages=info.size.div_ceil(PAGE_BYTES).max(1);
    let page=page.min(pages-1);
    let offset=page*PAGE_BYTES;
    if info.size==0{return Ok(Preview::Text{text:String::new(),pages:1,page:0})}
    let (_,bytes)=store.chat_artifact_page(chat,&info.id,offset,PAGE_BYTES+4)?;
    let text=utf8_window(&bytes,PAGE_BYTES)?.to_owned();
    Ok(Preview::Text{text,pages,page})
}

pub(super) fn deactivate_preview(s:&mut State){s.artifacts.preview=None;s.artifacts.menu=None;}

pub(super) fn preview_open(s:&State)->bool{!s.artifacts.tabs.is_empty()}
pub(super) fn preview_tab_open(s:&State,id:&str)->bool{s.artifacts.tabs.contains_key(id)}

pub(super) fn close_preview(s:&mut State,id:&str){
    s.artifacts.tabs.remove(id);
    if s.artifacts.preview.as_ref().is_some_and(|(meta,_)|meta.id==id){
        s.artifacts.preview=None;
        s.artifacts.menu=None;
    }
}

fn save(s: &mut State, tx: &mut rune::Tx, chat: &str, id: &str) {
    if s.active.as_deref() != Some(chat) { return; }
    let meta = match s.store.chat_artifact_metadata(chat, id) {
        Ok(value) => value, Err(e) => { s.error = e; return; }
    };
    let options = rune::FileDialogOptions {
        title: tr("Save artifact").into(), file_name: Some(meta.name), ..Default::default()
    }.add_to_recent(false);
    let (chat,id)=(chat.to_owned(),id.to_owned());
    tx.save_file(options, move |s: &mut State, result, _| match result {
        Ok(Some(path)) => {
            let (store,chat,id)=(s.store.clone(),chat.clone(),id.clone());
            start_artifact_io(s,move|_|store.export_chat_artifact(&chat,&id,&path).map(|()|None));
        }
        Ok(None) => {},
        Err(e) => s.error = e.to_string(),
    });
}

pub(super) fn export_new_file(path: &std::path::Path,bytes:&[u8])->std::io::Result<()> {
    let mut file=std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Session-local copies used only for shell reveal, never for execution.
#[derive(Default)]
struct Materialized {
    root: Option<PathBuf>,
    files: HashMap<String,(PathBuf,usize)>,
}

fn is_link(meta:&std::fs::Metadata)->bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes()&0x400!=0 {return true;}
    }
    meta.file_type().is_symlink()
}

impl Materialized {
    fn get(&mut self,artifact:&ChatArtifact,export:impl FnOnce(&std::path::Path)->Result<(),String>)->Result<PathBuf,String> {
        use std::{fs,path::Path};
        let failure=|e:std::io::Error|e.to_string();
        let name=Path::new(&artifact.name);
        let stem=artifact.name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
        if name.file_name().and_then(|n|n.to_str())!=Some(&artifact.name)
            || artifact.name.ends_with(['.',' '])
            || artifact.name.chars().any(|c|c.is_control()||matches!(c,'/'|'\\'|':'|'<'|'>'|'|'|'?'|'*'|'"'))
            || matches!(stem.as_str(),"CON"|"PRN"|"AUX"|"NUL"|"CONIN$"|"CONOUT$"|"CLOCK$")
            || ["COM","LPT"].iter().any(|key|stem.strip_prefix(key).is_some_and(|s|
                matches!(s,"0"|"1"|"2"|"3"|"4"|"5"|"6"|"7"|"8"|"9"|"¹"|"²"|"³")))
            || artifact.sha256.len()!=64 || !artifact.sha256.bytes().all(|b|b.is_ascii_hexdigit()) {
            return Err("Invalid stored artifact name or digest".into());
        }
        let key=artifact.sha256.clone();
        if let Some((path,size))=self.files.get(&key){
            self.check_root()?;
            let parent=path.parent().ok_or("Invalid materialized artifact location")?;
            let folder=fs::symlink_metadata(parent).map_err(failure)?;
            let meta=fs::symlink_metadata(path).map_err(failure)?;
            if !folder.is_dir()||is_link(&folder)||!meta.is_file()||is_link(&meta)||meta.len()!=*size as u64
                || !meta.permissions().readonly() {
                return Err("Materialized artifact was changed; use Download for the original".into());
            }
            let file=fs::File::open(path).map_err(failure)?;
            let mut reader=file.take(size.saturating_add(1) as u64);
            let mut digest=ring::digest::Context::new(&ring::digest::SHA256);
            let mut buffer=[0;64*1024];
            let mut observed_size=0usize;
            loop{
                let n=reader.read(&mut buffer).map_err(failure)?;
                if n==0{break;}
                observed_size+=n;
                digest.update(&buffer[..n]);
            }
            let observed=digest.finish().as_ref().iter().map(|b|format!("{b:02x}")).collect::<String>();
            if observed_size!=artifact.size||!observed.eq_ignore_ascii_case(&artifact.sha256) {
                return Err("Materialized artifact was changed; use Download for the original".into());
            }
            return Ok(path.clone());
        }
        if self.root.is_none(){
            let base=std::env::temp_dir().canonicalize().map_err(failure)?;
            let root=base.join(format!("agent-chat-artifacts-{}",uuid::Uuid::new_v4()));
            fs::create_dir(&root).map_err(failure)?;
            self.root=Some(root);
        }
        let root=self.check_root()?;
        let folder=root.join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&folder).map_err(failure)?;
        let path=folder.join(name);
        let created=export(&path).and_then(|()|{
            let meta=fs::symlink_metadata(&path).map_err(failure)?;
            if !meta.is_file()||is_link(&meta)||meta.len()!=artifact.size as u64{
                return Err("Export did not create an exact regular artifact".into());
            }
            let mut permissions=meta.permissions();
            permissions.set_readonly(true);
            fs::set_permissions(&path,permissions).map_err(failure)
        });
        if let Err(e)=created{
            remove_materialized(&path);
            let _=fs::remove_dir(&folder);
            return Err(e);
        }
        self.files.insert(key,(path.clone(),artifact.size));
        Ok(path)
    }

    fn check_root(&self)->Result<&std::path::Path,String>{
        let root=self.root.as_deref().ok_or("Artifact temporary folder is unavailable")?;
        let meta=std::fs::symlink_metadata(root).map_err(|e|e.to_string())?;
        if !meta.is_dir()||is_link(&meta)||root.canonicalize().map_err(|e|e.to_string())?!=root{
            return Err("Artifact temporary folder was replaced".into());
        }
        Ok(root)
    }
}

fn remove_materialized(path:&std::path::Path){
    if let Ok(meta)=std::fs::symlink_metadata(path) {
        if !meta.is_file()||is_link(&meta){return;}
        #[cfg(windows)]
        if meta.permissions().readonly(){
            let mut p=meta.permissions();p.set_readonly(false);
            if std::fs::set_permissions(path,p).is_err(){return;}
        }
        let _=std::fs::remove_file(path);
    }
}

impl Drop for Materialized {
    fn drop(&mut self){
        let Ok(root)=self.check_root() else{return};
        for (path,_) in self.files.values(){
            let Some(folder)=path.parent() else{continue};
            if folder.parent()!=Some(root){continue;}
            if std::fs::symlink_metadata(folder).is_ok_and(|m|m.is_dir()&&!is_link(&m)){
                remove_materialized(path);
                let _=std::fs::remove_dir(folder);
            }
        }
        let _=std::fs::remove_dir(root);
    }
}

fn reveal(s:&mut State,tx:&mut rune::Tx,chat:&str,id:&str){
    if s.active.as_deref()!=Some(chat){return;}
    let (store,chat,id)=(s.store.clone(),chat.to_owned(),id.to_owned());
    start_artifact_io(s,move|materialized|{
        let info=store.chat_artifact_metadata(&chat,&id)?;
        let path=materialized.get(&info,|path|store.export_chat_artifact(&chat,&id,path))?;
        Ok(Some((chat,path)))
    });
    tx.wake_after(Duration::from_millis(16));
}

fn start_artifact_io(s:&mut State,work:impl FnOnce(&mut Materialized)->Result<Option<(String,PathBuf)>,String>+Send+'static){
    if s.artifacts.io_job.is_some(){s.error=tr("An attachment is being prepared").into();return;}
    let mut files=std::mem::take(&mut s.artifacts.materialized);
    let (send,recv)=mpsc::channel();
    match std::thread::Builder::new().name("artifact-export".into()).spawn(move||{
        let result=work(&mut files);
        let _=send.send((files,result));
    }){
        Ok(_)=>{s.artifacts.io_job=Some(recv);s.error.clear();}
        Err(e)=>s.error=e.to_string(),
    }
}

impl State{
    pub(super) fn poll_artifact_io(&mut self,tx:&mut rune::Tx)->bool{
        let Some(rx)=self.artifacts.io_job.as_ref() else{return false};
        let (files,result)=match rx.try_recv(){
            Ok(value)=>value,
            Err(mpsc::TryRecvError::Empty)=>{tx.wake_after(Duration::from_millis(50));return false;}
            Err(_)=>{self.artifacts.io_job=None;self.error="Artifact export worker stopped".into();return true;}
        };
        self.artifacts.io_job=None;
        self.artifacts.materialized=files;
        match result{
            Ok(Some((chat,path))) if self.active.as_deref()==Some(&chat)=>{
                if let Err(e)=tx.reveal_path(path){self.error=e.to_string()}else{self.error.clear()}
            }
            Ok(_)=>self.error.clear(),
            Err(e)=>self.error=e,
        }
        true
    }
}

fn type_icon(kind:ArtifactKind)->Icon {
    match kind {
        ArtifactKind::Image=>Icon::FileImage,
        ArtifactKind::Markdown|ArtifactKind::Text=>Icon::FileText,
        ArtifactKind::Opaque=>Icon::FileBinary,
    }
}

fn type_label(a:&ChatArtifact)->String {
    match a.kind {
        ArtifactKind::Image=>match a.mime.as_str(){
            "image/png"=>"PNG","image/jpeg"=>"JPEG","image/webp"=>"WebP",_=>tr("Image"),
        }.into(),
        ArtifactKind::Markdown=>"Markdown".into(),
        ArtifactKind::Text=>"TXT".into(),
        ArtifactKind::Opaque=>std::path::Path::new(&a.name).extension().and_then(|x|x.to_str())
            .filter(|ext|ext.len()<=12&&ext.bytes().all(|b|b.is_ascii_alphanumeric()))
            .map_or_else(||tr("File").into(),|ext|ext.to_ascii_uppercase()),
    }
}

fn action_menu(s:&State,chat:&str,artifact:&ChatArtifact,header:bool,k:&Kit,layer:&mut Vec<El>)->El{
    use rune_kit::{Menu,MenuItem};
    let route=format!("artifact-actions-{}-{}",if header{"preview"}else{"row"},artifact.id);
    let menu_key=route.clone();
    let (reveal_chat,reveal_id)=(chat.to_owned(),artifact.id.clone());
    let (save_chat,save_id)=(chat.to_owned(),artifact.id.clone());
    let trigger=Icon::MoreVertical.button(tr("Artifact actions")).key(format!("{route}-trigger"))
        .press_on_return()
        .on_press(move|s:&mut State|{
            if s.artifacts.menu.as_deref()==Some(&menu_key){s.artifacts.menu=None;}
            else{s.artifacts.menu=Some(menu_key.clone());}
        });
    let open=s.artifacts.menu.as_deref()==Some(&route);
    Menu::new(format!("{route}-menu")).trigger(trigger).open(open).placement(Placement::BottomEnd)
        .surface_fill(c(PANEL)).backdrop_blur(0.).padding(5.).min_width(156.).max_width(216.)
        .label(tr("Artifact actions")).on_close(|s:&mut State|s.artifacts.menu=None)
        .item(MenuItem::new(tr("Open file")).key(format!("{route}-open")).lead(Icon::Folder.draw(16.,MUTED))
            .on_select_tx(move|s:&mut State,tx:&mut rune::Tx|{s.artifacts.menu=None;reveal(s,tx,&reveal_chat,&reveal_id);}))
        .item(MenuItem::new(tr("Download")).key(format!("{route}-download")).lead(Icon::File.draw(16.,MUTED))
            .on_select_tx(move|s:&mut State,tx:&mut rune::Tx|{s.artifacts.menu=None;save(s,tx,&save_chat,&save_id);}))
        .build(k,layer)
}

fn artifact_row(s:&State,chat:&str,a:&ChatArtifact,k:&Kit,layer:&mut Vec<El>)->El{
    let (show_chat,show_id)=(chat.to_owned(),a.id.clone());
    let mut tile=col().size(36.,36.).shrink().radius(7.).items_center().justify_center().fill(c(SURFACE));
    if let Some(img)=s.artifacts.thumbnails.get(&a.id).filter(|i|i.is_ready()&&i.error().is_none()){
        tile=tile.child(col().key(format!("artifact-thumbnail-{}",a.id))
            .size(32.,32.).radius(4.).pixels_fit(img.pixels(),rune::SurfaceFit::Fit).a11y_hidden());
    }else{
        tile=tile.child(type_icon(a.kind).draw(20.,INK).a11y_hidden());
    }
    if a.kind==ArtifactKind::Image{
        let (chat,id)=(chat.to_owned(),a.id.clone());
        tile=tile.on_visible(move|s:&mut State,on,tx|{
            if s.artifacts.owner.as_deref()!=Some(&chat){return;}
            if !on {s.artifacts.thumbnails.remove(&id);return;}
            if s.artifacts.thumbnails.len()>=12||s.artifacts.thumbnails.contains_key(&id){return;}
            if let Ok(info)=s.store.chat_artifact_metadata(&chat,&id){
                if info.kind==ArtifactKind::Image && info.size<=IMAGE_PREVIEW_BYTES
                    && let Ok((_,bytes))=s.store.chat_artifact_blob(&chat,&id){
                    s.artifacts.thumbnails.insert(id.clone(),crate::inline_image::attachment_thumbnail(bytes));
                    tx.wake_after(Duration::from_millis(16));
                }
            }
        });
    }
    row().key(format!("artifact-{}",a.id)).w_full().min_w(0.).padding(3.).gap(4.).items_center()
        .child(row().key(format!("preview-artifact-{}",a.id)).grow(1.).min_w(0.).padding(3.).gap(6.).items_center()
            .radius(7.).chrome_hover(HoverSkin::Pressable).focus_ring(1.,-1.,c(MUTED))
            .focusable(true).press_on_return().chrome_button()
            .label(format!("{}: {}",tr("Open artifact preview"),a.name))
            .on_press(move|s:&mut State|open_preview(s,&show_chat,&show_id))
            .child(tile)
            .child(col().grow(1.).min_w(0.)
                .child(l(&a.name,12.5,600.,INK).truncate())
                .child(l(format!("{} · {}",type_label(a),size_label(a.size as u64)),11.,400.,MUTED))))
        .child(action_menu(s,chat,a,false,k,layer))
}

pub(super) fn message_link(chat:&str,a:&ChatArtifact)->El{
    let (chat,id)=(chat.to_owned(),a.id.clone());
    row().max_w(240.).min_w(0.).shrink().gap(6.).items_center()
        .px(8.).py(5.).radius(7.).fill(c(SURFACE)).chrome_hover(HoverSkin::Pressable)
        .focus_ring(1.,-1.,c(MUTED)).focusable(true).press_on_return()
        .chrome_button().label(format!("{}: {}",tr("Open artifact preview"),a.name))
        .key(format!("message-artifact-{}",a.id))
        .help(tr("Open artifact preview"))
        .child(type_icon(a.kind).draw(16.,MUTED).a11y_hidden())
        .child(l(&a.name,11.5,550.,INK).truncate().min_w(0.))
        .on_press(move|s:&mut State|open_preview(s,&chat,&id))
}

pub(super) fn header_button(s:&State,chat:&str,k:&Kit,overlays:&mut Vec<El>)->El{
    let open=s.artifacts.owner.as_deref()==Some(chat);
    let target=chat.to_owned();
    let trigger=Icon::ArtifactLibrary.header_button(tr("Artifacts"),open).key("chat-artifacts")
        .on_press(move|s:&mut State|{
            if s.active.as_deref()!=Some(&target){return;}
            if s.artifacts.owner.as_deref()==Some(&target){s.artifacts.close_browser();}
            else{
                s.close_controls();
                goal_plan::close(s);
                s.artifacts.owner=Some(target.clone());
                s.artifacts.invalidate();
                s.refresh_artifact_browser();
            }
        });
    let mut menu_layers=Vec::new();
    let anchor=Popover::new("chat-artifact-browser").trigger(trigger).open(open).placement(Placement::BottomEnd)
        .gap(6.).label(tr("Artifacts")).on_close(|s:&mut State|s.artifacts.close_browser())
        .content_with(||{
            let mut list=col().w_full().gap(3.).max_h(280.).scroll(ScrollSpec{stick_bottom:false});
            if s.artifacts.cached.is_empty(){list=list.child(l(tr("No artifacts in this chat"),13.,400.,MUTED));}
            for entry in s.artifacts.cached.iter().filter(|_|s.artifacts.cached_chat.as_deref()==Some(chat)){
                list=list.child(artifact_row(s,chat,entry,k,&mut menu_layers));
            }
            popover::raised(k,col().w(374.).max_w(374.).padding(9.).gap(7.)
                .child(l(tr("Artifacts"),14.,650.,INK)).child(list),9.).fill(c(PANEL))
        }).build(overlays);
    overlays.extend(menu_layers);
    anchor
}

fn step_page(s:&mut State,id:&str,direction:isize){
    let Some(chat)=s.active.clone() else{return};
    let Some((info,Preview::Text{pages,page,..}))=s.artifacts.preview.as_ref().filter(|(meta,_)|meta.id==id) else{return};
    let next=page.saturating_add_signed(direction).min(pages-1);
    match read_text_page(&s.store,&chat,info,next){
        Ok(preview)=>{s.artifacts.preview=Some((info.clone(),preview));if let Some((_,saved))=s.artifacts.tabs.get_mut(id){*saved=next;}},
        Err(e)=>s.error=e,
    }
}

pub(super) fn preview_panel(s:&State,id:&str,_width:f32,overlays:&mut Vec<El>)->El{
    let base=col().key("artifact-preview-dock").w_full().grow(1.).min_h(0.).min_w(0.).padding(9.).gap(8.);
    let Some((chat,(meta,data)))=s.active.as_deref().zip(s.artifacts.preview.as_ref().filter(|(meta,_)|meta.id==id)) else{
        return base.child(l(tr("Choose an artifact"),13.,400.,MUTED));
    };
    let kit=presentation::kit();
    let menu=action_menu(s,chat,meta,true,&kit,overlays);
    let header=row().w_full().min_w(0.).items_center().gap(8.)
        .child(type_icon(meta.kind).draw(20.,MUTED).a11y_hidden())
        .child(col().grow(1.).min_w(0.)
            .child(l(&meta.name,14.,650.,INK).truncate())
            .child(l(format!("{} · {}",type_label(meta),size_label(meta.size as u64)),11.,400.,MUTED)))
        .child(menu);
    let preview=match data{
        Preview::Image(img) if img.is_ready()&&img.error().is_none()=>col()
            .key("artifact-image-preview").w_full().grow(1.).min_h(42.).fill(c(BG)).radius(6.)
            .pixels_fit(img.pixels(),rune::SurfaceFit::Fit).role("image").label(&meta.name),
        Preview::Image(img)=>l(tr(if img.error().is_some(){"Preview unavailable"}else{"Loading image"}),12.,400.,MUTED),
        Preview::Text{text,pages,page}=>{
            let previous=meta.id.clone();
            let next=meta.id.clone();
            let pages=*pages;
            col().w_full().grow(1.).min_h(0.).gap(7.).key("artifact-text-preview")
                .child(col().key(format!("artifact-preview-text-{}-{page}",meta.id)).w_full().grow(1.).min_h(0.)
                    .scroll(ScrollSpec{stick_bottom:false})
                    .child(l(text,13.,400.,INK).w_full().min_w(0.).wrap_anywhere().selectable(true)))
                .children((pages>1).then(||row().w_full().gap(5.).items_center()
                    .child(action_style::text_button(tr("Previous page"),false).key("artifact-prev-page")
                        .disabled(*page==0).press_on_return().on_press(move|s:&mut State|step_page(s,&previous,-1)))
                    .child(spacer().grow(1.))
                    .child(l(format!("{}/{}",page+1,pages),11.,400.,MUTED))
                    .child(spacer().grow(1.))
                    .child(action_style::text_button(tr("Next page"),false).key("artifact-next-page")
                        .disabled(*page+1>=pages).press_on_return().on_press(move|s:&mut State|step_page(s,&next,1)))))
        }
        Preview::Opaque=>col().key("artifact-opaque-preview").w_full().padding(8.).gap(5.)
            .fill(c(SURFACE)).radius(6.)
            .child(l(tr("No safe preview. Download the original to keep this file."),12.,400.,MUTED).wrap()),
    };
    base.child(header).child(preview)
}

#[cfg(test)]
mod tests{
    use super::*;

    #[test]
    fn artifact_picker_stages_beyond_previous_attachment_count_and_size(){
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();
        store.connect("staged-fixture","Fixture",None).unwrap();
        let mut state=State::new(store,"fixture".into());
        state.select("staged-fixture".into());
        let root=std::env::current_dir().unwrap().join("target").join(format!("large-picker-{}",uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let paths=(0..9).map(|i|{
            let path=root.join(format!("{i}.bin"));
            let file=std::fs::File::create(&path).unwrap();
            file.set_len(1024*1024+1).unwrap();
            path
        }).collect::<Vec<_>>();
        state.attach_artifact_files(&paths);
        let deadline=std::time::Instant::now()+Duration::from_secs(20);
        while !state.poll_artifact_import(){
            assert!(std::time::Instant::now()<deadline,"artifact picker worker timed out: {}",state.error);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(state.artifacts.draft("staged-fixture").len(),9,"{}",state.error);
        assert!(state.artifacts.draft("staged-fixture").iter().map(ArtifactDraft::size).sum::<usize>()>8*1024*1024);
        state.artifacts.clear_draft("staged-fixture");
        for path in paths{std::fs::remove_file(path).unwrap();}
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn artifact_tabs_rehydrate_only_active_payload_and_keep_page(){
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();
        store.connect("tab-fixture","Fixture",None).unwrap();
        let a=ArtifactDraft::new("long.txt","abc\n".repeat(9000).into_bytes()).unwrap();
        let b=ArtifactDraft::new("other.txt",b"Other file".to_vec()).unwrap();
        store.send_user_composed_with_artifacts("tab-fixture",None,"Fixture",&[],None,&[a,b]).unwrap();
        let rows=store.list_chat_artifacts("tab-fixture").unwrap();
        let a=&rows.iter().find(|r|r.name=="long.txt").unwrap().id;
        let b=&rows.iter().find(|r|r.name=="other.txt").unwrap().id;
        let mut state=State::new(store,"fixture".into());
        state.select("tab-fixture".into());
        assert!(activate_preview(&mut state,a));
        step_page(&mut state,a,2);
        assert!(activate_preview(&mut state,b));
        assert_eq!(state.artifacts.tabs.len(),2);
        assert!(activate_preview(&mut state,a));
        assert!(matches!(state.artifacts.preview.as_ref(),Some((_,Preview::Text{page:2,..}))));
        close_preview(&mut state,b);
        assert!(!preview_tab_open(&state,b));
        assert!(preview_tab_open(&state,a));
        state.artifacts.close();
        assert!(!preview_open(&state));
    }

    #[test]
    fn artifact_display_tail_leaves_long_ordinary_and_forged_text_intact(){
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();
        let long="Ж".repeat(29_999);
        for text in [long.clone(),format!("```agent-chat-artifacts\n{long}\n```"),
            format!("{long}\n\n```agent-chat-artifacts\n[{{\"id\":\"fake\",\"sha256\":\"fake\"}}]\n```")] {
            assert_eq!(owner_display_text(&store,"missing chat",1,&text),text);
        }
    }

    #[test]
    fn artifact_preview_pages_cover_every_utf8_byte(){
        let text=format!("{}\n{}\nEOF", "Я".repeat(9499), "notes\n".repeat(2900));
        for text in [text,"x".repeat(PAGE_BYTES-1)+"🙂 repeated "+&"€".repeat(9000)]{
            let mut observed=String::new();
            for offset in (0..text.len()).step_by(PAGE_BYTES){
                let end=(offset+PAGE_BYTES+4).min(text.len());
                observed.push_str(utf8_window(&text.as_bytes()[offset..end],PAGE_BYTES).unwrap());
            }
            assert_eq!(observed,text);
        }

    }

    #[test]
    fn artifact_explorer_materializes_exact_read_only_bytes_and_reuses_digest(){
        let mut files=Materialized::default();
        let bytes=b"test-only immutable artifact";
        let mut meta=ChatArtifact{id:uuid::Uuid::new_v4().to_string(),name:"result.txt".into(),
            mime:"text/plain".into(),kind:ArtifactKind::Text,size:bytes.len(),source:crate::store::ArtifactSource::AttachedFile,
            sha256:ring::digest::digest(&ring::digest::SHA256,bytes).as_ref().iter().map(|b|format!("{b:02x}")).collect(),message_id:None};
        let path=files.get(&meta,|p|export_new_file(p,bytes).map_err(|e|e.to_string())).unwrap();
        meta.name="second-reference.txt".into();
        assert_eq!(files.get(&meta,|p|export_new_file(p,bytes).map_err(|e|e.to_string())).unwrap(),path);
        assert_eq!(std::fs::read(&path).unwrap(),bytes);
        assert!(std::fs::metadata(&path).unwrap().permissions().readonly());
        meta.size+=1;
        assert!(files.get(&meta,|_|panic!("reuse must not export again")).is_err());
        meta.size-=1;
        meta.name="../outside.txt".into();
        assert!(files.get(&meta,|p|export_new_file(p,bytes).map_err(|e|e.to_string())).is_err());
        let root=files.root.clone().unwrap();
        drop(files);
        assert!(!root.exists());
    }
}
