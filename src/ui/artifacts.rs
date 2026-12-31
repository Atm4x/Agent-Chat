//! Native chat-scoped artifact browser. Preview and export read the stored
//! snapshot, never the source path or an externally supplied URI.
use crate::ui::action_style::{ChromeControl,HoverSkin};
use super::*;
use crate::store::{ArtifactDraft, ArtifactKind, ChatArtifact};
use rune_kit::{headless::Popover, popover, Placement, ScrollBar, ScrollBarStyle};
use std::{path::PathBuf, sync::{mpsc, Arc, atomic::{AtomicBool, Ordering}}, ops::Range, rc::Rc, cell::Cell, time::Instant};
use crate::store::ChatArtifactTextIndex;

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
    SmallText(SmallText),
    Text(TextViewport),
    Opaque,
}

#[derive(Clone,Copy,Default)]
struct Bookmark {row:usize,offset:[f32;2],source_byte:usize}
struct SmallText {
    text:String,
    offset:Rc<Cell<[f32;2]>>,
    restore:Option<[f32;2]>,
}
impl SmallText{
    fn new(text:String,bookmark:Bookmark)->Self{
        Self{text,offset:Rc::new(Cell::new(bookmark.offset)),restore:Some(bookmark.offset)}
    }
}
struct WrappedIndex { index:ChatArtifactTextIndex, row:usize, source_byte:usize, columns:usize }
// The verified index stores sparse source offsets only. A window owns only
// the visible visual rows plus two viewports on each side.
struct TextViewport {
    store:Store,
    chat:String,
    artifact:String,
    index: Option<Arc<ChatArtifactTextIndex>>,
    columns:usize,
    wanted_columns:usize,
    width_changed_at:Instant,
    cancel: Arc<AtomicBool>,
    index_job: Option<mpsc::Receiver<Result<WrappedIndex,String>>>,
    window_job: Option<(Range<usize>,mpsc::Receiver<Result<(usize,Vec<String>),String>>)>,
    verify_job:Option<mpsc::Receiver<Result<(),String>>>,
    verified_at:Instant,
    desired: Range<usize>,
    loaded: Range<usize>,
    loaded_byte:usize,
    rows: Vec<String>,
    epoch: u64,
    document_revision:u64,
    error: Option<String>,
    copy_error:Rc<std::cell::RefCell<Option<String>>>,
    copy_notice:Option<String>,
    restore: Option<Bookmark>,
    pending_anchor:Option<usize>,
    awaiting_anchor:Option<usize>,
    resize_anchor:Option<Bookmark>,
    anchor:Bookmark,
    offset:Rc<Cell<[f32;2]>>,
}
impl TextViewport {
    fn new(store:Store,chat:String,id:String,bookmark:Bookmark)->Self{
        Self{store,chat,artifact:id,index:None,columns:0,wanted_columns:0,width_changed_at:Instant::now(),
            cancel:Arc::new(AtomicBool::new(false)),index_job:None,window_job:None,verify_job:None,verified_at:Instant::now(),
            desired:0..1,loaded:0..0,loaded_byte:0,rows:Vec::new(),epoch:0,document_revision:0,
            error:None,copy_error:Rc::new(std::cell::RefCell::new(None)),copy_notice:None,
            restore:Some(bookmark),pending_anchor:None,awaiting_anchor:None,resize_anchor:None,anchor:bookmark,offset:Rc::new(Cell::new(bookmark.offset))}
    }
    fn configure_width(&mut self,columns:usize)->bool{
        if columns==self.wanted_columns{return false}
        if self.index.is_some()&&self.resize_anchor.is_none(){self.resize_anchor=Some(self.anchor);}
        self.wanted_columns=columns;self.width_changed_at=Instant::now();
        if columns==self.columns{self.resize_anchor=None;}
        // Cancel only obsolete indexing. Existing verified index is kept
        // until replacement is ready; new visual rows never publish stale data.
        self.cancel.store(true,Ordering::Relaxed);self.index_job=None;
        self.window_job=None;self.verify_job=None;
        self.epoch=self.epoch.wrapping_add(1);
        true
    }
    fn start_index(&mut self){
        if self.wanted_columns==0||self.wanted_columns==self.columns||self.index_job.is_some()||self.error.is_some(){return}
        if self.index.is_some()&&self.width_changed_at.elapsed()<Duration::from_millis(120){return}
        let (send,recv)=mpsc::channel();
        let columns=self.wanted_columns;
        let old=self.index.clone();let bookmark=self.resize_anchor.or(self.restore).unwrap_or(self.anchor);
        let source_row=if self.resize_anchor.is_some(){bookmark.row}else{self.desired.start};
        let (store,chat,id)=(self.store.clone(),self.chat.clone(),self.artifact.clone());
        let cancel=Arc::new(AtomicBool::new(false));self.cancel=cancel.clone();
        let worker=std::thread::Builder::new().name("artifact-text-wrap-index".into()).spawn(move||{
            let result=(||->Result<WrappedIndex,String>{
                let source_byte=match old{
                    Some(_) if bookmark.row==source_row=>bookmark.source_byte,
                    Some(index)=>index.row_source_offset(source_row)?,
                    None=>bookmark.source_byte,
                };
                let index=store.build_chat_artifact_text_index_wrapped(&chat,&id,columns,&cancel)?;
                let row=index.row_at_source_offset(source_byte)?;
                Ok(WrappedIndex{index,row,source_byte,columns})
            })();
            let _=send.send(result);
        });
        match worker{Ok(_)=>self.index_job=Some(recv),Err(e)=>self.fail(e.to_string())}
    }
    fn ready_width(&self)->bool{self.index.is_some()&&self.columns==self.wanted_columns}
    fn capture_anchor(&mut self){
        if self.loaded.contains(&self.desired.start){
            let offset=self.loaded_byte+self.rows[..self.desired.start-self.loaded.start].iter().map(String::len).sum::<usize>();
            let row=&self.rows[self.desired.start-self.loaded.start];
            let exact=if self.anchor.row==self.desired.start&&self.anchor.source_byte>=offset&&self.anchor.source_byte<offset.saturating_add(row.len()){self.anchor.source_byte}else{offset};
            self.anchor=Bookmark{row:self.desired.start,offset:self.offset.get(),source_byte:exact};
        }
    }
    fn request(&mut self,visible:Range<usize>){
        if visible.is_empty()||!self.ready_width(){return}
        let n=visible.len();
        self.desired=visible;
        self.capture_anchor();
        let Some(index)=self.index.as_ref() else{return};
        if self.window_job.is_some()||self.verify_job.is_some()||self.error.is_some(){return}
        // One in-flight bounded read, coalescing rapid jumps to latest viewport.
        let range=self.desired.start.saturating_sub(2*n)..self.desired.end.saturating_add(2*n).min(index.row_count());
        if self.loaded.start<=self.desired.start.saturating_sub(n)&&self.loaded.end>=self.desired.end.saturating_add(n).min(index.row_count()){return}
        let work=range.clone();let index=index.clone();
        let (send,recv)=mpsc::channel();
        match std::thread::Builder::new().name("artifact-text-window".into()).spawn(move||{
            let _=send.send(index.read_rows_with_offset(work.start,work.end));
        }){
            Ok(_)=>self.window_job=Some((range,recv)),
            Err(e)=>self.fail(e.to_string()),
        }
    }
    fn fail(&mut self,e:String){
        self.error=Some(e);self.rows.clear();self.loaded=0..0;self.index=None;self.window_job=None;self.verify_job=None;
        self.epoch=self.epoch.wrapping_add(1);
    }
    fn poll(&mut self)->bool{
        let mut changed=false;
        if let Some(error)=self.copy_error.borrow_mut().take(){self.copy_notice=Some(error);changed=true;}
        self.start_index();
        if let Some(rx)=self.index_job.as_ref(){
            let result=match rx.try_recv(){
                Ok(x)=>Some(x),
                Err(mpsc::TryRecvError::Disconnected)=>Some(Err("Artifact text index worker stopped".into())),
                Err(mpsc::TryRecvError::Empty)=>None,
            };
            if let Some(result)=result{
                self.index_job=None;changed=true;
                match result{
                    Ok(result)=>{
                        self.index=Some(Arc::new(result.index));self.columns=result.columns;
                        self.anchor=Bookmark{row:result.row,offset:[0.,0.],source_byte:result.source_byte};
                        self.pending_anchor=Some(result.row);self.desired=result.row..result.row.saturating_add(1);
                        self.restore=None;self.resize_anchor=None;self.awaiting_anchor=None;self.loaded=0..0;self.rows.clear();
                        self.verified_at=Instant::now();self.epoch=self.epoch.wrapping_add(1);
                        self.document_revision=self.document_revision.wrapping_add(1);
                    }
                    Err(e)=>self.fail(e),
                }
            }
        }
        if let Some((range,rx))=self.window_job.as_ref(){
            let result=match rx.try_recv(){
                Ok(x)=>Some(x),
                Err(mpsc::TryRecvError::Disconnected)=>Some(Err("Artifact text window worker stopped".into())),
                Err(mpsc::TryRecvError::Empty)=>None,
            };
            if let Some(result)=result{
                let range=range.clone();self.window_job=None;changed=true;
                match result{
                    Ok((base,rows)) if range.start<=self.desired.start&&range.end>=self.desired.end=>{
                        self.loaded=range;self.loaded_byte=base;self.rows=rows;self.capture_anchor();
                        self.verified_at=Instant::now();self.epoch=self.epoch.wrapping_add(1);
                    }
                    Ok(_)=>{}
                    Err(e)=>self.fail(e),
                }
            }
        }
        if let Some(rx)=self.verify_job.as_ref(){
            let result=match rx.try_recv(){
                Ok(x)=>Some(x),
                Err(mpsc::TryRecvError::Disconnected)=>Some(Err("Artifact text verification worker stopped".into())),
                Err(mpsc::TryRecvError::Empty)=>None,
            };
            if let Some(result)=result{
                self.verify_job=None;self.verified_at=Instant::now();
                if let Err(e)=result{self.fail(e);changed=true;}
            }
        }
        if self.ready_width()&&self.pending_anchor.is_none()&&self.awaiting_anchor.is_none(){self.request(self.desired.clone());}
        if self.error.is_none()&&!self.busy()&&self.verified_at.elapsed()>=Duration::from_secs(1){
            if let Some(index)=self.index.as_ref().cloned(){
                let (send,recv)=mpsc::channel();
                match std::thread::Builder::new().name("artifact-text-verify".into()).spawn(move||{let _=send.send(index.verify());}){
                    Ok(_)=>self.verify_job=Some(recv),
                    Err(e)=>{self.fail(e.to_string());changed=true;}
                }
            }
        }
        changed
    }
    fn busy(&self)->bool{self.index_job.is_some()||self.window_job.is_some()||self.verify_job.is_some()||
        (self.error.is_none()&&self.wanted_columns!=0&&self.wanted_columns!=self.columns)}
    fn poll_delay(&self,now:Instant)->Option<Duration>{
        if self.busy(){return Some(Duration::from_millis(16));}
        if self.error.is_some(){return None;}
        let due=self.verified_at+Duration::from_secs(1);
        Some(if now>=due{Duration::from_millis(16)}else{due.saturating_duration_since(now)})
    }
}
impl Drop for TextViewport {fn drop(&mut self){self.cancel.store(true,Ordering::Relaxed);}}
const SMALL_TEXT_BYTES:usize=64*1024;
const TEXT_ROW_HEIGHT:f32=20.;
struct ArtifactRefreshJob {
    chat: String,
    changes: u64,
    receive: mpsc::Receiver<crate::store::Result<(Vec<ChatArtifact>,Vec<ChatArtifact>)>>,
}
#[derive(Default)]
pub(super) struct Artifacts {
    owner: Option<String>,
    cached: Vec<ChatArtifact>,
    message_refs: Vec<ChatArtifact>,
    cached_chat: Option<String>,
    browser_job: Option<ArtifactRefreshJob>,
    browser_checked_chat: Option<String>,
    browser_checked_changes: Option<u64>,
    browser_force: bool,
    preview: Option<(ChatArtifact, Preview)>,
    tabs: HashMap<String,(ChatArtifact,Bookmark)>,
    menu: Option<String>,
    io_job: Option<mpsc::Receiver<Result<Option<(String,PathBuf)>,String>>>,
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

    pub fn invalidate(&mut self) {
        self.browser_force=true;
        self.browser_job=None;
        self.browser_checked_changes=None;
    }
    pub fn worker_poll_delay(&self)->Option<Duration> {
        let now=Instant::now();
        let mut delay=None;
        let mut add=|d:Duration|{delay=Some(delay.map_or(d,|old:Duration|old.min(d)));};
        if self.job.is_some()||self.io_job.is_some()||self.browser_job.is_some(){add(Duration::from_millis(25));}
        if let Some((_,Preview::Text(text)))=self.preview.as_ref(){if let Some(d)=text.poll_delay(now){add(d);}}
        delay
    }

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
            // The original clipboard bytes are preserved even when too
            // large/complex for the bounded preview decoder.
            ArtifactDraft::new("Clipboard image.png", bytes)
        }));
    }

    fn stage_artifact_import<I>(&mut self, count: usize, build: impl FnOnce() -> I + Send + 'static)
    where I: Iterator<Item=crate::store::Result<ArtifactDraft>> {
        let Some(chat) = self.active.clone() else { return; };
        if count == 0 || (!self.is_draft_chat(&chat)&&!self.agents.iter().any(|a| a.id == chat && !a.archived)) { return; }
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
            Ok(files) if self.is_draft_chat(&chat)||self.agents.iter().any(|a| a.id == chat && !a.archived) => {
                self.artifacts.drafts.entry(chat).or_default().extend(files);
            }
            Ok(_) => self.error = tr("Chat is no longer available for attachments").into(),
            Err(e) => self.error = tr(&e).into(),
        }
        true
    }

    fn adopt_artifact_views(&mut self,chat:&str,rows:Vec<ChatArtifact>,refs:Vec<ChatArtifact>)->bool {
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
    /// Explicit action path (chat switch, send, opening the browser): one
    /// synchronous query refreshes both views immediately.
    pub(super) fn refresh_artifact_browser(&mut self) -> bool {
        let Some(chat) = self.active.clone().filter(|chat|!self.is_draft_chat(chat)) else { return false; };
        let changes=self.store.data_changes();
        match self.store.list_chat_artifact_views(&chat) {
            Ok((rows,refs)) => {
                let changed=self.adopt_artifact_views(&chat,rows,refs);
                self.artifacts.browser_job=None;
                self.artifacts.browser_checked_chat=Some(chat);
                self.artifacts.browser_checked_changes=Some(changes);
                self.artifacts.browser_force=false;
                changed
            }
            Err(e) => { self.error = e; true }
        }
    }
    /// Quiet polling path: one background query on a real DB revision change,
    /// coalesced to one in-flight job and never run from animation wakeups.
    pub(super) fn poll_artifact_browser(&mut self) -> bool {
        let mut changed=false;
        if let Some(job)=self.artifacts.browser_job.as_ref() {
            let result=match job.receive.try_recv() {
                Ok(result)=>Some(result),
                Err(mpsc::TryRecvError::Empty)=>None,
                Err(mpsc::TryRecvError::Disconnected)=>Some(Err("Artifact browser worker stopped".into())),
            };
            if let Some(result)=result {
                let job=self.artifacts.browser_job.take().expect("artifact browser job");
                self.artifacts.browser_checked_chat=Some(job.chat.clone());
                self.artifacts.browser_checked_changes=Some(job.changes);
                if self.active.as_deref()==Some(job.chat.as_str())&&!self.is_draft_chat(&job.chat) {
                    match result {
                        Ok((rows,refs))=>changed|=self.adopt_artifact_views(&job.chat,rows,refs),
                        Err(e)=>{self.error=e;changed=true;}
                    }
                }
            }
        }
        let Some(chat)=self.active.clone().filter(|chat|!self.is_draft_chat(chat)) else { return changed; };
        let changes=self.store.data_changes();
        let current=self.artifacts.browser_checked_chat.as_deref()==Some(chat.as_str())
            && self.artifacts.browser_checked_changes==Some(changes)
            && self.artifacts.cached_chat.as_deref()==Some(chat.as_str());
        if current&&!self.artifacts.browser_force { return changed; }
        if let Some(job)=self.artifacts.browser_job.as_ref() {
            if job.chat==chat { return changed; }
        }
        self.artifacts.browser_job=None;
        self.artifacts.browser_force=false;
        let store=self.store.clone();let target=chat.clone();
        let (send,receive)=mpsc::channel();
        match std::thread::Builder::new().name("artifact-browser".into()).spawn(move||{
            let _=send.send(store.list_chat_artifact_views(&target));
        }) {
            Ok(_)=>self.artifacts.browser_job=Some(ArtifactRefreshJob{chat,changes,receive}),
            Err(e)=>{self.error=e.to_string();self.artifacts.browser_checked_chat=Some(chat);self.artifacts.browser_checked_changes=Some(changes);changed=true;}
        }
        changed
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
                .child(l(format!("{} · {}", tr(if file.is_reference(){"File reference"}else{"Snapshot"}), size_label(file.size() as u64)), 10.5, 450., MUTED)))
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
    // Explicit opening checks the reference anew, even on the current tab.
    // No stale bitmap should pass as the changed source file.
    if s.artifacts.preview.as_ref().is_some_and(|(meta,_)|meta.id==id){park_preview(s);}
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
    let bookmark=s.artifacts.tabs.get(id).map_or(Bookmark::default(),|(_,n)|*n);
    let load=s.store.chat_artifact_metadata(&chat,id).and_then(|info|{
        let content=match info.kind{
            ArtifactKind::Image if info.size<=IMAGE_PREVIEW_BYTES=>Preview::Image(crate::inline_image::attachment_preview(s.store.chat_artifact_blob(&chat,id)?.1)),
            ArtifactKind::Image|ArtifactKind::Opaque=>{s.store.chat_artifact_page(&chat,id,0,0)?;Preview::Opaque},
            ArtifactKind::Markdown|ArtifactKind::Text if info.size<=SMALL_TEXT_BYTES=>{
                let (_,bytes)=s.store.chat_artifact_page(&chat,id,0,info.size)?;
                Preview::SmallText(SmallText::new(String::from_utf8(bytes).map_err(|_|"Artifact text is not UTF-8")?,bookmark))
            }
            ArtifactKind::Markdown|ArtifactKind::Text=>Preview::Text(TextViewport::new(s.store.clone(),chat.clone(),id.into(),bookmark)),
        };
        Ok((info,content))
    });
    match load{
        Ok((info,preview))=>{
            park_preview(s);
            s.artifacts.tabs.entry(id.into()).or_insert_with(||(info.clone(),Bookmark::default()));
            s.artifacts.preview=Some((info,preview));
            s.error.clear();
            true
        }
        Err(e)=>{s.error=e;false}
    }
}

const IMAGE_PREVIEW_BYTES:usize=4*1024*1024;

fn park_preview(s:&mut State){
    if let Some((meta,preview))=s.artifacts.preview.take(){
        if let Some((_,bookmark))=s.artifacts.tabs.get_mut(&meta.id){
            match preview{
                Preview::SmallText(t)=>bookmark.offset=t.restore.unwrap_or_else(||t.offset.get()),
                Preview::Text(t)=>*bookmark=t.restore.unwrap_or(t.anchor),
                _=>{}
            }
        }
    }
}
pub(super) fn deactivate_preview(s:&mut State){park_preview(s);s.artifacts.menu=None;}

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
            start_artifact_io(s,move||store.export_chat_artifact(&chat,&id,&path).map(|()|None));
        }
        Ok(None) => {},
        Err(e) => s.error = e.to_string(),
    });
}

fn reveal(s:&mut State,tx:&mut rune::Tx,chat:&str,id:&str){
    if s.active.as_deref()!=Some(chat){return;}
    let (store,chat,id)=(s.store.clone(),chat.to_owned(),id.to_owned());
    start_artifact_io(s,move||{
        let path=store.chat_artifact_local_path(&chat,&id)?;
        Ok(Some((chat,path)))
    });
    tx.wake_after(Duration::from_millis(16));
}

fn start_artifact_io(s:&mut State,work:impl FnOnce()->Result<Option<(String,PathBuf)>,String>+Send+'static){
    if s.artifacts.io_job.is_some(){s.error=tr("An attachment is being prepared").into();return;}
    let (send,recv)=mpsc::channel();
    match std::thread::Builder::new().name("artifact-export".into()).spawn(move||{
        let _=send.send(work());
    }){
        Ok(_)=>{s.artifacts.io_job=Some(recv);s.error.clear();}
        Err(e)=>s.error=e.to_string(),
    }
}

impl State{
    pub(super) fn poll_artifact_preview(&mut self,tx:&mut rune::Tx)->bool{
        let mut preview_changed=false;
        if let Some((_,Preview::Text(text)))=self.artifacts.preview.as_mut(){
            preview_changed=text.poll();
            if text.busy(){tx.wake_after(Duration::from_millis(16));}
        }
        preview_changed
    }
    pub(super) fn poll_artifact_io(&mut self,tx:&mut rune::Tx)->bool{
        let preview_changed=self.poll_artifact_preview(tx);
        let Some(rx)=self.artifacts.io_job.as_ref() else{return preview_changed};
        let result=match rx.try_recv(){
            Ok(value)=>value,
            Err(mpsc::TryRecvError::Empty)=>{tx.wake_after(Duration::from_millis(50));return preview_changed;}
            Err(_)=>{self.artifacts.io_job=None;self.error="Artifact export worker stopped".into();return true;}
        };
        self.artifacts.io_job=None;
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

fn large_text_preview(meta:&ChatArtifact,data:&TextViewport,width:f32)->El{
    let mut base=col().key("artifact-text-preview").w_full().grow(1.).min_h(0.);
    if let Some(error)=data.error.as_ref(){return base.child(l(error,12.,500.,MUTED).wrap());}
    if let Some(notice)=data.copy_notice.as_ref(){base=base.child(l(notice,11.,450.,MUTED).wrap());}
    let id=meta.id.clone();
    let observe=id.clone();
    let resize=id.clone();
    let key=format!("artifact-text-scroll-{id}");
    let count=data.index.as_ref().map_or(32,|index|index.row_count());
    let font=TextStyle::new(13.,400.).mono().lh(TEXT_ROW_HEIGHT);
    let advance=(rune::text::measure("0000000000000000",&[],font,None).0/16.).max(1.);
    // Use the dock's target geometry, not intermediate animated viewport
    // widths; its 18pt panel inset and 20pt row/bar inset are fixed.
    let expected_columns=(((width-38.)/advance).floor() as usize).clamp(4,512);
    let mut list=col().key("artifact-text-rows").w_full().min_w(0.)
        .growth(rune::GrowthSpec::default())
        .virtual_rows(count,TEXT_ROW_HEIGHT,|_:&State,i|format!("source-row-{i}").into(),move|s:&State,i|{
            let text=s.artifacts.preview.as_ref().and_then(|(meta,p)|{
                if meta.id!=id{return None}
                match p{
                    Preview::Text(t) if t.ready_width()&&t.loaded.contains(&i)=>t.rows.get(i-t.loaded.start),
                    _=>None,
                }
            });
            let row=row().min_h(TEXT_ROW_HEIGHT).w_full().min_w(0.).px(4.).pr(16.).items_center();
            if let Some(source)=text{
                let (source,hard_break)=if let Some(s)=source.strip_suffix("\r\n"){(s,true)}
                    else if let Some(s)=source.strip_suffix('\n'){(s,true)}else{(source.as_str(),false)};
                row.child(rune::text(source).font(font).color(c(INK)).w_full().min_w(0.)
                    .wrap_anywhere().selectable(true).copy_breaks(0,u8::from(hard_break)))
            }else{
                // Keep only the virtual row geometry until its text arrives.
                // No paint, animated child, or loading placeholder.
                row.h(TEXT_ROW_HEIGHT)
            }
        })
        .virtual_rows_version(data.epoch)
        .virtual_overscan(1.,0.4)
        .on_visible_rows(move|s:&mut State,visible|{
            if let Some((meta,Preview::Text(t)))=s.artifacts.preview.as_mut().filter(|(m,_)|m.id==observe){
                // A resize can transiently report the old index's top row
                // before its layout observer runs. Never overwrite source
                // anchor with that intermediate geometry.
                if t.wanted_columns!=expected_columns||t.restore.is_some()||t.pending_anchor.is_some()||!t.ready_width(){return false}
                if let Some(row)=t.awaiting_anchor{
                    if !visible.contains(&row){return false}
                    t.awaiting_anchor=None;
                }
                t.request(visible);
                if let Some((_,saved))=s.artifacts.tabs.get_mut(&meta.id){*saved=t.anchor;}
            }
            false
        });
    if let Some(index)=data.index.as_ref().filter(|_|data.ready_width()){
        let index=index.clone();let notice=data.copy_error.clone();
        list=list.selection_group(true).virtual_selection_skip_eager(true)
            .virtual_document_copy(data.document_revision,move|range|{
                let (a,b)=(range.start(),range.end());
                match index.copy_range(a.row_index(),a.byte_offset(),b.row_index(),b.byte_offset()){
                    Ok(text)=>Some(text),
                    Err(error)=>{
                        // Never fall back to partially-built placeholders or
                        // silently synthesized line breaks on a refused copy.
                        *notice.borrow_mut()=Some(error);Some(String::new())
                    }
                }
            });
    }
    let bar=ScrollBarStyle::native(c("#414141"),c("#777777")).inside().always_visible();
    let offset=data.offset.clone();
    // A generation-scoped mount runs after the replacement virtual tree
    // has registered its row count. The previous scroll layout cannot steal
    // the anchor. Absolute estimated position is an initial fallback;
    // key anchoring resolves the actual row in the same commit.
    if data.ready_width()&&data.pending_anchor.is_some(){
        let target=key.clone();let owner=meta.id.clone();
        base=base.child(rune::el().key(format!("artifact-wrap-anchor-{}",data.document_revision)).absolute(0.,0.).size(0.,0.).inert()
            .on_mount(move|s:&mut State,tx|{
                if let Some((_,Preview::Text(t)))=s.artifacts.preview.as_mut().filter(|(m,_)|m.id==owner){
                    if let Some(row)=t.pending_anchor.take(){
                        t.awaiting_anchor=Some(row);
                        tx.scroll_to_instant(&target,0.,row as f32*TEXT_ROW_HEIGHT);
                        tx.scroll_key_to(format!("source-row-{row}"),0.);
                        tx.wake_after(Duration::from_millis(16));
                    }
                }
                tx.live_only();
            }));
    }
    base.child(col().key(key).w_full().grow(1.).min_h(0.)
        .on_layout_tx(move|s:&mut State,rect,tx|{
            if rect[2]<=20.||rect[3]<=0.{return}
            if let Some((_,Preview::Text(t)))=s.artifacts.preview.as_mut().filter(|(m,_)|m.id==resize){
                if t.configure_width(expected_columns){tx.wake_after(Duration::from_millis(16));return}
            }
            tx.live_only();
        })
        .help(tr("Select text; download the original for selections larger than 4 MiB."))
        .scroll(ScrollSpec{stick_bottom:false}).on_scroll_offset(move|p|offset.set(p.offset))
        .child(list).scroll_bar_styled(bar))
}

pub(super) fn preview_panel(s:&State,id:&str,width:f32,overlays:&mut Vec<El>)->El{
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
        Preview::SmallText(data)=>{
            let key=format!("artifact-small-text-scroll-{}",meta.id);
            let id=meta.id.clone();
            let offset=data.offset.clone();
            col().key("artifact-text-preview").w_full().grow(1.).min_h(0.)
                .child(col().key(key.clone()).w_full().grow(1.).min_h(0.)
                    .scroll(ScrollSpec{stick_bottom:false})
                    .on_scroll_offset(move|p|offset.set(p.offset))
                    .on_layout_tx(move|s:&mut State,rect,tx|{
                        if rect[3]>0.{
                            if let Some((_,Preview::SmallText(t)))=s.artifacts.preview.as_mut().filter(|(m,_)|m.id==id){
                                if let Some(offset)=t.restore.take(){tx.scroll_to_instant(&key,offset[0],offset[1]);return}
                            }
                        }
                        tx.live_only();
                    })
                    .child(l(&data.text,13.,400.,INK).w_full().min_w(0.).wrap_anywhere().selectable(true))
                    .scroll_bar_styled(ScrollBarStyle::native(c("#414141"),c("#777777")).inside().always_visible()))
        },
        Preview::Text(data)=>large_text_preview(meta,data,width),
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
    fn artifact_tabs_rehydrate_only_active_payload_and_keep_row(){
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();
        store.connect("tab-fixture","Fixture",None).unwrap();
        let a=ArtifactDraft::new("long.txt","abc\n".repeat(30000).into_bytes()).unwrap();
        let b=ArtifactDraft::new("other.txt",b"Other file".to_vec()).unwrap();
        store.send_user_composed_with_artifacts("tab-fixture",None,"Fixture",&[],None,&[a,b]).unwrap();
        let rows=store.list_chat_artifacts("tab-fixture").unwrap();
        let a=&rows.iter().find(|r|r.name=="long.txt").unwrap().id;
        let b=&rows.iter().find(|r|r.name=="other.txt").unwrap().id;
        let mut state=State::new(store,"fixture".into());
        state.select("tab-fixture".into());
        assert!(activate_preview(&mut state,a));
        let Preview::Text(t)=&mut state.artifacts.preview.as_mut().unwrap().1 else{panic!()};
        // Active viewport owns its bookmark until parked into the tab.
        t.anchor=Bookmark{row:200,source_byte:800,..Bookmark::default()};
        t.restore=None;
        assert!(activate_preview(&mut state,b));
        assert_eq!(state.artifacts.tabs.len(),2);
        assert!(activate_preview(&mut state,a));
        assert!(matches!(state.artifacts.preview.as_ref(),Some((_,Preview::Text(t))) if t.restore.is_some_and(|b|b.row==200&&b.source_byte==800)));
        close_preview(&mut state,b);
        assert!(!preview_tab_open(&state,b));
        assert!(preview_tab_open(&state,a));
        state.artifacts.close();
        assert!(!preview_open(&state));
    }

    #[test]
    fn native_large_artifact_scrollbar_jumps_bounded_window(){
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();
        store.connect("large-artifact-fixture","Large document",None).unwrap();
        const ROWS:usize=100_000;
        let mut contents=(0..ROWS-1).map(|i|format!("row {i:06} exact source\n")).collect::<String>();
        contents.push_str("row 099999 end witness");
        let text=ArtifactDraft::new("source.md",contents.into_bytes()).unwrap();
        store.send_user_composed_with_artifacts("large-artifact-fixture",None,"Fixture",&[],None,&[text]).unwrap();
        let id=store.list_chat_artifacts("large-artifact-fixture").unwrap().remove(0).id;
        let extras=(0..12).map(|i|ArtifactDraft::new(&format!("overflow-{i}.txt"),vec![b'a'+i]).unwrap()).collect::<Vec<_>>();
        let extra_message=store.send_user_composed_with_artifacts("large-artifact-fixture",None,"Overflow fixture",&[],None,&extras).unwrap();
        let extra_ids=store.list_message_artifacts("large-artifact-fixture",extra_message).unwrap().into_iter().map(|x|x.id).collect::<Vec<_>>();
        for width in [1100.,620.]{
            let mut rt=rune::Runtime::new(State::new(store.clone(),"fixture".into()),view,(width,740.),rune::Env::new(true,1.));
            rt.update(|s,_|{s.select("large-artifact-fixture".into());open_preview(s,"large-artifact-fixture",&id);});
            let key=format!("artifact-text-scroll-{id}");
            let settle=|rt:&mut rune::Runtime<State>,last:bool|{
                let deadline=std::time::Instant::now()+Duration::from_secs(15);
                loop{
                    rt.update(|s,tx|{s.poll_artifact_io(tx);});
                    rt.frame(0.016);
                    let ready=rt.state.artifacts.preview.as_ref().is_some_and(|(_,p)|match p{
                        Preview::Text(t)=>t.error.is_none()&&!t.busy()&&t.loaded.start<=t.desired.start&&t.loaded.end>=t.desired.end
                            &&t.index.as_ref().is_some_and(|index|index.row_count()==ROWS)
                            &&(!last||t.loaded.end==ROWS)&&!t.rows.is_empty(),
                        _=>false,
                    });
                    if ready{
                        for _ in 0..18{rt.frame(0.016);}
                        break
                    }
                    assert!(std::time::Instant::now()<deadline,"large preview did not settle: {}",rt.state.error);
                    std::thread::sleep(Duration::from_millis(6));
                }
            };
            settle(&mut rt,false);
            let before=rt.elements();
            assert!(before.iter().any(|e|e.text.as_deref()==Some("row 000000 exact source")));
            assert!(!before.iter().any(|e|matches!(e.key.as_deref(),Some("artifact-prev-page"|"artifact-next-page"))));
            assert!(!before.iter().any(|e|e.path.contains(&key)&&e.key.as_deref()==Some("scroll-bar-x")));
            let track=before.iter().find(|e|e.path.contains(&key)&&e.key.as_deref()==Some("scroll-bar")).unwrap().rect;
            let thumb=before.iter().find(|e|e.path.contains(&key)&&e.path.ends_with("/scroll-bar/thumb-slot/thumb")).unwrap().rect;
            let x=thumb[0]+thumb[2]/2.;let y=thumb[1]+thumb[3]/2.;
            rt.pointer_move(x,y);rt.pointer_down(x,y);
            rt.pointer_move(x,track[1]+track[3]);rt.frame(0.016);
            rt.pointer_up(x,track[1]+track[3]);
            // Deliberately do not poll async results yet: deterministic witness
            // of the blank, unpainted virtual rows after the physical jump.
            rt.frame(0.016);
            // Same cold-jump no-I/O-consumption workload on both versions.
            // Runtime frame and CPU paint measured separately, not GPU FPS.
            if std::env::var_os("AGENT_CHAT_PREVIEW_FRAME_BENCH").is_some(){
                let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
                let mut frames=Vec::new();let mut paints=Vec::new();
                for _ in 0..60{
                    let t=Instant::now();rt.frame(0.016);frames.push(t.elapsed().as_secs_f64()*1000.);
                    let t=Instant::now();let _=painter.capture_subtree(&mut rt,"kit-root").unwrap();paints.push(t.elapsed().as_secs_f64()*1000.);
                }
                frames.sort_by(|a,b|a.total_cmp(b));paints.sort_by(|a,b|a.total_cmp(b));
                eprintln!("preview-bench {width}px: frame p50 {:.3} p95 {:.3} peak {:.3}ms; paint p50 {:.3} p95 {:.3} peak {:.3}ms; elements {}",frames[30],frames[56],frames[59],paints[30],paints[56],paints[59],rt.elements().len());
            }
            let loading=rt.elements();
            // No child is mounted for rows outside the verified cache. The
            // fixed row geometry/scroll extent remains, without a drawable.
            let unloaded=loading.iter().filter(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("source-row-"))).map(|e|e.path.as_str()).collect::<Vec<_>>();
            assert!(unloaded.len()>10&&unloaded.len()<256);
            assert!(!loading.iter().any(|e|!e.exiting&&e.path.contains("/source-row-")&&e.text.is_some()),"an unloaded viewport must not paint old or synthetic text");
            assert!(!loading.iter().any(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.contains("skeleton")||k=="artifact-row-loading")));
            settle(&mut rt,true);
            let path=rt.elements().into_iter().find(|e|e.key.as_deref()==Some(&key)).unwrap().path;
            let y=rt.scroll_offset_f64(&path).unwrap().1;
            let max=rt.scroll_max_f64(&path).unwrap().1;
            assert!(max>1_000_000.&&(max-y).abs()<=2.,"thumb failed to jump: {y}/{max}");
            let mounted=rt.elements().iter().filter(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("source-row-"))).count();
            let (_,Preview::Text(t))=rt.state.artifacts.preview.as_ref().unwrap()else{panic!("large preview lost")};
            assert!(t.rows.len()<=5*t.desired.len()+2&&t.rows.len()<256,"cache not viewport-bounded: {}",t.rows.len());
            assert!(mounted<256,"mounted too many rows: {mounted}");
            assert!(rt.elements().iter().any(|e|!e.exiting&&e.text.as_deref()==Some("row 099999 end witness")));
            assert_eq!(t.loaded.end,ROWS);
            eprintln!("large preview {width}px: scroll {y}/{max}, mounted {mounted}, cached {}, viewport {}",t.rows.len(),t.desired.len());
            let capture=|rt:&mut rune::Runtime<State>,name:&str|{
                if let Some(dir)=std::env::var_os("AGENT_CHAT_ARTIFACT_CAPTURE_DIR"){
                    let dir=PathBuf::from(dir);std::fs::create_dir_all(&dir).unwrap();
                    let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
                    painter.capture_subtree(rt,"kit-root").unwrap().with_rgba(|w,h,bytes|
                        image::save_buffer(dir.join(format!("{name}-{width}.png")),bytes,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
                }
            };
            capture(&mut rt,"artifact-large-end");
            let close=|rt:&rune::Runtime<State>|rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some("close-changes-panel")).unwrap().rect;
            let single=close(&rt);
            for extra in &extra_ids{rt.update(|s,_|open_preview(s,"large-artifact-fixture",extra));rt.frame(0.016);}
            for _ in 0..24{rt.frame(0.016);}
            let overflow=close(&rt);
            assert!((single[0]-overflow[0]).abs()<1.&&single[2]==overflow[2],"dock close must not move with tab overflow: {single:?} {overflow:?}");
            let elements=rt.elements();
            let strip=elements.iter().find(|e|!e.exiting&&e.key.as_deref()==Some("workspace-documents-scroll")).unwrap().rect;
            let selected=format!("t-artifact-{}",extra_ids.last().unwrap());
            let tab=elements.iter().find(|e|!e.exiting&&e.key.as_deref()==Some(&selected)).unwrap().rect;
            assert!(tab[0]>=strip[0]-1.5&&tab[0]+tab[2]<=strip[0]+strip[2]+1.5,"selected overflow tab is not revealed: {tab:?} / {strip:?}");
            capture(&mut rt,"artifact-tabs-overflow");
            assert!(rt.state.artifacts.tabs.len()>10);
            rt.update(|s,_|open_preview(s,"large-artifact-fixture",&id));
            settle(&mut rt,true);
            assert!((rt.scroll_offset_f64(&path).unwrap().1-y).abs()<=TEXT_ROW_HEIGHT as f64+2.,"restored scroll row changed");
        }
    }

    #[test]
    fn native_wrapped_long_source_anchor_and_copy(){
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();
        store.connect("wrapped-source","Wrapped source",None).unwrap();
        let source=(0..1800).map(|i|format!("token{i:05}_abcdefghijklmnoABCDEFGHIJKLMNOP0123456789")).collect::<String>();
        let original=format!("{source}\r\nSECOND_exact_line\n");
        assert!(original.len()>SMALL_TEXT_BYTES);
        let draft=ArtifactDraft::new("source.rs",original.as_bytes().to_vec()).unwrap();
        store.send_user_composed_with_artifacts("wrapped-source",None,"Fixture",&[],None,&[draft]).unwrap();
        let id=store.list_chat_artifacts("wrapped-source").unwrap().remove(0).id;
        let mut rt=rune::Runtime::new(State::new(store,"fixture".into()),view,(1100.,740.),rune::Env::new(true,1.));
        rt.update(|s,_|{s.select("wrapped-source".into());open_preview(s,"wrapped-source",&id);});
        let settle=|rt:&mut rune::Runtime<State>,old:Option<usize>|{
            let deadline=Instant::now()+Duration::from_secs(15);
            loop{
                rt.update(|s,tx|{s.poll_artifact_io(tx);});rt.frame(0.016);
                let ready=rt.state.artifacts.preview.as_ref().is_some_and(|(_,p)|match p{
                    Preview::Text(t)=>t.ready_width()&&t.error.is_none()&&!t.busy()&&t.loaded.start<=t.desired.start&&t.loaded.end>=t.desired.end
                        &&!t.rows.is_empty()&&old.is_none_or(|n|t.columns!=n),
                    _=>false,
                });
                if ready{break}
                assert!(Instant::now()<deadline,"wrap fixture readiness: {}",rt.state.error);std::thread::sleep(Duration::from_millis(6));
            }
        };
        settle(&mut rt,None);
        let key=format!("artifact-text-scroll-{id}");
        let cols=match &rt.state.artifacts.preview.as_ref().unwrap().1{Preview::Text(t)=>t.columns,_=>panic!()};
        assert!(cols>15);
        assert!(rt.scroll_max_f64(&key).unwrap().0<=0.01,"long unbroken code must not scroll horizontally");
        let row_text=|rt:&rune::Runtime<State>,i:usize|{
            let row=format!("/source-row-{i}/");
            rt.elements().into_iter().find(|e|!e.exiting&&e.path.contains(&row)&&e.text.is_some()).expect("visible text row")
        };
        let a=row_text(&rt,0);let b=row_text(&rt,1);
        let expect=format!("{}{}",a.text.as_deref().unwrap(),b.text.as_deref().unwrap());
        assert_eq!(expect,&original[..expect.len()]);
        // Real pointer selection across two soft-wrapped rows. The provider
        // maps original byte endpoints rather than injecting a newline.
        let x=a.rect[0]+0.1;let y=a.rect[1]+a.rect[3]/2.;
        let end_x=b.rect[0]+b.rect[2]-0.1;let end_y=b.rect[1]+b.rect[3]/2.;
        rt.pointer_move(x,y);rt.pointer_down(x,y);
        rt.pointer_move(end_x,end_y);rt.frame(0.016);rt.pointer_up(end_x,end_y);rt.frame(0.016);
        let mut copy=rt.begin_selection_copy().expect("native cross-wrap copy selection");
        let result=match rt.step_selection_copy(&mut copy,rune::SelectionCopyBudget::rows(2)){
            rune::SelectionCopyStep::Complete(result)=>result,
            other=>panic!("expected verified source provider: {other:?}"),
        };
        assert_eq!(result.text(),expect,"soft wrapping must not add bytes");
        rt.update(|_,tx|{tx.clear_text_selection();tx.scroll_key_to("source-row-400",0.);});rt.frame(0.016);
        settle(&mut rt,None);
        let anchor=match &rt.state.artifacts.preview.as_ref().unwrap().1{Preview::Text(t)=>t.anchor,_=>panic!()};
        assert!(anchor.row>=399&&anchor.source_byte>10_000,"expected far source anchor");
        let capture=|rt:&mut rune::Runtime<State>,name:&str|{
            if let Some(dir)=std::env::var_os("AGENT_CHAT_ARTIFACT_CAPTURE_DIR"){
                let dir=PathBuf::from(dir);std::fs::create_dir_all(&dir).unwrap();
                let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
                painter.capture_subtree(rt,"kit-root").unwrap().with_rgba(|w,h,bytes|
                    image::save_buffer(dir.join(name),bytes,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
            }
        };
        rt.settle_all();rt.frame(0.016);capture(&mut rt,"artifact-wrapped-source-wide.png");
        rt.set_viewport((620.,740.),1.);
        settle(&mut rt,Some(cols));
        // Width and exit transitions are presentation-only. Wait for the
        // actual settled frame, then revalidate source identity & no X scroll.
        for _ in 0..30{rt.frame(0.02);}
        rt.settle_all();rt.frame(0.02);
        settle(&mut rt,Some(cols));

        let Preview::Text(t)=&rt.state.artifacts.preview.as_ref().unwrap().1 else{panic!()};
        let index=t.index.as_ref().unwrap();
        let start=index.row_source_offset(t.desired.start).unwrap();
        let end=index.row_source_offset(t.desired.start+1).unwrap();
        assert!(start<=anchor.source_byte&&anchor.source_byte<end,"resize reflow lost exact source byte {} not in {start}..{end}",anchor.source_byte);
        assert_eq!(t.anchor.source_byte,anchor.source_byte);
        assert!(rt.scroll_max_f64(&key).unwrap().0<=0.01);
        capture(&mut rt,"artifact-wrapped-source-narrow.png");
    }

    #[test]
    fn native_small_preview_retains_its_scroll_and_close_aligns(){
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();
        store.connect("small-docs","Small docs",None).unwrap();
        let small=ArtifactDraft::new("small.txt","exact small line\n".repeat(900).into_bytes()).unwrap();
        let other=ArtifactDraft::new("other.txt",b"other document".to_vec()).unwrap();
        store.send_user_composed_with_artifacts("small-docs",None,"Fixture",&[],None,&[small,other]).unwrap();
        let docs=store.list_chat_artifacts("small-docs").unwrap();
        let a=docs.iter().find(|r|r.name=="small.txt").unwrap().id.clone();
        let b=docs.iter().find(|r|r.name=="other.txt").unwrap().id.clone();
        let mut rt=rune::Runtime::new(State::new(store,"fixture".into()),view,(1100.,740.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..28{rt.frame(0.016);}};
        rt.update(|s,_|{s.select("small-docs".into());open_preview(s,"small-docs",&a);});settle(&mut rt);
        let key=format!("artifact-small-text-scroll-{a}");
        rt.update(|_,tx|tx.scroll_to_instant(&key,0.,4000.));settle(&mut rt);
        let pos=rt.scroll_offset_f64(&key).unwrap().1;
        assert!(pos>1000.);
        rt.update(|s,_|open_preview(s,"small-docs",&b));settle(&mut rt);
        rt.update(|s,_|open_preview(s,"small-docs",&a));settle(&mut rt);
        assert!((rt.scroll_offset_f64(&key).unwrap().1-pos).abs()<2.);
        rt.update(|s,_|open_preview(s,"small-docs","not-an-existing-artifact"));settle(&mut rt);
        assert!(rt.state.artifacts.preview.as_ref().is_some_and(|(meta,_)|meta.id==a),"failed new preview must not discard current doc");
        let rect=|key:&str|rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap().rect;
        let strip=rect("document-tabs-strip");let close=rect("close-changes-panel");let tab=rect(&format!("t-artifact-{a}"));
        assert!((close[1]+close[3]/2.-tab[1]-tab[3]/2.).abs()<=1.5,"tab and fixed close not aligned {strip:?} {tab:?} {close:?}");
        assert!(tab[1]>=strip[1]&&tab[1]+tab[3]<=strip[1]+strip[3]+0.5,"tab extends outside strip {strip:?} {tab:?}");
    }

    #[test]
    fn large_text_cached_reference_detects_change_without_new_scroll(){
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();
        store.connect("large-source","Fixture",None).unwrap();
        let path=std::env::current_dir().unwrap().join("target").join(format!("large-source-{}.txt",uuid::Uuid::new_v4()));
        std::fs::write(&path,"source line\n".repeat(8000)).unwrap();
        let draft=ArtifactDraft::from_path(&path).unwrap();
        store.send_user_composed_with_artifacts("large-source",None,"Fixture",&[],None,&[draft]).unwrap();
        let id=store.list_chat_artifacts("large-source").unwrap().remove(0).id;
        let mut preview=TextViewport::new(store,"large-source".into(),id,Bookmark::default());
        preview.configure_width(80);
        let deadline=Instant::now()+Duration::from_secs(8);
        while preview.rows.is_empty(){
            preview.poll();if let Some(row)=preview.pending_anchor.take(){preview.request(row..row+1);}assert!(Instant::now()<deadline,"{:?}",preview.error);std::thread::sleep(Duration::from_millis(5));
        }
        std::fs::write(&path,b"changed source").unwrap();
        preview.verified_at=Instant::now()-Duration::from_secs(2);
        while preview.error.is_none(){preview.poll();assert!(Instant::now()<deadline);std::thread::sleep(Duration::from_millis(5));}
        assert!(preview.rows.is_empty()&&preview.index.is_none());
        std::fs::remove_file(path).unwrap();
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
    fn artifact_explorer_reveals_original_reference_and_owned_clipboard_path(){
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();
        store.connect("open-fixture","Fixture",None).unwrap();
        let source=std::env::current_dir().unwrap().join("target").join(format!("open-original-{}.txt",uuid::Uuid::new_v4()));
        std::fs::write(&source,b"original reference").unwrap();
        let reference=ArtifactDraft::from_path(&source).unwrap();
        let owned=ArtifactDraft::new("Clipboard image.png",crate::attachments::fixture().bytes).unwrap();
        assert!(reference.is_reference());assert!(!owned.is_reference());
        store.send_user_composed_with_artifacts("open-fixture",None,"Fixture",&[],None,&[reference,owned]).unwrap();
        let rows=store.list_chat_artifacts("open-fixture").unwrap();
        let original=&rows.iter().find(|r|r.name!="Clipboard image.png").unwrap().id;
        let image=&rows.iter().find(|r|r.name=="Clipboard image.png").unwrap().id;
        assert_eq!(store.chat_artifact_local_path("open-fixture",original).unwrap(),crate::project_context::canonical_existing(&source).unwrap());
        let local=store.chat_artifact_local_path("open-fixture",image).unwrap();
        assert_eq!(std::fs::read(&local).unwrap(),crate::attachments::fixture().bytes);
        assert_eq!(store.chat_artifact_local_path("open-fixture",image).unwrap(),local);
        std::fs::write(&source,b"changed reference").unwrap();
        assert!(store.chat_artifact_local_path("open-fixture",original).is_err());
        std::fs::remove_file(source).unwrap();
        assert!(store.chat_artifact_local_path("open-fixture",original).is_err());
    }
}
