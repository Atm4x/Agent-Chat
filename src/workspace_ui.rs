use crate::environment::VarRead;
use crate::{dsl::RuntimeValue, presentation::{Scope, ACCENT, BG, EDGE, INK, MUTED, PANEL, SURFACE, c, label}, ui::State, workspace_model::*};
use rune::{El, TextStyle, col, row};

fn frame() -> El { col().w_full().gap(0.).radius(10.).border(1., c(EDGE)).fill(c(SURFACE)).clip_rounded(10.) }
fn action(name: &str) -> El {
    row().w_fit().items_center().padding(6.).radius(6.).hover(c(PANEL)).role("button").focusable(true).label(name).child(label(name,11.5,550.,ACCENT))
}
fn copy(name:&str,value:String)->El {action(name).on_press(move|_:&mut State,tx: &mut rune::Tx|tx.copy(value.clone()))}
fn reveal(target:String)->El {action("Reveal").help("Reveal in file manager").on_press(move|s:&mut State,tx: &mut rune::Tx|s.navigate(&target,tx))}
fn divider()->El{col().w_full().h(1.).fill(c(EDGE))}
fn header(title:&str,subtitle:&str)->El{row().w_full().items_center().gap(10.).px(12.).py(10.).child(col().grow(1.).min_w(0.).gap(3.).child(label(title,15.,650.,INK)).child(label(subtitle,11.,400.,MUTED)))}
fn toggle(scope:Scope,key:String)->impl Fn(&mut State)+'static {move|s|{if !s.visual.workspace_toggles.remove(&(scope,key.clone())){s.visual.workspace_toggles.insert((scope,key.clone()));}}}
fn file_color(status:FileStatus)->&'static str{match status{FileStatus::Added=>"#83d6a5",FileStatus::Deleted=>"#f28a92",FileStatus::Modified=>"#e4bf87",FileStatus::Renamed=>ACCENT,FileStatus::Unchanged=>MUTED}}

struct TreeRender<'a>{scope:Scope,key:&'a str,state:&'a State,root:&'a Option<String>}
impl TreeRender<'_>{
    fn branch(&self,node:&TreeNode,prefix:&str,depth:usize,out:&mut Vec<El>){
        let mut children=node.children.iter().collect::<Vec<_>>();
        children.sort_by(|(a,x),(b,y)|y.directory().cmp(&x.directory()).then_with(||a.cmp(b)));
        for (name,child) in children{
            let path=if prefix.is_empty(){name.clone()}else{format!("{prefix}/{name}")};
            let id=format!("{}-tree-{path}",self.key);
            let dir=child.directory();let open=dir&&(depth==0)!=self.state.visual.workspace_toggles.contains(&(self.scope,id.clone()));
            let entry=child.entry.as_ref();let status=entry.map(|e|e.status).unwrap_or_default();
            let mut item=row().w_full().items_center().gap(5.).px(8.).py(3.).key(id.clone());
            if depth>0{item=item.child(col().w(depth as f32*14.).shrink());}
            let mut namecell=row().grow(1.).min_w(0.).items_center().gap(7.).padding(5.).radius(5.);
            namecell=namecell.child(label(if dir {if open{"⌄"}else{"›"}}else{"·"},15.,550.,MUTED).w(12.).shrink())
                .child(label(if dir{"DIR"}else{"FILE"},9.,650.,if dir{ACCENT}else{MUTED}).w(28.).shrink())
                .child(col().grow(1.).min_w(0.).gap(2.).child(label(name,13.,if dir{600.}else{400.},INK)).children(entry.filter(|e|!e.detail.is_empty()).map(|e|label(&e.detail,10.5,400.,MUTED))));
            if dir&&!child.children.is_empty(){namecell=namecell.hover(c(PANEL)).role("button").focusable(true).label(format!("{} {path}",if open{"Collapse"}else{"Expand"})).on_press(toggle(self.scope,id));}
            item=item.child(namecell);
            if !status.marker().is_empty(){item=item.child(label(status.marker(),12.,650.,file_color(status)).w(18.).shrink().help(format!("{status:?}")));}
            if !matches!(status,FileStatus::Deleted)&&let Some(target)=reveal_target(self.root,&path){item=item.child(reveal(target));}
            item=item.child(copy("Copy path",path.clone()));out.push(item);
            if dir&&open{self.branch(child,&path,depth+1,out);}
        }
    }
}
pub fn tree(spec:&TreeSpec,scope:Scope,key:&str,state:&State)->Result<El,String>{
    let model=spec.compile()?;let ctx=TreeRender{scope,key,state,root:&spec.root};let mut nodes=Vec::new();ctx.branch(&model,"",0,&mut nodes);
    let head=header(&spec.title,&format!("{} entries · agent snapshot",spec.entries.len()));
    let mut result=frame().child(head);if let Some(root)=&spec.root{result=result.child(row().w_full().items_center().px(12.).pb(8.).gap(8.).child(label(root,11.,400.,MUTED).grow(1.).min_w(0.)).child(copy("Copy root",root.clone())));}
    Ok(result.child(divider()).child(col().w_full().py(5.).gap(0.).children(nodes)))
}
fn note_view(note:&ReviewNote)->El {
    row().w_full().gap(8.).px(10.).py(6.).items_start().fill(c("#141e2b"))
        .child(label(format!("Agent · {} {}", if note.side==ReviewSide::Old {"old"} else {"new"},note.line),11.,550.,ACCENT).shrink())
        .child(label(&note.text,12.,400.,INK).grow(1.).min_w(0.))
}

use rune_kit::diff::{Annotation, DiffMode, DiffState, DiffView, FileDiff, Hunk as KitHunk, Line as KitLine, LineKind as KitKind, LineRef, PreparedEmbeddedDiff, PreparedModeLayout, Side};
use std::{cell::RefCell, rc::Rc};
use crate::review_jobs::{Completion, ReviewJobs};

fn kit_side(side: ReviewSide) -> Side { match side { ReviewSide::Old=>Side::Old, ReviewSide::New=>Side::New } }

/// The validated domain patch is authoritative. The renderer never parses a second
/// Git patch, reconstructs missing context or reads a current workspace file.
fn native_file(file: &DiffFile) -> Result<FileDiff,String> {
    let patch = file.parse()?;
    let hunks = patch.hunks.iter().map(|h| {
        let ((old,count),(new,new_count)) = hunk_header(h.header)?;
        let section = h.header.split_once(" @@").map(|(_,s)|s.strip_prefix(' ').unwrap_or(s)).unwrap_or_default().to_owned();
        let mut lines: Vec<KitLine> = Vec::with_capacity(h.lines.len());
        for l in &h.lines {
            let kind = match l.kind {
                LineKind::Context=>KitKind::Context,
                LineKind::Added=>KitKind::Added,
                LineKind::Removed=>KitKind::Removed,
                LineKind::Note=>{ if let Some(last)=lines.last_mut(){last.no_newline=true;} continue; }
            };
            lines.push(KitLine::new(kind,l.old,l.new,l.text));
        }
        Ok(KitHunk::from_validated_lines(old,count,new,new_count,section,lines))
    }).collect::<Result<Vec<_>,String>>()?;
    let status = file.metadata.as_ref().map(|m|m.status).unwrap_or(if file.old_path.is_some(){ChangeKind::Renamed}else{ChangeKind::Modified});
    let old = (status!=ChangeKind::Added).then(||file.old_path.clone().unwrap_or_else(||file.path.clone()));
    let new = (status!=ChangeKind::Deleted).then(||file.path.clone());
    let mut model=FileDiff::from_validated_hunks(old,new,hunks);
    if let Some(m)=&file.metadata {
        model.status=match m.status {ChangeKind::Modified=>rune_kit::diff::FileStatus::Modified,ChangeKind::Added=>rune_kit::diff::FileStatus::Added,ChangeKind::Deleted=>rune_kit::diff::FileStatus::Deleted,ChangeKind::Renamed=>rune_kit::diff::FileStatus::Renamed,ChangeKind::Copied=>rune_kit::diff::FileStatus::Copied};
        model.similarity=m.similarity; model.old_mode=m.old_mode.clone(); model.new_mode=m.new_mode.clone(); model.binary=m.binary;
    }
    Ok(model)
}

struct NativeReview {
    view: Rc<RefCell<DiffState>>,
    notes: Rc<Vec<ReviewNote>>,
    annotations: Vec<Annotation>,
    note_visibility: std::cell::Cell<bool>,
    source_rows: usize,
    max_line_bytes: usize,
}
struct PreparedReview {
    view: PreparedEmbeddedDiff,
    notes: Vec<ReviewNote>,
    source_rows: usize,
    max_line_bytes: usize,
}

impl PreparedReview {
    fn new(file: DiffFile, split: bool) -> Result<Self, String> {
        let model = native_file(&file)?;
        let source_rows = model.hunks.iter().map(|h| h.lines.len() + 1).sum();
        let max_line_bytes = model.hunks.iter().flat_map(|h| &h.lines).map(|l| l.text.len()).max().unwrap_or(0);
        let mode = if split { DiffMode::Split } else { DiffMode::Unified };
        Ok(Self { view: PreparedEmbeddedDiff::new(model, mode), notes: file.notes, source_rows, max_line_bytes })
    }
}

impl NativeReview {
    #[cfg(test)]
    fn new(file: DiffFile) -> Result<Self, String> {
        Ok(Self::adopt(PreparedReview::new(file, false)?))
    }

    fn adopt(prepared: PreparedReview) -> Self {
        let PreparedReview { view, notes, source_rows, max_line_bytes } = prepared;
        let annotations = notes.iter().enumerate().map(|(i, n)| Annotation::new(0, LineRef::new(kit_side(n.side), n.line), i.to_string())).collect::<Vec<_>>();
        let mut view = DiffState::from_prepared_embedded(view);
        view.set_wrap(true);
        view.set_annotations(annotations.clone());
        Self { view: Rc::new(RefCell::new(view)), notes: Rc::new(notes), annotations, note_visibility: std::cell::Cell::new(true), source_rows, max_line_bytes }
    }
    fn configure_notes(&self,show_notes:bool) {
        if self.note_visibility.replace(show_notes)!=show_notes {
            self.view.borrow_mut().set_annotations(if show_notes{self.annotations.clone()}else{Vec::new()});
        }
    }
    #[cfg(test)]
    fn configure(&self,split:bool,show_notes:bool) {
        self.view.borrow_mut().set_mode(review_mode(split));
        self.configure_notes(show_notes);
    }
}

type ReviewKey = (Scope, String);

fn review_mode(split: bool) -> DiffMode {
    if split { DiffMode::Split } else { DiffMode::Unified }
}

struct ReviewRequest {
    key: ReviewKey,
    mode: DiffMode,
    relayout: bool,
}

enum PreparedJob {
    Open(PreparedReview),
    Mode(PreparedModeLayout),
}

#[derive(Default)]
pub(crate) struct ReviewCache {
    open: std::collections::HashMap<ReviewKey,Rc<NativeReview>>,
    closed: std::collections::VecDeque<(ReviewKey,Rc<NativeReview>)>,
    errors: std::collections::HashMap<ReviewKey, String>,
    mode_errors: std::collections::HashMap<(ReviewKey, DiffMode), String>,
    jobs: ReviewJobs<ReviewRequest, PreparedJob>,
}
impl ReviewCache {
    pub fn retain(&mut self,live:&std::collections::HashSet<i64>){
        self.open.retain(|(sc,_),_|live.contains(&sc.message));
        self.closed.retain(|((sc,_),_)|live.contains(&sc.message));
        self.errors.retain(|(sc, _), _| live.contains(&sc.message));
        self.mode_errors.retain(|((sc,_),_),_|live.contains(&sc.message));
        self.jobs.cancel_if(|request| !live.contains(&request.key.0.message));
    }
    pub fn reset(&mut self,scope:Scope) {
        self.open.retain(|(sc,_),_|*sc!=scope);
        self.closed.retain(|((sc,_),_)|*sc!=scope);
        self.errors.retain(|(sc, _), _| *sc != scope);
        self.mode_errors.retain(|((sc,_),_),_|*sc!=scope);
        self.jobs.cancel_if(|request| request.key.0 == scope);
    }
    fn get(&self,scope:Scope,key:&str)->Option<Rc<NativeReview>> { self.open.get(&(scope,key.to_owned())).cloned() }
    fn close(&mut self,scope:Scope,key:&str) {
        let k=(scope,key.to_owned());
        self.errors.remove(&k);
        self.mode_errors.retain(|(key,_),_|key!=&k);
        self.jobs.cancel_if(|request| request.key == k);
        if let Some(entry)=self.open.remove(&k) {
            while self.closed.len()>=4 || (!self.closed.is_empty() && self.closed.iter().map(|(_,e)|e.source_rows).sum::<usize>()+entry.source_rows>SNAPSHOT_MAX_LINES) { self.closed.pop_front(); }
            self.closed.push_back((k,entry));
        }
    }
    fn select_mode(&mut self, scope: Scope, block_key: &str, mode: DiffMode) {
        let prefix = format!("{block_key}-diff-");
        let matches = |key: &ReviewKey| key.0 == scope && key.1.strip_prefix(&prefix).is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()));
        self.jobs.cancel_if(|request| request.relayout && request.mode != mode && matches(&request.key));
        self.mode_errors.retain(|(key, _), _| !matches(key));
    }
    fn reuse(&mut self, key: &ReviewKey) -> Option<Rc<NativeReview>> {
        if let Some(entry) = self.open.get(key) { return Some(entry.clone()); }
        let i = self.closed.iter().position(|(id, _)| id == key)?;
        let (_, entry) = self.closed.remove(i).expect("closed entry");
        self.open.insert(key.clone(), entry.clone());
        Some(entry)
    }

    fn open(&mut self, load: impl FnOnce() -> Result<DiffFile, String>, scope: Scope, key: &str, split: bool) -> Result<Rc<NativeReview>, String> {
        let key = (scope, key.to_owned());
        if let Some(entry) = self.reuse(&key) {
            entry.view.borrow_mut().set_mode(review_mode(split));
            return Ok(entry);
        }
        let entry = Rc::new(NativeReview::adopt(PreparedReview::new(load()?, split)?));
        self.open.insert(key, entry.clone());
        Ok(entry)
    }

    fn ensure_mode(&mut self, key: &ReviewKey, entry: &NativeReview, mode: DiffMode) {
        self.jobs.cancel_if(|request| request.relayout && request.key == *key && request.mode != mode);
        if self.jobs.busy() || self.mode_errors.contains_key(&(key.clone(),mode)) { return; }
        let Some(layout) = entry.view.borrow().request_mode_layout(mode) else { return; };
        let request = ReviewRequest { key: key.clone(), mode, relayout: true };
        if let Err(error) = self.jobs.start(request, move || Ok(PreparedJob::Mode(layout.prepare()))) {
            self.mode_errors.insert((key.clone(), mode), error);
        }
    }

    fn open_stored(&mut self, store: crate::store::Store, snapshot: &str, index: usize, scope: Scope, key: &str, split: bool) -> Result<Option<Rc<NativeReview>>, String> {
        let key = (scope, key.to_owned());
        let mode = review_mode(split);
        if let Some(entry) = self.reuse(&key) {
            self.ensure_mode(&key, &entry, mode);
            return Ok(Some(entry));
        }
        if let Some(error) = self.errors.get(&key) { return Err(error.clone()); }
        if !self.jobs.busy() {
            let snapshot = snapshot.to_owned();
            let request = ReviewRequest { key: key.clone(), mode, relayout: false };
            if let Err(error) = self.jobs.start(request, move || PreparedReview::new(store.message_diff_file(scope.message, &snapshot, index)?, split).map(PreparedJob::Open)) {
                self.errors.insert(key, error.clone());
                return Err(error);
            }
        }
        Ok(None)
    }

    fn mode_error(&self, scope: Scope, key: &str, mode: DiffMode) -> Option<&str> {
        self.mode_errors.get(&((scope,key.to_owned()),mode)).map(String::as_str)
    }

    pub(crate) fn busy(&self) -> bool { self.jobs.busy() }
    pub(crate) fn poll(&mut self) -> bool {
        let Some(completion) = self.jobs.poll() else { return false; };
        match completion {
            Completion::Finished(request, Ok(PreparedJob::Open(prepared))) => { self.open.insert(request.key, Rc::new(NativeReview::adopt(prepared))); }
            Completion::Finished(request, Ok(PreparedJob::Mode(prepared))) => {
                if let Some(entry) = self.open.get(&request.key) {
                    entry.view.borrow_mut().apply_mode_layout(prepared);
                }
            }
            Completion::Finished(request, Err(error)) => {
                if request.relayout { self.mode_errors.insert((request.key, request.mode), error); }
                else { self.errors.insert(request.key, error); }
            }
            Completion::Cancelled => {}
        }
        true
    }

}
fn toggle_file(scope:Scope,key:String)->impl Fn(&mut State)+'static {
    move |s| {
        if s.visual.workspace_toggles.remove(&(scope,key.clone())) {s.visual.review_cache.get_mut().close(scope,&key);}
        else {s.visual.workspace_toggles.insert((scope,key.clone()));}
    }
}
fn diff_kit()->rune_kit::Kit {
    let mut k=crate::presentation::kit();
    k.c.bg_base=c(BG);k.c.layer_01=c(SURFACE);k.c.border_weak=c(EDGE);
    k.c.text_base=c(INK);k.c.text_muted=c(MUTED);k.c.text_faint=c("#778391");
    k.c.info.icon=c(ACCENT);k.c.success.icon=c("#71b88d");k.c.danger.icon=c("#cf737d");
    k.c.success.fg=c("#a6e2b9");k.c.danger.fg=c("#f4adb4");
    k
}
fn patch_view(review: Rc<NativeReview>,requested_split:bool,show_notes:bool,scope:Scope,key:&str,state:&State)->Result<El,String>{
    use rune_kit::ScrollBarStyle;
    review.configure_notes(show_notes);
    let split = review.view.borrow().mode() == DiffMode::Split;
    let mut result=col().key(format!("{key}-patch")).w_full().gap(0.).fill(c(BG));
    if split != requested_split {
        let cache = state.visual.review_cache.borrow();
        let requested_mode = review_mode(requested_split);
        let status = cache.mode_error(scope,key,requested_mode);
        result = result.child(col().w_full().padding(8.).child(label(
            status.unwrap_or(if requested_split { "Preparing split view…" } else { "Preparing unified view…" }),
            12.,400.,if status.is_some() { "#f28a92" } else { MUTED })));
    }
    let (rows,small,single)={
        let view=review.view.borrow();
        let rows=view.row_count();let single=view.single_column(0);
        // Small files use native rows at natural height; long or large ones have a local viewport.
        let small=rows<=12 && review.max_line_bytes < if split{60}else{100};
        (rows,small,single)
    };
    if split {
        let mut controls=row().w_full().gap(1.).items_center().fill(c(SURFACE));
        let labels=match single {Some(Side::Old)=>vec!["Before · old"],Some(Side::New)=>vec!["After · new"],None=>vec!["Before · old","After · new"]};
        controls=controls.children(labels.into_iter().map(|t|col().w(0.).grow(1.).px(10.).py(5.).child(label(t,11.,550.,MUTED))));
        result=result.child(controls);
    }
    let notes=review.notes.clone();
    let view=DiffView::<State>::shared(review.view.clone()).key("native-diff")
        .code_font(TextStyle::new(12.,400.).mono().lh(20.))
        .annotation(move|_,a|a.id.parse::<usize>().ok().and_then(|i|notes.get(i)).map(note_view).unwrap_or_else(||col()))
        .inline(small)
        .scroll_bar_styled(ScrollBarStyle::native(c("#414d5d"),c("#718096")).inside().always_visible())
        .build(state,&diff_kit());
    let view=if small{view}else{col().key("file-viewport").w_full().h((rows as f32*24.).clamp(120.,360.)).shrink().clip_rounded(0.).child(view)};
    Ok(result.child(view))
}
pub fn diff(spec:&DiffSpec,scope:Scope,key:&str,state:&State)->Result<El,String>{
    diff_view(&spec.manifest()?,ReviewSource::Inline(spec),scope,key,state)
}
pub fn stored_diff(manifest:&ReviewManifest,snapshot_id:&str,scope:Scope,key:&str,state:&State)->Result<El,String>{
    diff_view(manifest,ReviewSource::Stored(snapshot_id),scope,key,state)
}
enum ReviewSource<'a>{Inline(&'a DiffSpec),Stored(&'a str)}
impl ReviewSource<'_>{
    fn open(&self, i: usize, scope: Scope, key: &str, split: bool, state: &State) -> Result<Option<Rc<NativeReview>>, String> {
        let mut cache = state.visual.review_cache.borrow_mut();
        match self {
            Self::Inline(spec) => cache.open(|| Ok(spec.files[i].clone()), scope, key, split).map(Some),
            Self::Stored(id) => cache.open_stored(state.review_store(), id, i, scope, key, split),
        }
    }
    fn copy(&self,i:usize,scope:Scope)->El{match self{Self::Inline(spec)=>copy("Copy hunks",spec.files[i].patch.clone()),Self::Stored(id)=>{let id=id.to_string();action("Copy hunks").on_press(move|s:&mut State,tx: &mut rune::Tx|s.copy_review_hunks(scope.message,&id,i,tx))}}}
}
fn diff_view(spec:&ReviewManifest,source:ReviewSource<'_>,scope:Scope,key:&str,state:&State)->Result<El,String>{
    let additions:usize=spec.files.iter().map(|p|p.additions).sum();let deletions:usize=spec.files.iter().map(|p|p.deletions).sum();let notes:usize=spec.files.iter().map(|p|p.notes).sum();
    let mode_key=format!("{key}-split");let split=state.visual.workspace_toggles.contains(&(scope,mode_key.clone()));
    let note_key=format!("{key}-hide-notes");let show_notes=!state.visual.workspace_toggles.contains(&(scope,note_key.clone()));
    let mut root=frame().child(header(&spec.title,&format!("{} files · +{additions} / −{deletions}",spec.files.len())));
    let key_owned=key.to_owned();
    let unified_key=key.to_owned();
    let mut controls=row().w_full().items_center().gap(8.).px(10.).pb(7.).flex_wrap()
        .child(action(if split{"Unified"}else{"Unified ✓"}).on_press(move|s:&mut State|{s.visual.workspace_toggles.remove(&(scope,mode_key.clone()));s.visual.review_cache.get_mut().select_mode(scope,&unified_key,DiffMode::Unified);}))
        .child(action(if split{"Split ✓"}else{"Split"}).on_press(move|s:&mut State|{s.visual.workspace_toggles.insert((scope,format!("{}-split",key_owned)));s.visual.review_cache.get_mut().select_mode(scope,&key_owned,DiffMode::Split);}));
    if notes>0{controls=controls.child(action(&format!("{} notes ({notes})",if show_notes{"Hide"}else{"Show"})).on_press(toggle(scope,note_key)));}
    if let Some(url)=&spec.source_url{let url=url.clone();controls=controls.child(action("Open GitHub PR").help("Source URL (agent snapshot)").on_press(move|s:&mut State,tx: &mut rune::Tx|s.navigate(&url,tx)));}
    root=root.child(controls);
    for (i,file) in spec.files.iter().enumerate(){
        let id=format!("{key}-diff-{i}");let open=state.visual.workspace_toggles.contains(&(scope,id.clone()));
        let path=if let Some(old)=&file.old_path{format!("{old} → {}",file.path)}else{file.path.clone()};
        let name=row().grow(1.).min_w(0.).items_center().gap(7.).padding(6.).radius(6.).hover(c(PANEL)).focusable(true).role("button").label(format!("{} {}",if open{"Collapse"}else{"Expand"},file.path)).child(label(if open{"⌄"}else{"›"},16.,600.,MUTED)).child(label(path,13.,550.,INK).grow(1.).min_w(0.)).on_press(toggle_file(scope,id.clone()));
        let mut top=row().w_full().items_center().gap(6.).padding(6.).child(name);
        if file.hunks!=0{top=top.child(label(format!("+{}",file.additions),12.,600.,"#83d6a5")).child(label(format!("−{}",file.deletions),12.,600.,"#f28a92"));}
        if let Some(meta)=&file.metadata {top=top.child(label(if meta.binary{"Binary"}else{meta.status.label()},11.,500.,MUTED));}
        if file.notes>0{top=top.child(label(format!("{} notes",file.notes),11.,400.,MUTED));}
        if (spec.root.is_some()||spec.source_url.is_none())&&!file.metadata.as_ref().is_some_and(|m|m.status==ChangeKind::Deleted)&&let Some(target)=reveal_target(&spec.root,&file.path){top=top.child(reveal(target));}
        let selected=if open {state.visual.review_cache.borrow().get(scope,&id).filter(|r|r.view.borrow().selection().is_some())}else{None};
        if let Some(review)=selected {
            let view=review.view.clone();let clear=view.clone();
            top=top.child(action("Copy lines").on_press(move|_:&mut State,tx: &mut rune::Tx|{if let Some(text)=view.borrow().selected_text(){tx.copy(text)}}))
                .child(action("Clear").help("Clear line selection").on_press(move|_:&mut State|clear.borrow_mut().set_selection(None)));
        }
        if file.hunks!=0{top=top.child(source.copy(i,scope));}else{top=top.child(copy("Copy path",file.path.clone()));}root=root.child(divider()).child(top);
        if open{
            if let Some(meta)=&file.metadata {
                let mut details=col().w_full().px(12.).py(8.).gap(4.).fill(c(BG));
                if meta.binary{details=details.child(label("Binary file changed · no text diff available",12.,400.,MUTED));}
                if let Some(n)=meta.similarity{details=details.child(label(format!("Similarity: {n}%"),12.,400.,MUTED));}
                if meta.old_mode.is_some()||meta.new_mode.is_some(){details=details.child(label(format!("Mode: {} → {}",meta.old_mode.as_deref().unwrap_or("—"),meta.new_mode.as_deref().unwrap_or("—")),12.,400.,MUTED));}
                if file.hunks==0&&!meta.binary{details=details.child(label("Metadata-only change · no text hunks",12.,400.,MUTED));}
                if meta.binary||meta.similarity.is_some()||meta.old_mode.is_some()||meta.new_mode.is_some()||file.hunks==0{root=root.child(details);}
            }
            if file.hunks != 0 {
                root = root.child(match source.open(i, scope, &id, split, state) {
                    Ok(Some(review)) => patch_view(review, split, show_notes, scope, &id, state)?,
                    Ok(None) => col().key(format!("{id}-preparing")).w_full().padding(12.).child(label("Preparing diff…",12.,400.,MUTED)),
                    Err(error) => col().w_full().padding(12.).child(label(&error,12.,400.,"#f28a92")),
                });
            }
        }
    }Ok(root)
}
fn format_number(v:f64,unit:&str)->String{let s=RuntimeValue::Num(v).display();if unit.is_empty(){s}else{format!("{s} {unit}")}}
fn bar(value:f64,max:f64,ink:&str)->El{
    let fraction=if max>0.{(value/max) as f32}else{0.};
    row().w_full().h(5.).radius(3.).clip_rounded(3.).fill(c(EDGE)).children((fraction>0.).then(||col().w(0.).grow(fraction).h_full().fill(c(ink)))).children((fraction<1.).then(||col().w(0.).grow(1.-fraction).h_full()))
}
pub fn benchmark(spec:&BenchmarkSpec,vars:&dyn VarRead)->Result<El,String>{
    let mut root=frame().child(header(&spec.title,"Relative change · each metric scaled independently"));
    let legend=row().w_full().px(12.).pb(8.).gap(15.).items_center().flex_wrap().child(label(format!("● {}",spec.baseline_label),11.,550.,MUTED)).child(label(format!("● {}",spec.candidate_label),11.,550.,ACCENT));root=root.child(legend);
    for r in &spec.rows{
        let v=r.evaluate(vars)?;let color=match v.verdict{Verdict::Improved=>"#83d6a5",Verdict::Regressed=>"#f28a92",Verdict::Neutral=>MUTED};let sign=match r.better{Better::Lower=>"Lower is better",Better::Higher=>"Higher is better",Better::Neutral=>"No preference"};
        let delta=v.percent.map(|p|if p==0.{"0.0%".to_owned()}else if p.abs()>=100000.||(p.abs()<0.05){format!("{p:+.2e}%")}else{format!("{p:+.1}%")}).unwrap_or_else(||"N/A".into());
        let max=v.baseline.max(v.candidate);
        let value_cell=|value:f64,ink:&str|col().w(0.).grow(1.).min_w(0.).gap(5.).child(label(format_number(value,&r.unit),14.,600.,INK)).child(bar(value,max,ink));
        root=root.child(divider()).child(col().w_full().gap(8.).padding(12.).child(row().w_full().items_center().gap(8.).child(col().grow(1.).min_w(0.).gap(2.).child(label(&r.label,13.,600.,INK)).child(label(sign,10.5,400.,MUTED))).child(label(delta,15.,650.,color))).child(row().w_full().gap(14.).child(value_cell(v.baseline,"#697582")).child(value_cell(v.candidate,ACCENT))));
    }Ok(root)
}

#[cfg(test)]
mod native_review_tests {
    use super::*;
    fn fixture() -> DiffFile {
        DiffFile{path:"src/пример file.rs".into(),old_path:None,metadata:None,patch:concat!(
            "@@ -1,3 +1,4 @@ fn score\n",
            " pub fn score() -> u32 {\n",
            "-    1\n",
            "+    let v = 42;\n",
            "+    v\n",
            " }\n",
            "@@ -100,1 +101,1 @@ end\n",
            "-old\n\\ No newline at end of file\n",
            "+new\n\\ No newline at end of file\n"
        ).into(),notes:vec![ReviewNote{side:ReviewSide::Old,line:2,text:"Old side".into()},ReviewNote{side:ReviewSide::New,line:101,text:"Last line".into()}]}
    }
    #[test]
    fn native_adapter_preserves_coordinates_paths_notes_and_eof() {
        let file=fixture();let expected=file.parse().unwrap();let model=native_file(&file).unwrap();
        assert_eq!(model.path(),file.path);assert_eq!((model.additions(),model.deletions()),(expected.additions,expected.deletions));
        for (domain,kit) in expected.hunks.iter().zip(&model.hunks) {
            for side in [Side::Old,Side::New] {
                let a=domain.lines.iter().filter_map(|l|match side{Side::Old=>l.old,Side::New=>l.new}.map(|n|(n,l.text))).collect::<Vec<_>>();
                let b=kit.lines.iter().filter_map(|l|l.number(side).map(|n|(n,l.text.as_str()))).collect::<Vec<_>>();assert_eq!(a,b);
            }
        }
        assert_eq!(model.hunks[1].lines.iter().filter(|l|l.no_newline).count(),2);
        assert!(model.hunks.iter().flat_map(|h|&h.lines).all(|l|l.changes.is_empty()));
        assert!(!model.expandable());
        let mut bad=file.clone();bad.patch=bad.patch.replace("-1,3","-1,9");assert!(native_file(&bad).is_err());
        let mut added=DiffFile{path:"new.rs".into(),old_path:None,metadata:Some(DiffMetadata{status:ChangeKind::Added,..Default::default()}),patch:"@@ -0,0 +1 @@\n+hello\n".into(),notes:Vec::new()};
        let mut st=DiffState::embedded(native_file(&added).unwrap());st.set_mode(DiffMode::Split);assert_eq!(st.single_column(0),Some(Side::New));
        added.metadata.as_mut().unwrap().status=ChangeKind::Deleted;added.patch="@@ -1 +0,0 @@\n-hello\n".into();let mut st=DiffState::embedded(native_file(&added).unwrap());st.set_mode(DiffMode::Split);assert_eq!(st.single_column(0),Some(Side::Old));
    }
    #[test]
    fn native_cache_keeps_open_views_and_folds_across_mode_switches() {
        let scope=Scope{message:1,block:0};let mut cache=ReviewCache::default();
        let review=cache.open(||Ok(fixture()),scope,"file0",false).unwrap();
        assert_eq!(review.view.borrow().annotations().len(),2);
        let before=review.view.borrow().row_count();review.view.borrow_mut().set_hunk_collapsed(0,0,true);
        assert!(review.view.borrow().row_count()<before);review.configure(true,false);assert!(review.view.borrow().hunk_collapsed(0,0));assert!(review.view.borrow().annotations().is_empty());
        for i in 1..8 {cache.open(||Ok(fixture()),scope,&format!("file{i}"),false).unwrap();}
        assert!(Rc::ptr_eq(&review,&cache.open(||panic!("must not reload open file"),scope,"file0",false).unwrap()));
        cache.close(scope,"file0");let reopened=cache.open(||panic!("must reuse closed file"),scope,"file0",false).unwrap();assert!(Rc::ptr_eq(&review,&reopened));
        reopened.configure(false,true);assert_eq!(reopened.view.borrow().annotations().len(),2);reopened.view.borrow_mut().set_hunk_collapsed(0,0,false);
        reopened.view.borrow_mut().set_selection(Some(rune_kit::diff::LineRange{file:0,start:LineRef::new(Side::New,2),end:LineRef::new(Side::New,3)}));
        assert_eq!(reopened.view.borrow().selected_text().as_deref(),Some("    let v = 42;\n    v"));
        cache.retain(&std::collections::HashSet::new());assert!(cache.open.is_empty()&&cache.closed.is_empty());
    }
    #[test]
    fn native_embedded_virtualizes_large_file_with_far_selection() {
        let mut patch="@@ -0,0 +1,30000 @@\n".to_owned();for i in 1..=30000{patch.push_str(&format!("+let fixture_{i:05} = {i};\n"));}
        let file=DiffFile{path:"generated.rs".into(),old_path:None,patch,metadata:Some(DiffMetadata{status:ChangeKind::Added,..Default::default()}),notes:vec![ReviewNote{side:ReviewSide::New,line:30000,text:"Last line".into()}]};
        struct Fixture { review: Rc<NativeReview> }
        fn view(s:&Fixture,_:&mut rune::Cx<Fixture>)->El {
            col().w_full().h_full().child(DiffView::<Fixture>::shared(s.review.view.clone()).key("native-diff").annotation(|s,a|note_view(&s.review.notes[a.id.parse::<usize>().unwrap()])).scroll_bar(true).build(s,&diff_kit()))
        }
        let mut rt=rune::Runtime::new(Fixture{review:Rc::new(NativeReview::new(file).unwrap())},view,(800.,360.),rune::Env::new(true,1.));rt.frame(0.);
        let mounted=|rt:&rune::Runtime<Fixture>|rt.elements().iter().filter(|e|e.key.as_deref().is_some_and(|k|k.starts_with("df0.n"))).count();
        let initial=mounted(&rt);assert!(initial>0&&initial<200,"initial {initial}");
        rt.update(|s,tx|{s.review.view.borrow_mut().set_selection(Some(rune_kit::diff::LineRange{file:0,start:LineRef::new(Side::New,1),end:LineRef::new(Side::New,30000)}));s.review.view.borrow_mut().scroll_to_line(0,LineRef::new(Side::New,30000),tx);});
        for _ in 0..15{rt.frame(0.016);}
        let far=mounted(&rt);assert!(far>0&&far<200,"far {far}");assert!(rt.elements().iter().any(|e|e.key.as_deref()==Some("df0.n30000")));
        rt.update(|s,_|{let v=s.review.view.borrow();let text=v.selected_text().unwrap();assert_eq!(text.lines().count(),30000);assert!(text.ends_with("let fixture_30000 = 30000;"));});
        println!("embedded native diff: {initial}/30000 initial mounted, {far}/30000 after reveal");
    }

    #[test]
    fn prepared_review_worker_adopts_only_live_scope_and_mode() {
        use std::time::{Duration, Instant};
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let agent = store.connect("review", "Review", None).unwrap();
        let spec = DiffSpec { title: "Worker fixture".into(), root: None, source_url: None, files: vec![fixture()] };
        let snapshot = store.save_diff_snapshot("review", &agent.session_token, &spec).unwrap();
        let mid = store.send_agent("review", &agent.session_token, "review", "worker-fixture").unwrap();
        let scope = Scope { message: mid, block: 0 };
        let mut cache = ReviewCache::default();
        let wait = |cache: &mut ReviewCache| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !cache.poll() { assert!(Instant::now() < deadline); std::thread::sleep(Duration::from_millis(1)); }
        };
        assert!(cache.open_stored(store.clone(), &snapshot, 0, scope, "file", true).unwrap().is_none());
        cache.close(scope, "file");
        assert!(cache.open_stored(store.clone(), &snapshot, 0, scope, "file", false).unwrap().is_none());
        wait(&mut cache);
        assert!(cache.get(scope, "file").is_none());
        assert!(cache.open_stored(store.clone(), &snapshot, 0, scope, "file", true).unwrap().is_none());
        wait(&mut cache);
        let review = cache.get(scope, "file").unwrap();
        let mut expected = DiffState::embedded(native_file(&spec.files[0]).unwrap());
        expected.set_mode(DiffMode::Split);
        assert_eq!(review.view.borrow().row_count(), expected.row_count());
        assert_eq!(review.view.borrow().mode(), DiffMode::Split);
        assert_eq!(review.view.borrow().annotations().len(), 2);
        review.view.borrow_mut().set_hunk_collapsed(0, 0, true);
        cache.close(scope, "file");
        let reused = cache.open_stored(store.clone(), &snapshot, 0, scope, "file", false).unwrap().unwrap();
        assert!(Rc::ptr_eq(&review, &reused));
        assert!(reused.view.borrow().hunk_collapsed(0, 0));
        assert_eq!(reused.view.borrow().mode(), DiffMode::Split);
        wait(&mut cache);
        assert_eq!(reused.view.borrow().mode(), DiffMode::Unified);
        assert!(reused.view.borrow().hunk_collapsed(0, 0));
        assert!(cache.open_stored(store.clone(), &snapshot, 1, scope, "missing", false).unwrap().is_none());
        wait(&mut cache);
        assert!(cache.open_stored(store.clone(), &snapshot, 1, scope, "missing", false).is_err());
        cache.reset(scope);
        assert!(cache.open.is_empty() && cache.closed.is_empty() && cache.errors.is_empty());
        assert!(cache.open_stored(store, &snapshot, 0, scope, "file", false).unwrap().is_none());
        cache.retain(&std::collections::HashSet::new());
        wait(&mut cache);
        assert!(cache.get(scope, "file").is_none());
    }

    #[test]
    fn mode_worker_keeps_old_view_and_rejects_stale_fold_and_toggle() {
        use std::time::{Duration, Instant};
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let owner = store.connect("mode", "Mode", None).unwrap();
        let spec = DiffSpec { title: "Mode fixture".into(), root: None, source_url: None, files: vec![fixture()] };
        let snapshot = store.save_diff_snapshot("mode", &owner.session_token, &spec).unwrap();
        let mid = store.send_agent("mode", &owner.session_token, "mode", "mode-fixture").unwrap();
        let scope = Scope { message: mid, block: 0 };
        let key = "root-diff-0";
        let mut cache = ReviewCache::default();
        let wait = |cache: &mut ReviewCache| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !cache.poll() { assert!(Instant::now() < deadline); std::thread::sleep(Duration::from_millis(1)); }
        };
        assert!(cache.open_stored(store.clone(), &snapshot, 0, scope, key, false).unwrap().is_none());
        wait(&mut cache);
        let review = cache.get(scope,key).unwrap();
        let old_count = review.view.borrow().row_count();
        let selection = rune_kit::diff::LineRange::line(0, LineRef::new(Side::New,2));
        review.view.borrow_mut().set_selection(Some(selection));
        assert!(Rc::ptr_eq(&review, &cache.open_stored(store.clone(), &snapshot, 0, scope, key, true).unwrap().unwrap()));
        assert_eq!(review.view.borrow().mode(), DiffMode::Unified);
        assert_eq!(review.view.borrow().row_count(), old_count);
        cache.select_mode(scope,"root",DiffMode::Unified);
        wait(&mut cache);
        assert_eq!(review.view.borrow().mode(), DiffMode::Unified);
        assert_eq!(review.view.borrow().selection(), Some(selection));

        cache.open_stored(store.clone(), &snapshot, 0, scope, key, true).unwrap();
        review.view.borrow_mut().set_hunk_collapsed(0,0,true);
        let folded_count = review.view.borrow().row_count();
        wait(&mut cache);
        assert_eq!(review.view.borrow().mode(), DiffMode::Unified);
        assert_eq!(review.view.borrow().row_count(), folded_count);
        cache.open_stored(store.clone(), &snapshot, 0, scope, key, true).unwrap();
        wait(&mut cache);
        let mut expected = DiffState::embedded(native_file(&spec.files[0]).unwrap());
        expected.set_hunk_collapsed(0,0,true);
        expected.set_mode(DiffMode::Split);
        assert_eq!(review.view.borrow().mode(), DiffMode::Split);
        assert_eq!(review.view.borrow().row_count(), expected.row_count());
        assert!(review.view.borrow().hunk_collapsed(0,0));
        assert_eq!(review.view.borrow().annotations().len(),2);
        let last = rune_kit::diff::LineRange::line(0, LineRef::new(Side::New,101));
        review.view.borrow_mut().set_selection(Some(last));
        cache.open_stored(store.clone(), &snapshot, 0, scope, key, false).unwrap();
        wait(&mut cache);
        assert_eq!(review.view.borrow().mode(), DiffMode::Unified);
        assert_eq!(review.view.borrow().selection(), Some(last));
        assert_eq!(review.view.borrow().selected_text().as_deref(),Some("new"));
        cache.open_stored(store.clone(), &snapshot, 0, scope, key, true).unwrap();
        wait(&mut cache);
        assert_eq!(review.view.borrow().mode(), DiffMode::Split);
        assert_eq!(review.view.borrow().selection(), Some(last));

        cache.open_stored(store.clone(), &snapshot, 0, scope, key, false).unwrap();
        cache.close(scope,key);
        wait(&mut cache);
        assert!(cache.get(scope,key).is_none());
        let reopened = cache.open_stored(store, &snapshot, 0, scope, key, true).unwrap().unwrap();
        assert!(Rc::ptr_eq(&review,&reopened));
        assert_eq!(reopened.view.borrow().mode(), DiffMode::Split);
        assert!(!cache.jobs.busy());
    }

}
