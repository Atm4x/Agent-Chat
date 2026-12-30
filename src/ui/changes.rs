use super::{ACCENT, BG, EDGE, HOVER, INK, MUTED, PANEL, State, c, col, l, row};
use super::{action_style, icons::Icon};
use crate::{
    change_capture::FileChange,
    store::{ChangeFile, ChangeOperation},
};
use rune::{El, ScrollSpec, TextStyle};
use rune_kit::diff::{
    DiffMode, DiffState, DiffView, FileDiff, Hunk, Line, LineKind, PreparedEmbeddedDiff,
};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Eq, PartialEq)]
enum DocumentKey { Journal, Pass(i64), Artifact(String), Goal(String) }
impl DocumentKey {
    fn id(&self)->String{match self{Self::Journal=>"changes-journal".into(),Self::Pass(id)=>format!("diff-{id}"),Self::Artifact(id)=>format!("artifact-{id}"),Self::Goal(id)=>format!("goal-{id}")}}
    fn is_preview(&self)->bool{matches!(self,Self::Artifact(_)|Self::Goal(_))}
}
struct DocumentTab { key:DocumentKey, title:String, parked:DiffDocument }
#[derive(Default)]
pub(super) struct Changes {
    chat:Option<String>,
    visible:bool,
    selected:Option<DocumentKey>,
    tabs:Vec<DocumentTab>,
    drag:rune_kit::shell::TabDragState,
    preferred_width:Option<f32>,
    open_width:Option<f32>,
    active:DiffDocument,
    pass_summaries:std::collections::HashMap<i64,usize>,
}
#[derive(Default)]
pub(super) struct DiffDocument {
    chat: Option<String>,
    pass:Option<i64>,
    operations: Vec<ChangeOperation>,
    chosen: Option<i64>,
    files: Vec<ChangeFile>,
    selected_file: Option<String>,
    diff: Option<Rc<RefCell<DiffState>>>,
    no_diff: Option<&'static str>,
    error: Option<String>,
    last_refresh: Option<Instant>,
    split: bool,
    picker: Option<Picker>,
}
impl std::ops::Deref for Changes{type Target=DiffDocument;fn deref(&self)->&DiffDocument{&self.active}}
impl std::ops::DerefMut for Changes{fn deref_mut(&mut self)->&mut DiffDocument{&mut self.active}}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Picker {
    Operations,
    Files,
}
impl Changes {
    pub(super) fn open(&self)->bool{self.visible&&self.chat.is_some()&&!self.tabs.is_empty()}
    pub(super) fn close(&mut self){*self=Self{preferred_width:self.preferred_width,..Self::default()};}
    fn hide(&mut self){self.visible=false;self.active.picker=None;}
}
impl DiffDocument {
    fn reload(&mut self, store: &crate::store::Store) -> bool {
        let Some(chat) = self.chat.as_deref() else {
            return false;
        };
        let latest = match self.pass.map_or_else(||store.desktop_change_operations(chat),|pass|store.desktop_pass_change_operations(chat,pass)) {
            Ok(v) => v,
            Err(e) => {
                let changed = self.error.as_deref() != Some(&e);
                self.error = Some(e);
                return changed;
            }
        };
        let changed = self.error.take().is_some() || latest != self.operations;
        self.operations = latest;
        if changed {
            let selected = self
                .chosen
                .filter(|id| self.operations.iter().any(|op| op.id == *id))
                .or_else(|| self.operations.first().map(|op| op.id));
            if let Some(id) = selected {
                self.choose(store, id);
            } else {
                self.chosen = None;
                self.files.clear();
                self.diff = None;
                self.selected_file = None;
                self.no_diff = None;
            }
        }
        changed
    }
    fn choose(&mut self, store: &crate::store::Store, id: i64) {
        let Some(chat) = self.chat.as_deref() else {
            return;
        };
        let Some(op) = self.operations.iter().find(|op| op.id == id) else {
            return;
        };
        let last = self
            .chosen
            .filter(|old| *old == id)
            .and(self.selected_file.take());
        self.chosen = Some(id);
        self.diff = None;
        self.selected_file = None;
        self.no_diff = None;
        match store.desktop_change_files(chat, id, op.source == "patch") {
            Ok(f) => self.files = f,
            Err(e) => {
                self.files.clear();
                self.error = Some(e);
            }
        }
        if let Some(path) = last
            .filter(|p| self.files.iter().any(|f| f.path == *p))
            .or_else(|| self.files.first().map(|f| f.path.clone()))
        {
            self.select_file(store, &path);
        }
    }
    fn select_file(&mut self, store: &crate::store::Store, path: &str) {
        let Some(chat) = self.chat.as_deref() else {
            return;
        };
        let Some(op) = self.operations.iter().find(|op| Some(op.id) == self.chosen) else {
            return;
        };
        if !self.files.iter().any(|f| f.path == path) {
            return;
        }
        self.selected_file = Some(path.to_owned());
        self.diff = None;
        self.no_diff = None;
        self.error = None;
        match store.desktop_change_images(chat, op.id, op.source == "patch", path) {
            Ok(Some(f)) => match change_diff(f) {
                Ok(model) => {
                    if model.hunks.is_empty() {
                        self.no_diff = Some("Bytes unchanged; file metadata may differ.");
                        return;
                    }
                    self.diff = Some(wrapped_diff(model,self.mode()));
                }
                Err(reason) => self.no_diff = Some(reason),
            },
            Ok(None) => self.no_diff = Some("This patch step was attempted but is not confirmed."),
            Err(e) => self.error = Some(e),
        }
    }
    fn mode(&self) -> DiffMode {
        if self.split {
            DiffMode::Split
        } else {
            DiffMode::Unified
        }
    }
}
fn select_document(s:&mut State,key:DocumentKey){
    if s.changes.selected.as_ref()==Some(&key)&&s.changes.open(){return;}
    if let DocumentKey::Artifact(id)=&key{
        if !super::artifacts::activate_preview(s,id){return;}
    }else{super::artifacts::deactivate_preview(s);}
    let Some(index)=s.changes.tabs.iter().position(|tab|tab.key==key)else{return;};
    if s.changes.selected.as_ref()!=Some(&key){
        let mut old=std::mem::take(&mut s.changes.active);
        old.diff=None;old.picker=None; // metadata/selection is retained, inactive big diff layouts are not.
        if let Some(selected)=s.changes.selected.as_ref(){
            if let Some(i)=s.changes.tabs.iter().position(|tab|&tab.key==selected){s.changes.tabs[i].parked=old;}
        }
        let mut active=std::mem::take(&mut s.changes.tabs[index].parked);
        if !key.is_preview(){
            active.chat=s.active.clone();active.pass=if let DocumentKey::Pass(id)=&key{Some(*id)}else{None};
            active.reload(&s.store);
            if active.diff.is_none(){if let Some(path)=active.selected_file.clone(){active.select_file(&s.store,&path);}}
        }
        s.changes.active=active;s.changes.selected=Some(key);
    }
    s.changes.visible=true;
}
fn open_document(s:&mut State,key:DocumentKey,title:String){
    let Some(chat)=s.active.clone()else{return;};
    if s.changes.chat.as_ref()!=Some(&chat){
        // Summaries may already have been projected for this chat before the first dock opens.
        s.changes.close();s.changes.chat=Some(chat.clone());s.refresh_pass_summaries();
    }
    if !s.changes.tabs.iter().any(|tab|tab.key==key){
        s.changes.tabs.push(DocumentTab{key:key.clone(),title,parked:DiffDocument::default()});
    }
    select_document(s,key);
}
pub(super) fn open_goal(s:&mut State){if let Some(g)=&s.goal_board{let id=g.id.clone();let title=g.objective.chars().take(80).collect::<String>();open_document(s,DocumentKey::Goal(id),title);}}
pub(super) fn retain_goal_on_switch(s:&mut State,new_chat:&str){
    let selected=s.changes.selected.clone();let visible=s.changes.visible;let tabs=std::mem::take(&mut s.changes.tabs).into_iter().filter(|t|matches!(t.key,DocumentKey::Goal(_))).collect::<Vec<_>>();s.changes.close();
    if !tabs.is_empty(){s.changes.chat=Some(new_chat.into());s.changes.selected=selected.filter(|k|matches!(k,DocumentKey::Goal(_))).or_else(||tabs.first().map(|t|t.key.clone()));s.changes.visible=visible&&s.changes.selected.is_some();s.changes.tabs=tabs;}
}
pub(super) fn open_artifact(s:&mut State,id:&str,name:&str){open_document(s,DocumentKey::Artifact(id.into()),name.into());}
fn open_pass(s:&mut State,pass:i64,title:String){
    if s.changes.pass_summaries.get(&pass).copied().unwrap_or(0)==0{return;}
    open_document(s,DocumentKey::Pass(pass),title);
}
fn close_document(s:&mut State,id:&str){
    let Some(index)=s.changes.tabs.iter().position(|t|t.key.id()==id)else{return;};
    let was_current=s.changes.selected.as_ref()==Some(&s.changes.tabs[index].key);
    let key=s.changes.tabs.remove(index).key;
    if let DocumentKey::Artifact(id)=key{super::artifacts::close_preview(s,&id);}
    if was_current{
        s.changes.selected=None;s.changes.active=DiffDocument::default();
        if let Some(next)=s.changes.tabs.get(index.min(s.changes.tabs.len().saturating_sub(1))).map(|t|t.key.clone()){
            select_document(s,next);
        }else{s.changes.hide();s.changes.open_width=None;}
    }
}
impl State {
    pub(super) fn refresh_pass_summaries(&mut self){
        let Some(chat)=self.active.as_deref()else{self.changes.pass_summaries.clear();return;};
        let mut ids=self.pass_by_row.values().chain(self.quiet_passes.values()).filter(|p|p.ended_ms.is_some()).map(|p|p.id).collect::<Vec<_>>();
        ids.sort_unstable();ids.dedup();
        match self.store.desktop_pass_change_summaries(chat,&ids){Ok(rows)=>self.changes.pass_summaries=rows,Err(e)=>{self.changes.pass_summaries.clear();self.error=e;}}
    }
}
fn diff_attachment(s:&State,pass:i64,anchor:i64)->Option<El>{
    let count=s.changes.pass_summaries.get(&pass).copied()?;
    if count==0{return None;}
    let title=format!("{} #{anchor}",translate(s,"Diff","Дифф"));
    let detail=if s.language.code()=="ru"{format!("Операций: {count}")}else{format!("Operations: {count}")};
    let click=title.clone();
    // Distinct work-result summary, deliberately not an attachment tile.
    let mark=rune::Shape::new()
        .stroke(vec![[3.,6.],[9.,6.]],1.6,c("#79ba86"))
        .stroke(vec![[6.,3.],[6.,9.]],1.6,c("#79ba86"))
        .stroke(vec![[11.,14.],[17.,14.]],1.6,c("#d97d85"))
        .view_box(20.,20.);
    let view=translate(s,"View diff","Просмотреть");
    // Container-width breakpoint is tracked only when it crosses the compact
    // threshold (not on every drag pixel), so the card still works alongside
    // a very narrow transcript. Desktop uses the right-hand action row.
    let compact=rune::memo::layout_with("chat-center",|r|r[2]<245.).unwrap_or(false);
    if compact {
        return Some(col().key(format!("pass-diff-attachment-{pass}")).w_full().min_w(0.).gap(5.).padding(6.)
            .radius(8.).fill(c(super::PANEL))
            .child(l(title,11.5,650.,INK).key(format!("pass-diff-title-{pass}")).wrap())
            .child(l(detail,10.,400.,MUTED).wrap())
            .child(action_style::text_button(translate(s,"View","Откр."),true).key(format!("pass-diff-view-{pass}"))
                .w_full().min_w(0.).label(view).help(view).press_on_return()
                .on_press(move|s:&mut State,tx:&mut rune::Tx|{open_pass(s,pass,click.clone());tx.animated();})));
    }
    Some(row().key(format!("pass-diff-attachment-{pass}")).w_full().min_w(0.).items_center().gap(10.).padding(10.)
        .radius(9.).fill(c(super::PANEL))
        .child(col().size(34.,34.).radius(7.).shrink().fill(c(BG)).items_center().justify_center()
            .child(rune::canvas(mark).size(22.,22.)))
        .child(col().grow(1.).min_w(0.).gap(3.)
            .child(l(title,13.,650.,INK).key(format!("pass-diff-title-{pass}")).truncate())
            .child(l(detail,11.5,400.,MUTED).truncate()))
        .child(action_style::text_button(view,true).key(format!("pass-diff-view-{pass}")).min_w(0.).max_w(112.).shrink()
            .label(view).help(view).press_on_return()
            .on_press(move|s:&mut State,tx:&mut rune::Tx|{open_pass(s,pass,click.clone());tx.animated();})))
}
pub(super) fn pass_diff_attachment(s:&State,mid:i64)->Option<El>{
    let pass=s.pass_by_row.get(&mid)?;
    (pass.final_message_id==Some(mid)&&pass.ended_ms.is_some()).then(||diff_attachment(s,pass.id,mid)).flatten()
}
pub(super) fn ended_pass_diff_attachment(s:&State,pass:i64)->Option<El>{
    let p=s.pass_by_row.values().chain(s.quiet_passes.values()).find(|p|p.id==pass)?;
    (p.final_message_id.is_none()&&p.ended_ms.is_some()).then(||diff_attachment(s,pass,p.first_row_id.filter(|_|p.first_owner_message_id==0).unwrap_or(p.first_owner_message_id))).flatten()
}
pub(super) fn poll(s: &mut State) -> bool {
    if !s.changes.open(){return false;}
    if s.changes.chat != s.active{s.changes.close();return true;}
    if s.changes.selected!=Some(DocumentKey::Journal){return false;}
    let now=Instant::now();
    if s.changes.last_refresh.is_some_and(|last|now.duration_since(last)<Duration::from_secs(1)){return false;}
    s.changes.last_refresh=Some(now);s.changes.reload(&s.store)
}
fn translate<'a>(s: &State, english: &'a str, russian: &'a str) -> &'a str {
    if s.language.code() == "ru" {
        russian
    } else {
        english
    }
}
pub(super) fn header(s: &State, chat: &str) -> El {
    use rune::{Shape, canvas};
    let label = translate(s, "File changes", "Изменения файлов");
    let icon = Shape::new()
        .stroke(
            vec![[3., 3.], [13., 3.], [13., 14.], [3., 14.], [3., 3.]],
            1.3,
            c(if s.changes.open()&&s.changes.selected.as_ref().is_some_and(|k|!k.is_preview()) { ACCENT } else { MUTED }),
        )
        .stroke(vec![[5.5, 6.], [9., 6.]], 1.2, c(ACCENT))
        .stroke(vec![[7.25, 4.35], [7.25, 7.65]], 1.2, c(ACCENT))
        .stroke(vec![[7., 10.5], [10.5, 10.5]], 1.2, c(MUTED))
        .view_box(16., 16.);
    let chat = chat.to_owned();
    super::action_style::toolbar_button(label, 34.)
        .key("chat-changes-toggle")
        .child(canvas(icon).size(17., 17.))
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            if s.active.as_deref()!=Some(chat.as_str()){return;}
            if s.changes.open()&&s.changes.selected==Some(DocumentKey::Journal){
                s.changes.hide();tx.instant();
            }else{
                let title=translate(s,"Changes","Изменения").to_owned();
                open_document(s,DocumentKey::Journal,title);tx.animated();
            }
        })
}
fn choice(text: String, active: bool) -> El {
    row()
        .w_full()
        .min_w(0.)
        .min_h(27.)
        .items_center()
        .px(9.)
        .py(3.)
        .radius(6.)
        .fill(c(if active { HOVER } else { PANEL }))
        .hover(c(HOVER))
        .role("button")
        .focusable(true)
        .press_on_return()
        .label(text.clone())
        .help(text.clone())
        .child(
            l(text, 12., if active { 600. } else { 450. }, INK)
                .truncate()
                .min_w(0.),
        )
}
fn icon_control(icon: Icon, label: &str, key: &str) -> El {
    action_style::toolbar_button(label, 27.)
        .key(key)
        .press_on_return()
        .child(icon.draw(15., INK))
}
fn operation_label(s: &State, op: &ChangeOperation) -> String {
    let source = translate(
        s,
        if op.source == "patch" {
            "Patch"
        } else {
            "Command"
        },
        if op.source == "patch" {
            "Патч"
        } else {
            "Команда"
        },
    );
    format!("{source} #{}", op.id)
}
fn toggle_picker(s: &mut State, p: Picker) {
    s.changes.picker = if s.changes.picker == Some(p) {
        None
    } else {
        Some(p)
    };
}
const DIVIDER: f32 = 7.;

// Real Rune browser-style tab strip, with exact document IDs, close buttons,
// overflow scrolling, keyboard selection and native drag reorder.
fn dock_contents(s:&State,width:f32,overlays:&mut Vec<El>)->El{
    use rune_kit::shell::{TabStrip,TabItem,TabOrientation,TabOverflow,TabWords};
    let selected=s.changes.selected.as_ref().map(DocumentKey::id);
    let tab_viewport=(width-DIVIDER-12.-31.).max(40.);
    let needs_reveal=s.changes.tabs.len()>1&&s.changes.tabs.len() as f32 *96.>tab_viewport;
    let tabs=s.changes.tabs.iter().map(|tab|{
        let icon=if tab.key.is_preview(){Icon::File}else{Icon::FileText};
        let id=tab.key.id();
        let active=selected.as_deref()==Some(id.as_str());
        let target=format!("t-{id}");
        let mut avatar=icon.draw(15.,MUTED).key(if active{"selected-tab-icon"}else{"tab-icon"});
        if active&&needs_reveal{
            avatar=avatar.on_mount(move|_:&mut State,tx|{
                tx.scroll_into_view_in("workspace-documents-scroll",target.clone());
                tx.live_only();
            });
        }
        TabItem::<State>::new(id,tab.title.as_str()).avatar(avatar)
    });
    let close_dock=icon_control(Icon::Close,translate(s,"Hide panel","Скрыть панель"),"close-changes-panel")
        .on_press(|s:&mut State,tx:&mut rune::Tx|{s.changes.hide();tx.instant();});
    let kit=super::presentation::kit();
    let strip=TabStrip::new("workspace-documents",TabOrientation::Horizontal).tabs(tabs)
        .active(selected.as_deref()).viewport_width(Some(tab_viewport))
        .overflow(TabOverflow::ShrinkThenScroll{min_width:92.,max_width:172.,pinned_width:36.,fade_width:12.})
        .gap(4.).row_height(30.).fill(c(BG)).close_tab_stop(true)
        .words(TabWords{close:translate(s,"Close tab","Закрыть вкладку"),..TabWords::default()})
        .drag_state(&s.changes.drag,|s:&mut State|&mut s.changes.drag)
        .on_select(|s:&mut State,id,tx|{
            if let Some(key)=s.changes.tabs.iter().find(|t|t.key.id()==id).map(|t|t.key.clone()){select_document(s,key);tx.instant();}
        })
        .on_close(|s:&mut State,id,tx|{close_document(s,id);tx.animated();})
        .on_reorder(|s:&mut State,r,tx|{
            let Some(from)=s.changes.tabs.iter().position(|t|t.key.id()==r.id)else{return;};
            let t=s.changes.tabs.remove(from);let pos=r.to.min(s.changes.tabs.len());s.changes.tabs.insert(pos,t);tx.animated();
        }).build(&kit);
    col().key("chat-changes-panel").grow(1.).min_w(0.).h_full().min_h(0.).fill(c(PANEL))
        .child(row().key("document-tabs-strip").w_full().h(40.).shrink_by(0.).min_w(0.).fill(c(BG)).px(6.).py(5.).gap(4.).items_center()
            .child(strip.h(30.).min_w(0.).clip_x())
            .child(close_dock.shrink_by(0.)))
        .child(match &s.changes.selected{
            Some(DocumentKey::Artifact(id))=>super::artifacts::preview_panel(s,id,width-DIVIDER,overlays),
            Some(DocumentKey::Goal(id))=>super::goal_plan::goal_panel(s,id,width-DIVIDER),
            _=>panel(s,width),
        })
}

pub(super) fn dock(s: &State, width: f32, sidebar: f32, overlays:&mut Vec<El>) -> El {
    let open = s.changes.open() && s.active.is_some();
    let workspace = (width - sidebar).max(0.);
    // Keep room for the conversation and composer, including in narrow windows.
    let max = (workspace * 0.64).min(1000.);
    let min = (workspace * 0.40).min(192.);
    let preview=s.changes.selected.as_ref().is_some_and(DocumentKey::is_preview);
    let desired=s.changes.preferred_width.or(s.changes.open_width).unwrap_or_else(||if preview{(width*0.43).max(220.)}else{(width*0.21).max(168.)}).clamp(min,max);
    let resize_label = translate(s, "Resize side panel", "Изменить ширину панели");
    // This slot is mounted even while closed. Rune animates its layout width;
    // both the left border and the conversation edge therefore move together.
    row().key("chat-changes-dock").w(0.).min_w(0.).h_full().shrink_by(0.).clip_x()
        .animated_width(
            if open { desired } else { 0. },
            if open { rune::Spring::new(0.28, 0.) } else { rune::Spring::NONE },
        )
        .children(open.then(|| row().w(desired).h_full().shrink_by(0.)
            .child(col().key("chat-changes-resize").w(DIVIDER).h_full().shrink_by(0.)
                .fill(c(BG)).border_sides([0., 0., 0., 1.], c("#303030"))
                .hover(c("#474542")).press(c("#55514b"))
                .label(resize_label).role("separator").cursor(rune::Cursor::ResizeEw)
                .on_drag(move |s: &mut State, drag, tx| {
                    match drag.phase {
                        rune::Phase::Down => drag.data = desired,
                        rune::Phase::Move => {
                            let w=Some((drag.data - drag.dx).clamp(min,max));
                            s.changes.preferred_width=w;s.changes.open_width=w;
                            tx.instant();
                        }
                        rune::Phase::Up => {}
                    }
                }))
            .child(dock_contents(s, desired,overlays))))
        .on_layout_tx(move |s:&mut State,rect,tx| {if s.changes.open()&&s.changes.open_width.is_none()&&rect[2]>1.{s.changes.open_width=Some(desired);}else{tx.live_only();}})
}

fn panel(s: &State, width: f32) -> El {
    let changes = &s.changes;
    let operation = changes
        .operations
        .iter()
        .find(|op| Some(op.id) == changes.chosen);
    let history = translate(s, "Choose operation", "Выбрать операцию");
    let file_label = translate(s, "Choose file", "Выбрать файл");
    let mut panel = col()
        .key("chat-diff-content")
        .grow(1.)
        .min_w(0.)
        .min_h(0.)
        .fill(c(PANEL))
        .gap(5.)
        .padding(10.)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(4.)
                .children(operation.map(|op| {
                    let control = if width < 265. {
                        icon_control(Icon::FileText, history, "changes-operations-toggle")
                    } else {
                        action_style::text_button(operation_label(s, op), false)
                            .key("changes-operations-toggle").label(history).help(history)
                    };
                    control.press_on_return()
                        .on_press(|s: &mut State| toggle_picker(s, Picker::Operations))
                })),
        );
    if let Some(error) = &changes.error {
        panel = panel.child(l(error, 11., 450., "#f0a8a9").wrap());
    }
    let Some(op) = operation else {
        return panel.child(l(
            translate(
                s,
                "No changes recorded yet.",
                "Пока нет записанных изменений.",
            ),
            12.,
            450.,
            MUTED,
        ));
    };
    if changes.picker == Some(Picker::Operations) {
        panel = panel.child(
            col()
                .key("chat-changes-operations")
                .w_full()
                .max_h(125.)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .children(changes.operations.iter().map(|op| {
                    let id = op.id;
                    choice(
                        format!("{} · {}", operation_label(s, op), op.files),
                        changes.chosen == Some(id),
                    )
                    .key(format!("changes-op-{id}"))
                    .on_press(move |s: &mut State| {
                        s.changes.picker = None;
                        s.changes.choose(&s.store, id);
                    })
                })),
        );
    }
    let coverage = if op.coverage == "not_a_repository" {
        Some(translate(
            s,
            "No Git repository in scope.",
            "В выбранной папке нет Git-репозитория.",
        ))
    } else if op.incomplete {
        Some(translate(s, "Partial record", "Неполная запись"))
    } else if op.source == "command" {
        Some(translate(
            s,
            "Observed during command",
            "Замерено во время команды",
        ))
    } else {
        None
    };
    if let Some(coverage) = coverage {
        let detail = if op.source == "command" {
            let origin = translate(
                s,
                "Simultaneous edits may be included.",
                "В замер могли попасть параллельные изменения.",
            );
            format!(
                "{coverage}
{origin}
{}
{}",
                op.workdir.as_deref().unwrap_or("."),
                op.command.as_deref().unwrap_or("")
            )
        } else {
            translate(
                s,
                "Only confirmed patch steps have a diff.",
                "Сравнение доступно только для подтверждённых шагов патча.",
            )
            .to_owned()
        };
        panel = panel.child(l(coverage, 11., 450., MUTED).help(detail));
    }
    if changes.files.is_empty() {
        return panel.child(l(
            translate(
                s,
                "No file changes in the recorded scope.",
                "В записанной области изменений файлов нет.",
            ),
            12.,
            450.,
            MUTED,
        ));
    }

    let selected = changes
        .files
        .iter()
        .find(|f| changes.selected_file.as_deref() == Some(f.path.as_str()));
    let current = selected.map_or(file_label, |f| f.path.as_str());
    let modes = selected
        .and_then(|f| f.before_mode.zip(f.after_mode))
        .filter(|(a, b)| a != b)
        .map(|(a, b)| format!("{a:o} → {b:o}"));
    let selector = action_style::toolbar_button(file_label, 29.)
        .key("changes-files-toggle")
        .w_full()
        .grow(1.)
        .min_w(0.)
        .px(6.)
        .items_start()
        .help(current)
        .press_on_return()
        .child(
            row()
                .w_full()
                .min_w(0.)
                .gap(6.)
                .items_center()
                .child(Icon::File.draw(14., MUTED))
                .child(l(current, 12., 600., INK).grow(1.).min_w(0.).truncate())
                .child(l(changes.files.len().to_string(), 11., 500., MUTED))
                .child(Icon::Down.draw(12., MUTED)),
        )
        .on_press(|s: &mut State| toggle_picker(s, Picker::Files));
    let mode = changes.diff.as_ref().map(|_| {
        let (mode, key, label) = if changes.split {
            (
                DiffMode::Unified,
                "changes-unified",
                translate(s, "Unified diff", "Единая колонка"),
            )
        } else {
            (
                DiffMode::Split,
                "changes-split",
                translate(s, "Side-by-side diff", "Две колонки"),
            )
        };
        icon_control(Icon::Panel, label, key).on_press(move |s: &mut State| {
            s.changes.split = mode == DiffMode::Split;
            if let Some(d) = &s.changes.diff {
                d.borrow_mut().set_mode(mode);
            }
        })
    });
    panel = panel
        .child(
            row()
                .w_full()
                .min_w(0.)
                .gap(4.)
                .items_center()
                .child(selector)
                .children(mode),
        )
        .children(modes.map(|m| l(m, 11., 450., MUTED)));
    if changes.picker == Some(Picker::Files) {
        panel = panel.child(
            col()
                .key("chat-changes-files")
                .w_full()
                .max_h(126.)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .children(changes.files.iter().enumerate().map(|(i, f)| {
                    let path = f.path.clone();
                    let mark = if !f.before_present {
                        "+"
                    } else if !f.after_present {
                        "−"
                    } else if f.state == "attempting" {
                        "?"
                    } else {
                        "~"
                    };
                    choice(
                        format!("{mark}  {path}"),
                        changes.selected_file.as_deref() == Some(path.as_str()),
                    )
                    .key(format!("changes-file-{i}"))
                    .on_press(move |s: &mut State| {
                        s.changes.picker = None;
                        s.changes.select_file(&s.store, &path);
                    })
                })),
        );
    }
    if let Some(error) = changes.no_diff {
        let ru = match error {
            "This patch step was attempted but is not confirmed." => "Шаг патча не подтверждён.",
            "Bytes unchanged; file metadata may differ." => {
                "Байты не изменились; свойства файла могли измениться."
            }
            _ => "Файл нельзя сравнить в предпросмотре.",
        };
        panel = panel.child(l(translate(s, error, ru), 12., 500., MUTED).wrap());
    }
    if let Some(diff) = &changes.diff {
        panel = panel.child(change_diff_view(s,diff));
    }
    panel
}

/// Keep the actual desktop diff preview and its replay fixtures on one
/// wrapped, vertically virtualized state constructor.
fn wrapped_diff(model:FileDiff,mode:DiffMode)->Rc<RefCell<DiffState>>{
    let mut diff=DiffState::from_prepared_embedded(PreparedEmbeddedDiff::new(model,mode));
    diff.set_wrap(true);
    Rc::new(RefCell::new(diff))
}
fn change_diff_view(s:&State,diff:&Rc<RefCell<DiffState>>)->El{
        let mut kit = crate::presentation::kit();
        kit.c.bg_base = c(BG);
        kit.c.layer_01 = c(PANEL);
        kit.c.border_weak = c(EDGE);
        let russian=s.language.code()=="ru";
        col().w_full().grow(1.).min_h(0.).clip_rounded(6.).child(
                DiffView::<State>::shared(diff.clone())
                    .compact_gutter(true)
                    .labels(move|label|if russian{match label{rune_kit::diff::DiffLabel::ShiftedContext{old,new,text}=>Some(if text.is_empty(){format!("Старая строка: {old} · Новая: {new}")}else{format!("Без изменений, старая строка {old}, новая {new}: {text}")}),_=>None}}else{None})
                    .key("changes-native-diff")
                    .code_font(TextStyle::new(12., 400.).mono().lh(20.))
                    .scroll_bar(true)
                    .build(s, &kit),
            )
}

/// Compare at most 1M line pairs for exact shortest edits. Large edited
/// regions are rendered as one verifiable replacement, not guessed lines.
fn change_diff(f: FileChange) -> Result<FileDiff, &'static str> {
    let missing = "Text preview is unavailable.";
    if f.before_present && f.before.is_none() || f.after_present && f.after.is_none() {
        return Err(missing);
    }
    let a = std::str::from_utf8(f.before.as_deref().unwrap_or_default()).map_err(|_| missing)?;
    let b = std::str::from_utf8(f.after.as_deref().unwrap_or_default()).map_err(|_| missing)?;
    let a = a.split_inclusive('\n').collect::<Vec<_>>();
    let b = b.split_inclusive('\n').collect::<Vec<_>>();
    // Historical capture has an aggregate byte budget; no additional line
    // cap here. The diff model is built once, then Rune mounts only its viewport.
    let mut edits = Vec::new();
    #[derive(PartialEq, Eq)]
    enum Kind {
        Keep,
        Remove,
        Add,
    }
    let mut prefix = 0;
    while prefix < a.len().min(b.len()) && a[prefix] == b[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < (a.len() - prefix).min(b.len() - prefix)
        && a[a.len() - suffix - 1] == b[b.len() - suffix - 1]
    {
        suffix += 1;
    }
    for _ in 0..prefix {
        edits.push(Kind::Keep);
    }
    let (n, m) = (a.len() - prefix - suffix, b.len() - prefix - suffix);
    if n.saturating_mul(m) <= 1_000_000 && n > 0 && m > 0 {
        let w = m + 1;
        let mut table = vec![0u32; (n + 1) * w];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                table[i * w + j] = if a[i + prefix] == b[j + prefix] {
                    1 + table[(i + 1) * w + j + 1]
                } else {
                    table[(i + 1) * w + j].max(table[i * w + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n || j < m {
            if i < n && j < m && a[i + prefix] == b[j + prefix] {
                edits.push(Kind::Keep);
                i += 1;
                j += 1;
            } else if i < n && (j == m || table[(i + 1) * w + j] >= table[i * w + j + 1]) {
                edits.push(Kind::Remove);
                i += 1;
            } else {
                edits.push(Kind::Add);
                j += 1;
            }
        }
    } else {
        for _ in 0..n {
            edits.push(Kind::Remove);
        }
        for _ in 0..m {
            edits.push(Kind::Add);
        }
    }
    for _ in 0..suffix {
        edits.push(Kind::Keep);
    }
    let mut windows: Vec<(usize, usize)> = Vec::new();
    for (i, k) in edits.iter().enumerate().filter(|(_, k)| **k != Kind::Keep) {
        let _ = k;
        let (start, end) = (i.saturating_sub(3), (i + 4).min(edits.len()));
        if let Some(last) = windows.last_mut().filter(|last| last.1 >= start) {
            last.1 = end;
        } else {
            windows.push((start, end));
        }
    }
    let mut old = 0usize;
    let mut new = 0usize;
    let mut cursor = 0;
    let mut hunks = Vec::new();
    for (start, end) in windows {
        for k in &edits[cursor..start] {
            old += usize::from(*k != Kind::Add);
            new += usize::from(*k != Kind::Remove);
        }
        let base = (old, new);
        let mut lines = Vec::with_capacity(end - start);
        for k in &edits[start..end] {
            let (kind, ol, nl, text) = match k {
                Kind::Keep => {
                    old += 1;
                    new += 1;
                    (
                        LineKind::Context,
                        Some(old as u32),
                        Some(new as u32),
                        a[old - 1],
                    )
                }
                Kind::Remove => {
                    old += 1;
                    (LineKind::Removed, Some(old as u32), None, a[old - 1])
                }
                Kind::Add => {
                    new += 1;
                    (LineKind::Added, None, Some(new as u32), b[new - 1])
                }
            };
            let mut line = Line::new(
                kind,
                ol,
                nl,
                text.strip_suffix("\r\n")
                    .or_else(|| text.strip_suffix('\n'))
                    .unwrap_or(text),
            );
            line.no_newline = !text.ends_with('\n');
            lines.push(line);
        }
        let (old_count, new_count) = ((old - base.0) as u32, (new - base.1) as u32);
        hunks.push(Hunk::from_validated_lines(
            base.0 as u32 + u32::from(old_count > 0),
            old_count,
            base.1 as u32 + u32::from(new_count > 0),
            new_count,
            String::new(),
            lines,
        ));
        cursor = end;
    }
    Ok(FileDiff::from_validated_hunks(
        f.before_present.then(|| f.path.clone()),
        f.after_present.then_some(f.path),
        hunks,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn change_audit_real_rune_drawer_and_numbered_hunks() {
        let examples = FileChange {
            path: "test.rs".into(),
            before_present: true,
            after_present: true,
            before: Some(b"a\nb\nc\n".to_vec()),
            after: Some(b"a\nnew\nc\n".to_vec()),
        };
        let model = change_diff(examples).unwrap();
        let lines = &model.hunks[0].lines;
        assert_eq!(lines[1].old, Some(2));
        assert_eq!(lines[1].new, None);
        assert_eq!(lines[2].old, None);
        assert_eq!(lines[2].new, Some(2));
        let store =
            crate::store::Store::open_with_desktop(std::path::Path::new(":memory:"), true).unwrap();
        let a = store.connect("changes-fixture", "Дифы", None).unwrap();
        let cwd =
            crate::project_context::canonical_directory(&std::env::current_dir().unwrap()).unwrap();
        store
            .set_project_root("changes-fixture", Some(&cwd))
            .unwrap();
        let id = store
            .fixture_command_diff("changes-fixture", &a.session_token)
            .unwrap();
        for width in [1120., 400.] {
            let mut s = State::new(store.clone(), "fixture".into());
            s.language = super::super::UiLanguage::Russian;
            s.select("changes-fixture".into());
            let mut rt = rune::Runtime::new(
                s,
                super::super::view,
                (width, 720.),
                rune::Env::new(true, 1.),
            );
            fn click(rt: &mut rune::Runtime<State>, key: &str) {
                let [x, y, w, h] = rt
                    .elements()
                    .iter()
                    .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                    .unwrap_or_else(|| panic!("missing {key}"))
                    .rect;
                rt.pointer_down(x + w / 2., y + h / 2.);
                rt.pointer_up(x + w / 2., y + h / 2.);
                for _ in 0..15 {
                    rt.frame(0.016);
                }
            }
            let has = |rt: &rune::Runtime<State>, key: &str| {
                rt.elements()
                    .iter()
                    .any(|e| !e.exiting && e.key.as_deref() == Some(key))
            };
            for _ in 0..10 {
                rt.frame(0.016);
            }
            let bounds = |rt: &rune::Runtime<State>, key: &str| {
                rt.elements()
                    .into_iter()
                    .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                    .unwrap()
                    .rect
            };
            let closed_center = bounds(&rt, "chat-center");
            let header = bounds(&rt, "chat-header");
            let toggle = bounds(&rt, "chat-changes-toggle");
            let workspace = bounds(&rt, "chat-workspace");
            let composer = bounds(&rt, "composer-frame");
            let [x, y, w, h] = bounds(&rt, "chat-changes-toggle");
            let capture = |rt: &mut rune::Runtime<State>, name: &str, key: &str| {
                if let Some(dir) = std::env::var_os("AGENT_CHAT_CHANGES_CAPTURE_DIR") {
                    let file = std::path::PathBuf::from(dir).join(format!("{name}-{width}.png"));
                    let mut painter = rune::render::cpu_boot::CpuPainter::new(1);
                    painter
                        .capture_subtree(rt, key)
                        .unwrap()
                        .with_rgba(|w, h, bytes| {
                            image::save_buffer(file, bytes, w, h, image::ColorType::Rgba8).unwrap()
                        })
                        .unwrap();
                }
            };
            capture(&mut rt, "chat-changes-closed", "kit-root");
            rt.pointer_down(x + w / 2., y + h / 2.);
            rt.pointer_up(x + w / 2., y + h / 2.);
            rt.frame(0.004);
            let first = bounds(&rt, "chat-changes-dock");
            assert_eq!(bounds(&rt, "chat-header"), header);
            assert_eq!(bounds(&rt, "chat-changes-toggle"), toggle);
            for _ in 0..6 {
                rt.frame(0.016);
            }
            let middle = bounds(&rt, "chat-changes-dock");
            assert_eq!(bounds(&rt, "chat-header"), header);
            assert_eq!(bounds(&rt, "chat-changes-toggle"), toggle);
            assert!(bounds(&rt, "chat-center")[2] < closed_center[2]);
            capture(&mut rt, "chat-changes-slide-in", "kit-root");
            for _ in 0..32 {
                rt.frame(0.016);
            }
            let last = bounds(&rt, "chat-changes-dock");
            let expected_width = if width == 1120. {235.2} else {168.};
            assert!((last[2] - expected_width).abs() < 0.5, "unexpected initial width: {last:?}");
            assert!(first[0] > middle[0] && middle[0] > last[0] + 1.,
                "{first:?} -> {middle:?} -> {last:?}");
            let check_layout = |rt: &rune::Runtime<State>| {
                assert_eq!(bounds(rt, "chat-header"), header);
                assert_eq!(bounds(rt, "chat-changes-toggle"), toggle);
                let center = bounds(rt, "chat-center");
                let panel = bounds(rt, "chat-changes-panel");
                let dock = bounds(rt, "chat-changes-dock");
                let editor = bounds(rt, "composer-frame");
                assert!((dock[0] + dock[2] - width).abs() < 0.5);
                assert!((center[0] + center[2] - dock[0]).abs() < 0.5);
                assert!((panel[1] - workspace[1]).abs() < 0.5,
                    "panel intrudes into header: {panel:?}, {workspace:?}");
                assert!((panel[3] - workspace[3]).abs() < 0.5,
                    "panel does not fill the workspace: {panel:?}, {workspace:?}");
                assert!(editor[2] < composer[2] && editor[0] + editor[2] < dock[0]);
            };
            check_layout(&rt);
            let gutter_cells = |rt: &rune::Runtime<State>, key: &str| {
                rt.elements().into_iter()
                    .filter(|e| !e.exiting && e.path.contains("changes-native-diff/")
                        && e.path.contains("/gutter/") && e.key.as_deref() == Some(key))
                    .count()
            };
            assert_eq!(gutter_cells(&rt, "no"), 0, "added file has no old numbers");
            assert!(gutter_cells(&rt, "nn") > 0);
            let compact_geometry=|rt:&rune::Runtime<State>,kind:&str|{
                let elems=rt.elements();
                let gutters=elems.iter().filter(|e|!e.exiting&&e.path.contains("changes-native-diff/")&&e.key.as_deref()==Some("gutter")).collect::<Vec<_>>();
                assert!(!gutters.is_empty(),"no rendered unified gutter");
                for g in &gutters{
                    assert!(g.rect[2]<=30.,"compact line-number gutter too wide: {:?}",g.rect);
                    let children=elems.iter().filter(|e|!e.exiting&&e.path.starts_with(&format!("{}/",g.path))&&matches!(e.key.as_deref(),Some("no"|"nn"))).count();
                    assert_eq!(children,1,"one visible source number per unified row");
                }
                println!("compact {kind} {width}px viewport: {} gutters, max {:.1}px",gutters.len(),gutters.iter().map(|g|g.rect[2]).fold(0.,f32::max));
            };
            compact_geometry(&rt,"added");
            capture(&mut rt, "chat-changes-open", "kit-root");
            let drag = |rt: &mut rune::Runtime<State>, dx: f32| {
                let [x,y,w,h] = bounds(rt, "chat-changes-resize");
                let (x,y) = (x+w/2.,y+h/2.);
                rt.pointer_move(x,y);
                rt.pointer_down(x,y);
                rt.pointer_move(x+dx,y);
                rt.frame(0.016);
                let held = bounds(rt, "chat-changes-dock");
                rt.pointer_up(x+dx,y);
                for _ in 0..15 {rt.frame(0.016);}
                assert_eq!(bounds(rt, "chat-changes-dock"), held);
                check_layout(rt);
                held
            };
            let grow_by = if width == 1120. {235.2} else {53.};
            let wider = drag(&mut rt, -grow_by);
            assert!(wider[2] > last[2] + 10., "{last:?} -> {wider:?}");
            capture(&mut rt, "chat-changes-resized", "kit-root");
            assert!((wider[2] - (last[2] + grow_by)).abs() < 0.5);
            let narrower = drag(&mut rt, grow_by + 24.);
            assert!(narrower[2] < last[2] - 5.);
            println!("Changes width {width}: {:.1} -> {:.1} -> {:.1}", last[2], wider[2], narrower[2]);
            assert_eq!(rt.state.changes.mode(), DiffMode::Unified);
            println!(
                "drawer {width}: x {:.1} -> {:.1} -> {:.1}, height {:.1}",
                first[0], middle[0], last[0], last[3]
            );
            assert!(has(&rt, "chat-changes-panel"));
            assert!(!has(&rt, "chat-changes-operations"));
            assert!(!has(&rt, "chat-changes-files"));
            click(&mut rt, "changes-operations-toggle");
            assert!(has(&rt, &format!("changes-op-{id}")));
            click(&mut rt, &format!("changes-op-{id}"));
            assert!(!has(&rt, "chat-changes-operations"));
            assert!(has(&rt, "changes-native-diff"));
            click(&mut rt, "changes-files-toggle");
            click(&mut rt, "changes-file-1");
            assert!(!has(&rt, "chat-changes-files"));
            assert_eq!(
                rt.state.changes.selected_file.as_deref(),
                Some("src/chat.rs")
            );
            assert!(gutter_cells(&rt, "no") > 0, "modified file retains old numbers");
            assert!(gutter_cells(&rt, "nn") > 0, "modified file retains new numbers");
            compact_geometry(&rt,"mixed");
            capture(&mut rt,"chat-changes-compact-mixed","kit-root");
            click(&mut rt, "changes-split");
            assert_eq!(rt.state.changes.mode(), DiffMode::Split);
            click(&mut rt, "changes-unified");
            assert_eq!(rt.state.changes.mode(), DiffMode::Unified);
            capture(&mut rt, "chat-changes", "chat-changes-panel");
            let lines = |side: &str| {
                (0..6000)
                    .map(|i| {
                        format!(
                            "{side} line {i:03}
"
                        )
                    })
                    .collect::<String>()
                    .into_bytes()
            };
            let model = change_diff(FileChange {
                path: "long.rs".into(),
                before_present: true,
                after_present: true,
                before: Some(lines("old")),
                after: Some(lines("new")),
            })
            .unwrap();
            rt.update(move |s, _| {
                s.changes.diff = Some(wrapped_diff(model,DiffMode::Unified))
            });
            for _ in 0..24 {
                rt.frame(0.016);
            }
            let tall = bounds(&rt, "chat-changes-panel")[3];
            assert!((tall - workspace[3]).abs() < 0.5);
            let scroll = rt
                .elements()
                .into_iter()
                .find(|e| {
                    e.path.contains("changes-native-diff/") && e.key.as_deref() == Some("scroll")
                })
                .unwrap();
            let [x, y, w, h] = scroll.rect;
            let max = rt.scroll_max_f64(&scroll.path).unwrap().1;
            assert!(max > 300., "long fixture should overflow: {max}");
            let before = rt.scroll_offset_f64(&scroll.path).unwrap().1;
            rt.wheel(x + w / 2., y + h / 2., -300.);
            for _ in 0..30 {
                rt.frame(0.016);
            }
            let scrolled = (rt.scroll_offset_f64(&scroll.path).unwrap().1 - before).abs();
            assert!(scrolled > 20., "long diff viewer did not scroll");
            let elements=rt.elements();
            let track=elements.iter().find(|e|e.path.contains("changes-native-diff/")&&e.key.as_deref()==Some("scroll-bar")).unwrap().rect;
            let thumb=elements.iter().find(|e|e.path.contains("changes-native-diff/")&&e.path.ends_with("/scroll-bar/thumb-slot/thumb")).unwrap().rect;
            let x=thumb[0]+thumb[2]/2.;let y=thumb[1]+thumb[3]/2.;
            rt.pointer_move(x,y);rt.pointer_down(x,y);
            rt.pointer_move(x,track[1]+track[3]);rt.frame(0.016);rt.pointer_up(x,track[1]+track[3]);
            for _ in 0..30{rt.frame(0.016);}
            let end=rt.scroll_offset_f64(&scroll.path).unwrap().1;
            let landed_max=rt.scroll_max_f64(&scroll.path).unwrap().1;
            // Unequal measured line heights can update the estimated extent
            // during remount. The selected row must still be the real end.
            assert!(landed_max>100_000.&&(landed_max-end).abs()<=4.,"large diff thumb jump {end}/{landed_max} (prior estimate {max})");
            assert!(rt.elements().iter().any(|e|!e.exiting&&e.text.as_deref().is_some_and(|t|t.contains("new line 5999"))),"final exact diff row not visible");
            capture(&mut rt,"chat-changes-large-end","kit-root");
            // An ordinary backward thumb move is still positional, not a
            // sticky tail-following mode introduced by the endpoint seek.
            let elements=rt.elements();
            let track=elements.iter().find(|e|e.path.contains("changes-native-diff/")&&e.key.as_deref()==Some("scroll-bar")).unwrap().rect;
            let thumb=elements.iter().find(|e|e.path.contains("changes-native-diff/")&&e.path.ends_with("/scroll-bar/thumb-slot/thumb")).unwrap().rect;
            let x=thumb[0]+thumb[2]/2.;let y=thumb[1]+thumb[3]/2.;
            rt.pointer_move(x,y);rt.pointer_down(x,y);
            rt.pointer_move(x,track[1]+track[3]*0.5);rt.frame(0.016);rt.pointer_up(x,track[1]+track[3]*0.5);
            for _ in 0..30{rt.frame(0.016);}
            let middle=rt.scroll_offset_f64(&scroll.path).unwrap().1;
            let measured=rt.scroll_max_f64(&scroll.path).unwrap().1;
            assert!(middle>measured*0.3&&middle<measured*0.7,"intermediate thumb position must remain positional: {middle}/{measured}");
            assert!(!rt.elements().iter().any(|e|!e.exiting&&e.text.as_deref().is_some_and(|t|t.contains("new line 5999"))),"backward thumb drag must leave the tail");
            println!(
                "long diff: {:.1}px panel, {:.1}px wheel scroll, thumb {end}/{landed_max}",
                tall, scrolled
            );
            click(&mut rt, "close-changes-panel");
            assert!(!has(&rt, "chat-changes-panel"));
            assert_eq!(bounds(&rt, "chat-header"), header);
            for _ in 0..28 {rt.frame(0.016);}
            assert_eq!(bounds(&rt, "chat-center"), closed_center);
            click(&mut rt, "chat-changes-toggle");
            for _ in 0..28 {rt.frame(0.016);}
            assert!((bounds(&rt, "chat-changes-dock")[2] - narrower[2]).abs() < 0.5);
            check_layout(&rt);

        }
    }
    #[test]
    fn native_wrapped_diff_large_unbroken_unicode_preserves_source_and_virtualization(){
        use rune_kit::diff::{LineRange,LineRef,Side};
        fn fixture(s:&State,_:&mut rune::Cx<State>)->El{
            col().key("wrapped-diff-fixture").w_full().h_full()
                .child(change_diff_view(s,s.changes.diff.as_ref().unwrap()))
        }
        let new_head=format!("\tnew.path/{}","\u{0436}\u{0416}\u{754c}A".repeat(75));
        let old_head=format!("\told.path/{}","\u{043e}\u{754c}B".repeat(75));
        let lines=|side:&str,head:&str|{
            let mut out=format!("{head}\n");
            for i in 1..6000{out.push_str(&format!("{side} tail {i:04}\n"));}
            out.into_bytes()
        };
        let settle=|rt:&mut rune::Runtime<State>|for _ in 0..28{rt.frame(0.016);};
        for width in [400.,1120.] {
            for mode in [DiffMode::Unified,DiffMode::Split]{
                let model=change_diff(FileChange{path:"wrapped.rs".into(),before_present:true,after_present:true,
                    before:Some(lines("old",&old_head)),after:Some(lines("new",&new_head))}).unwrap();
                assert_eq!(model.hunks.iter().map(|h|h.lines.len()).sum::<usize>(),12000);
                let store=crate::store::Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
                let mut s=State::new(store,"wrapped diff".into());
                s.changes.diff=Some(wrapped_diff(model,mode));
                let mut rt=rune::Runtime::new(s,fixture,(width,720.),rune::Env::new(true,1.));
                let board=rune::clipboard::memory();rt.use_clipboard(&board);
                settle(&mut rt);
                rt.update(|s,tx|{
                    let mut diff=s.changes.diff.as_ref().unwrap().borrow_mut();
                    diff.scroll_to_line(0,LineRef::new(Side::New,1),tx);
                    diff.set_selection(Some(LineRange::line(0,LineRef::new(Side::New,1))));
                    assert_eq!(diff.selected_text().as_deref(),Some(new_head.as_str()));
                });settle(&mut rt);
                let elems=rt.elements();
                let scroll=elems.iter().find(|e|e.path.contains("changes-native-diff/")&&e.key.as_deref()==Some("scroll")).unwrap();
                let scroll_path=scroll.path.clone();
                assert!(rt.scroll_max_f64(&scroll_path).unwrap().0<=0.01,"wrapped mode must not scroll horizontally");
                let line=elems.iter().find(|e|!e.exiting&&e.key.as_deref()==Some("text")&&e.text.as_deref().is_some_and(|t|t.contains("new")&&t.contains("\u{754c}"))).expect("mounted long new line");
                assert!(line.rect[3]>40.,"long unbroken line did not wrap: {:?}",line.rect);
                assert!(line.rect[0]>=scroll.rect[0]-0.5&&line.rect[0]+line.rect[2]<=scroll.rect[0]+scroll.rect[2]+0.5,"code escaped viewport: {:?} vs {:?}",line.rect,scroll.rect);
                let group=line.path.strip_suffix("/code/text").expect("native code row path");
                let numbers=elems.iter().filter(|e|!e.exiting&&e.path.starts_with(&format!("{group}/"))&&matches!(e.key.as_deref(),Some("no"|"nn"|"n"))).count();
                assert_eq!(numbers,1,"one source number per displayed wrapped side");
                let mounted=elems.iter().filter(|e|!e.exiting&&e.key.as_deref()==Some("text")&&e.path.contains("changes-native-diff/")).count();
                assert!(mounted>0&&mounted<200,"virtualized text cells: {mounted}/12000");
                let path=line.path.clone();let rendered_bytes=line.text.as_ref().unwrap().len();
                // Native text selection strips visual tab padding and inserted
                // break opportunities, while keeping the original tab/Unicode.
                rt.update(|_,tx|tx.select_text(path,0..rendered_bytes));settle(&mut rt);
                rt.key(rune::KeyEvent{key:rune::Key::Command('c'),mods:rune::Mods{cmd:true,..Default::default()}});settle(&mut rt);
                assert_eq!(board.text().as_deref().map(String::as_str),Some(new_head.as_str()),"visual wrapping must not modify copied bytes");
                if let Some(dir)=std::env::var_os("AGENT_CHAT_CHANGES_CAPTURE_DIR"){
                    let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
                    painter.capture_subtree(&mut rt,"wrapped-diff-fixture").unwrap().with_rgba(|w,h,bytes|
                        image::save_buffer(std::path::Path::new(&dir).join(format!("diff-wrap-{mode:?}-{width}.png")),bytes,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
                }
                rt.update(|s,tx|s.changes.diff.as_ref().unwrap().borrow_mut().scroll_to_line(0,LineRef::new(Side::New,6000),tx));settle(&mut rt);
                let elems=rt.elements();
                assert!(elems.iter().any(|e|!e.exiting&&e.text.as_deref()==Some("new tail 5999")),"far source row must remain reachable");
                let far=elems.iter().filter(|e|!e.exiting&&e.key.as_deref()==Some("text")&&e.path.contains("changes-native-diff/")).count();
                assert!(far>0&&far<200);
                assert!(rt.scroll_max_f64(&scroll_path).unwrap().0<=0.01);
                println!("wrapped {mode:?} at {width}px: {mounted} then {far} mounted / 12000 source rows");
            }
        }
    }

    #[test]
    fn native_pass_diff_documents_open_exact_reorder_and_close(){
        let store=crate::store::Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let chat=store.create_pool_chat("Exact diff tabs",false).unwrap();
        let other=store.create_pool_chat("Other chat",false).unwrap();
        let run=uuid::Uuid::new_v4().to_string();
        store.queue_pool_launch(&run,Some(&chat),None,"gpt-6.2-sol","worker",20).unwrap();
        let handoff=store.pool_handoff(&run).unwrap();let invitation=handoff["invitation"].as_str().unwrap();
        store.ack_pool_launch(&run,invitation,true).unwrap();
        let w=store.connect_pool_runtime_fixture(&run,invitation).unwrap();
        let a=w.assignment.as_ref().unwrap();let auth=&w.runtime_token;
        let root=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
        store.set_project_root(&chat,Some(&root)).unwrap();
        let turn=|n:i64,name:&str|{
            let mid=store.send_user_composed_to(&chat,Some(&a.id),&format!("Fixture task {n}"),&[],None).unwrap();
            store.managed_inbox(&run,auth,&a.id).unwrap();store.ack_managed_message(&run,auth,&a.id,mid).unwrap();
            let scope=store.code_scope(&run,auth,&a.id).unwrap();let cell=format!("diff-fixture-{n}");
            let op=store.begin_code_observation(&run,auth,&a.id,&cell,"return 1;",&scope).unwrap();
            store.publish_code_observation(op,&cell,"Fixture receipt".into(),12,Some(("completed",None))).unwrap();
            store.fixture_pass_audit(op,name).unwrap();
            let pass=store.agent_passes_for_rows(&chat,&[op]).unwrap()[&op].id;
            assert!(store.desktop_pass_change_summaries(&chat,&[pass]).unwrap().is_empty());
            let (final_id,_)=store.send_pool_composed_bound(&run,auth,&a.id,&format!("Fixture final {n}"),&format!("diff-final-{n}"),"final",None,Some(mid)).unwrap();
            (pass,op,final_id)
        };
        let (p1,o1,f1)=turn(1,"src/first.rs");let (p2,o2,f2)=turn(2,"src/second.rs");
        assert_eq!(store.desktop_pass_change_operations(&chat,p1).unwrap().iter().map(|o|o.id).collect::<Vec<_>>(),vec![o1]);
        assert_eq!(store.desktop_pass_change_operations(&chat,p2).unwrap().iter().map(|o|o.id).collect::<Vec<_>>(),vec![o2]);
        assert!(store.desktop_pass_change_operations(&other,p1).unwrap().is_empty());
        assert!(store.desktop_pass_change_summaries(&other,&[p1,p2]).unwrap().is_empty());
        let mut state=State::new(store.clone(),"fixture".into());state.language=super::super::UiLanguage::Russian;state.select(chat.clone());
        let mut rt=rune::Runtime::new(state,super::super::view,(1120.,930.),rune::Env::new(true,1.));
        fn settle(rt:&mut rune::Runtime<State>){for _ in 0..50{rt.frame(0.025);}rt.settle_all();rt.frame(0.016);}
        fn rect(rt:&rune::Runtime<State>,key:&str)->[f32;4]{rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap_or_else(||panic!("missing {key}")).rect}
        fn click(rt:&mut rune::Runtime<State>,key:&str){let [x,y,w,h]=rect(rt,key);rt.pointer_move(x+w/2.,y+h/2.);rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);}
        let capture=|rt:&mut rune::Runtime<State>,name:&str|{if let Some(dir)=std::env::var_os("AGENT_CHAT_CHANGES_CAPTURE_DIR"){
            let mut painter=rune::render::cpu_boot::CpuPainter::new(1);painter.capture_subtree(rt,"kit-root").unwrap().with_rgba(|w,h,bytes|image::save_buffer(std::path::PathBuf::from(dir).join(name),bytes,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
        }};
        settle(&mut rt);let head=rect(&rt,"chat-header");
        let chip1=format!("pass-diff-attachment-{p1}");let chip2=format!("pass-diff-attachment-{p2}");
        assert!(rect(&rt,&chip1)[1]>=rect(&rt,&format!("msg-{f1}"))[1]);
        assert!(rect(&rt,&chip2)[1]>=rect(&rt,&format!("msg-{f2}"))[1]);
        for (chip,mid,pass) in [(&chip1,f1,p1),(&chip2,f2,p2)]{
            let card=rect(&rt,chip);let message=rect(&rt,&format!("msg-{mid}"));let button=rect(&rt,&format!("pass-diff-view-{pass}"));
            assert!(card[2]>=message[2]-48.,"diff action card must fill the message content: {card:?} vs {message:?}");
            assert!((card[0]+card[2]-button[0]-button[2]-10.).abs()<=1.5,"view button is right-aligned: {card:?} {button:?}");
        }
        capture(&mut rt,"diff-card-in-chat.png");
        click(&mut rt,&format!("pass-diff-view-{p1}"));assert_eq!(rt.state.changes.selected,Some(DocumentKey::Pass(p1)));assert_eq!(rt.state.changes.chosen,Some(o1));assert_eq!(rt.state.changes.selected_file.as_deref(),Some("src/first.rs"));
        click(&mut rt,&format!("pass-diff-view-{p2}"));assert_eq!(rt.state.changes.selected,Some(DocumentKey::Pass(p2)));assert_eq!(rt.state.changes.chosen,Some(o2));assert_eq!(rt.state.changes.selected_file.as_deref(),Some("src/second.rs"));
        assert!(rt.elements().iter().any(|e|e.label.as_deref().is_some_and(|v|v.contains("старая строка 2, новая 3")&&v.contains("stable context"))),"shifted context preserves both revision line numbers in accessibility");
        // Widen using the same real divider so both document headers can be dragged visibly.
        let [x,y,w,h]=rect(&rt,"chat-changes-resize");let x=x+w/2.;let y=y+h/2.;rt.pointer_move(x,y);rt.pointer_down(x,y);rt.pointer_move(x-220.,y);rt.frame(0.016);rt.pointer_up(x-220.,y);settle(&mut rt);
        let t1=format!("t-diff-{p1}");let t2=format!("t-diff-{p2}");
        let r1=rect(&rt,&t1);let r2=rect(&rt,&t2);assert!(r1[0]<r2[0]);
        capture(&mut rt,"document-tabs-open.png");
        let x=r2[0]+r2[2]/2.;let y=r2[1]+r2[3]/2.;rt.pointer_move(x,y);rt.pointer_down(x,y);
        for step in 1..=8{rt.pointer_move(x+(r1[0]+r1[2]/3.-x)*step as f32/8.,y);rt.frame(0.016);}
        rt.pointer_up(r1[0]+r1[2]/3.,y);settle(&mut rt);
        assert_eq!(rt.state.changes.tabs.iter().map(|t|t.key.clone()).collect::<Vec<_>>(),vec![DocumentKey::Pass(p2),DocumentKey::Pass(p1)]);
        assert!(rect(&rt,&t2)[0]<rect(&rt,&t1)[0]);capture(&mut rt,"document-tabs-reordered.png");
        click(&mut rt,&t1);assert_eq!(rt.state.changes.chosen,Some(o1));assert_eq!(rt.state.changes.selected_file.as_deref(),Some("src/first.rs"));assert_eq!(rect(&rt,"chat-header"),head);
        let r=rect(&rt,&t1);rt.pointer_move(r[0]+r[2]/2.,r[1]+r[3]/2.);settle(&mut rt);capture(&mut rt,"document-tabs-hover-close.png");
        let close=rt.elements().into_iter().find(|e|!e.exiting&&e.path.contains(&t1)&&e.key.as_deref()==Some("close")).expect("native tab close").rect;
        let x=close[0]+close[2]/2.;let y=close[1]+close[3]/2.;rt.pointer_move(x,y);rt.pointer_down(x,y);rt.pointer_up(x,y);settle(&mut rt);
        assert_eq!(rt.state.changes.tabs.len(),1);assert_eq!(rt.state.changes.selected,Some(DocumentKey::Pass(p2)));assert_eq!(rt.state.changes.chosen,Some(o2));capture(&mut rt,"document-tabs-closed-one.png");
        let draft=crate::store::ArtifactDraft::new("fixture-note.txt",b"Exact artifact beside diff".to_vec()).unwrap();
        let owner=store.send_user_composed_with_artifacts(&chat,Some(&a.id),"A full new owner message",&[],None,&[draft]).unwrap();
        let artifact=store.list_message_artifacts(&chat,owner).unwrap()[0].id.clone();
        rt.update(|s,tx|{s.artifacts.invalidate();s.refresh_artifact_browser();s.refresh();s.reveal_history_search_result(owner,tx);});settle(&mut rt);
        click(&mut rt,&format!("message-artifact-{artifact}"));
        assert_eq!(rt.state.changes.tabs.len(),2);assert_eq!(rt.state.changes.selected,Some(DocumentKey::Artifact(artifact.clone())));
        assert!(rt.elements().iter().any(|e|e.text.as_deref()==Some("Exact artifact beside diff")));capture(&mut rt,"document-tabs-mixed.png");
        click(&mut rt,&t2);assert_eq!(rt.state.changes.chosen,Some(o2));assert_eq!(rt.state.changes.selected_file.as_deref(),Some("src/second.rs"));
        rt.set_viewport((400.,800.),1.);settle(&mut rt);assert_eq!(rt.state.changes.selected,Some(DocumentKey::Pass(p2)));
        let title=rect(&rt,&format!("pass-diff-title-{p2}"));assert!(title[2]>35.,"narrow card retains readable title: {title:?}");
        capture(&mut rt,"document-tabs-narrow.png");
    }

}
