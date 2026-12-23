//! Native chat-scoped artifact browser. Preview and export read the stored
//! snapshot, never the source path or an externally supplied URI.
use crate::ui::action_style::{ChromeControl,HoverSkin};
use super::*;
use crate::store::{ArtifactDraft, ArtifactKind, ChatArtifact};
use rune_kit::{headless::Popover, popover, Placement};
use std::{io::Write, path::PathBuf, sync::mpsc};

/// Drop only the exact machine-generated manifest from the *view*. This
/// never changes signed text, and a forged same-looking fence remains prose.
pub(super) fn owner_display_text<'a>(store:&Store,chat:&str,mid:i64,body:&'a str)->&'a str {
    let Some((display,trailer))=body.rsplit_once("\n\n```agent-chat-artifacts\n") else { return body; };
    let Some(trailer)=trailer.strip_suffix("\n```") else { return body; };
    let Ok(bound)=store.list_message_artifacts(chat,mid) else { return body; };
    if bound.is_empty() { return body; }
    let canonical=bound.iter().map(|a|serde_json::json!({"id":a.id,"sha256":a.sha256})).collect::<Vec<_>>();
    if serde_json::to_string(&canonical).is_ok_and(|value|value==trailer){display}else{body}
}

enum Preview {
    Image(rune::Image),
    Text { excerpt: String, truncated: bool },
    Opaque(ChatArtifact),
}

#[derive(Default)]
pub(super) struct Artifacts {
    owner: Option<String>,
    cached: Vec<ChatArtifact>,
    message_refs: Vec<ChatArtifact>,
    cached_chat: Option<String>,
    last_refresh: Option<std::time::Instant>,
    preview: Option<(String, Preview)>,
    thumbnails: HashMap<String, rune::Image>,
    drafts: HashMap<String, Vec<ArtifactDraft>>,
    job: Option<(String, mpsc::Receiver<crate::store::Result<Vec<ArtifactDraft>>>)>,
}

impl Artifacts {
    pub fn close(&mut self) {
        self.owner = None;
        self.preview = None;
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
        self.job.is_some() || !self.drafts.is_empty()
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
        let previous = self.artifacts.draft(&chat);
        if previous.len().saturating_add(count) > 8 {
            self.error = tr("At most eight artifact snapshots per message").into();
            return;
        }
        if previous.is_empty() && self.artifacts.drafts.len() >= 4 {
            self.error = tr("Send or remove unsent artifacts from another chat first").into();
            return;
        }
        let mut size = previous.iter().map(ArtifactDraft::size).sum::<usize>();
        self.capture_pool_draft_target();
        let (send, receive) = mpsc::channel();
        match std::thread::Builder::new().name("artifact-import".into()).spawn(move || {
            let result = build().map(|draft| {
                let draft = draft?;
                size += draft.size();
                if size > 8 * 1024 * 1024 { return Err("Artifact snapshots exceed 8 MiB per message".into()); }
                Ok(draft)
            }).collect();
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
    s.artifacts.owner = Some(chat.into());
    s.artifacts.preview = None;
    s.artifacts.invalidate();
    s.refresh_artifact_browser();
    open_preview(s, chat, id);
}

fn open_preview(s: &mut State, chat: &str, id: &str) {
    if s.active.as_deref() != Some(chat) || s.artifacts.owner.as_deref() != Some(chat) { return; }
    if s.artifacts.preview.as_ref().is_some_and(|(current, _)| current == id) {
        s.artifacts.preview = None;
        return;
    }
    if let Some(info)=s.artifacts.cached.iter().chain(&s.artifacts.message_refs)
        .find(|a|s.artifacts.cached_chat.as_deref()==Some(chat)&&a.id==id&&a.kind==ArtifactKind::Opaque).cloned() {
        s.artifacts.preview=Some((id.into(),Preview::Opaque(info)));
        s.error.clear();
        return;
    }
    match s.store.chat_artifact_blob(chat, id) {
        Ok((info, bytes)) => {
            let content = match info.kind {
                ArtifactKind::Image => Preview::Image(crate::inline_image::attachment_preview(bytes)),
                ArtifactKind::Opaque => Preview::Opaque(info),
                ArtifactKind::Markdown|ArtifactKind::Text => {
                const TEXT_PREVIEW_BYTES: usize = 8 * 1024;
                let Ok(text) = String::from_utf8(bytes) else {
                    s.error = tr("Artifact is not UTF-8").into(); return;
                };
                let mut end = text.len().min(TEXT_PREVIEW_BYTES);
                while !text.is_char_boundary(end) { end -= 1; }
                Preview::Text { excerpt: text[..end].to_owned(), truncated: end < text.len() }
                },
            };
            s.artifacts.preview = Some((id.into(), content));
            s.error.clear();
        }
        Err(e) => s.error = e,
    }
}

fn save(s: &mut State, tx: &mut rune::Tx, chat: &str, id: &str) {
    if s.active.as_deref() != Some(chat) { return; }
    let (meta, bytes) = match s.store.chat_artifact_blob(chat, id) {
        Ok(value) => value, Err(e) => { s.error = e; return; }
    };
    let options = rune::FileDialogOptions {
        title: tr("Save artifact").into(), file_name: Some(meta.name), ..Default::default()
    }.add_to_recent(false);
    tx.save_file(options, move |s: &mut State, result, _| match result {
        Ok(Some(path)) => match export_new_file(&path,&bytes) {
            Ok(()) => s.error.clear(),
            Err(e) => s.error = format!("{}: {e}", tr("Could not save artifact to a new file")),
        },
        Ok(None) => {},
        Err(e) => s.error = e.to_string(),
    });
}

pub(super) fn export_new_file(path: &std::path::Path,bytes:&[u8])->std::io::Result<()> {
    let mut file=std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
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

fn artifact_row(chat: &str, a: &ChatArtifact, shown: bool, thumbs:&HashMap<String,rune::Image>) -> El {
    let (show_chat, show_id) = (chat.to_owned(), a.id.clone());
    let (save_chat, save_id) = (chat.to_owned(), a.id.clone());
    let title=tr(if shown{"Close preview"}else{"Open artifact preview"});
    let mut tile=col().size(36.,36.).shrink().radius(7.).items_center().justify_center()
        .fill(c(if shown{HOVER}else{SURFACE})).chrome_hover(HoverSkin::Pressable)
        .focus_ring(1.,-1.,c(MUTED)).focusable(true).press_on_return()
        .chrome_button().label(format!("{title}: {}",a.name)).help(title)
        .key(format!("preview-artifact-{}", a.id))
        .on_press(move |s:&mut State|open_preview(s,&show_chat,&show_id));
    if let Some(img)=thumbs.get(&a.id).filter(|i|i.is_ready()&&i.error().is_none()){
        tile=tile.child(col().key(format!("artifact-thumbnail-{}",a.id))
            .size(32.,32.).radius(4.).pixels_fit(img.pixels(),rune::SurfaceFit::Fit).a11y_hidden());
    }else{
        tile=tile.child(type_icon(a.kind).draw(20.,INK).a11y_hidden());
    }
    if a.kind==ArtifactKind::Image {
        let (chat,id)=(chat.to_owned(),a.id.clone());
        tile=tile.on_visible(move|s:&mut State,on,tx|{
            if s.artifacts.owner.as_deref()!=Some(&chat){return;}
            if !on {s.artifacts.thumbnails.remove(&id);return;}
            if s.artifacts.thumbnails.len()>=12||s.artifacts.thumbnails.contains_key(&id){return;}
            if let Ok((info,bytes))=s.store.chat_artifact_blob(&chat,&id){
                if info.kind==ArtifactKind::Image {
                    s.artifacts.thumbnails.insert(id.clone(),crate::inline_image::attachment_thumbnail(bytes));
                    tx.wake_after(Duration::from_millis(16));
                }
            }
        });
    }
    row().key(format!("artifact-{}", a.id)).w_full().min_w(0.).padding(5.).gap(6.).items_center()
        .child(tile)
        .child(col().grow(1.).min_w(0.)
            .child(l(&a.name, 12.5, 600., INK).truncate())
            .child(l(format!("{} · {}",type_label(a),size_label(a.size as u64)),11.,400.,MUTED)))
        .child(action_style::text_button(tr("Save"), false).key(format!("save-artifact-{}", a.id))
            .on_press(move |s: &mut State, tx: &mut rune::Tx| save(s, tx, &save_chat, &save_id)))
}

pub(super) fn message_link(chat: &str, a: &ChatArtifact) -> El {
    let (chat, id) = (chat.to_owned(), a.id.clone());
    row().max_w(240.).min_w(0.).shrink().gap(6.).items_center()
        .px(8.).py(5.).radius(7.).fill(c(SURFACE)).chrome_hover(HoverSkin::Pressable)
        .focus_ring(1.,-1.,c(MUTED)).focusable(true).press_on_return()
        .chrome_button().label(format!("{}: {}",tr("Open artifact preview"),a.name))
        .key(format!("message-artifact-{}",a.id))
        .help(tr("Open artifact preview"))
        .child(type_icon(a.kind).draw(16.,MUTED).a11y_hidden())
        .child(l(&a.name,11.5,550.,INK).truncate().min_w(0.))
        .on_press(move |s: &mut State| {
            if s.active.as_deref()!=Some(&chat) { return; }
            s.artifacts.owner=Some(chat.clone());
            s.artifacts.invalidate();
            s.refresh_artifact_browser();
            open_preview(s,&chat,&id);
        })
}

pub(super) fn header_button(s: &State, chat: &str, k: &Kit, overlays: &mut Vec<El>) -> El {
    let open = s.artifacts.owner.as_deref() == Some(chat);
    let target = chat.to_owned();
    let trigger = Icon::ArtifactLibrary.header_button(tr("Artifacts"),open).key("chat-artifacts")
        .on_press(move |s: &mut State| {
            if s.active.as_deref() != Some(&target) { return; }
            if s.artifacts.owner.as_deref() == Some(&target) { s.artifacts.close(); }
            else {
                s.close_controls();
                goal_plan::close(s);
                s.artifacts.owner = Some(target.clone());
                s.artifacts.invalidate();
                s.refresh_artifact_browser();
            }
        });
    Popover::new("chat-artifact-browser").trigger(trigger).open(open).placement(Placement::BottomEnd)
        .gap(6.).label(tr("Artifacts")).on_close(|s: &mut State| s.artifacts.close())
        .content_with(|| {
            let mut list = col().w_full().gap(3.).max_h(280.).scroll(ScrollSpec { stick_bottom: false });
            if s.artifacts.cached.is_empty() { list = list.child(l(tr("No artifacts in this chat"), 13., 400., MUTED)); }
            for entry in s.artifacts.cached.iter().filter(|_|s.artifacts.cached_chat.as_deref()==Some(chat)) {
                let preview = s.artifacts.preview.as_ref().filter(|(id, _)| id == &entry.id).map(|(_, p)| p);
                list = list.child(artifact_row(chat, entry, preview.is_some(),&s.artifacts.thumbnails));
            }
            let preview = s.artifacts.preview.as_ref().map(|(_, data)| match data {
                Preview::Image(img) if img.is_ready() && img.error().is_none() => col()
                    .key("artifact-image-preview").w_full().h(210.).fill(c(BG)).radius(6.)
                    .pixels_fit(img.pixels(), rune::SurfaceFit::Fit).role("image").label(tr("Artifact image")),
                Preview::Image(img) => l(tr(if img.error().is_some() { "Preview unavailable" } else { "Loading image" }), 12., 400., MUTED),
                Preview::Text { excerpt, truncated } => col().w_full().gap(4.)
                    .key("artifact-text-preview")
                    .child(col().w_full().max_h(170.).scroll(ScrollSpec { stick_bottom: false })
                        .child(l(excerpt, 12., 400., INK).wrap_anywhere().selectable(true)))
                    .children(truncated.then(|| l(tr("Save to read the full text"), 11., 400., MUTED))),
                Preview::Opaque(info)=>col().key("artifact-opaque-preview").w_full().padding(8.).gap(5.)
                    .fill(c(SURFACE)).radius(6.)
                    .child(l(&info.name,12.,600.,INK).wrap_anywhere())
                    .child(l(format!("{} · {}",type_label(info),size_label(info.size as u64)),11.,400.,MUTED))
                    .child(l(tr("No safe preview. Save the original to keep this file."),11.5,400.,MUTED).wrap()),
            });
            // A message chip can name a distinct reference hidden by the
            // library's deduplication; its exact original is still exportable.
            let detached_save=s.artifacts.preview.as_ref().filter(|(id,_)|!s.artifacts.cached.iter().any(|a|a.id==*id))
                .map(|(id,_)|{
                    let (id,chat)=(id.clone(),chat.to_owned());
                    action_style::text_button(tr("Save"),false).key("save-preview-artifact")
                        .on_press(move|s:&mut State,tx:&mut rune::Tx|save(s,tx,&chat,&id))
                });
            popover::raised(k, col().w(374.).max_w(374.).padding(9.).gap(7.)
                .child(l(tr("Artifacts"), 14., 650., INK)).child(list).children(preview).children(detached_save), 9.).fill(c(PANEL))
        }).build(overlays)
}
