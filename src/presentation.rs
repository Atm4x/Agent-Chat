mod nodes;
mod snapshot;
use snapshot::{PreviewBudget, SnapshotView};
use crate::environment::{VarRead,Overlay};
use crate::{
    dsl::{self, Action, ButtonTone, Expr, Mark, Node, RuntimeValue, Vars, Datasets, StatusTone},
    ui::State,
};
use crate::message_format::CodeFile;
use agent_chat_presentation::CompiledPart;
use crate::collection::{CollectionOverrides, CollectionSpec, Dataset, ResolvedEdit, RowSnapshot};
use rune::{El, LineCap, Shape, TextEdit, TextStyle, canvas, col, row, text, text_input};
use rune_kit::{Kit, MarkdownStyle, SegmentedControl};
use std::{collections::BTreeMap, rc::Rc};

pub(crate) use agent_chat_presentation::{c, label, kit, ACCENT, BG, EDGE, INK, MUTED, PANEL, SURFACE};
use agent_chat_presentation::{code_fence, prepare_markdown_style};

impl agent_chat_presentation::Host for State {
    fn navigate(&mut self, url:&str, tx:&mut rune::Tx) { State::navigate(self,url,tx); }
    fn copy(&mut self, tx:&mut rune::Tx, text:&str) {tx.copy(text.to_owned());}
    fn code_open(&self,key:agent_chat_presentation::CodeKey)->bool {self.visual.open_code.contains(&key)}
    fn toggle_code(&mut self,key:agent_chat_presentation::CodeKey) {
        if !self.visual.open_code.remove(&key) {self.visual.open_code.insert(key);}
    }
}

fn status_colors(tone: StatusTone) -> (&'static str,&'static str) {
    match tone {StatusTone::Neutral=>(MUTED,PANEL),StatusTone::Info=>(ACCENT,"#101d2b"),StatusTone::Success=>("#91d5b3","#10241c"),StatusTone::Warning=>("#e4bf87","#2a2115"),StatusTone::Danger=>("#f0a3ab","#2b171b")}
}
const MESSAGE_POPUP_LAYER:&str="message-popups";

pub(crate) fn message_popup_host()->El {
    rune::el().key("message-popup-host").pin(Some(0.),Some(0.),Some(0.),Some(0.))
        .overlay_target(MESSAGE_POPUP_LAYER)
}

pub(crate) use agent_chat_presentation::visual_core::{visual_text,tone_color};
fn md(src: &str, k:&Kit)->El {agent_chat_presentation::md::<State>(src,k)}
pub(super) fn user_excerpt(src:&str,k:&Kit)->El {md(src,k)}
fn chat_artifact_image(store:&crate::store::Store,chat:&str,artifact_id:&str)->Option<rune::Image>{
    if !agent_chat_presentation::dsl::valid_artifact_image_id(artifact_id){return None;}
    thread_local! {
        static PREVIEWS: std::cell::RefCell<std::collections::VecDeque<((String,String,String),rune::Image)>> =
            const {std::cell::RefCell::new(std::collections::VecDeque::new())};
    }
    let key=(store.instance_id().to_owned(),chat.to_owned(),artifact_id.to_owned());
    PREVIEWS.with_borrow_mut(|cache|{
        if let Some(at)=cache.iter().position(|(k,_)|k==&key){
            let entry=cache.remove(at)?;
            let image=entry.1.clone();
            cache.push_back(entry);
            return Some(image);
        }
        let bytes=store.chat_artifact_png(chat,artifact_id).ok()?;
        let image=crate::inline_image::attachment_preview(bytes);
        cache.push_back((key,image.clone()));
        if cache.len()>8{cache.pop_front();}
        Some(image)
    })
}
fn markdown_in_chat(src:&str,style:&MarkdownStyle,store:&crate::store::Store,chat:&str)->El{
    if !src.contains("artifact:"){return render_markdown(src,style);}
    let store=store.clone();
    let chat=chat.to_owned();
    agent_chat_presentation::render_markdown_with_images::<State>(src,style,move|source|{
        if let Some(id)=source.strip_prefix("artifact:"){chat_artifact_image(&store,&chat,id)}
        else{crate::inline_image::load(source)}
    })
}
fn render_markdown(src: &str, style:&MarkdownStyle)->El {agent_chat_presentation::render_markdown::<State>(src,style)}
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct Scope {
    pub message: i64,
    pub block: usize,
}
fn instance_row_prefix(dataset:&str,id:&str)->String{format!("@{dataset}/{}/",crate::collection::row_key(id))}
fn nested_row_prefix(parent:Option<&str>,dataset:&str,id:&str)->String{
    let row=instance_row_prefix(dataset,id);
    match parent{Some(parent)=>format!("{parent}{}",&row[1..]),None=>row}
}
fn instance_cell_key(prefix:&str,path:&str,name:&str)->String{
    let digest=ring::digest::digest(&ring::digest::SHA256,path.as_bytes());
    let mut key=String::with_capacity(prefix.len()+64+1+name.len());
    key.push_str(prefix);crate::collection::push_hex(&mut key,digest.as_ref());
    key.push('/');key.push_str(name);key
}
fn valid_instance_key(key:&str)->bool{
    let Some(key)=key.strip_prefix('@')else{return false;};
    let Some((head,name))=key.rsplit_once('/')else{return false;};
    let Some((rows,hash))=head.rsplit_once('/')else{return false;};
    let ident=|s:&str|!s.is_empty()&&s.len()<=48&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_');
    let hex=|s:&str|s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b));
    if hash.len()!=64||!hex(hash)||!ident(name){return false;}
    let mut parts=rows.split('/');let mut depth=0;
    while let Some(dataset)=parts.next(){
        let Some(id)=parts.next()else{return false;};depth+=1;
        if depth>3||!(ident(dataset)||dataset.strip_prefix('!').is_some_and(|s|s.len()==32&&hex(s)))||id.is_empty()||id.len()>160||id.len()%2!=0||!hex(id){return false;}
    }
    depth>0
}
fn instance_contains_row(key:&str,row_prefix:&str)->bool{
    if !valid_instance_key(key){return false;}
    let (head,_)=key[1..].rsplit_once('/').unwrap();
    let (rows,_)=head.rsplit_once('/').unwrap();
    let row=row_prefix.trim_start_matches('@').trim_end_matches('/');
    let mut parts=rows.split('/');
    while let (Some(dataset),Some(id))=(parts.next(),parts.next()){
        if row.split('/').eq([dataset,id]){return true;}
    }
    false
}
fn valid_instance_value(value:&RuntimeValue)->bool{value.valid(4096)}
#[derive(Default)]
pub struct VisualState {
    overrides: std::collections::HashMap<Scope, Vars>,
    collections: std::collections::HashMap<Scope, CollectionOverrides>,
    quizzes: std::collections::HashMap<(Scope, String), crate::choice_ui::QuizState>,
    edits: std::collections::HashMap<(Scope, String), TextEdit>,
    pub(crate) hover: std::collections::HashMap<(Scope, String), crate::visual_items::HoverSample>,
    dirty: std::collections::HashSet<i64>,
    open_code: std::collections::HashSet<(i64,usize,usize)>,
    pub(crate) graphics: crate::graphics::GraphicsState,
    pub(crate) workspace_toggles: std::collections::HashSet<(Scope,String)>,
    pub(crate) active_popup: Option<(Scope,String)>,
    pub(crate) comparison: Option<crate::image_comparison_ui::ComparisonView>,
    pub(crate) review_cache: std::cell::RefCell<crate::workspace_ui::ReviewCache>,
}
#[derive(serde::Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(deny_unknown_fields)]
struct VisualSnapshot {
    block:usize,
    vars:Vars,
    quizzes:std::collections::BTreeMap<String,crate::choice_ui::QuizState>,
    #[serde(default,skip_serializing_if="std::collections::BTreeMap::is_empty")]
    collections:CollectionOverrides,
    #[serde(default,skip_serializing_if="Vars::is_empty")]
    instance_vars:Vars,
}
#[cfg(test)]
impl VisualSnapshot {
    fn empty(block:usize)->Self{Self{block,vars:Default::default(),quizzes:Default::default(),collections:Default::default(),instance_vars:Default::default()}}
}
struct VisualMutation {
    vars: Vars,
    collections: CollectionOverrides,
    removed: Vec<String>,
}
/// Read only declared document bindings, choosing a validated override without
/// cloning either the name or its value. Event replay still owns its mutable map.
struct BoundEnvironment<'a>{defaults:&'a Vars,overrides:Option<&'a Vars>}
fn bound_ref<'a>(overrides:Option<&'a Vars>,key:&str,default:&'a RuntimeValue)->&'a RuntimeValue{
    overrides.and_then(|v|v.get(key)).filter(|v|default.same_kind(v)&&(!key.starts_with('@')||valid_instance_value(v))).unwrap_or(default)
}
impl VarRead for BoundEnvironment<'_>{
    fn get(&self,name:&str)->Option<&RuntimeValue>{self.defaults.get(name).map(|default|bound_ref(self.overrides,name,default))}
    fn visit(&self,f:&mut dyn FnMut(&str,&RuntimeValue)){
        for (name,default) in self.defaults{f(name,bound_ref(self.overrides,name,default));}
    }
}
impl VisualState {
    fn touch(&mut self,scope:Scope){self.dirty.insert(scope.message);}
    pub fn restore(&mut self,message:i64,payload:&str){
        if payload.len()>65536{return;}
        let Ok(rows)=serde_json::from_str::<Vec<VisualSnapshot>>(payload) else{return;};
        if rows.len()>64{return;}
        let collection_bytes=rows.iter().filter(|row|!row.collections.is_empty()).map(|row|serde_json::to_vec(&row.collections).map(|v|v.len()).unwrap_or(usize::MAX)).fold(0usize,usize::saturating_add);
        for row in rows {
            if row.block>=64||row.vars.len()>32||row.quizzes.len()>24{continue;}
            let scope=Scope{message,block:row.block};
            if row.vars.iter().any(|(k,v)|k.is_empty()||k.len()>48||!k.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'_')||!v.valid(4096)){continue;}
            let mut vars=row.vars;
            if row.instance_vars.len()<=64 && row.instance_vars.iter().all(|(k,v)|valid_instance_key(k)&&valid_instance_value(v)) {vars.extend(row.instance_vars);}
            self.overrides.insert(scope,vars);
            if collection_bytes<=crate::collection::MAX_STATE_BYTES && row.collections.len()<=6 && row.collections.iter().all(|(name,rows)|name.len()<=48&&rows.len()<=crate::collection::MAX_ROWS) && !row.collections.is_empty(){self.collections.insert(scope,row.collections);}
            for (path,state) in row.quizzes {if path.len()<=512&&state.answers.len()<=12&&state.answers.values().all(|v|v.len()<=8){self.quizzes.insert((scope,path),state);}}
        }
    }
    fn snapshot(&self,message:i64)->Result<String,String>{
        SnapshotView::new(self,message,None)?.encode()
    }
    pub fn flush(&mut self,store:&crate::store::Store)->Result<(),String>{
        let ids=self.dirty.iter().copied().collect::<Vec<_>>();
        for message in ids {let data=self.snapshot(message)?;store.save_visual(message,&data)?;self.dirty.remove(&message);}
        Ok(())
    }
    fn bound_value(&self,scope:Scope,key:&str,default:&RuntimeValue)->RuntimeValue{
        bound_ref(self.overrides.get(&scope),key,default).clone()
    }
    pub fn vars(&self, scope: Scope, defaults: &Vars) -> Vars {
        defaults.iter().map(|(key,value)|(key.clone(),self.bound_value(scope,key,value))).collect()
    }
    fn collection_snapshot<'a>(&'a self,scope:Scope,name:&str,spec:&'a CollectionSpec)->&'a RowSnapshot{
        self.collections.get(&scope).and_then(|c|c.get(name)).filter(|rows|rows.accepts(spec)).unwrap_or(&spec.rows)
    }
    #[cfg(test)]
    fn collection_rows<'a>(&'a self,scope:Scope,name:&str,spec:&'a CollectionSpec)->&'a [dsl::DataRow]{
        self.collection_snapshot(scope,name,spec)
    }
    fn dataset_snapshot<'a>(&'a self,scope:Scope,name:&str,dataset:&'a Dataset)->&'a RowSnapshot{
        match dataset {Dataset::Static(rows)=>rows,Dataset::Reactive(spec)=>self.collection_snapshot(scope,name,spec)}
    }
    fn dataset_rows<'a>(&'a self,scope:Scope,name:&str,dataset:&'a Dataset)->&'a [dsl::DataRow]{
        self.dataset_snapshot(scope,name,dataset)
    }
    fn expression_datasets(&self,scope:Scope,datasets:&Datasets,reads:Option<&std::collections::BTreeSet<String>>,vars:&mut Vars){
        let Some(reads)=reads else{return;};
        for name in reads {
            let dataset=&datasets[name];
            if let Ok(value)=dataset.project_snapshot(self.dataset_snapshot(scope,name,dataset)){
                vars.insert(name.clone(),value);
            }
        }
    }
    fn resolve_rows(&self,scope:Scope,source:&crate::collection::RowSource,datasets:&dsl::Datasets,vars:&dyn VarRead)->Result<RowSnapshot,String>{
        use crate::collection::RowSource;
        match source {
            RowSource::Dataset(name)=>Ok(self.dataset_snapshot(scope,name,datasets.get(name).ok_or("Unknown dataset")?).clone()),
            RowSource::Expression(source)=>source.evaluate(vars),
        }
    }
    #[cfg(test)]
    fn edit_collection(&mut self,scope:Scope,name:&str,spec:&CollectionSpec,edit:&ResolvedEdit)->Result<(),String>{
        let datasets=Datasets::from([(name.into(),Dataset::Reactive(std::sync::Arc::new(spec.clone())))]);
        self.commit_mutation(scope,Vars::new(),&datasets,&[(name.into(),edit.clone())])
    }
    fn stage_mutation(&self,scope:Scope,values:Vars,datasets:&Datasets,edits:&[(String,ResolvedEdit)])->Result<VisualMutation,String>{
        if values.iter().any(|(key,value)|!valid_instance_value(value)||(key.starts_with('@')&&!valid_instance_key(key))){return Err("Invalid local state value".into());}
        let mut vars=self.overrides.get(&scope).cloned().unwrap_or_default();
        let empty_collections=CollectionOverrides::new();
        let (collections,removed)=crate::collection::stage_edits(self.collections.get(&scope).unwrap_or(&empty_collections),datasets,edits)?;
        let removed=removed.into_iter().map(|(name,id)|instance_row_prefix(&name,&id)).collect::<Vec<_>>();
        let removed_key=|key:&str|removed.iter().any(|prefix|instance_contains_row(key,prefix));
        if values.keys().any(|key|removed_key(key)){return Err("Transaction writes local state of a removed row".into());}
        vars.retain(|key,_|!removed_key(key));
        vars.extend(values);
        Ok(VisualMutation{vars,collections,removed})
    }
    fn commit_mutation(&mut self,scope:Scope,values:Vars,datasets:&Datasets,edits:&[(String,ResolvedEdit)])->Result<(),String>{
        if values.is_empty()&&edits.is_empty(){return Ok(());}
        let changed_keys=values.keys().cloned().collect::<std::collections::BTreeSet<_>>();
        let mutation=self.stage_mutation(scope,values,datasets,edits)?;
        SnapshotView::new(self,scope.message,Some((scope,&mutation.vars,&mutation.collections)))?.validate()?;
        if mutation.vars.is_empty(){self.overrides.remove(&scope);}else{self.overrides.insert(scope,mutation.vars);}
        if mutation.collections.is_empty(){self.collections.remove(&scope);}else{self.collections.insert(scope,mutation.collections);}
        self.edits.retain(|(sc,key),_|*sc!=scope||(!changed_keys.contains(key)&&!mutation.removed.iter().any(|prefix|instance_contains_row(key,prefix))));
        self.touch(scope);
        Ok(())
    }
    fn instance_values(&self,scope:Scope,prefix:&str,path:&str,locals:&Vars)->(Vars,BTreeMap<String,String>){
        let mut bindings=BTreeMap::new();let mut values=Vars::new();
        for (name,default) in locals{let key=instance_cell_key(prefix,path,name);
            let value=self.bound_value(scope,&key,default);
            bindings.insert(name.clone(),key);values.insert(name.clone(),value);
        }(values,bindings)
    }
    fn checked_batch(&mut self,scope:Scope,values:Vars)->Result<(),String>{
        self.commit_mutation(scope,values,&Datasets::new(),&[])
    }
    #[cfg(test)]
    pub(crate) fn set(&mut self, scope: Scope, key: String, value: RuntimeValue) {
        self.touch(scope);
        self.edits.remove(&(scope, key.clone()));
        self.overrides.entry(scope).or_default().insert(key, value);
    }
    fn reset(&mut self, scope: Scope) {
        self.touch(scope);
        self.overrides.remove(&scope);
        self.collections.remove(&scope);
        self.quizzes.retain(|(sc, _), _| *sc != scope);
        self.edits.retain(|(sc, _), _| *sc != scope);
        self.hover.retain(|(sc, _), _| *sc != scope);
        self.graphics.reset(scope);
        self.workspace_toggles.retain(|(sc,_)|*sc!=scope);
        self.review_cache.get_mut().reset(scope);
        if self.active_popup.as_ref().is_some_and(|(sc,_)|*sc==scope){self.active_popup=None;}
    }
    pub fn prune(&mut self, live: &std::collections::HashSet<i64>) {
        self.overrides.retain(|s, _| live.contains(&s.message));
        self.collections.retain(|s, _| live.contains(&s.message));
        self.quizzes.retain(|(sc, _), _| live.contains(&sc.message));
        self.edits.retain(|(s, _), _| live.contains(&s.message));
        self.hover.retain(|(s, _), _| live.contains(&s.message));
        self.graphics.prune(live);
        self.open_code.retain(|(m,_,_)| live.contains(m));
        self.workspace_toggles.retain(|(sc,_)|live.contains(&sc.message));
        self.review_cache.get_mut().retain(live);
        if self.active_popup.as_ref().is_some_and(|(sc,_)|!live.contains(&sc.message)){self.active_popup=None;}
        if self.comparison.as_ref().is_some_and(|v|!live.contains(&v.scope.message)){self.comparison=None;}
    }
}
#[derive(Clone)]
enum Segment {
    Markdown(String),
    Visual(Result<CompiledVisual, String>, String, usize),
    Code(Vec<CodeFile>),
    StoredDiff(Result<(String,std::rc::Rc<crate::workspace_model::ReviewManifest>),String>,usize),
}
#[derive(Clone)]
struct CompiledVisual { defaults:Rc<Vars>, render_plan: crate::render_plan::RenderPlan, plan: crate::data_ui::DerivedPlan, cache: Rc<std::cell::RefCell<crate::data_ui::DerivedCache>>, lexical_cache: Rc<std::cell::RefCell<crate::data_ui::ScopedDerivedCache>> }
impl CompiledVisual {
    fn parse(source: &str) -> Result<Self,String> {
        let root=dsl::parse(source)?;
        let plan=match &root {Node::Document{state,derived,datasets,..} => crate::data_ui::DerivedPlan::compile_in(crate::data_ui::document_names(state,datasets)?,derived)?,_=>Default::default()};
        let defaults=Rc::new(match &root{Node::Document{state,..}=>state.clone(),_=>Vars::new()});
        let budget=std::sync::Arc::new(crate::cache_budget::CacheBudget::child(2*1024*1024,crate::cache_budget::global()));
        Ok(Self{defaults,render_plan:crate::render_plan::RenderPlan::new(root),plan,cache:Rc::new(std::cell::RefCell::new(crate::data_ui::DerivedCache::retained(budget.clone()))),lexical_cache:Rc::new(std::cell::RefCell::new(crate::data_ui::ScopedDerivedCache::retained(budget)))})
    }
}
#[derive(Clone)]
pub struct Presentation {
    segments: Vec<Segment>,
    generation: u64,
    retained: Vec<bool>,
}
// Async resources and external layout effects are never hidden behind a static memo.
fn static_markdown(src:&str)->bool {
    !rune_kit::math::may_have_math(src) && !src.contains("![") && !src.contains('<') && !src.contains("mermaid")
}
fn static_segment(segment:&Segment)->bool {
    match segment {
        Segment::Markdown(src)=>static_markdown(src),
        Segment::Code(files) if files.len()==1 && files[0].name.is_none()=>{
            let fence=code_fence(&files[0]);
            !rune_kit::math::may_have_math(&fence) && !fence.contains("mermaid")
        },
        _=>false,
    }
}

impl Presentation {
    #[cfg(feature="rune-native-history")]
    pub(crate) fn supports_window_selection(&self)->bool {
        !self.segments.is_empty() && self.segments.iter().all(|seg|matches!(seg,Segment::Markdown(src) if static_markdown(src)))
    }
    pub fn parse(src: &str) -> Self {
        let parts=agent_chat_presentation::compile(src,CompiledVisual::parse);
        let unified=parts.iter().all(|p|match p{CompiledPart::Markdown(_)=>true,CompiledPart::Code(files)=>files.len()==1&&files[0].name.is_none(),_=>false});
        let segments:Vec<Segment>=if unified && !src.trim().is_empty(){vec![Segment::Markdown(src.to_owned())]}else{parts.into_iter().map(|p|match p {
            CompiledPart::Markdown(s)=>Segment::Markdown(s),
            CompiledPart::Code(files)=>Segment::Code(files),
            CompiledPart::Visual{result,source,legacy_block}=>Segment::Visual(result,source,legacy_block),
        }).collect()};
        static NEXT:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(1);
        let generation=NEXT.fetch_add(1,std::sync::atomic::Ordering::Relaxed);
        let retained=segments.iter().map(static_segment).collect();
        Self { segments,generation,retained }
    }
    pub fn has_stored_diff(&self)->bool { self.segments.iter().any(|s|matches!(s,Segment::StoredDiff(..))) }
    pub fn parse_for_message(src:&str,message:i64,store:&crate::store::Store)->Self {
        let mut p=Self::parse(src);
        for seg in &mut p.segments {
            if let Segment::Visual(Ok(compiled),_,block)=seg {
                if let Node::DiffRef{snapshot_id}=compiled.render_plan.root() {
                    let loaded=store.message_diff_manifest(message,snapshot_id).map(|manifest|(snapshot_id.clone(),std::rc::Rc::new(manifest)));
                    *seg=Segment::StoredDiff(loaded,*block);
                }
            }
        }p
    }
    #[cfg(test)]
    pub fn render(&self, message: i64, s: &State, k: &Kit, agent: &str) -> El {
        self.render_inner(message,s,k,agent,false)
    }
    /// Chat uses the fixed Agent Chat palette; Rune joins its window environment to memo versions.
    /// The cached closures capture only immutable source. Link callbacks resolve against current State.
    pub(crate) fn render_chat(&self,message:i64,s:&State,k:&Kit,agent:&str)->El {
        self.render_inner(message,s,k,agent,true)
    }
    pub(crate) fn render_long_user(&self,message:i64,s:&State,k:&Kit,agent:&str,src:&str)->El {
        #[cfg(test)]
        if std::env::var_os("AGENT_CHAT_MARKDOWN_FLAT").is_some(){return self.render_chat(message,s,k,agent);}
        // Never reinterpret named file stacks, Rich UI, or persisted snapshots as Markdown.
        if src.len()<4096 || src.contains("![") || src.contains("mermaid")
            || rune_kit::math::may_have_math(src) || !self.segments.iter().all(|seg|match seg{
            Segment::Markdown(_)=>true,
            Segment::Code(files)=>files.len()==1 && files[0].name.is_none(),
            _=>false,
        }) { return self.render_chat(message,s,k,agent); }
        let store=s.artifact_store().clone();
        let chat=agent.to_owned();
        rune::memo(format!("message-{message}-user-window"),self.generation,||{
            col().w_full().child(agent_chat_presentation::render_markdown_flow::<State>(src,&prepare_markdown_style(k),move|source|{
                if let Some(id)=source.strip_prefix("artifact:"){chat_artifact_image(&store,&chat,id)}
                else{crate::inline_image::load(source)}
            },true))
        })
    }

    fn render_inner(&self,message:i64,s:&State,k:&Kit,agent:&str,retain:bool)->El {
        // A single Markdown document already owns a native source-aware selection.
        // Mixed prose/rich content and file stacks share a message-level flow;
        // section boundaries change styling, not pointer ownership.
        let mixed=!matches!(self.segments.as_slice(),[Segment::Markdown(_)]);
        col().selection_group(mixed)
            .w_full()
            .gap(12.)
            .children(self.segments.iter().enumerate().map(|(i, seg)| {
                if retain && self.retained[i] {
                    let key=format!("message-{message}-static-{i}");
                    return rune::memo(key,self.generation,||{
                        #[cfg(test)] record_item_build(&format!("message-{message}-static-{i}"));
                        match seg {
                            Segment::Markdown(src)=>col().w_full().child(md(src,k).selection_group(!mixed)),
                            Segment::Code(files)=>code_stack(files,message,i,s,k).selection_group(false),
                            _=>unreachable!("static segment classification"),
                        }
                    });
                }
                match seg {
                    Segment::Markdown(src) => col()
                        .key(format!("markdown-{i}"))
                        .w_full()
                        .child(markdown_in_chat(src,&prepare_markdown_style(k),s.artifact_store(),agent).selection_group(!mixed)),
                    Segment::Code(files)=>code_stack(files,message,i,s,k).selection_group(false),
                    Segment::StoredDiff(Ok((snapshot_id,manifest)),block)=>{
                        let scope=Scope{message,block:*block};
                        crate::workspace_ui::stored_diff(manifest,snapshot_id,scope,&format!("v-{message}-{block}-root"),s).unwrap_or_else(|e|label(e,12.,500.,"#e0ad98"))
                    },
                    Segment::StoredDiff(Err(e),_)=>label(format!("Diff snapshot: {e}"),12.,500.,"#e0ad98"),
                    Segment::Visual(Ok(compiled), _, legacy_block) => {
                        let node=compiled.render_plan.root();
                        let defaults=&compiled.defaults;
                        let scope = Scope { message, block: *legacy_block };
                        let base=BoundEnvironment{defaults,overrides:s.visual.overrides.get(&scope)};
                        let empty = Datasets::new();
                        let empty_defs=BTreeMap::new();
                        let mut projections=Vars::new();
                        let (datasets,definitions)=match node {
                            Node::Document { derived,datasets,dataset_reads,.. } => {
                                s.visual.expression_datasets(scope,datasets,dataset_reads.get(),&mut projections);
                                (datasets,derived)
                            },
                            _ => (&empty,&empty_defs),
                        };
                        let projected=Overlay{parent:&base,local:&projections};
                        let output=compiled.cache.borrow_mut().evaluate_layer(&projected,&compiled.plan);
                        let vars=crate::data_ui::DerivedEnvironment{parent:&projected,values:&output.values,definitions};
                        let bindings=Rc::new(BTreeMap::new());
                        let lexical=LexicalPath::default();
                        let visual_kit=crate::visual_style::controls(k);
                        compiled.lexical_cache.borrow_mut().begin();
                        let preview_budget=std::cell::OnceCell::new();
                        let markdown_style=std::cell::OnceCell::new();
                        let ctx = Render {
                            preview_budget:&preview_budget,
                            markdown_style:&markdown_style,
                            lexical_cache:&compiled.lexical_cache,
                            form_report:None,
                            feedback:None,
                            bindings:&bindings,
                            instance_row:None,
                            lexical:&lexical,
                            scope,
                            vars: &vars,
                            defaults,
                            datasets,
                            plan: &compiled.render_plan,
                            derived_plan:&compiled.plan,
                            state: s,
                            k:&visual_kit,
                            agent,
                        };
                        let body=ctx.node(node,"root");
                        compiled.lexical_cache.borrow_mut().finish();
                        col()
                            .key(format!("visual-{i}"))
                            .w_full()
                            .child(body)
                            .children(output.errors.iter().cloned().map(|e| ctx.error(e)))
                    }
                    Segment::Visual(Err(e), src, _) => col()
                        .key(format!("invalid-{i}"))
                        .w_full()
                        .gap(5.)
                        .child(label(format!("Visual block: {e}"), 12., 500., "#e0ad98"))
                        .child(md(&code_fence(&CodeFile{language:"json".into(),name:None,source:src.clone()}), k).selection_group(false)),
                }
            }))
    }
}
fn code_stack(files:&[CodeFile],message:i64,block:usize,s:&State,k:&Kit)->El {
    agent_chat_presentation::code_stack(files,message,block,s,k)
}
#[cfg(test)]
thread_local!{
    static RENDER_BUILDS:std::cell::RefCell<std::collections::BTreeMap<String,usize>>=Default::default();
    static RECORD_ITEM_BUILDS:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};
    static ITEM_MEMO_ENABLED:std::cell::Cell<bool>=const{std::cell::Cell::new(true)};
}
#[cfg(test)]
fn record_item_build(key:&str){RECORD_ITEM_BUILDS.with(|enabled|{if enabled.get(){RENDER_BUILDS.with(|counts|*counts.borrow_mut().entry(key.to_owned()).or_default()+=1);}});}
#[inline]
fn item_memo_enabled()->bool{
    #[cfg(test)] {return ITEM_MEMO_ENABLED.with(std::cell::Cell::get);}
    #[cfg(not(test))] {true}
}
#[cfg(test)]
pub(crate) fn render_build_counts()->std::collections::BTreeMap<String,usize>{RENDER_BUILDS.with(|counts|counts.borrow().clone())}
#[cfg(test)]
pub(crate) fn reset_render_build_counts(){RENDER_BUILDS.with(|counts|counts.borrow_mut().clear());}
pub(crate) fn apply_visual_updates(s:&mut State,scope:Scope,values:Vars){
    if let Err(error)=s.visual.checked_batch(scope,values){s.visual_error(error);}
}
pub(crate) fn apply_visual_value(s:&mut State,scope:Scope,key:String,value:RuntimeValue){
    apply_visual_updates(s,scope,Vars::from([(key,value)]));
}
#[derive(Clone)]
struct ControlEvent {
    scope:Scope,
    variable:String,
    target:String,
    extra:Option<std::rc::Rc<ControlEventContext>>,
}
#[derive(Clone)]
enum LexicalFrame {
    Row {source:crate::collection::RowSource,id:String,prefix:String,filter:Option<Expr>},
    Derived {plan:crate::data_ui::DerivedPlan},
    Guard {condition:Expr,expected:bool},
    ValueGuard {var:String,expected:RuntimeValue},
    PopupGuard {path:String},
}
#[derive(Clone,Default)]
struct LexicalPath(Option<Rc<LexicalLink>>);
struct LexicalLink { parent: LexicalPath, frame: LexicalFrame }
impl LexicalPath {
    fn push(&mut self,frame:LexicalFrame){
        self.0=Some(Rc::new(LexicalLink{parent:self.clone(),frame}));
    }
    fn is_empty(&self)->bool{self.0.is_none()}
    fn try_visit(&self,f:&mut impl FnMut(&LexicalFrame)->Result<(),String>)->Result<(),String>{
        if let Some(link)=&self.0 {link.parent.try_visit(f)?;f(&link.frame)?;}
        Ok(())
    }
}
#[cfg(test)]
impl From<Vec<LexicalFrame>> for LexicalPath {
    fn from(frames:Vec<LexicalFrame>)->Self{let mut path=Self::default();for frame in frames{path.push(frame);}path}
}
pub(crate) struct ControlEventContext {
    pub(crate) defaults:Rc<Vars>,
    bindings:Rc<BTreeMap<String,String>>,
    lexical:LexicalPath,
    handler:dsl::ChangeHandler,
    plan:crate::render_plan::RenderPlan,
    derived_plan:crate::data_ui::DerivedPlan,
}
impl ControlEventContext {
    pub(crate) fn current(&self,s:&State,scope:Scope)->Result<Vars,String>{
        let mut vars=self.defaults.iter().map(|(name,default)|{
            let key=self.bindings.get(name).unwrap_or(name);
            (name.clone(),s.visual.bound_value(scope,key,default))
        }).collect::<Vars>();
        let empty=Datasets::new();
        let datasets=if let Node::Document{datasets,dataset_reads,..}=self.plan.root(){
            s.visual.expression_datasets(scope,datasets,dataset_reads.get(),&mut vars);
            vars=crate::data_ui::DerivedCache::default().evaluate(vars,&self.derived_plan).0;
            datasets
        }else{&empty};
        self.lexical.try_visit(&mut |frame| {
            match frame {
                LexicalFrame::Row{source,id,prefix,filter}=>{
                    let rows=s.visual.resolve_rows(scope,source,datasets,&vars)?;
                    let row=rows.iter().find(|row|row.id==*id).ok_or("Event row no longer exists")?;
                    crate::data_ui::bind_row(&mut vars,row,prefix);
                    if let Some(filter)=filter {if filter.eval(&vars)?.boolean()!=Some(true){return Err("Event row is no longer visible".into());}}
                },
                LexicalFrame::Derived{plan}=>{vars=crate::data_ui::DerivedCache::default().evaluate(std::mem::take(&mut vars),plan).0;},
                LexicalFrame::Guard{condition,expected}=>{if condition.eval(&vars)?.boolean()!=Some(*expected){return Err("Event control is no longer visible or enabled".into());}},
                LexicalFrame::ValueGuard{var,expected}=>{if vars.get(var)!=Some(expected){return Err("Event control is no longer visible".into());}},
                LexicalFrame::PopupGuard{path}=>{if !s.visual.active_popup.as_ref().is_some_and(|(current_scope,current_path)|*current_scope==scope&&current_path==path){return Err("Event popover is no longer open".into());}},
            }
            Ok(())
        })?;
        Ok(vars)
    }
    fn resolve_mutation(&self,vars:&dyn VarRead)->Result<(Vars,Vec<(String,ResolvedEdit)>),String>{
        let (values,edits)=crate::data_ui::resolve_mutation(&self.defaults,vars,&self.handler.values,&self.handler.edits)?;
        Ok((self.targets(values),edits))
    }
    pub(crate) fn commit_resolved(&self,s:&mut State,scope:Scope,values:Vars,edits:&[(String,ResolvedEdit)])->Result<(),String>{
        let empty=Datasets::new();
        let datasets=match self.plan.root(){Node::Document{datasets,..}=>datasets,_=>&empty};
        s.visual.commit_mutation(scope,self.targets(values),datasets,edits)
    }
    pub(crate) fn targets(&self,updates:Vars)->Vars{
        updates.into_iter().map(|(name,value)|(self.bindings.get(&name).cloned().unwrap_or(name),value)).collect()
    }
    fn commit_control(&self,s:&mut State,scope:Scope,vars:&Vars,var:&str,value:RuntimeValue)->Result<(),String>{
        if vars.get(var)==Some(&value){return Ok(());}
        let (updates,edits)=crate::data_ui::resolve_control_mutation(&self.defaults,vars,var,value,&self.handler)?;
        self.commit_resolved(s,scope,updates,&edits)
    }
}
struct TableEvent {
    scope:Scope,
    context:ControlEventContext,
    source:crate::collection::RowSource,
    columns:Vec<dsl::DataColumn>,
    query:Option<String>,
    sort:Option<String>,
    selection:Option<String>,
}
impl TableEvent {
    fn sort(&self,s:&mut State,field:&str)->Result<(),String>{
        if !self.columns.iter().any(|c|c.field==field){return Err("Unknown table sort column".into());}
        let var=self.sort.as_deref().ok_or("Missing sort binding")?;
        let vars=self.context.current(s,self.scope)?;
        let current=vars.get(var).ok_or("Missing sort state")?.display();
        self.context.commit_control(s,self.scope,&vars,var,RuntimeValue::Text(crate::data_ui::next_sort(&current,field)))
    }
    fn select(&self,s:&mut State,id:&str)->Result<(),String>{
        let var=self.selection.as_deref().ok_or("Missing selection binding")?;
        let vars=self.context.current(s,self.scope)?;
        let empty=Datasets::new();
        let datasets=match self.context.plan.root(){Node::Document{datasets,..}=>datasets,_=>&empty};
        let rows=s.visual.resolve_rows(self.scope,&self.source,datasets,&vars)?;
        let get=|v:&Option<String>|v.as_ref().and_then(|v|vars.get(v)).map(RuntimeValue::display).unwrap_or_default();
        if !crate::data_ui::table_row_visible(&rows,&self.columns,&get(&self.query),id){return Err("Table row is no longer visible".into());}
        self.context.commit_control(s,self.scope,&vars,var,RuntimeValue::Text(id.to_owned()))
    }
}
struct FormEvent {
    scope:Scope,
    context:ControlEventContext,
    title:dsl::TextProp,
    fields:Vec<dsl::Field>,
    preview:Option<dsl::FormProjection>,
}
impl FormEvent {
    fn checked_payload(&self,s:&State)->Result<String,String>{
        let vars=self.context.current(s,self.scope)?;
        let projection=dsl::form_projection(&self.fields,&vars,&self.title.resolve(&vars)?)?;
        if self.preview.as_ref()!=Some(&projection){return Err("Form changed; review the new preview and submit again".into());}
        Ok(projection.payload)
    }
}
#[derive(Clone)]
struct ChoiceEvent {
    control: ControlEvent,
    options: std::rc::Rc<dsl::ChoiceList>,
    max: usize,
}
impl ChoiceEvent {
    fn commit(&self,s:&mut State,value:&str)->Result<(),String>{
        self.control.commit_guarded(s,RuntimeValue::Text(value.to_owned()),|vars|{
            crate::visual_items::ChoiceProjection::resolve(&self.options,vars,self.max,value)?.require_available(value)
        })
    }
    fn fire(&self,s:&mut State,value:&str){
        if let Err(error)=self.commit(s,value){s.visual_error(error);}
    }
}
#[derive(Clone)]
struct SliderEvent {
    control:ControlEvent,
    props:std::rc::Rc<[Expr;3]>,
    rendered:crate::numeric_prop::SliderRange,
}
impl SliderEvent {
    fn commit(&self,s:&mut State,native:f32)->Result<(),String>{
        let value=self.rendered.from_native(native)?;
        self.control.commit_guarded(s,RuntimeValue::Num(value),|vars|{
            let [min,max,step]=self.props.as_ref();
            let current=crate::numeric_prop::SliderRange::resolve(min,max,step,vars)?;
            if current!=self.rendered {return Err("Slider range changed; start a new gesture".into());}
            if !current.contains(value){return Err("Slider value outside current range".into());}
            Ok(())
        })
    }
    fn fire(&self,s:&mut State,native:f32){if let Err(error)=self.commit(s,native){s.visual_error(error);}}
}
impl ControlEvent {
    fn commit(&self,s:&mut State,value:RuntimeValue)->Result<(),String>{
        self.commit_guarded(s,value,|_|Ok(()))
    }
    fn commit_guarded(&self,s:&mut State,value:RuntimeValue,guard:impl FnOnce(&Vars)->Result<(),String>)->Result<(),String>{
        match &self.extra {
            Some(ctx)=>{
                let vars=ctx.current(s,self.scope)?;
                guard(&vars)?;
                ctx.commit_control(s,self.scope,&vars,&self.variable,value)
            },
            None=>{guard(&Vars::new())?;s.visual.checked_batch(self.scope,Vars::from([(self.target.clone(),value)]))},
        }
    }
    fn fire(&self,s:&mut State,value:RuntimeValue){
        if let Err(error)=self.commit(s,value){s.visual_error(error);}
    }
    fn commit_text_edit(&self,s:&mut State,default:&str){
        let key=(self.scope,self.target.clone());
        let Some(mut edit)=s.visual.edits.remove(&key) else{return;};
        let RuntimeValue::Text(previous)=s.visual.bound_value(self.scope,&self.target,&RuntimeValue::Text(default.to_owned())) else{unreachable!()};
        if edit.text==previous {s.visual.edits.insert(key,edit);return;}
        let result=if edit.text.len()>1024 {Err("Input text byte limit exceeded".into())} else {self.commit(s,RuntimeValue::Text(edit.text.clone()))};
        match result {
            Ok(())=>{s.visual.edits.insert(key,edit);},
            Err(error)=>{
                let (anchor,focus)=(edit.anchor,edit.focus);
                edit.replace_text(previous);
                edit.set_selection(anchor,focus);
                s.visual.edits.insert(key,edit);
                s.visual_error(error);
            },
        }
    }
}
struct Render<'a, 'state> {
    markdown_style: &'a std::cell::OnceCell<MarkdownStyle>,
    preview_budget: &'a std::cell::OnceCell<Result<PreviewBudget<'state>,String>>,
    lexical_cache: &'a std::cell::RefCell<crate::data_ui::ScopedDerivedCache>,
    form_report: Option<&'a dsl::FormReport>,
    feedback: Option<&'a [String]>,
    bindings: &'a Rc<BTreeMap<String,String>>,
    instance_row: Option<&'a str>,
    lexical: &'a LexicalPath,
    scope: Scope,
    vars: &'a dyn VarRead,
    defaults: &'a Rc<Vars>,
    datasets: &'a Datasets,
    plan: &'a crate::render_plan::RenderPlan,
    derived_plan:&'a crate::data_ui::DerivedPlan,
    state: &'state State,
    k: &'a Kit,
    agent: &'a str,
}
impl Render<'_, '_> {
    fn markdown(&self, src: &str) -> El {
        // JSX Markdown can be interpolated from mutable state. Only the typed
        // ArtifactImage node may reference a chat artifact in a JSX document.
        render_markdown(src, self.markdown_style.get_or_init(|| prepare_markdown_style(self.k))).selection_group(false)
    }
    fn binding(&self,name:&str)->String{self.bindings.get(name).cloned().unwrap_or_else(||name.to_owned())}
    fn event_context(&self,handler:&dsl::ChangeHandler)->ControlEventContext{
        ControlEventContext{defaults:self.defaults.clone(),bindings:self.bindings.clone(),lexical:self.lexical.clone(),handler:handler.clone(),plan:self.plan.clone(),derived_plan:self.derived_plan.clone()}
    }
    fn control_event(&self,var:&str,handler:&dsl::ChangeHandler)->ControlEvent{
        let extra=(!handler.is_empty()||!self.lexical.is_empty()).then(||std::rc::Rc::new(self.event_context(handler)));
        ControlEvent{scope:self.scope,variable:var.to_owned(),target:self.binding(var),extra}
    }
    fn choice_control(&self,var:&str,caption:&dsl::TextProp,options:&dsl::ChoiceList,handler:&dsl::ChangeHandler,key:&str,radio:bool)->Result<El,String>{
        let Some(RuntimeValue::Text(value))=self.vars.get(var) else{return Err("Choice requires text state".into());};
        let max=if radio{8}else{6};
        let projection=crate::visual_items::ChoiceProjection::resolve(options,self.vars,max,value)?;
        let caption=self.prop(caption)?;
        let mut root=col().w_full().gap(8.).child(label(&caption,12.,550.,INK));
        if projection.items.is_empty(){return Ok(root.child(label("No options available",12.,400.,MUTED)));}
        let event=ChoiceEvent{control:ControlEvent{scope:self.scope,variable:var.to_owned(),target:self.binding(var),extra:Some(std::rc::Rc::new(self.event_context(handler)))},options:std::rc::Rc::new(options.clone()),max};
        if projection.selected.is_none(){
            root=root.child(label(if value.is_empty(){"Choose an option"}else{"Selected option is unavailable. Choose another option."},11.,400.,MUTED));
        }
        if radio {
            for (i,o) in projection.items.into_iter().enumerate(){
                let event=event.clone();let val=o.value;
                let mut item=rune_kit::RadioItem::new(o.label,projection.selected==Some(i));
                if !o.description.is_empty(){item=item.description(o.description);}
                root=root.child(item.on_select({let val=val.clone();move |s:&mut State|event.fire(s,&val)}).build(self.k).key(format!("{key}-option-{}",crate::collection::row_key(&val))));
            }
        }else{
            let labels=projection.items.iter().map(|o|o.label.as_str()).collect::<Vec<_>>();
            let mut segments=SegmentedControl::new(&labels,projection.selected).width(None).label(caption);
            for (i,o) in projection.items.iter().enumerate(){
                segments=segments.segment_key(i,format!("option-{}",crate::collection::row_key(&o.value))).help(i,if o.description.is_empty(){o.label.clone()}else{o.description.clone()});
            }
            let values=projection.items.into_iter().map(|o|o.value).collect::<Vec<_>>();
            root=root.child(segments.on_pick(move |s:&mut State,i,_|{if let Some(value)=values.get(i){event.fire(s,value);}}).build(self.k));
        }
        Ok(root)
    }
    fn value(&self, e: &Expr) -> Result<RuntimeValue, String> {
        e.eval(self.vars)
    }
    fn number(&self, e: &Expr) -> Result<f32, String> {
        self.value(e)?
            .num()
            .map(|x| x as f32)
            .filter(|x| x.is_finite())
            .ok_or_else(|| "Expected number".into())
    }
    fn string(&self, s: &str) -> String {
        dsl::interpolate(s, self.vars)
    }
    fn prop(&self,p:&dsl::TextProp)->Result<String,String>{p.resolve(self.vars)}
    fn error(&self, e: impl Into<String>) -> El {
        label(e, 12., 500., "#e0ad98")
    }
    fn panel(&self)->El {agent_chat_presentation::visual_core::panel()}
    fn guarded_children(&self,ns:&[Node],path:&str,guard:LexicalFrame)->Vec<El>{
        let mut lexical=self.lexical.clone();
        lexical.push(guard);
        Render{lexical:&lexical,..*self}.children(ns,path)
    }
    fn children(&self, ns: &[Node], path: &str) -> Vec<El> {
        let is_math=|i:usize| matches!(ns.get(i),Some(Node::Math{..}));
        ns.iter()
            .enumerate()
            .map(|(i, n)| {
                let mut child=self.node(n, &format!("{path}-{i}"));
                if is_math(i) {
                    // About a line and a half of visible separation with the
                    // normal document gap. Adjacent equations share one inset.
                    child=child.pt(if i>0&&is_math(i-1){0.}else{8.})
                        .pb(if is_math(i+1){0.}else{8.});
                }
                child
            })
            .collect()
    }
    fn node(&self, n: &Node, path: &str) -> El { self.node_in(n,path,false) }
    fn node_in(&self,n:&Node,path:&str,box_row_child:bool)->El {
        let version=self.plan.version_with_rows(n,path,self.vars,|name|self.datasets.get(name).map(|dataset|self.state.visual.dataset_snapshot(self.scope,name,dataset).identity()));
        let identity=if version.is_some(){format!("visual-{}-{}-{path}",self.scope.message,self.scope.block)}else{path.to_owned()};
        let build=||{
            #[cfg(test)] RENDER_BUILDS.with(|counts|*counts.borrow_mut().entry(path.to_owned()).or_default()+=1);
            let style=match n {Node::Box{style,..}|Node::Repeat{style:Some(style),..}=>Some(style),_=>None};
            let resolved=match style.map(|style|style.resolve(self.vars)).transpose(){Ok(v)=>v,Err(e)=>{
                let root=col().key(identity.clone()).min_w(0.).child(self.error(e));
                return if box_row_child {root.w(0.).grow(1.)} else {root.w_full()};
            }};
            let body=self.try_node(n,path,resolved.as_ref()).unwrap_or_else(|e|self.error(e));
            let root=col().key(identity.clone()).min_w(0.).child(body);
            let root=if let Some(style)=&resolved {crate::layout_ui::size(root,style)} else if matches!(n, Node::Button { .. } | Node::Badge { .. }) { root.w_fit() } else { root.w_full() };
            if !box_row_child { return root; }
            if let (Node::Box{style,..},Some(resolved))=(n,&resolved) {
                if let Some(f)=resolved.flex {root.w(0.).grow(f)}
                else if style.width.is_none()&&style.width_px.is_none(){root.w(0.).grow(1.)}else{root}
            } else {root.w_fit().shrink()}
        };
        if let Some(version)=version{rune::memo(identity.clone(),(version,box_row_child),build)}else{build()}
    }
    fn option_card(&self, option: &crate::choice_ui::OptionCard, key: String, selected: bool, multiple: bool, disabled: bool, feedback: Option<bool>) -> El {
        let border = match feedback { Some(true) => "#68b692", Some(false) => "#c77982", None if selected => ACCENT, _ => crate::visual_style::EDGE };
        let fill = match feedback { Some(true) => crate::visual_style::SUCCESS_SOFT, Some(false) => crate::visual_style::DANGER_SOFT, None if selected => crate::visual_style::SELECTED, _ => crate::visual_style::SURFACE };
        let indicator = match feedback { Some(true) => "✓", Some(false) => "×", None if multiple && selected => "✓", None if selected => "●", None => "" };
        let marker = col().w(21.).h(21.).items_center().justify_center().radius(if multiple { 6. } else { 11. }).border(1., c(border)).shrink().child(label(indicator, 13., 650., border));
        let mut card = col().key(key).w_full().min_w(0.).padding(12.).gap(9.).radius(12.).border(1., c(border)).fill(c(fill));
        if let Some(source) = &option.image {
            match crate::inline_image::load(source) {
                Some(image) if image.error().is_none() => {card=card.child(col().w_full().h(104.).radius(8.).fill(c(BG)).pixels_fit(image.pixels(),rune::SurfaceFit::Fit).role("image").label(option.title.clone()));},
                _ => {card=card.child(label("Image unavailable",11.,400.,MUTED));}
            }
        }
        card.child(row().w_full().items_start().gap(10.).child(marker).child(col().grow(1.).min_w(0.).gap(3.)
            .child(label(self.string(&option.title),14.,600.,if disabled && feedback.is_none(){MUTED}else{INK}))
            .children((!option.description.is_empty()).then(|| label(self.string(&option.description),12.,400.,MUTED)))))
            .role(if multiple {"checkbox"} else {"radio"}).label(option.title.clone()).focusable(!disabled).focus_selected(selected)
    }
    fn choice_cards(&self, spec: &crate::choice_ui::ChoiceSpec, key: &str) -> El {
        use crate::choice_ui::{Binding,Layout};
        let selected=spec.selected(self.vars);
        let multiple=matches!(spec.binding,Binding::Multiple{..});
        let (min,max)=spec.limits();
        let mut root=col().w_full().gap(10.).child(label(self.string(&spec.title),17.,650.,INK));
        if !spec.description.is_empty(){root=root.child(label(self.string(&spec.description),12.,400.,MUTED));}
        let mut cards=Vec::new();
        let contract=std::sync::Arc::new(spec.clone());
        for (i,o) in spec.options.iter().enumerate(){
            let change=spec.change(&o.id,self.vars);
            let mut item=self.option_card(o,format!("{key}-option-{i}"),selected.contains(&o.id),multiple,change.is_none(),None);
            if change.is_some(){let sc=self.scope;let contract=contract.clone();let id=o.id.clone();let defaults=self.defaults.clone();item=item.hover(c(if selected.contains(&o.id){crate::visual_style::SELECTED}else{crate::visual_style::PANEL})).on_press(move|s:&mut State|{let vars=s.visual.vars(sc,&defaults);if let Some((var,val))=contract.change(&id,&vars){apply_visual_value(s,sc,var,val);}});}
            cards.push(item);
        }
        match spec.layout {Layout::List=>{root=root.children(cards);},Layout::Grid=>{root=root.child(col().w_full().auto_fit_columns(220.).gap(10.).children(cards));}}
        let hint=if multiple{format!("{} selected · choose {}–{}",selected.len(),min,max)}else if selected.is_empty(){"Choose one option".into()}else{"1 selected".into()};
        let mut footer=row().w_full().items_center().justify_between().flex_wrap().gap(8.).child(label(hint,12.,500.,crate::visual_style::MUTED));
        if let Some(caption)=&spec.submit_label{
            let ready=spec.payload(self.vars).is_some();let agent=self.agent.to_owned();let defaults=self.defaults.clone();let sc=self.scope;
            footer=footer.child(rune_kit::Button::new(self.string(caption)).variant(rune_kit::ButtonVariant::Contrast).control_size(rune_kit::ControlSize::ExtraLarge).disabled(!ready).on_press(move|s:&mut State|{if let Some(message)=contract.payload(&s.visual.vars(sc,&defaults)){s.send_visual(&agent,&message);}}).build(self.k).radius(10.).w_fit());
        }
        root.child(footer)
    }
    fn quiz(&self,spec:&crate::choice_ui::QuizSpec,path:&str,key:&str)->El{
        let state_key=(self.scope,path.to_owned());
        let state=self.state.visual.quizzes.get(&state_key).cloned().unwrap_or_default();
        let page=state.page.min(spec.questions.len()-1);let q=&spec.questions[page];
        let chosen=state.answers.get(&q.id);let answered=spec.questions.iter().filter(|q|state.answers.get(&q.id).is_some_and(|s|!s.is_empty())).count();
        let mut root=col().w_full().gap(10.).child(row().w_full().justify_between().items_center().child(label(self.string(&spec.title),17.,650.,INK)).child(label(if state.graded{format!("Score: {} / {}",state.score(spec),spec.questions.len())}else{format!("{} / {} answered",answered,spec.questions.len())},12.,600.,ACCENT)))
            .child(row().w_full().gap(4.).children((0..spec.questions.len()).map(|i|col().w(0.).grow(1.).h(4.).radius(2.).fill(c(if i<answered{ACCENT}else{EDGE})))))
            .child(label(format!("Question {} of {} · {}",page+1,spec.questions.len(),if q.multiple{"Select all correct answers"}else{"Choose one answer"}),11.,500.,MUTED))
            .child(self.markdown(&self.string(&q.prompt)));
        for (i,o) in q.options.iter().enumerate(){
            let picked=chosen.is_some_and(|s|s.contains(&o.id));
            let feedback=if state.graded {if q.correct.contains(&o.id){Some(true)}else if picked{Some(false)}else{None}}else{None};
            let mut card=self.option_card(o,format!("{key}-q{page}-{i}"),picked,q.multiple,state.graded,feedback);
            if !state.graded{let k=state_key.clone();let q=q.clone();let id=o.id.clone();card=card.on_press(move|s:&mut State|{s.visual.touch(k.0);s.visual.quizzes.entry(k.clone()).or_default().pick(&q,&id)});}
            root=root.child(card);
        }
        if state.graded {root=root.child(col().w_full().gap(4.).padding(10.).radius(9.).fill(c(SURFACE)).child(label(if state.correct(q){"Correct"}else{"Incorrect"},13.,650.,if state.correct(q){"#91d5b3"}else{"#f0a3ab"})).children((!q.explanation.is_empty()).then(||self.markdown(&self.string(&q.explanation)))));}
        let k=state_key.clone();let mut controls=row().w_full().justify_between().items_center().gap(8.).child(rune_kit::Button::new("Previous").variant(rune_kit::ButtonVariant::Outline).disabled(page==0).on_press(move|s:&mut State|{s.visual.touch(k.0);s.visual.quizzes.entry(k.clone()).or_default().page=page.saturating_sub(1)}).build(self.k).radius(18.));
        let mut right=row().gap(8.).items_center();
        if state.graded{let k=state_key.clone();right=right.child(rune_kit::Button::new("Retry").variant(rune_kit::ButtonVariant::GhostMuted).on_press(move|s:&mut State|{s.visual.touch(k.0);s.visual.quizzes.remove(&k);}).build(self.k));}
        if page+1<spec.questions.len(){let k=state_key.clone();right=right.child(rune_kit::Button::new("Next").variant(rune_kit::ButtonVariant::Outline).on_press(move|s:&mut State|{s.visual.touch(k.0);s.visual.quizzes.entry(k.clone()).or_default().page=page+1}).build(self.k).radius(18.));}
        if !state.graded{let k=state_key.clone();let spec=spec.clone();let ready=state.complete(&spec);right=right.child(rune_kit::Button::new("Check answers").variant(rune_kit::ButtonVariant::Contrast).disabled(!ready).on_press(move|s:&mut State|{s.visual.touch(k.0);s.visual.quizzes.entry(k.clone()).or_default().grade(&spec)}).build(self.k).radius(18.));}
        controls=controls.child(right);root.child(controls)
    }
    fn metric(&self,name:&str,value:&str,unit:&str,tone:Option<dsl::TextTone>)->El { agent_chat_presentation::visual_core::metric(name,value,unit,tone) }
    fn point(&self, p: &[Expr; 2]) -> Result<[f32; 2], String> {
        let p = [self.number(&p[0])?, self.number(&p[1])?];
        if p.iter().any(|v| v.abs() > 10000.) {
            Err("Scene coordinate out of range".into())
        } else {
            Ok(p)
        }
    }
    fn mark(&self, s: Shape, m: &Mark) -> Result<Shape, String> {
        let color = |s: &str| rune::color::hex(s).ok_or_else(|| "Invalid scene color".to_string());
        Ok(match m {
            Mark::Line {
                from,
                to,
                width,
                color: ink,
            } => s.line(
                self.point(from)?,
                self.point(to)?,
                width.clamp(0.5, 20.),
                LineCap::Round,
                color(ink)?,
            ),
            Mark::Rect {
                at,
                size,
                color: ink,
            } => {
                let a = self.point(at)?;
                let z = self.point(size)?;
                if z[0] < 0. || z[1] < 0. {
                    return Err("Negative rectangle size".into());
                }
                s.rect([a[0], a[1], z[0], z[1]], color(ink)?)
            }
            Mark::Circle {
                center,
                radius,
                color: ink,
            } => {
                let a = self.point(center)?;
                let r = self.number(radius)?;
                if !(0.1..=1000.).contains(&r) {
                    return Err("Circle radius out of range".into());
                }
                let pts = (0..48)
                    .map(|i| {
                        let t = i as f32 * std::f32::consts::TAU / 48.;
                        [a[0] + r * t.cos(), a[1] + r * t.sin()]
                    })
                    .collect::<Vec<_>>();
                s.fill(pts, color(ink)?)
            }
            Mark::Polyline {
                points,
                width,
                color: ink,
            } => {
                if points.len() < 2 || points.len() > 256 {
                    return Err("Polyline point count".into());
                }
                s.stroke(
                    points
                        .iter()
                        .map(|p| self.point(p))
                        .collect::<Result<Vec<_>, _>>()?,
                    width.clamp(0.5, 20.),
                    color(ink)?,
                )
            }
        })
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn native_message_prose_line_pitch_and_selection(){
        use crate::store::Store;
        let plain=["Readable line Aa";4].join("\n");
        let markdown=["Readable line Aa";4].join("  \n");
        let framed=crate::message_format::frame_jsx_flow(&format!("<Document><Text text={}/></Document>",serde_json::to_string(&plain).unwrap())).unwrap();
        let mut pitches=Vec::new();
        let mut ink_sizes=Vec::new();
        for (case,source) in [("markdown-before",markdown.clone()),("markdown-15px",markdown.clone()),("markdown-after",markdown.clone()),("jsx-before",plain.clone()),("jsx-15px",plain.clone()),("jsx-after",framed)] {
            let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
            let parsed=Presentation::parse(&source);
            let mut rt=rune::Runtime::new((State::new(store,"prose fixture".into()),case,source,parsed),|(s,case,source,parsed):&(State,&str,String,Presentation),_|{
                let content=match *case {
                    "markdown-before"=>render_markdown(source,&prepare_markdown_style(&kit()).body_font(TextStyle::new(14.,400.).lh(21.))),
                    "markdown-15px"=>render_markdown(source,&prepare_markdown_style(&kit()).body_font(TextStyle::new(15.,400.).lh(23.))),
                    "jsx-before"=>label(source,14.,400.,INK).selectable(true),
                    "jsx-15px"=>text(source).font(TextStyle::new(15.,400.).lh(23.)).color(c(INK)).wrap().selectable(true),
                    _=>parsed.render_chat(1,s,&kit(),"prose-fixture"),
                };
                col().key("prose-pitch").w_full().padding(12.).fill(c(BG)).child(content)
            },(420.,240.),rune::Env::new(true,1.));
            rt.settle_all();rt.frame(0.016);
            let rendered=rt.elements().into_iter().find(|e|!e.exiting&&e.text.as_deref().is_some_and(|t|t.starts_with("Readable line Aa"))).expect("prose text");
            assert_eq!(rendered.text_style.as_ref().unwrap().size,if case.ends_with("after"){16.}else if case.ends_with("15px"){15.}else{14.});
            let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
            let raster=painter.capture_subtree(&mut rt,"prose-pitch").unwrap();
            let (pitch,ink_width,ink_height)=raster.with_rgba(|w,h,bytes|{
                let mut starts=Vec::new();let mut previous=false;
                for (y,line) in bytes.chunks_exact(w as usize*4).enumerate(){
                    let ink=line.chunks_exact(4).filter(|p|p[0]>125&&p[1]>125&&p[2]>125&&p[3]>200).count()>3;
                    if ink&&!previous{starts.push(y as f32);}previous=ink;
                }
                assert_eq!(starts.len(),4,"{case}: raster line starts {starts:?}");
                if let Some(dir)=std::env::var_os("AGENT_CHAT_PROSE_PNG_DIR"){
                    image::save_buffer(std::path::Path::new(&dir).join(format!("{case}.png")),bytes,w,h,image::ColorType::Rgba8).unwrap();
                }
                let mut min_x=w;let mut max_x=0;let mut min_y=h;let mut max_y=0;
                for (i,p) in bytes.chunks_exact(4).enumerate(){
                    if p[0]>125&&p[1]>125&&p[2]>125&&p[3]>200 {
                        let x=i as u32%w;let y=i as u32/w;
                        min_x=min_x.min(x);max_x=max_x.max(x);min_y=min_y.min(y);max_y=max_y.max(y);
                    }
                }
                ((starts[3]-starts[0])/3.,max_x-min_x+1,max_y-min_y+1)
            }).unwrap();
            eprintln!("{case}: measured raster pitch {pitch:.2}px, ink {ink_width}x{ink_height}, text rect {:?}, line_height {}",rendered.rect,rendered.text_style.as_ref().unwrap().line_height);
            if case.ends_with("after"){
                assert!((pitch-26.).abs()<1.1,"{case}: {pitch}");
                assert_eq!(rendered.text_style.as_ref().unwrap().family.as_deref(),Some("Segoe UI"));
                let clipboard=rune::clipboard::memory();rt.use_clipboard(&clipboard);
                let len=rendered.text.as_ref().unwrap().len();let path=rendered.path;
                rt.update(|_,tx|tx.select_text(path.clone(),0..len));rt.frame(0.016);
                rt.key(rune::KeyEvent{key:rune::Key::Command('c'),mods:rune::Mods{cmd:true,..Default::default()}});rt.frame(0.016);
                let copied=clipboard.text().expect("copied prose");
                assert_eq!(copied.replace("  \n","\n").trim(),plain);
            }
            pitches.push(pitch);ink_sizes.push((ink_width,ink_height));
        }
        assert!(pitches[1]>pitches[0]+1.0,"Markdown spacing improvement preserved: {pitches:?}");
        assert!(pitches[4]>pitches[3]+1.0,"JSX spacing improvement preserved: {pitches:?}");
        assert!((pitches[2]-26.).abs()<0.5 && (pitches[5]-26.).abs()<0.5,"new font uses 26-point baseline: {pitches:?}");
        assert_ne!(ink_sizes[2],ink_sizes[1],"new resolved font must change raster metrics");
    }

    #[test]
    fn native_markdown_diff_and_code_wrap_unbroken_tokens_with_original_copy(){
        use crate::store::Store;
        let diff_line=format!("+\tdiffneedle.path/{}","\u{0436}\u{754c}A".repeat(90));
        let code_line=format!("\tcodeneedle.path/{}","\u{0416}\u{754c}B".repeat(90));
        let doc=format!("\x60\x60\x60diff\n{diff_line}\n\x60\x60\x60\n\n\x60\x60\x60text\n{code_line}\n\x60\x60\x60");
        for width in [400.,1120.] {
            let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
            let state=(State::new(store,"markdown wrap".into()),doc.clone());
            let mut rt=rune::Runtime::new(state,|(s,src):&(State,String),_|{
                col().key("wrapped-markdown").w_full().h_full()
                    .child(render_markdown(src,&prepare_markdown_style(&kit())))
            },(width,1500.),rune::Env::new(true,1.));
            for _ in 0..24{rt.frame(0.016);}
            let board=rune::clipboard::memory();rt.use_clipboard(&board);
            for (marker,original) in [("diffneedle",diff_line.as_str()),("codeneedle",code_line.as_str())]{
                let el=rt.elements().into_iter().find(|e|!e.exiting&&e.text.as_deref().is_some_and(|t|t.contains(marker)&&t.contains("\u{754c}"))).expect("native typed code line");
                assert!(el.rect[3]>36.,"{marker}: unbroken token must wrap: {:?}",el.rect);
                assert!(el.rect[0]+el.rect[2]<=width+0.5,"{marker}: overflow {:?}",el.rect);
                let path=el.path.clone();let displayed=el.text.as_ref().unwrap();
                // Whole-block Markdown selection is intentionally source
                // copy (including its original fence), not raw line copy.
                let fence=if marker=="diffneedle"{"diff"}else{"text"};
                let expected=format!("\x60\x60\x60{fence}\n{original}\n\x60\x60\x60");
                let display_len=displayed.len();
                let cluster=if marker=="diffneedle"{"\u{0436}\u{754c}A"}else{"\u{0416}\u{754c}B"};
                let partial_end=displayed.find(cluster).unwrap()+cluster.len();
                let original_end=original.find(cluster).unwrap()+cluster.len();
                rt.update(|_,tx|tx.select_text(path.clone(),0..partial_end));rt.frame(0.016);
                rt.key(rune::KeyEvent{key:rune::Key::Command('c'),mods:rune::Mods{cmd:true,..Default::default()}});rt.frame(0.016);
                assert_eq!(board.text().as_deref().map(String::as_str),Some(&original[..original_end]),"{marker}: partial line preserves tab and Unicode");
                rt.update(|_,tx|tx.select_text(path,0..display_len));rt.frame(0.016);
                rt.key(rune::KeyEvent{key:rune::Key::Command('c'),mods:rune::Mods{cmd:true,..Default::default()}});rt.frame(0.016);
                assert_eq!(board.text().as_deref().map(String::as_str),Some(expected.as_str()),"{marker}: complete Markdown source is unchanged");
            }
        }
    }

    #[test]
    fn chat_artifact_references_paint_real_png_in_jsx_and_markdown_only_in_the_owning_chat(){
        use super::*;
        use image::ImageEncoder;
        let store=crate::store::Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let chat=store.create_pool_chat("Artifact render fixture",true).unwrap();
        let foreign=store.create_pool_chat("Foreign render fixture",false).unwrap();
        let run=uuid::Uuid::new_v4().to_string();
        store.queue_pool_launch(&run,None,None,"gpt-6.2-sol","worker",30).unwrap();
        let handoff=store.pool_handoff(&run).unwrap();
        let invitation=handoff["invitation"].as_str().unwrap();
        store.connect_pool_runtime_with_consent(&run,invitation,"worker").unwrap();
        let assignment=store.assign_pool_runtime(&run,&chat).unwrap();
        let rgba=[243,17,197,255].repeat(36*30);
        let mut png=Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&rgba,36,30,image::ExtendedColorType::Rgba8).unwrap();
        let draft=crate::store::ArtifactDraft::new("reference.png",png).unwrap();
        store.send_user_composed_with_artifacts(&chat,Some(&assignment.id),"Synthetic screenshot",&[],None,&[draft]).unwrap();
        let id=store.list_chat_artifacts(&chat).unwrap()[0].id.clone();
        let decoded=chat_artifact_image(&store,&chat,&id).unwrap();
        for _ in 0..100 {
            if decoded.is_ready(){break;}
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(decoded.is_ready()&&decoded.error().is_none(),"PNG never decoded");
        assert!(chat_artifact_image(&store,&foreign,&id).is_none());
        let sources=[
            crate::message_format::frame_jsx_flow(&format!("<Document><Text>Stored screenshot</Text><ArtifactImage artifactId='{id}' alt='Fixture image' height={{122}}/></Document>")).unwrap(),
            format!("Stored screenshot\n\n![Fixture image](artifact:{id})"),
        ];
        for (i,source) in sources.iter().enumerate(){
            for (owns,target) in [(true,&chat),(false,&foreign)]{
                let state=(State::new(store.clone(),"fixture".into()),Presentation::parse(source),target.clone());
                let mut rt=rune::Runtime::new(state,|(s,doc,chat):&(State,Presentation,String),_|
                    col().w_full().h_full().fill(c(BG)).key("artifact-proof").child(doc.render_chat(1,s,&kit(),chat)),
                    (420.,220.),rune::Env::new(true,1.));
                rt.frame(0.016);rt.settle_all();rt.frame(0.016);
                let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
                let bitmap=painter.capture_subtree(&mut rt,"artifact-proof").unwrap();
                bitmap.with_rgba(|w,h,bytes|{
                    let witness=bytes.chunks_exact(4).filter(|pixel|pixel[0]>220&&pixel[1]<40&&pixel[2]>175).count();
                    assert_eq!(witness>100,owns,"artifact pixels must match the possessing chat; source {i}: {witness}");
                    if owns&&i==0&&std::env::var_os("AGENT_CHAT_ARTIFACT_INLINE_CAPTURE").is_some(){
                        image::save_buffer("target/artifact-inline.png",bytes,w,h,image::ColorType::Rgba8).unwrap();
                    }
                }).unwrap();
            }
        }
    }
    use super::*;

    #[test]
    fn native_report_preview_matches_shared_desktop_nodes_at_two_widths() {
        use agent_chat_presentation::{ReportPreview,ReportPreviewHost};
        const SOURCE:&str=concat!(
            "ui;\n",
            "<Document><Section title='Comparison'>",
            "<Text>Measured values</Text>",
            "<Metrics items={[{label:'Previous',value:8},{label:'Candidate',value:12}]}/>",
            "<Bars title='Elapsed' items={[{label:'Baseline',value:8},{label:'Selected',value:12}]}/>",
            "</Section></Document>",
        );
        thread_local!{
            static PREVIEW:ReportPreview=ReportPreview::compile(&crate::message_format::frame_jsx_flow(SOURCE).unwrap());
            static PRODUCTION:Presentation=Presentation::parse(&crate::message_format::frame_jsx_flow(SOURCE).unwrap());
        }
        let labels=["Comparison","Measured values","Previous","Candidate","Elapsed"];
        for width in [310.,720.] {
            let state=State::new(crate::store::Store::open(std::path::Path::new(":memory:")).unwrap(),"test".into());
            let mut chat=rune::Runtime::new(state,|s:&State,_|PRODUCTION.with(|p|p.render_chat(31,s,&kit(),"fixture")),(width,760.),rune::Env::new(true,1.));
            let mut headless=rune::Runtime::new(ReportPreviewHost::default(),|s,_|PREVIEW.with(|p|p.render(31,s,&kit()).unwrap()),(width,760.),rune::Env::new(true,1.));
            chat.frame(0.);chat.settle_all();chat.frame(0.);
            headless.frame(0.);headless.settle_all();headless.frame(0.);
            for label in labels {
                let actual=chat.elements().into_iter().find(|e|e.text.as_deref()==Some(label)).expect(label).rect;
                let wanted=headless.elements().into_iter().find(|e|e.text.as_deref()==Some(label)).expect(label).rect;
                assert!(actual.into_iter().zip(wanted).all(|(a,b)|(a-b).abs()<0.75),"{width}: {label}: {actual:?} != {wanted:?}");
            }
        }
    }

    #[test]
    fn fences() {
        let p = Presentation::parse(
            "Before\n\n```agent-ui\n{\"type\":\"text\",\"text\":\"x\"}\n```\n\nAfter",
        );
        assert_eq!(p.segments.len(), 3);
        assert!(matches!(&p.segments[1], Segment::Visual(Ok(_), _, _)));
        assert!(matches!(&p.segments[2],Segment::Markdown(x) if x.contains("After")));
    }
    #[test]
    fn scoped_state() {
        let mut s = VisualState::default();
        let a = Scope {
            message: 1,
            block: 0,
        };
        let b = Scope {
            message: 2,
            block: 0,
        };
        let vars = BTreeMap::from([("n".to_string(), RuntimeValue::Num(2.))]);
        s.set(a, "n".into(), RuntimeValue::Num(4.));
        assert_eq!(s.vars(a, &vars)["n"], RuntimeValue::Num(4.));
        assert_eq!(s.vars(b, &vars)["n"], RuntimeValue::Num(2.));
        s.reset(a);
        assert_eq!(s.vars(a, &vars)["n"], RuntimeValue::Num(2.));
    }
    #[test]
    fn mixed_mutation_rolls_back_state_collections_and_edit_buffers(){
        let root=dsl::parse(include_str!("../tests/fixtures/v58_transaction.jsx")).unwrap();
        let Node::Document{state:defaults,datasets,..}=&root else{panic!()};
        let mut state=VisualState::default();let scope=Scope{message:58,block:0};
        let key=instance_cell_key(&instance_row_prefix("runs","a"),"root","note");
        state.checked_batch(scope,Vars::from([(key.clone(),RuntimeValue::Text("memo".into()))])).unwrap();
        state.edits.insert((scope,key.clone()),TextEdit::new("memo"));
        state.dirty.clear();let before=state.snapshot(scope.message).unwrap();
        let remove=("runs".into(),ResolvedEdit::Remove{id:"a".into()});
        let bad=vec![remove.clone(),("runs".into(),ResolvedEdit::Remove{id:"missing".into()})];
        let total=Vars::from([("total".into(),RuntimeValue::Num(5.))]);
        assert!(state.commit_mutation(scope,total.clone(),datasets,&bad).is_err());
        assert_eq!(state.snapshot(scope.message).unwrap(),before);assert!(state.dirty.is_empty());assert!(state.edits.contains_key(&(scope,key.clone())));
        let conflict=Vars::from([(key.clone(),RuntimeValue::Text("new".into()))]);
        assert!(state.commit_mutation(scope,conflict,datasets,&[remove.clone()]).is_err());
        assert_eq!(state.snapshot(scope.message).unwrap(),before);assert!(state.dirty.is_empty());
        state.commit_mutation(scope,total,datasets,&[remove]).unwrap();
        assert_eq!(state.vars(scope,defaults)["total"],RuntimeValue::Num(5.));
        assert!(!state.edits.contains_key(&(scope,key.clone())));assert!(!state.overrides[&scope].contains_key(&key));
        assert_eq!(state.collection_rows(scope,"runs",datasets["runs"].reactive().unwrap())[0].id,"b");
        let payload=state.snapshot(scope.message).unwrap();let mut restored=VisualState::default();restored.restore(scope.message,&payload);assert_eq!(restored.snapshot(scope.message).unwrap(),payload);
    }
    #[test]
    fn native_mixed_transaction_uses_pre_event_values_and_current_row(){
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v58_transaction.jsx"),"\n```"));}
        let root=dsl::parse(include_str!("../tests/fixtures/v58_transaction.jsx")).unwrap();
        let Node::Document{state:defaults,datasets,..}=&root else{panic!()};
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let state=State::new(store,"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(58,s,&kit(),"test")),(700.,600.),rune::Env::new(true,1.));rt.frame(0.);
        let scope=Scope{message:58,block:0};
        let click=|rt:&mut rune::Runtime<State>,caption:&str|{let e=rt.elements().into_iter().find(|e|e.role=="button"&&e.label.as_deref()==Some(caption)).unwrap_or_else(||panic!("Missing {caption}"));let [x,y,w,h]=e.rect;rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);rt.frame(0.016);};
        click(&mut rt,"Advance a");
        let vals=rt.state.visual.vars(scope,defaults);assert_eq!(vals["total"],RuntimeValue::Num(2.));assert_eq!(vals["selected"],RuntimeValue::Text("a".into()));
        let rows=rt.state.visual.collection_rows(scope,"runs",datasets["runs"].reactive().unwrap());assert_eq!(rows[1].id,"a");assert_eq!(rows[1].values["score"],RuntimeValue::Num(3.));
        click(&mut rt,"Advance a");let vals=rt.state.visual.vars(scope,defaults);assert_eq!(vals["total"],RuntimeValue::Num(5.));
        assert_eq!(rt.state.visual.collection_rows(scope,"runs",datasets["runs"].reactive().unwrap())[1].values["score"],RuntimeValue::Num(6.));
        let before=rt.state.visual.snapshot(58).unwrap();click(&mut rt,"Invalid transaction");assert_eq!(rt.state.visual.snapshot(58).unwrap(),before);
        click(&mut rt,"Remove A");assert_eq!(rt.state.visual.vars(scope,defaults)["total"],RuntimeValue::Num(15.));assert_eq!(rt.state.visual.collection_rows(scope,"runs",datasets["runs"].reactive().unwrap()).len(),1);
    }
    #[test]
    fn stale_transaction_context_rejects_hidden_row_and_disabled_guard(){
        let root=dsl::parse(include_str!("../tests/fixtures/v58_transaction.jsx")).unwrap();
        let Node::Document{state:defaults,derived,..}=&root else{panic!()};let derived_plan=crate::data_ui::DerivedPlan::compile(defaults,derived).unwrap();
        let defaults=defaults.clone();let plan=crate::render_plan::RenderPlan::new(root);
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let mut s=State::new(store,"test".into());let scope=Scope{message:58,block:0};
        let ctx=ControlEventContext{defaults:Rc::new(defaults),bindings:Rc::new(BTreeMap::new()),lexical:vec![LexicalFrame::Row{source:crate::collection::RowSource::Dataset("runs".into()),id:"a".into(),prefix:"item_run_".into(),filter:None},LexicalFrame::Guard{condition:serde_json::from_str(r#"{"var":"show"}"#).unwrap(),expected:true}].into(),handler:dsl::ChangeHandler::default(),plan,derived_plan};
        assert!(ctx.current(&s,scope).is_ok());s.visual.checked_batch(scope,Vars::from([("show".into(),RuntimeValue::Bool(false))])).unwrap();assert!(ctx.current(&s,scope).is_err());
        s.visual.checked_batch(scope,Vars::from([("show".into(),RuntimeValue::Bool(true))])).unwrap();
        let Node::Document{datasets,..}=ctx.plan.root()else{panic!()};s.visual.commit_mutation(scope,Vars::new(),datasets,&[("runs".into(),ResolvedEdit::Remove{id:"a".into()})]).unwrap();assert!(ctx.current(&s,scope).is_err());
    }
    #[test]
    fn choice_grid_reflows_and_selection_is_preserved(){
        const SOURCE:&str=r#"```agent-ui
{"type":"document","state":{"choice":""},"children":[{"type":"choice_cards","spec":{"id":"plans","title":"Choose an approach","description":"Review the alternatives before selecting.","layout":"grid","binding":{"mode":"single","var":"choice"},"options":[{"id":"a","title":"Baseline","description":"Preserve current behaviour and use a conservative plan."},{"id":"b","title":"Refactor","description":"Replace the old architecture with a typed semantic model."},{"id":"c","title":"Experiment","description":"Measure the new approach first."}],"submit_label":"Send selection"}}]}
```"#;
        thread_local!{static CHOICES:Presentation=Presentation::parse(SOURCE);}
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let state=State::new(store,"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|CHOICES.with(|p|p.render(58,s,&kit(),"test")),(600.,700.),rune::Env::new(true,1.));rt.frame(0.);
        let rect=|rt:&rune::Runtime<State>,i:usize|rt.elements().into_iter().find(|e|e.key.as_deref()==Some(&format!("v-58-0-root-0-option-{i}"))).unwrap().rect;
        let a=rect(&rt,0);let b=rect(&rt,1);assert!((a[1]-b[1]).abs()<1.&&b[0]>a[0],"{a:?} {b:?}");
        rt.pointer_down(b[0]+b[2]/2.,b[1]+b[3]/2.);rt.pointer_up(b[0]+b[2]/2.,b[1]+b[3]/2.);rt.frame(0.016);
        let scope=Scope{message:58,block:0};assert_eq!(rt.state.visual.bound_value(scope,"choice",&RuntimeValue::Text(String::new())),RuntimeValue::Text("b".into()));
        rt.set_viewport((300.,700.),1.);rt.frame(0.016);rt.settle_all();rt.frame(0.016);let a=rect(&rt,0);let b=rect(&rt,1);assert!((a[0]-b[0]).abs()<1.&&b[1]>a[1],"{a:?} {b:?}");
        assert_eq!(rt.state.visual.bound_value(scope,"choice",&RuntimeValue::Text(String::new())),RuntimeValue::Text("b".into()));
    }
    #[test]
    fn mixed_candidate_budget_failure_preserves_state(){
        let spec:CollectionSpec=serde_json::from_str(r#"{"schema":{"a":"text","b":"text","c":"text","d":"text"},"capacity":5}"#).unwrap();
        let data=Datasets::from([("d".into(),Dataset::Reactive(std::sync::Arc::new(spec.clone())))]);
        let mut state=VisualState::default();let sc=Scope{message:59,block:0};
        let fields=Vars::from_iter(["a","b","c","d"].map(|key|(key.into(),RuntimeValue::Text("x".repeat(1024)))));
        for id in ["1","2","3"]{state.edit_collection(sc,"d",&spec,&ResolvedEdit::Insert{id:id.into(),values:fields.clone()}).unwrap();}
        state.dirty.clear();let before=state.snapshot(59).unwrap();
        assert!(state.commit_mutation(sc,Vars::from([("count".into(),RuntimeValue::Num(1.))]),&data,&[("d".into(),ResolvedEdit::Insert{id:"4".into(),values:fields})]).is_err());
        assert_eq!(state.snapshot(59).unwrap(),before);assert!(state.dirty.is_empty());
    }
    #[test]
    fn vector_state_isolated_persistent_and_transactional() {
        use agent_chat_presentation::number_vector::NumberVector;
        let mut state=VisualState::default();let a=Scope{message:11,block:0};let b=Scope{message:12,block:0};
        let defaults=Vars::from([("samples".into(),RuntimeValue::Vector(NumberVector::new(vec![2.,4.,6.]).unwrap()))]);
        let changed=RuntimeValue::Vector(NumberVector::new(vec![2.,6.,6.]).unwrap());
        state.checked_batch(a,Vars::from([("samples".into(),changed.clone())])).unwrap();
        assert_eq!(state.vars(b,&defaults),defaults);assert_eq!(state.vars(a,&defaults)["samples"],changed);
        let snapshot=state.snapshot(a.message).unwrap();let mut restored=VisualState::default();restored.restore(a.message,&snapshot);
        assert_eq!(restored.vars(a,&defaults)["samples"],changed);
        let large=RuntimeValue::Vector(NumberVector::new(vec![123456789.123456;64]).unwrap());
        for block in 1..36 {restored.checked_batch(Scope{message:11,block},Vars::from([("samples".into(),large.clone())])).unwrap();}
        let before=restored.snapshot(11).unwrap();
        let over=Vars::from_iter((0..32).map(|i|(format!("v{i}"),large.clone())));
        assert!(restored.checked_batch(Scope{message:11,block:36},over).is_err());assert_eq!(restored.snapshot(11).unwrap(),before);
        restored.reset(a);assert_eq!(restored.vars(a,&defaults),defaults);
    }
    #[test]
    fn compound_state_isolated_structural_restore_and_quota_rollback(){
        let a=Scope{message:54,block:0};let b=Scope{message:55,block:0};
        let initial:RuntimeValue=serde_json::from_str(r#"{"array_type":{"record":{"name":"text","ms":"number"}},"items":[]}"#).unwrap();
        let changed:RuntimeValue=serde_json::from_str(r#"[{"record":{"name":"A","ms":8}}]"#).unwrap();
        let defaults=Vars::from([("rows".into(),initial.clone())]);let mut state=VisualState::default();
        state.checked_batch(a,Vars::from([("rows".into(),changed.clone())])).unwrap();assert_eq!(state.vars(b,&defaults),defaults);assert_eq!(state.vars(a,&defaults)["rows"],changed);
        let snapshot=state.snapshot(a.message).unwrap();let mut restored=VisualState::default();restored.restore(a.message,&snapshot);assert!(restored.vars(a,&defaults)["rows"].same_bits(&changed));
        let wrong:RuntimeValue=serde_json::from_str(r#"{"array_type":"text","items":[]}"#).unwrap();restored.checked_batch(a,Vars::from([("rows".into(),wrong)])).unwrap();assert_eq!(restored.vars(a,&defaults)["rows"],initial,"schema-mismatched restored state must not become visible");
        let large=RuntimeValue::array(None,vec![RuntimeValue::Text("a".repeat(1024));12]).unwrap();
        for block in 1..5{restored.checked_batch(Scope{message:54,block},Vars::from([("rows".into(),large.clone())])).unwrap();}
        let before=restored.snapshot(54).unwrap();let over=Vars::from([("rows".into(),large.clone()),("other".into(),large),("count".into(),RuntimeValue::Num(7.))]);
        assert!(restored.checked_batch(a,over).is_err());assert_eq!(restored.snapshot(54).unwrap(),before);
        restored.reset(a);assert_eq!(restored.vars(a,&defaults),defaults);
    }
    #[test]
    fn collection_state_persists_isolated_and_rejects_bad_restore(){
        let mut state=VisualState::default();let a=Scope{message:11,block:0};let b=Scope{message:12,block:0};
        let spec:CollectionSpec=serde_json::from_str(r#"{"schema":{"n":"number"},"capacity":3,"rows":[{"id":"x","values":{"n":1}}]}"#).unwrap();
        state.edit_collection(a,"d",&spec,&ResolvedEdit::Clear).unwrap();assert!(state.collection_rows(a,"d",&spec).is_empty());assert_eq!(state.collection_rows(b,"d",&spec),spec.rows.as_slice());
        let payload=state.snapshot(a.message).unwrap();let mut restored=VisualState::default();restored.restore(a.message,&payload);assert!(restored.collection_rows(a,"d",&spec).is_empty());
        restored.reset(a);assert_eq!(restored.collection_rows(a,"d",&spec),spec.rows.as_slice());
        restored.restore(a.message,r#"[{"block":0,"vars":{},"quizzes":{},"collections":{"d":[{"id":"x","values":{"n":false}}]}}]"#);assert_eq!(restored.collection_rows(a,"d",&spec),spec.rows.as_slice());
        restored.restore(b.message,r#"[{"block":0,"vars":{"n":7},"quizzes":{}}]"#);assert_eq!(restored.vars(b,&BTreeMap::from([("n".into(),RuntimeValue::Num(1.))]))["n"],RuntimeValue::Num(7.));
    }
    #[test]
    fn oversized_collection_edit_does_not_change_state(){
        let spec:CollectionSpec=serde_json::from_str(r#"{"schema":{"a":"text","b":"text","c":"text","d":"text"},"capacity":5}"#).unwrap();
        let mut state=VisualState::default();let scope=Scope{message:1,block:0};
        let values=Vars::from_iter(["a","b","c","d"].map(|key|(key.into(),RuntimeValue::Text("x".repeat(1024)))));
        for id in ["1","2","3"] {state.edit_collection(scope,"d",&spec,&ResolvedEdit::Insert{id:id.into(),values:values.clone()}).unwrap();}
        let before=state.snapshot(1).unwrap();assert!(state.edit_collection(scope,"d",&spec,&ResolvedEdit::Insert{id:"4".into(),values}).is_err());assert_eq!(state.snapshot(1).unwrap(),before);
    }

    #[test]
    fn repeated_instances_survive_moves_and_restore_but_not_row_deletion(){
        let spec:CollectionSpec=serde_json::from_str(r#"{"schema":{"n":"number"},"capacity":3,"rows":[{"id":"a/b","values":{"n":1}},{"id":"a-b","values":{"n":2}}]}"#).unwrap();
        let mut state=VisualState::default();let scope=Scope{message:11,block:0};let other=Scope{message:12,block:0};
        let defaults=Vars::from([("n".into(),RuntimeValue::Num(0.)),("note".into(),RuntimeValue::Text(String::new()))]);
        let prefix_a=instance_row_prefix("runs","a/b");let prefix_b=instance_row_prefix("runs","a-b");
        let path_a="root-0-item-612f62-0";let path_b="root-0-item-612d62-0";
        let (_,a)=state.instance_values(scope,&prefix_a,path_a,&defaults);let (_,b)=state.instance_values(scope,&prefix_b,path_b,&defaults);
        assert_ne!(a["n"],b["n"]);assert_ne!(a["n"],state.instance_values(scope,&prefix_a,"another-repeat",&defaults).1["n"]);
        state.checked_batch(scope,Vars::from([(a["n"].clone(),RuntimeValue::Num(7.)),(a["note"].clone(),RuntimeValue::Text("memo".into()))])).unwrap();
        state.checked_batch(scope,Vars::from([(b["n"].clone(),RuntimeValue::Num(3.))])).unwrap();
        state.edit_collection(scope,"runs",&spec,&ResolvedEdit::Move{id:"a/b".into(),before:None}).unwrap();
        assert_eq!(state.collection_rows(scope,"runs",&spec)[1].id,"a/b");
        assert_eq!(state.instance_values(scope,&prefix_a,path_a,&defaults).0["n"],RuntimeValue::Num(7.));
        let payload=state.snapshot(scope.message).unwrap();let mut restored=VisualState::default();restored.restore(scope.message,&payload);
        assert_eq!(restored.instance_values(scope,&prefix_a,path_a,&defaults).0["note"],RuntimeValue::Text("memo".into()));
        assert_eq!(restored.instance_values(scope,&prefix_b,path_b,&defaults).0["n"],RuntimeValue::Num(3.));
        assert_eq!(restored.instance_values(other,&prefix_a,path_a,&defaults).0,defaults);
        let other_prefix=instance_row_prefix("other","a/b");let other_key=instance_cell_key(&other_prefix,path_a,"n");
        restored.checked_batch(scope,Vars::from([(other_key.clone(),RuntimeValue::Num(5.))])).unwrap();
        restored.edit_collection(scope,"runs",&spec,&ResolvedEdit::Remove{id:"a/b".into()}).unwrap();
        restored.edit_collection(scope,"runs",&spec,&ResolvedEdit::Insert{id:"a/b".into(),values:Vars::from([("n".into(),RuntimeValue::Num(1.))])}).unwrap();
        assert_eq!(restored.instance_values(scope,&prefix_a,path_a,&defaults).0,defaults);
        assert_eq!(restored.instance_values(scope,&prefix_b,path_b,&defaults).0["n"],RuntimeValue::Num(3.));
        assert_eq!(restored.bound_value(scope,&other_key,&RuntimeValue::Num(0.)),RuntimeValue::Num(5.));
        restored.reset(scope);assert_eq!(restored.instance_values(scope,&prefix_b,path_b,&defaults).0,defaults);
    }
    #[test]
    fn local_state_batch_rolls_back_on_invalid_or_over_budget_values(){
        let mut state=VisualState::default();let scope=Scope{message:9,block:0};let prefix=instance_row_prefix("rows","a");
        let key=instance_cell_key(&prefix,"root","note");let text=RuntimeValue::Text("ok".into());
        state.checked_batch(scope,Vars::from([(key.clone(),text.clone())])).unwrap();let before=state.snapshot(9).unwrap();
        assert!(state.checked_batch(scope,Vars::from([(key.clone(),RuntimeValue::Text("x".repeat(4097))),("global".into(),RuntimeValue::Num(1.))])).is_err());assert_eq!(state.snapshot(9).unwrap(),before);
        for i in 0..15 {let k=instance_cell_key(&prefix,&format!("p{i}"),"note");state.checked_batch(scope,Vars::from([(k,RuntimeValue::Text("x".repeat(4096)))])).unwrap();}
        let before=state.snapshot(9).unwrap();let k=instance_cell_key(&prefix,"last","note");
        assert!(state.checked_batch(scope,Vars::from([(k,RuntimeValue::Text("x".repeat(4096))),("global".into(),RuntimeValue::Num(2.))])).is_err());assert_eq!(state.snapshot(9).unwrap(),before);
    }
    #[test]
    fn nested_identity_cleanup_matches_every_ancestor_and_not_other_datasets(){
        let spec:CollectionSpec=serde_json::from_str(r#"{"schema":{"n":"number"},"capacity":2,"rows":[{"id":"A","values":{"n":1}},{"id":"B","values":{"n":2}}]}"#).unwrap();
        let mut state=VisualState::default();let scope=Scope{message:11,block:0};
        let prefix=|outer:&str,inner:&str|nested_row_prefix(Some(&instance_row_prefix("groups",outer)),"runs",inner);
        let keys=[instance_cell_key(&prefix("A","X"),"root","n"),instance_cell_key(&prefix("B","X"),"root","n"),instance_cell_key(&prefix("B","Y"),"root","n"),instance_cell_key(&instance_row_prefix("other","A"),"root","n")];
        for (i,key) in keys.iter().enumerate(){assert!(valid_instance_key(key));state.checked_batch(scope,Vars::from([(key.clone(),RuntimeValue::Num((i+1) as f64))])).unwrap();}
        let payload=state.snapshot(scope.message).unwrap();let mut restored=VisualState::default();restored.restore(scope.message,&payload);
        assert_eq!(restored.snapshot(scope.message).unwrap(),payload);
        restored.edit_collection(scope,"groups",&spec,&ResolvedEdit::Remove{id:"A".into()}).unwrap();
        assert_eq!(restored.bound_value(scope,&keys[0],&RuntimeValue::Num(0.)),RuntimeValue::Num(0.));
        assert_eq!(restored.bound_value(scope,&keys[1],&RuntimeValue::Num(0.)),RuntimeValue::Num(2.));
        assert_eq!(restored.bound_value(scope,&keys[3],&RuntimeValue::Num(0.)),RuntimeValue::Num(4.));
        let inner:CollectionSpec=serde_json::from_str(r#"{"schema":{"n":"number"},"capacity":2,"rows":[{"id":"X","values":{"n":1}},{"id":"Y","values":{"n":2}}]}"#).unwrap();
        restored.edit_collection(scope,"runs",&inner,&ResolvedEdit::Remove{id:"X".into()}).unwrap();
        assert_eq!(restored.bound_value(scope,&keys[1],&RuntimeValue::Num(0.)),RuntimeValue::Num(0.));
        assert_eq!(restored.bound_value(scope,&keys[2],&RuntimeValue::Num(0.)),RuntimeValue::Num(3.));
    }
    #[test]
    fn nested_event_reloads_parent_and_child_and_evaluates_local_dependencies(){
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let mut s=State::new(store,"test".into());
        let root=dsl::parse(include_str!("../tests/fixtures/v46_nested.ui")).unwrap();
        let Node::Document{state,derived,datasets,..}=&root else{panic!()};let plan=crate::data_ui::DerivedPlan::compile(state,derived).unwrap();let groups=datasets["groups"].reactive().unwrap().clone();let runs=datasets["runs"].reactive().unwrap().clone();
        let mut defaults=state.clone();defaults.insert("count".into(),RuntimeValue::Num(0.));defaults.insert("enabled".into(),RuntimeValue::Bool(false));
        let scope=Scope{message:5,block:0};let prefix=nested_row_prefix(Some(&instance_row_prefix("groups","A")),"runs","X");let count=instance_cell_key(&prefix,"root","count");let enabled=instance_cell_key(&prefix,"root","enabled");
        let defs:BTreeMap<String,Expr>=serde_json::from_str(r#"{"cost":{"op":"mul","args":[{"op":"mul","args":[{"var":"item_group_weight"},{"var":"item_run_cost"}]},{"var":"factor"}]},"score":{"op":"add","args":[{"var":"cost"},{"var":"count"}]}}"#).unwrap();
        let derived_frame=LexicalFrame::Derived{plan:crate::data_ui::DerivedPlan::compile_lexical(&defs).unwrap()};
        let event=ControlEvent{scope,variable:"enabled".into(),target:enabled.clone(),extra:Some(std::rc::Rc::new(ControlEventContext{defaults:Rc::new(defaults),bindings:Rc::new(BTreeMap::from([("enabled".into(),enabled),("count".into(),count.clone())])),lexical:vec![LexicalFrame::Row{source:crate::collection::RowSource::Dataset("groups".into()),id:"A".into(),prefix:"item_group_".into(),filter:None},LexicalFrame::Row{source:crate::collection::RowSource::Dataset("runs".into()),id:"X".into(),prefix:"item_run_".into(),filter:None},derived_frame].into(),handler:dsl::ChangeHandler{values:serde_json::from_str(r#"{"count":{"var":"score"}}"#).unwrap(),edits:vec![]},plan:crate::render_plan::RenderPlan::new(root),derived_plan:plan}))};
        event.fire(&mut s,RuntimeValue::Bool(true));assert_eq!(s.visual.bound_value(scope,&count,&RuntimeValue::Num(0.)),RuntimeValue::Num(18.));
        s.visual.edit_collection(scope,"groups",&groups,&ResolvedEdit::Update{id:"A".into(),values:Vars::from([("weight".into(),RuntimeValue::Num(4.))])}).unwrap();
        s.visual.edit_collection(scope,"runs",&runs,&ResolvedEdit::Update{id:"X".into(),values:Vars::from([("cost".into(),RuntimeValue::Num(5.))])}).unwrap();
        s.visual.set(scope,"scale".into(),RuntimeValue::Num(3.));
        event.fire(&mut s,RuntimeValue::Bool(false));assert_eq!(s.visual.bound_value(scope,&count,&RuntimeValue::Num(0.)),RuntimeValue::Num(98.));
        s.visual.edit_collection(scope,"groups",&groups,&ResolvedEdit::Remove{id:"A".into()}).unwrap();let before=s.visual.snapshot(5).unwrap();event.fire(&mut s,RuntimeValue::Bool(true));assert_eq!(s.visual.snapshot(5).unwrap(),before);
    }
    #[test]
    fn native_input_commit_preserves_previous_and_rolls_back() {
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let state=State::new(store,"test".into());
        let source=include_str!("../tests/fixtures/v50_input.jsx");
        let root=dsl::parse(source).unwrap();
        let Node::Document{state:defaults,..}=&root else{panic!()};
        let scope=Scope{message:1,block:0};
        let mut rt=rune::Runtime::new(state,|s:&State,_|Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v50_input.jsx"),"\n```")).render(1,s,&kit(),"test"),(700.,600.),rune::Env::new(true,1.));
        rt.frame(0.);
        let field=rt.elements().into_iter().find(|e|e.key.as_deref()==Some("v-1-0-root-0-0")).expect("input");
        let [x,y,w,h]=field.rect;
        rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);rt.frame(0.016);
        rt.ime(rune::Ime::Preedit("あ".into(),Some((0,3)),Vec::new()));rt.frame(0.016);
        assert_eq!(rt.state.visual.vars(scope,defaults),*defaults);
        rt.ime(rune::Ime::Commit("あ".into()));rt.frame(0.016);
        let values=rt.state.visual.vars(scope,defaults);
        assert_eq!(values["note"],RuntimeValue::Text("あ".into()));
        assert_eq!(values["previous"],RuntimeValue::Text("".into()));
        assert_eq!(values["changes"],RuntimeValue::Num(1.));
        rt.ime(rune::Ime::Commit("b".into()));rt.frame(0.016);
        let values=rt.state.visual.vars(scope,defaults);
        assert_eq!(values["note"],RuntimeValue::Text("あb".into()));
        assert_eq!(values["previous"],RuntimeValue::Text("あ".into()));
        assert_eq!(values["changes"],RuntimeValue::Num(2.));
        let before=rt.state.visual.snapshot(1).unwrap();
        rt.update(|s,_|s.visual.edits.get_mut(&(scope,"note".into())).unwrap().set_selection(0,"あb".len()));
        rt.frame(0.016);rt.ime(rune::Ime::Commit("!".into()));rt.frame(0.016);
        assert_eq!(rt.state.visual.snapshot(1).unwrap(),before);
        assert_eq!(rt.state.visual.edits[&(scope,"note".into())].text,"あb");
        let mut restored=VisualState::default();restored.restore(1,&before);
        assert_eq!(restored.vars(scope,defaults),values);
        rt.update(|s,_|apply_visual_value(s,scope,"note".into(),RuntimeValue::Text("preset".into())));rt.frame(0.016);
        assert_eq!(rt.state.visual.vars(scope,defaults)["note"],RuntimeValue::Text("preset".into()));
        if let Some(edit)=rt.state.visual.edits.get(&(scope,"note".into())){assert_eq!(edit.text,"preset");}
        assert_eq!(rt.state.visual.vars(scope,defaults)["changes"],RuntimeValue::Num(2.));
    }
    #[test]
    fn native_reactive_layout_motion_uses_rune_frames(){
        thread_local! { static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v51_motion.jsx"),"\n```")); }
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let state=State::new(store,"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(1,s,&kit(),"test")),(700.,600.),rune::Env::new(true,1.));
        let key="v-1-0-root-0-1-box";
        let pose=|rt:&rune::Runtime<State>|rt.elements().into_iter().find(|e|e.key.as_deref()==Some(key)).expect("motion box");
        let click=|rt:&mut rune::Runtime<State>,caption:&str| {
            let button=rt.elements().into_iter().find(|e|e.role=="button"&&e.label.as_deref()==Some(caption)).unwrap_or_else(||panic!("Missing button {caption}"));
            let [x,y,w,h]=button.rect;rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);rt.frame(0.);
        };
        rt.frame(0.);let initial=pose(&rt);assert!((initial.rect[2]-100.).abs()<1.&&initial.opacity>0.99);
        click(&mut rt,"Toggle transition");
        let snapshot=rt.state.visual.snapshot(1).unwrap();
        let builds=render_build_counts();
        rt.frame(0.2);let middle=pose(&rt);
        eprintln!("motion initial {:?} {} {:?}; middle {:?} {} {:?} radius {}",initial.rect,initial.opacity,initial.fill,middle.rect,middle.opacity,middle.fill,middle.radius);
        assert!((100.0..240.).contains(&middle.rect[2]),"intermediate width {:?}",middle.rect);
        assert!((0.6..1.).contains(&middle.opacity),"intermediate opacity {}",middle.opacity);
        assert!((6.0..24.).contains(&middle.radius),"intermediate radius {}",middle.radius);
        assert_ne!(middle.fill,initial.fill);assert_ne!(middle.fill,c("#397f79"));
        assert_eq!(rt.state.visual.snapshot(1).unwrap(),snapshot,"presentation frames are not state writes");
        assert_eq!(render_build_counts(),builds,"native motion does not rebuild DSL on every frame");
        rt.frame(0.25);for _ in 0..30{rt.frame(1./60.);}
        let settled=pose(&rt);assert!((settled.rect[2]-240.).abs()<0.5);assert!((settled.rect[3]-88.).abs()<0.5);
        assert!((settled.rect[0]-initial.rect[0]-32.).abs()<1.);assert!((settled.opacity-0.6).abs()<0.01);assert!((settled.radius-24.).abs()<0.1);
        let target=c("#397f79");assert!((settled.fill.r-target.r).abs()<0.002&&(settled.fill.g-target.g).abs()<0.002&&(settled.fill.b-target.b).abs()<0.002);
        let before=render_build_counts();click(&mut rt,"Unrelated change");rt.frame(0.02);assert!((pose(&rt).rect[2]-240.).abs()<0.5);
        assert_eq!(before.get("root-0-1"),render_build_counts().get("root-0-1"),"unrelated state must not rebuild animated Box");
        click(&mut rt,"Toggle transition");rt.frame(0.1);let returning=pose(&rt);
        assert!((100.0..240.).contains(&returning.rect[2]));
        click(&mut rt,"Toggle transition");let retarget=pose(&rt);
        assert!((retarget.rect[2]-returning.rect[2]).abs()<1.,"retarget must not jump to the previous endpoint");
        for _ in 0..60{rt.frame(1./60.);}
        assert!((pose(&rt).rect[2]-240.).abs()<0.5);
        rt.set_system_reduced_motion(true);click(&mut rt,"Toggle transition");rt.frame(0.016);let reduced=pose(&rt);
        assert!((reduced.rect[2]-100.).abs()<0.5&& (reduced.rect[0]-initial.rect[0]).abs()<0.5);
    }
    #[test]
    fn native_pure_scene_reuses_only_unchanged_dependency_values(){
        const SOURCE:&str=r#"state n=2;state hue='#257b83';state visible=true;state label='First';state other=0;<Column><Value label='Unrelated' value={other}/><Graphics width={200} height={100}><SceneGroup visible={visible}><SceneShape id='dots' repeat={{count:n,limit:4}} geometry={{kind:'circle',center:[30+20*shape_index,25],radius:8}} fill={hue}/><SceneLabel at={[10,50]} size={[120,25]} text='{{label}}'/></SceneGroup></Graphics></Column>"#;
        assert!(dsl::parse(SOURCE).is_ok(), "fixture must compile");
        thread_local! { static FIXTURE:Presentation=Presentation::parse(&format!("```agent-ui\n{SOURCE}\n```")); }
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let state=State::new(store,"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(1,s,&kit(),"test")),(700.,600.),rune::Env::new(true,1.));
        rt.frame(0.);reset_render_build_counts();
        let scope=Scope{message:1,block:0};
        let change=|rt:&mut rune::Runtime<State>,key:&str,value:RuntimeValue|{rt.update(|s,_|apply_visual_value(s,scope,key.into(),value));rt.frame(0.016);};
        change(&mut rt,"other",RuntimeValue::Num(1.));
        assert_eq!(render_build_counts().get("root-0-1"),None);
        assert_eq!(render_build_counts().get("root-0-0"),Some(&1));
        for (i,(k,value)) in [("n",RuntimeValue::Num(3.)),("hue",RuntimeValue::Text("#d5a74e".into())),("label",RuntimeValue::Text("Second".into())),("visible",RuntimeValue::Bool(false)),("visible",RuntimeValue::Bool(true))].into_iter().enumerate(){
            change(&mut rt,k,value);assert_eq!(render_build_counts().get("root-0-1"),Some(&(i+1)),"{k}");
        }
        change(&mut rt,"other",RuntimeValue::Num(2.));assert_eq!(render_build_counts().get("root-0-1"),Some(&5));
    }
    #[test]
    #[ignore = "manual paired CPU profile; run with --test-threads=1"]
    fn profile_unchanged_graphics_frames(){
        use serde_json::json;
        let groups=(0..4).map(|i|json!({"type":"group","translate":[240,65+55*i],"rotation":{"var":"phase"},"nodes":[{"type":"shape","id":format!("row{i}"),"repeat":{"count":16,"limit":16},"geometry":{"kind":"circle","center":[{"op":"add","args":[-120,{"op":"mul","args":[16,{"var":"shape_index"}]}]},0],"radius":5},"fill":{"var":"paint"}}]})).collect::<Vec<_>>();
        let doc=json!({"type":"document","state":{"phase":0,"other":0,"paint":"#628cae"},"children":[{"type":"value","label":"Other work","value":{"var":"other"}},{"type":"graphics","spec":{"width":480,"height":300,"nodes":groups}}]});
        let source=doc.to_string();assert!(dsl::parse(&source).is_ok());
        thread_local! { static PROFILE:std::cell::RefCell<Option<Presentation>>=const{std::cell::RefCell::new(None)}; }
        PROFILE.with(|p|*p.borrow_mut()=Some(Presentation::parse(&format!("```agent-ui\n{source}\n```"))));
        fn run(dependent:bool)->(Vec<f64>,usize){
            let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
            let state=State::new(store,"test".into());
            let mut rt=rune::Runtime::new(state,|s:&State,_|PROFILE.with(|p|p.borrow().as_ref().unwrap().render(1,s,&kit(),"test")),(700.,600.),rune::Env::new(true,1.));
            rt.frame(0.);
            let scope=Scope{message:1,block:0};reset_render_build_counts();
            let mut samples=Vec::new();
            for i in 0..100{
                let t=std::time::Instant::now();
                rt.update(|s,_|apply_visual_value(s,scope,if dependent{"phase"}else{"other"}.into(),RuntimeValue::Num((i+1) as f64/20.)));
                std::hint::black_box(rt.frame(1./60.));
                if i>=20{samples.push(t.elapsed().as_secs_f64()*1000.);}
            }
            let builds=render_build_counts().get("root-1").copied().unwrap_or(0);
            if dependent{assert_eq!(builds,100);}else{assert_eq!(render_build_counts().get("root-0").copied(),Some(100));}
            (samples,builds)
        }
        let mut unrelated=Vec::new();let mut changed=Vec::new();let mut unchanged_builds=0;let mut changed_builds=0;
        for dependent in [false,true,true,false]{let (samples,builds)=run(dependent);if dependent{changed.extend(samples);changed_builds+=builds;}else{unrelated.extend(samples);unchanged_builds+=builds;}}
        for (name,times,builds) in [("unrelated",&mut unrelated,unchanged_builds),("dependent",&mut changed,changed_builds)]{
            times.sort_by(f64::total_cmp);let n=times.len();
            println!("{name}: samples={n} scene_builds={builds} median_ms={:.4} p95_ms={:.4}",times[n/2],times[(n*95/100).min(n-1)]);
        }
    }
    #[test]
    fn native_ordered_scene_picks_topmost_interactive_shape(){
        thread_local! { static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v53_ordered_scene.jsx"),"\n```")); }
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let state=State::new(store,"test".into());
        let Node::Document{state:defaults,..}=dsl::parse(include_str!("../tests/fixtures/v53_ordered_scene.jsx")).unwrap() else{panic!()};
        let scope=Scope{message:1,block:0};
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(1,s,&kit(),"test")),(700.,600.),rune::Env::new(true,1.));
        rt.frame(0.);
        let click=|rt:&mut rune::Runtime<State>,x:f32,y:f32|{rt.pointer_down(x,y);rt.pointer_up(x,y);rt.frame(0.016);};
        let select=|rt:&mut rune::Runtime<State>,x:f32,y:f32,expected:&str|{
            let scene=rt.elements().into_iter().find(|e|e.key.as_deref().is_some_and(|k|k.starts_with("scene-key-1-0-"))).expect("scene");
            let [sx,sy,w,h]=scene.rect;assert!(w>0.&&h>0.);
            click(rt,sx+x*w/360.,sy+y*h/200.);
            assert_eq!(rt.state.visual.vars(scope,&defaults)["picked"],RuntimeValue::Text(expected.into()));
        };
        for (x,y,expected) in [(20.,20.,"back"),(100.,55.,"middle"),(155.,80.,"core"),(180.,105.,"cap"),(210.,115.,"front")]{select(&mut rt,x,y,expected);}
        let toggle=|rt:&mut rune::Runtime<State>|{
            let e=rt.elements().into_iter().find(|e|e.role=="button"&&e.label.as_deref()==Some("Toggle assembly")).unwrap();
            let [x,y,w,h]=e.rect;click(rt,x+w/2.,y+h/2.);
        };
        toggle(&mut rt);assert_eq!(rt.state.visual.vars(scope,&defaults)["showGroup"],RuntimeValue::Bool(false));
        select(&mut rt,180.,105.,"back");select(&mut rt,210.,115.,"front");
        toggle(&mut rt);select(&mut rt,180.,105.,"cap");
    }
    #[test]
    fn native_keyed_scene_clicks_use_current_identity_and_cancel_held_reorder(){
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v67_keys/interactive.jsx"),"\n```"));}
        let root=dsl::parse(include_str!("../tests/fixtures/v67_keys/interactive.jsx")).unwrap();
        let Node::Document{state:defaults,children,..}=&root else{panic!()};let Node::Card{children,..}=&children[0]else{panic!()};let Node::Graphics{spec}=&children[2]else{panic!()};assert!(spec.flow);
        let scope=Scope{message:67,block:0};let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let state=State::new(store,"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(67,s,&kit(),"test")),(700.,600.),rune::Env::new(true,1.));rt.frame(0.);
        let point=|rt:&rune::Runtime<State>,i:usize|{
            let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("scene-key-67-0-"))).unwrap().rect;
            let values=rt.state.visual.vars(scope,defaults);
            let count=if values["limit"].num().unwrap()<=6.{1}else{3};
            let cw=(w-8.-12.*(count-1) as f32)/count as f32;
            (x+4.+cw/2.+(cw+12.)*i as f32,y+h/2.)
        };
        let settle=|rt:&mut rune::Runtime<State>|{rt.frame(0.016);rt.settle_all();rt.frame(0.016);};
        let click=|rt:&mut rune::Runtime<State>,i:usize|{let(x,y)=point(rt,i);rt.pointer_down(x,y);rt.pointer_up(x,y);settle(rt);};
        settle(&mut rt);click(&mut rt,1);
        let values=rt.state.visual.vars(scope,defaults);assert_eq!(values["picked"],RuntimeValue::Text("b".into()));assert_eq!(values["total"].num(),Some(8.));assert_eq!(values["clicks"].num(),Some(1.));
        let selected=values["selected"].clone();
        let (x,y)=point(&rt,0);rt.pointer_down(x,y);rt.frame(0.016);
        rt.update(|s,_|apply_visual_value(s,scope,"reverse".into(),RuntimeValue::Bool(true)));settle(&mut rt);
        rt.pointer_up(x,y);settle(&mut rt);
        let values=rt.state.visual.vars(scope,defaults);assert_eq!(values["clicks"].num(),Some(1.));assert_eq!(values["selected"],selected);
        click(&mut rt,0);let values=rt.state.visual.vars(scope,defaults);assert_eq!(values["picked"],RuntimeValue::Text("c".into()));assert_eq!(values["total"].num(),Some(20.));
        rt.update(|s,_|apply_visual_value(s,scope,"limit".into(),RuntimeValue::Num(6.)));settle(&mut rt);
        click(&mut rt,1);assert_eq!(rt.state.visual.vars(scope,defaults)["clicks"].num(),Some(2.));
        click(&mut rt,0);let values=rt.state.visual.vars(scope,defaults);assert_eq!(values["picked"],RuntimeValue::Text("a".into()));assert_eq!(values["total"].num(),Some(24.));
        let payload=rt.state.visual.snapshot(67).unwrap();let mut restored=VisualState::default();restored.restore(67,&payload);assert_eq!(restored.vars(scope,defaults),values);
    }
    #[test]
    fn native_table_identity_column_sorts_filters_and_selects_without_duplicate_fields(){
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v73_mixed/identity-table.jsx"),"\n```"));}
        let Node::Document{state:defaults,..}=dsl::parse(include_str!("../tests/fixtures/v73_mixed/identity-table.jsx")).unwrap()else{panic!()};
        let scope=Scope{message:730,block:0};let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let state=State::new(store,"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(730,s,&kit(),"test")),(600.,600.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..8{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);};
        let rect=|rt:&rune::Runtime<State>,key:&str|rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap_or_else(||panic!("Missing {key}")).rect;
        let click=|rt:&mut rune::Runtime<State>,key:&str|{let [x,y,w,h]=rect(rt,key);rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);};
        let base="v-730-0-root-0-1";let row=|id:&str|format!("{base}-row-{}",crate::collection::row_key(id));
        settle(&mut rt);click(&mut rt,&format!("{base}-header-0"));click(&mut rt,&format!("{base}-header-0"));
        assert_eq!(rt.state.visual.vars(scope,&defaults)["sort"],RuntimeValue::Text("id:desc".into()));
        assert!(rect(&rt,&row("serving"))[1]<rect(&rt,&row("recovery"))[1]);
        click(&mut rt,&row("schema"));assert_eq!(rt.state.visual.vars(scope,&defaults)["selected"],RuntimeValue::Text("schema".into()));
        rt.update(|s,_|apply_visual_value(s,scope,"query".into(),RuntimeValue::Text("SCHEMA".into())));settle(&mut rt);
        assert!(rt.elements().iter().all(|e|e.exiting||e.key.as_deref()!=Some(&row("serving"))));
        assert!(rect(&rt,&row("schema"))[3]>0.);
        assert_eq!(rt.state.visual.vars(scope,&defaults)["selected"],RuntimeValue::Text("schema".into()));
    }
    #[test]
    fn form_and_table_events_reject_stale_payloads_and_hidden_rows(){
        let root=dsl::parse("state note='original';state query='';state picked='';state visible=true;collection runs={schema:{label:'text'},capacity:2,rows:[{id:'a',values:{label:'Formation'}},{id:'b',values:{label:'Serving'}}]};<Column><Form title='Review' submitLabel='Submit' fields={[{var:'note',required:true}]}><Input bind={note} label='Note'/></Form><DataTable each={runs} query='query' selection='picked' columns={[{field:'label',label:'Run'}]}/></Column>").unwrap();
        let Node::Document{state:defaults,datasets,derived,children,..}=&root else{panic!()};let Node::Column{children:content,..}=&children[0]else{panic!()};
        let Node::Form{title,fields,..}=&content[0]else{panic!()};let Node::DataTable{source,columns,query,sort,selection}=&content[1]else{panic!()};
        let scope=Scope{message:760,block:0};let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let mut state=State::new(store,"test".into());
        let context=||ControlEventContext{defaults:Rc::new(defaults.clone()),bindings:Rc::new(BTreeMap::new()),lexical:vec![LexicalFrame::Guard{condition:serde_json::from_str(r#"{"var":"visible"}"#).unwrap(),expected:true}].into(),handler:dsl::ChangeHandler::default(),plan:crate::render_plan::RenderPlan::new(root.clone()),derived_plan:crate::data_ui::DerivedPlan::compile_in(crate::data_ui::document_names(defaults,datasets).unwrap(),derived).unwrap()};
        let form=FormEvent{scope,context:context(),title:title.clone(),fields:fields.clone(),preview:Some(dsl::form_projection(fields,defaults,"Review").unwrap())};
        assert!(form.checked_payload(&state).unwrap().contains("original"));
        apply_visual_value(&mut state,scope,"note".into(),RuntimeValue::Text("new".into()));assert!(form.checked_payload(&state).is_err());
        let table=TableEvent{scope,context:context(),source:source.clone(),columns:columns.clone(),query:query.clone(),sort:sort.clone(),selection:selection.clone()};
        table.select(&mut state,"a").unwrap();apply_visual_value(&mut state,scope,"query".into(),RuntimeValue::Text("Formation".into()));assert!(table.select(&mut state,"b").is_err());assert_eq!(state.visual.vars(scope,defaults)["picked"],RuntimeValue::Text("a".into()));
        apply_visual_value(&mut state,scope,"visible".into(),RuntimeValue::Bool(false));assert!(table.select(&mut state,"a").is_err());assert!(form.checked_payload(&state).is_err());
    }
    #[test]
    fn form_projection_checks_labels_and_container_visibility() {
        let root=dsl::parse("state n=2;state caption='Original label';state other=0;state page='review';state opened=true;<Form title='Review' submitLabel='Send' fields={[{name:'score',value:n*2,label:caption}]}/>").unwrap();
        let Node::Document{state:defaults,datasets,derived,children,..}=&root else{panic!()};let Node::Form{title,fields,..}=&children[0]else{panic!()};
        let scope=Scope{message:780,block:0};let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let mut state=State::new(store,"test".into());
        let guards=vec![LexicalFrame::ValueGuard{var:"page".into(),expected:RuntimeValue::Text("review".into())},LexicalFrame::ValueGuard{var:"opened".into(),expected:RuntimeValue::Bool(true)},LexicalFrame::PopupGuard{path:"settings".into()}];
        let context=ControlEventContext{defaults:Rc::new(defaults.clone()),bindings:Rc::new(BTreeMap::new()),lexical:guards.into(),handler:dsl::ChangeHandler::default(),plan:crate::render_plan::RenderPlan::new(root.clone()),derived_plan:crate::data_ui::DerivedPlan::compile_in(crate::data_ui::document_names(defaults,datasets).unwrap(),derived).unwrap()};
        let preview=dsl::form_projection(fields,defaults,"Review").unwrap();let revision=preview.revision();
        let form=FormEvent{scope,context,title:title.clone(),fields:fields.clone(),preview:Some(preview)};
        assert!(form.checked_payload(&state).is_err());state.visual.active_popup=Some((scope,"settings".into()));assert!(form.checked_payload(&state).is_ok());
        apply_visual_value(&mut state,scope,"other".into(),RuntimeValue::Num(7.));assert!(form.checked_payload(&state).is_ok());
        apply_visual_value(&mut state,scope,"caption".into(),RuntimeValue::Text("New label".into()));
        let new=dsl::form_projection(fields,&state.visual.vars(scope,defaults),"Review").unwrap();assert_ne!(new.revision(),revision);assert_eq!(new.payload,form.preview.as_ref().unwrap().payload);assert!(form.checked_payload(&state).unwrap_err().contains("changed"));
        apply_visual_value(&mut state,scope,"caption".into(),RuntimeValue::Text("Original label".into()));assert!(form.checked_payload(&state).is_ok());
        apply_visual_value(&mut state,scope,"page".into(),RuntimeValue::Text("details".into()));assert!(form.checked_payload(&state).is_err());
        apply_visual_value(&mut state,scope,"page".into(),RuntimeValue::Text("review".into()));apply_visual_value(&mut state,scope,"opened".into(),RuntimeValue::Bool(false));assert!(form.checked_payload(&state).is_err());
        apply_visual_value(&mut state,scope,"opened".into(),RuntimeValue::Bool(true));state.visual.active_popup=None;assert!(form.checked_payload(&state).is_err());
    }
    #[test]
    fn native_field_feedback_isolates_scoped_input_accessibility() {
        const SOURCE:&str=concat!("```agent-ui\n",include_str!("../tests/fixtures/v81_feedback/review.jsx"),"\n```");
        assert!(dsl::parse(include_str!("../tests/fixtures/v81_feedback/review.jsx")).is_ok());
        thread_local!{static FIXTURE:Presentation=Presentation::parse(SOURCE);static MID:std::cell::Cell<i64>=const{std::cell::Cell::new(0)};}
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let agent=store.connect("test","Test",None).unwrap();let mid=store.send_agent("test",&agent.session_token,SOURCE,"feedback-fixture").unwrap();
        MID.set(mid);let mut rt=rune::Runtime::new(State::new(store,"test".into()),|s:&State,_|FIXTURE.with(|p|p.render(MID.get(),s,&kit(),"test")),(600.,1000.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..8{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);};
        let verify=|rt:&rune::Runtime<State>,formation:bool,serving:bool|{
            let nodes=rt.accessibility_tree().nodes;
            for (name,invalid) in [("Formation",formation),("Serving",serving)] {
                let expected=format!("{name} note");
                let (_,node)=nodes.iter().find(|(_,n)|matches!(n.role(),rune::a11y::Role::TextInput|rune::a11y::Role::MultilineTextInput)&&n.label()==Some(expected.as_str())).unwrap_or_else(||panic!("Missing {expected}"));
                assert_eq!(node.invalid().is_some(),invalid,"{name}");
                assert_eq!(node.description().is_some_and(|s|s.contains("needs a note")),invalid,"{name}");
            }
        };
        settle(&mut rt);verify(&rt,true,true);
        let click=|rt:&mut rune::Runtime<State>,caption:&str|{let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.label.as_deref()==Some(caption)&&(e.role=="button"||e.role=="checkbox")).unwrap().rect;rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);};
        click(&mut rt,"Fill Formation");verify(&rt,false,true);
        click(&mut rt,"Include Serving");verify(&rt,false,false);
        click(&mut rt,"Include Serving");verify(&rt,false,true);
    }

    #[test]
    fn native_keyed_row_feedback_tracks_single_form_projection() {
        const SOURCE:&str=concat!("```agent-ui\n",include_str!("../tests/fixtures/v82_row_checks/review.jsx"),"\n```");
        thread_local!{static FIXTURE:Presentation=Presentation::parse(SOURCE);static MID:std::cell::Cell<i64>=const{std::cell::Cell::new(0)};}
        dsl::parse(include_str!("../tests/fixtures/v82_row_checks/review.jsx")).unwrap();
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let agent=store.connect("test","Test",None).unwrap();let mid=store.send_agent("test",&agent.session_token,SOURCE,"row-feedback").unwrap();
        MID.set(mid);let mut rt=rune::Runtime::new(State::new(store.clone(),"test".into()),|s:&State,_|FIXTURE.with(|p|p.render(MID.get(),s,&kit(),"test")),(850.,1400.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..8{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);};
        let verify=|rt:&rune::Runtime<State>,name:&str,invalid:Option<bool>|{
            let nodes=rt.accessibility_tree().nodes;let expected=format!("{name} note");
            let node=nodes.iter().find(|(_,n)|matches!(n.role(),rune::a11y::Role::TextInput|rune::a11y::Role::MultilineTextInput)&&n.label()==Some(expected.as_str()));
            assert_eq!(node.map(|(_,n)|n.invalid().is_some()),invalid,"{name}");
            if invalid==Some(true){assert!(node.unwrap().1.description().is_some_and(|s|s.contains(&format!("{name} needs a note"))));}
        };
        let click=|rt:&mut rune::Runtime<State>,caption:&str|{let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.label.as_deref()==Some(caption)&&(e.role=="button"||e.role=="checkbox")).unwrap_or_else(||panic!("Missing {caption}")).rect;rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);};
        settle(&mut rt);verify(&rt,"Formation",Some(true));verify(&rt,"Serving",Some(true));verify(&rt,"Recovery",Some(false));
        click(&mut rt,"Move Formation");verify(&rt,"Formation",Some(true));verify(&rt,"Serving",Some(true));
        click(&mut rt,"Fill Formation");verify(&rt,"Formation",Some(false));verify(&rt,"Serving",Some(true));
        click(&mut rt,"Toggle Serving");verify(&rt,"Serving",Some(false));
        click(&mut rt,"Show inactive");verify(&rt,"Serving",None);verify(&rt,"Recovery",None);
        click(&mut rt,"Show inactive");verify(&rt,"Serving",Some(false));
        click(&mut rt,"Toggle Serving");verify(&rt,"Serving",Some(true));
        click(&mut rt,"Remove Serving");verify(&rt,"Serving",None);verify(&rt,"Formation",Some(false));
        click(&mut rt,"Submit batch");
        let outgoing=&rt.state.visual_submission_attempts;assert_eq!(outgoing.len(),1);
        assert_eq!(store.history("test").unwrap().len(),1,"a historical form cannot append a user message");
        let payload:serde_json::Value=serde_json::from_str(outgoing[0].split_once('\n').unwrap().1).unwrap();assert_eq!(payload,serde_json::json!({"form":"Review batch","values":{"reviews":[{"id":"a","label":"Formation","note":"reviewed","active":true}]}}));
    }

    #[test]
    fn native_scoped_derived_cache_reuses_only_current_keyed_instances(){
        const SOURCE:&str=concat!("```agent-ui\n",include_str!("../tests/fixtures/v84_snapshots/mixed.jsx"),"\n```");
        thread_local!{static FIXTURE:Presentation=Presentation::parse(SOURCE);}
        dsl::parse(include_str!("../tests/fixtures/v84_snapshots/mixed.jsx")).unwrap();
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut rt=rune::Runtime::new(State::new(store,"test".into()),|s:&State,_|FIXTURE.with(|p|p.render(830,s,&kit(),"test")),(900.,1800.),rune::Env::new(true,1.));
        let stats=||FIXTURE.with(|p|{let Segment::Visual(Ok(v),_,_)=&p.segments[0]else{panic!("fixture failed")};let c=v.lexical_cache.borrow();(c.evaluations,c.live_entries())});
        let snapshot_stats=|rt:&rune::Runtime<State>,name:&str|FIXTURE.with(|p|{
            let Segment::Visual(Ok(v),_,_)=&p.segments[0]else{panic!("fixture failed")};
            let Node::Document{datasets,..}=v.render_plan.root()else{panic!("expected document")};
            rt.state.visual.dataset_snapshot(Scope{message:830,block:0},name,&datasets[name]).clone()
        });
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..8{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);};
        let check=|rt:&rune::Runtime<State>,group:&str,run:&str,value:&str|{
            let caption=format!("Score {group}-{run}");let nodes=rt.elements();
            let e=nodes.iter().find(|e|!e.exiting&&e.text.as_deref()==Some(caption.as_str())).unwrap_or_else(||panic!("Missing {caption}"));
            let parent=e.path.rsplit_once('/').map(|(p,_)|p).unwrap_or(&e.path);
            let same=nodes.iter().any(|n|!n.exiting&&n.text.as_deref()==Some(value)&&n.path.starts_with(parent));
            assert!(same,"{caption} expected {value}, path {}",e.path);
        };
        settle(&mut rt);assert_eq!(stats(),(12,6));check(&rt,"a","x","12");check(&rt,"b","x","30");
        let groups=snapshot_stats(&rt,"groups");let initial_runs=snapshot_stats(&rt,"runs");
        assert_eq!(groups.read_counts(),(1,1));assert_eq!(initial_runs.read_counts(),(1,1));
        let click=|rt:&mut rune::Runtime<State>,caption:&str,delta:usize,live:usize|{
            let before=stats().0;
            let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.label.as_deref()==Some(caption)&&e.role=="button").unwrap_or_else(||panic!("Missing {caption}")).rect;
            rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);
            assert_eq!(stats(),(before+delta,live),"{caption}");println!("{caption}: evaluations={delta}, live={live}");
        };
        click(&mut rt,"Unrelated",0,6);click(&mut rt,"Bump a-x",1,6);check(&rt,"a","x","13");check(&rt,"b","x","30");
        assert!(snapshot_stats(&rt,"runs").shares_storage(&initial_runs));assert_eq!(initial_runs.read_counts(),(1,1));
        click(&mut rt,"Change X",4,6);check(&rt,"a","x","37");check(&rt,"b","x","90");
        let updated=snapshot_stats(&rt,"runs");assert!(!updated.shares_storage(&initial_runs));assert_eq!(updated.read_counts(),(1,1));
        click(&mut rt,"Move X",0,6);check(&rt,"a","x","37");click(&mut rt,"Toggle groups",0,3);click(&mut rt,"Toggle groups",6,6);check(&rt,"b","x","90");
        click(&mut rt,"Change factor",12,6);check(&rt,"a","x","55");check(&rt,"b","x","135");
        click(&mut rt,"Remove X",0,4);click(&mut rt,"Restore X",4,6);check(&rt,"a","x","18");check(&rt,"b","x","45");
        assert!(snapshot_stats(&rt,"groups").shares_storage(&groups));assert_eq!(groups.read_counts(),(1,1));
        assert_eq!(snapshot_stats(&rt,"runs").read_counts(),(1,1));assert_eq!(updated.read_counts(),(1,1));
        println!("Initial and updated run versions, unchanged groups: one validation and one projection each across render/event reads");
    }

    #[test]
    fn native_nested_slot_forms_submit_exact_whitelist_and_cancel_changed_press(){
        const SOURCE:&str=concat!("```agent-ui\n",include_str!("../tests/fixtures/v78_forms/review.jsx"),"\n```");
        thread_local!{static FIXTURE:Presentation=Presentation::parse(SOURCE);static MID:std::cell::Cell<i64>=const{std::cell::Cell::new(0)};}
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let agent=store.connect("test","Test",None).unwrap();let mid=store.send_agent("test",&agent.session_token,SOURCE,"form-fixture").unwrap();let scope=Scope{message:mid,block:0};let state=State::new(store.clone(),"test".into());
        MID.set(mid);let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(MID.get(),s,&kit(),"test")),(850.,1800.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..8{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);};
        let find=|rt:&rune::Runtime<State>,outer:&str,part:&str|rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.contains(&format!("-item-{}",crate::collection::row_key(outer)))&&k.contains(part))).unwrap_or_else(||panic!("Missing {outer}/{part}"));
        let click=|rt:&mut rune::Runtime<State>,rect:[f32;4]|{let [x,y,w,h]=rect;rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);};
        let user_messages=|rt:&rune::Runtime<State>|rt.state.visual_submission_attempts.clone();
        settle(&mut rt);
        for (outer,inner) in [("a","62"),("b","61")] {
            let row=find(&rt,outer,&format!("-row-{inner}")).rect;click(&mut rt,row);
            let block=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.ends_with(&format!("-item-{}",crate::collection::row_key(outer))))).unwrap().rect;
            let checkbox=rt.elements().into_iter().find(|e|!e.exiting&&e.role=="checkbox"&&e.rect[1]>=block[1]&&e.rect[1]<block[1]+block[3]).expect("scoped confirmation checkbox");
            click(&mut rt,checkbox.rect);
        }
        assert!(user_messages(&rt).is_empty());
        let old=find(&rt,"a","-submit-");let [x,y,w,h]=old.rect;rt.pointer_down(x+w/2.,y+h/2.);rt.frame(0.016);
        let note_key=rt.state.visual.overrides[&scope].keys().find(|k|k.starts_with("@runs/61/")&&k.ends_with("/__cmp_review_confirmed")).expect("actual instance binding").replace("/__cmp_review_confirmed","/__cmp_review_note");
        rt.update(|s,_|apply_visual_value(s,scope,note_key.clone(),RuntimeValue::Text("updated note".into())));settle(&mut rt);
        let changed=find(&rt,"a","-submit-");assert_ne!(changed.key,old.key,"a different preview must have a different press identity");
        rt.pointer_up(x+w/2.,y+h/2.);settle(&mut rt);assert!(user_messages(&rt).is_empty(),"held press sent a changed preview");
        let elements=rt.elements();assert!(elements.iter().any(|e|e.text.as_deref()==Some("Normalized score · score")));assert!(elements.iter().any(|e|e.text.as_deref()==Some("1.3333333333333333")));
        let button=find(&rt,"a","-submit-").rect;click(&mut rt,button);let messages=user_messages(&rt);assert_eq!(messages.len(),1);
        let payload:serde_json::Value=serde_json::from_str(messages[0].split_once('\n').unwrap().1).unwrap();assert_eq!(payload,serde_json::json!({"form":"Review Formation","values":{"run_id":"a","selected_id":"b","note":"updated note","confirmed":true,"score":4./3.}}));
        let button=find(&rt,"b","-submit-").rect;click(&mut rt,button);let messages=user_messages(&rt);assert_eq!(messages.len(),2);
        let payload:serde_json::Value=serde_json::from_str(messages[1].split_once('\n').unwrap().1).unwrap();assert_eq!(payload,serde_json::json!({"form":"Review Serving","values":{"run_id":"b","selected_id":"a","note":"review","confirmed":true,"score":7./3.}}));
    }
    #[test]
    fn native_multistep_form_reacts_to_dataset_validation_without_new_state() {
        const SOURCE:&str=concat!("```agent-ui\n",include_str!("../tests/fixtures/v79_validation/deployment.jsx"),"\n```");
        thread_local!{static FIXTURE:Presentation=Presentation::parse(SOURCE);static MID:std::cell::Cell<i64>=const{std::cell::Cell::new(0)};}
        let Node::Document{datasets,..}=dsl::parse(include_str!("../tests/fixtures/v79_validation/deployment.jsx")).unwrap()else{panic!()};
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let agent=store.connect("test","Test",None).unwrap();let mid=store.send_agent("test",&agent.session_token,SOURCE,"form-validation").unwrap();let scope=Scope{message:mid,block:0};let state=State::new(store.clone(),"test".into());
        MID.set(mid);let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(MID.get(),s,&kit(),"test")),(400.,1250.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..8{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);};
        let find_key=|rt:&rune::Runtime<State>,part:&str|rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.contains(part))).unwrap_or_else(||panic!("Missing {part}"));
        let click=|rt:&mut rune::Runtime<State>,rect:[f32;4]|{let [x,y,w,h]=rect;rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);};
        let button=|rt:&rune::Runtime<State>,caption:&str|rt.elements().into_iter().find(|e|!e.exiting&&e.role=="button"&&e.label.as_deref()==Some(caption)).unwrap_or_else(||panic!("Missing button {caption}")).rect;
        let has=|rt:&rune::Runtime<State>,s:&str|rt.elements().iter().any(|e|!e.exiting&&e.text.as_deref()==Some(s)&&!e.text_cut);
        let messages=|rt:&rune::Runtime<State>|rt.state.visual_submission_attempts.clone();
        settle(&mut rt);
        for text in ["3 of 3 fields need attention","Available workers: 4","Change note is required","Review confirmation must be selected"]{assert!(has(&rt,text),"Missing {text}");}
        assert!(find_key(&rt,"-preview").scroll_axes[1]);
        let disabled=find_key(&rt,"-submit-invalid").rect;click(&mut rt,disabled);assert!(messages(&rt).is_empty());
        let choose=button(&rt,"Use four workers");click(&mut rt,choose);assert!(has(&rt,"2 of 3 fields need attention"));assert!(!has(&rt,"Available workers: 4"));
        let tab=find_key(&rt,"-tab-1").rect;click(&mut rt,tab);let preset=button(&rt,"Use suggested note");click(&mut rt,preset);assert!(has(&rt,"1 of 3 fields need attention"));
        let checkbox=rt.elements().into_iter().find(|e|!e.exiting&&e.role=="checkbox").expect("confirmation");click(&mut rt,checkbox.rect);
        assert!(has(&rt,"Submission preview"));assert!(!has(&rt,"Field validation"));assert!(messages(&rt).is_empty());
        let ready=find_key(&rt,"-submit-");assert!(!ready.key.as_deref().unwrap().ends_with("invalid"));
        let [x,y,w,h]=ready.rect;rt.pointer_down(x+w/2.,y+h/2.);rt.frame(0.016);
        rt.update(|s,_|s.visual.commit_mutation(scope,Vars::new(),&datasets,&[("pools".into(),ResolvedEdit::Update{id:"east".into(),values:BTreeMap::from([("free".into(),RuntimeValue::Num(1.))])})]).unwrap());settle(&mut rt);
        assert!(has(&rt,"Available workers: 3"));assert!(find_key(&rt,"-submit-invalid").rect[3]>0.);rt.pointer_up(x+w/2.,y+h/2.);settle(&mut rt);assert!(messages(&rt).is_empty());
        let restore=button(&rt,"Restore pool capacity");click(&mut rt,restore);assert!(has(&rt,"Submission preview"));
        let restored=find_key(&rt,"-submit-");assert_eq!(restored.key,ready.key,"only a check dependency changed, not the ready projection");click(&mut rt,restored.rect);
        let sent=messages(&rt);assert_eq!(sent.len(),1);assert_eq!(serde_json::from_str::<serde_json::Value>(sent[0].split_once('\n').unwrap().1).unwrap(),serde_json::json!({"form":"Deployment request","values":{"workers":4.,"note":"Routine deployment","confirmed":true}}));
        let snapshot=rt.state.visual.snapshot(mid).unwrap();let saved:serde_json::Value=serde_json::from_str(&snapshot).unwrap();assert_eq!(saved[0]["vars"]["step"],"review");assert_eq!(saved[0]["vars"].as_object().unwrap().len(),4);assert!(saved[0].get("validation").is_none());
    }
    #[test]
    fn native_conditional_form_uses_one_dataset_for_repeated_rows_preview_and_submit() {
        const SOURCE:&str=concat!("```agent-ui\n",include_str!("../tests/fixtures/v80_conditional/allocation.jsx"),"\n```");
        thread_local!{static FIXTURE:Presentation=Presentation::parse(SOURCE);static MID:std::cell::Cell<i64>=const{std::cell::Cell::new(0)};}
        let Node::Document{datasets,..}=dsl::parse(include_str!("../tests/fixtures/v80_conditional/allocation.jsx")).unwrap()else{panic!()};
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let agent=store.connect("test","Test",None).unwrap();let mid=store.send_agent("test",&agent.session_token,SOURCE,"form-conditional").unwrap();let scope=Scope{message:mid,block:0};let state=State::new(store.clone(),"test".into());
        MID.set(mid);let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(MID.get(),s,&kit(),"test")),(600.,1600.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..8{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);};
        let find_key=|rt:&rune::Runtime<State>,part:&str|rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.contains(part))).unwrap_or_else(||panic!("Missing {part}"));
        let click=|rt:&mut rune::Runtime<State>,rect:[f32;4]|{let [x,y,w,h]=rect;rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);};
        let control=|rt:&rune::Runtime<State>,role:&str,caption:&str|rt.elements().into_iter().find(|e|!e.exiting&&e.role==role&&e.label.as_deref()==Some(caption)).unwrap_or_else(||panic!("Missing {role} {caption}")).rect;
        let row_button=|rt:&rune::Runtime<State>,id:&str,caption:&str|{
            let row=find_key(rt,&format!("-item-{}",crate::collection::row_key(id))).rect;
            rt.elements().into_iter().find(|e|!e.exiting&&e.role=="button"&&e.label.as_deref()==Some(caption)&&e.rect[1]>=row[1]&&e.rect[1]<row[1]+row[3]).unwrap_or_else(||panic!("Missing row {id}/{caption}")).rect
        };
        let has=|rt:&rune::Runtime<State>,s:&str|rt.elements().iter().any(|e|!e.exiting&&e.text.as_deref()==Some(s));
        let messages=|rt:&rune::Runtime<State>|rt.state.visual_submission_attempts.clone();
        settle(&mut rt);
        assert!(has(&rt,"Allocations below one unit: 1"));assert!(has(&rt,"Requires one unit"));assert!(!has(&rt,"Advanced reason · note"));assert!(find_key(&rt,"-submit-invalid").rect[3]>0.);
        let checkbox=control(&rt,"checkbox","Include allocations");click(&mut rt,checkbox);assert!(has(&rt,"Submission preview"));assert!(!has(&rt,"Selected allocations · allocations"));assert!(!has(&rt,"Requires one unit"));
        let ready=find_key(&rt,"-submit-");let [x,y,w,h]=ready.rect;rt.pointer_down(x+w/2.,y+h/2.);rt.frame(0.016);
        rt.update(|s,_|apply_visual_value(s,scope,"advanced".into(),RuntimeValue::Bool(true)));settle(&mut rt);
        assert!(has(&rt,"Advanced reason is required"));rt.pointer_up(x+w/2.,y+h/2.);settle(&mut rt);assert!(messages(&rt).is_empty());
        let preset=control(&rt,"button","Use reviewed reason");click(&mut rt,preset);assert!(has(&rt,"Submission preview"));let checkbox=control(&rt,"checkbox","Include allocations");click(&mut rt,checkbox);assert!(has(&rt,"Allocations below one unit: 1"));
        let repair=row_button(&rt,"west","Add unit");click(&mut rt,repair);assert!(has(&rt,"Submission preview"));assert!(!has(&rt,"Requires one unit"));
        let exclude=row_button(&rt,"east","Exclude");click(&mut rt,exclude);let include=row_button(&rt,"north","Include");click(&mut rt,include);
        let ready=find_key(&rt,"-submit-");let [x,y,w,h]=ready.rect;rt.pointer_down(x+w/2.,y+h/2.);rt.frame(0.016);
        rt.update(|s,_|apply_visual_value(s,scope,"include_rows".into(),RuntimeValue::Bool(false)));settle(&mut rt);let changed=find_key(&rt,"-submit-");assert_ne!(changed.key,ready.key,"different included fields must change press identity");assert!(has(&rt,"Submission preview"));rt.pointer_up(x+w/2.,y+h/2.);settle(&mut rt);assert!(messages(&rt).is_empty());
        let checkbox=control(&rt,"checkbox","Include allocations");click(&mut rt,checkbox);
        let button=find_key(&rt,"-submit-").rect;click(&mut rt,button);let sent=messages(&rt);assert_eq!(sent.len(),1);
        assert_eq!(serde_json::from_str::<serde_json::Value>(sent[0].split_once('\n').unwrap().1).unwrap(),serde_json::json!({"form":"Allocation request","values":{"mode":"advanced","note":"Approved exception","allocations":[{"id":"west","units":1.},{"id":"north","units":3.}]}}));
        // Clear all enabled rows; the same required check rejects the typed empty array.
        rt.update(|s,_|s.visual.commit_mutation(scope,Vars::new(),&datasets,&[("pools".into(),ResolvedEdit::Update{id:"west".into(),values:BTreeMap::from([("enabled".into(),RuntimeValue::Bool(false))])}),("pools".into(),ResolvedEdit::Update{id:"north".into(),values:BTreeMap::from([("enabled".into(),RuntimeValue::Bool(false))])})]).unwrap());settle(&mut rt);
        assert!(has(&rt,"Selected allocations is required"));assert!(find_key(&rt,"-submit-invalid").rect[3]>0.);assert_eq!(messages(&rt).len(),1);
        let old_row=crate::collection::row_key("east");
        rt.update(|s,_|s.visual.commit_mutation(scope,Vars::new(),&datasets,&[("pools".into(),ResolvedEdit::Remove{id:"east".into()}),("pools".into(),ResolvedEdit::Insert{id:"south".into(),values:Vars::from([("region".into(),RuntimeValue::Text("South".into())),("units".into(),RuntimeValue::Num(2.)),("enabled".into(),RuntimeValue::Bool(true))])})]).unwrap());settle(&mut rt);
        assert!(!rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.contains(&format!("-item-{old_row}")))));
        assert!(has(&rt,"South"));assert!(has(&rt,"Submission preview"));let button=find_key(&rt,"-submit-").rect;click(&mut rt,button);let sent=messages(&rt);assert_eq!(sent.len(),2);
        assert_eq!(serde_json::from_str::<serde_json::Value>(sent[1].split_once('\n').unwrap().1).unwrap(),serde_json::json!({"form":"Allocation request","values":{"mode":"advanced","note":"Approved exception","allocations":[{"id":"south","units":2.}]}}));
    }
    #[test]
    fn form_preview_keeps_long_exact_json_in_local_scroll_viewport(){
        fn source()->serde_json::Value {let long="quoted text \" and \n".repeat(35);serde_json::json!({"type":"document","state":{"note":long},"children":[{"type":"form","title":"Review","submit_label":"Send","fields":[{"var":"note","name":"first","label":"Full note"},{"var":"note","name":"second"}]}]})}
        thread_local!{static FIXTURE:Presentation=Presentation::parse(&format!("```agent-ui\n{}\n```",source()));}
        let state=State::new(crate::store::Store::open(std::path::Path::new(":memory:")).unwrap(),"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|fixture|fixture.render(781,s,&kit(),"test")),(320.,600.),rune::Env::new(true,1.));
        for _ in 0..8{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);
        let elements=rt.elements();let viewport=elements.iter().find(|e|e.key.as_deref().is_some_and(|k|k.ends_with("-preview"))).expect("preview");assert!(viewport.scroll_axes[1]&&viewport.rect[3]<=220.5,"{viewport:?}");
        let exact=serde_json::to_string(&source()["state"]["note"]).unwrap();assert_eq!(elements.iter().filter(|e|e.text.as_deref()==Some(exact.as_str())&&!e.text_cut).count(),2);
    }
    #[test]
    fn nested_form_tables_isolate_instances_and_revalidate_events(){
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v76_nested/review.jsx"),"\n```"));}
        let root=dsl::parse(include_str!("../tests/fixtures/v76_nested/review.jsx")).unwrap();
        let Node::Document{state:defaults,..}=&root else{panic!()};
        let scope=Scope{message:76,block:0};let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let state=State::new(store,"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(76,s,&kit(),"test")),(850.,1400.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..8{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);};
        let rect=|rt:&rune::Runtime<State>,outer:&str,inner:&str|rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.contains(&format!("-item-{}",crate::collection::row_key(outer)))&&k.ends_with(inner))).unwrap_or_else(||panic!("Missing {outer}/{inner}")).rect;
        let click=|rt:&mut rune::Runtime<State>,outer:&str,inner:&str|{let [x,y,w,h]=rect(rt,outer,inner);rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);};
        settle(&mut rt);click(&mut rt,"a","-row-62");click(&mut rt,"b","-row-61");click(&mut rt,"a","-header-0");
        let snapshot=rt.state.visual.snapshot(76).unwrap();let persisted:serde_json::Value=serde_json::from_str(&snapshot).unwrap();let locals=persisted[0]["instance_vars"].as_object().unwrap();
        assert!(locals.iter().any(|(k,v)|k.starts_with("@runs/61/")&&v=="b"),"{locals:?}");assert!(locals.iter().any(|(k,v)|k.starts_with("@runs/62/")&&v=="a"),"{locals:?}");assert!(locals.iter().any(|(k,v)|k.starts_with("@runs/61/")&&v=="id:asc"),"{locals:?}");
        let [x,y,w,h]=rect(&rt,"a","-row-61");rt.pointer_down(x+w/2.,y+h/2.);rt.frame(0.016);
        rt.update(|s,_|apply_visual_value(s,scope,"show_a".into(),RuntimeValue::Bool(false)));settle(&mut rt);rt.pointer_up(x+w/2.,y+h/2.);settle(&mut rt);
        let persisted:serde_json::Value=serde_json::from_str(&rt.state.visual.snapshot(76).unwrap()).unwrap();assert_eq!(persisted[0]["instance_vars"],serde_json::to_value(locals).unwrap());assert_eq!(rt.state.visual.vars(scope,defaults)["show_a"],RuntimeValue::Bool(false));
    }
    #[test]
    fn scoped_graphics_mutate_current_row_and_independent_local_state(){
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v75_scoped/review.jsx"),"\n```"));}
        let Node::Document{state:defaults,datasets,..}=dsl::parse(include_str!("../tests/fixtures/v75_scoped/review.jsx")).unwrap()else{panic!()};
        let scope=Scope{message:75,block:0};let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let state=State::new(store,"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(75,s,&kit(),"test")),(700.,900.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..8{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);};
        let scenes=|rt:&rune::Runtime<State>|{let mut rects=rt.elements().into_iter().filter(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("scene-key-75-0-"))).map(|e|e.rect).collect::<Vec<_>>();rects.sort_by(|a,b|a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));rects};
        let click=|rt:&mut rune::Runtime<State>,i:usize|{let [x,y,w,h]=scenes(rt)[i];rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);};
        let check=|visual:&VisualState,a:f64,b:f64,n:f64|{let rows=visual.dataset_rows(scope,"runs",&datasets["runs"]);assert_eq!(rows.iter().find(|r|r.id=="a").unwrap().values["score"].num(),Some(a));assert_eq!(rows.iter().find(|r|r.id=="b").unwrap().values["score"].num(),Some(b));assert_eq!(visual.vars(scope,&defaults)["changes"].num(),Some(n));};
        settle(&mut rt);assert_eq!(scenes(&rt).len(),2);click(&mut rt,0);click(&mut rt,0);click(&mut rt,1);check(&rt.state.visual,6.,8.,3.);
        let payload=rt.state.visual.snapshot(75).unwrap();let persisted:serde_json::Value=serde_json::from_str(&payload).unwrap();let locals=persisted[0]["instance_vars"].as_object().unwrap();assert_eq!(locals.len(),2,"{locals:?}");assert!(locals.iter().any(|(k,v)|k.starts_with("@runs/61/")&&v.as_f64()==Some(2.)),"{locals:?}");assert!(locals.iter().any(|(k,v)|k.starts_with("@runs/62/")&&v.as_f64()==Some(1.)),"{locals:?}");
        let [x,y,w,h]=scenes(&rt)[0];rt.pointer_down(x+w/2.,y+h/2.);rt.frame(0.016);
        rt.update(|s,_|apply_visual_value(s,scope,"show_a".into(),RuntimeValue::Bool(false)));settle(&mut rt);assert_eq!(scenes(&rt).len(),1);rt.pointer_up(x+w/2.,y+h/2.);settle(&mut rt);check(&rt.state.visual,6.,8.,3.);
        rt.update(|s,_|apply_visual_value(s,scope,"show_a".into(),RuntimeValue::Bool(true)));settle(&mut rt);click(&mut rt,0);check(&rt.state.visual,7.,8.,4.);
        let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.role=="button"&&e.label.as_deref()==Some("Move Formation to end")).unwrap().rect;rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(&mut rt);assert_eq!(rt.state.visual.dataset_rows(scope,"runs",&datasets["runs"])[0].id,"b");click(&mut rt,0);check(&rt.state.visual,7.,9.,5.);
        let payload=rt.state.visual.snapshot(75).unwrap();let mut restored=VisualState::default();restored.restore(75,&payload);check(&restored,7.,9.,5.);assert_eq!(restored.snapshot(75).unwrap(),payload);
    }
    #[test]
    fn dataset_projection_reacts_to_current_graph_clicks_and_restores_without_duplicate_state(){
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v74_dataset/unified.jsx"),"\n```"));}
        let root=dsl::parse(include_str!("../tests/fixtures/v74_dataset/unified.jsx")).unwrap();
        let Node::Document{state:defaults,datasets,derived,dataset_reads,..}=&root else{panic!()};
        let scope=Scope{message:74,block:0};let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let state=State::new(store,"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(74,s,&kit(),"test")),(700.,1000.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..8{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);};
        let click=|rt:&mut rune::Runtime<State>,i:usize|{
            let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("scene-key-74-0-"))).unwrap().rect;
            let cx=x+w*(i as f32+0.5)/3.;let cy=y+h/2.;rt.pointer_down(cx,cy);rt.pointer_up(cx,cy);settle(rt);
        };
        let plan=crate::data_ui::DerivedPlan::compile_in(crate::data_ui::document_names(defaults,datasets).unwrap(),derived).unwrap();
        let projected=|visual:&VisualState,scope:Scope|{
            let mut vars=visual.vars(scope,defaults);visual.expression_datasets(scope,datasets,dataset_reads.get(),&mut vars);
            let (vars,err)=crate::data_ui::DerivedCache::default().evaluate(vars,&plan);assert!(err.is_empty(),"{err:?}");vars
        };
        let contains=|rt:&rune::Runtime<State>,text:&str|rt.elements().into_iter().any(|e|!e.exiting&&e.text.as_deref()==Some(text));
        settle(&mut rt);assert_eq!(projected(&rt.state.visual,scope)["total"].num(),Some(25.));assert!(contains(&rt,"Serving: 5"));
        click(&mut rt,0);
        let v=projected(&rt.state.visual,scope);assert_eq!(v["total"].num(),Some(26.));assert_eq!(v["pending"].array_len(),Some(2));assert_eq!(v["chosen"],RuntimeValue::Text("c".into()));assert!(contains(&rt,"Serving: 6"));
        click(&mut rt,0);let v=projected(&rt.state.visual,scope);assert_eq!(v["total"].num(),Some(27.));assert_eq!(v["pending"].array_len(),Some(3));assert_eq!(v["clicks"].num(),Some(2.));assert!(contains(&rt,"Serving: 7"));
        let snapshot=rt.state.visual.snapshot(scope.message).unwrap();assert!(!snapshot.contains("\"ordered\""));assert!(!snapshot.contains("\"pending\""));assert!(!snapshot.contains("\"total\""));
        let mut restored=VisualState::default();restored.restore(scope.message,&snapshot);assert!(v["audit"].same_bits(&projected(&restored,scope)["audit"]));assert_eq!(projected(&restored,Scope{message:75,block:0})["total"].num(),Some(25.));
        rt.update(|s,_|s.visual.commit_mutation(scope,Vars::new(),datasets,&[("audit".into(),ResolvedEdit::Remove{id:"c".into()})]).unwrap());settle(&mut rt);
        assert_eq!(projected(&rt.state.visual,scope)["total"].num(),Some(20.));assert!(!contains(&rt,"Serving: 7"));
        rt.update(|s,_|s.visual.commit_mutation(scope,Vars::new(),datasets,&[("audit".into(),ResolvedEdit::Clear)]).unwrap());settle(&mut rt);
        let v=projected(&rt.state.visual,scope);assert_eq!(v["total"].num(),Some(0.));assert_eq!(v["ordered"].array_len(),Some(0));assert_eq!(v["pending"].array_len(),Some(0));
    }
    #[test]
    fn native_scene_click_commits_collection_and_state_or_neither(){
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v73_mixed/review.jsx"),"\n```"));}
        let root=dsl::parse(include_str!("../tests/fixtures/v73_mixed/review.jsx")).unwrap();
        let Node::Document{state:defaults,datasets,..}=&root else{panic!()};
        let scope=Scope{message:73,block:0};let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let state=State::new(store,"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(73,s,&kit(),"test")),(700.,600.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..8{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);};
        let click=|rt:&mut rune::Runtime<State>,i:usize|{
            let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("scene-key-73-0-"))).unwrap().rect;
            let cx=x+w*(i as f32+0.5)/3.;let cy=y+h/2.;rt.pointer_down(cx,cy);rt.pointer_up(cx,cy);settle(rt);
        };
        settle(&mut rt);click(&mut rt,1);
        let rows=rt.state.visual.collection_rows(scope,"audit",datasets["audit"].reactive().unwrap());
        assert_eq!(rows[1].values["status"],RuntimeValue::Text("Reviewed".into()));assert_eq!(rows[1].values["revision"],RuntimeValue::Num(1.));
        assert_eq!(rt.state.visual.vars(scope,defaults)["clicks"],RuntimeValue::Num(1.));
        assert_eq!(rt.state.visual.vars(scope,defaults)["chosen"],RuntimeValue::Text("b".into()));
        rt.update(|s,_|s.visual.commit_mutation(scope,Vars::new(),datasets,&[("audit".into(),ResolvedEdit::Remove{id:"a".into()})]).unwrap());settle(&mut rt);
        let before=rt.state.visual.snapshot(73).unwrap();rt.state.visual.dirty.clear();
        click(&mut rt,0);assert_eq!(rt.state.visual.snapshot(73).unwrap(),before);assert!(rt.state.visual.dirty.is_empty());
        click(&mut rt,2);let values=rt.state.visual.vars(scope,defaults);assert_eq!(values["clicks"],RuntimeValue::Num(2.));assert_eq!(values["chosen"],RuntimeValue::Text("c".into()));
        let rows=rt.state.visual.collection_rows(scope,"audit",datasets["audit"].reactive().unwrap());assert_eq!(rows[1].id,"c");assert_eq!(rows[1].values["revision"],RuntimeValue::Num(2.));
        let payload=rt.state.visual.snapshot(73).unwrap();let mut restored=VisualState::default();restored.restore(73,&payload);assert_eq!(restored.snapshot(73).unwrap(),payload);
    }
    #[test]
    fn native_intrinsic_flow_preserves_text_and_clicks_after_content_reflow(){
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v70_intrinsic/inspection.jsx"),"\n```"));}
        let root=dsl::parse(include_str!("../tests/fixtures/v70_intrinsic/inspection.jsx")).unwrap();
        let Node::Document{state:defaults,..}=&root else{panic!()};
        let scope=Scope{message:70,block:0};let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let state=State::new(store,"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(70,s,&kit(),"test")),(700.,900.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..8{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);};
        let find=|rt:&rune::Runtime<State>,caption:&str|rt.elements().into_iter().find(|e|!e.exiting&&e.text.as_deref().is_some_and(|t|t.starts_with(caption))).unwrap_or_else(||panic!("Missing {caption}"));
        let canvas=|rt:&rune::Runtime<State>|rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("scene-key-70-0-"))).unwrap().rect;
        let check=|rt:&rune::Runtime<State>|{
            for caption in ["Formation basis:","Delta index:","Recovery","Serving"]{
                let e=find(rt,caption);let size=e.text_size.unwrap();
                assert!(size[0]<=e.rect[2]+1.&&size[1]<=e.rect[3]+1.,"{caption}: {size:?} > {:?}",e.rect);
                assert!((e.text_style.unwrap().size-15.).abs()<0.5,"Text must retain its authored size");
                assert!(!e.text_cut);
                assert!(e.visible[2]+1.>=e.rect[2]&&e.visible[3]+1.>=e.rect[3],"Label clipped: {caption}");
            }
        };
        settle(&mut rt);check(&rt);
        let wide=canvas(&rt);let a=find(&rt,"Formation basis:");let short=find(&rt,"Recovery");
        assert!(a.rect[3]>short.rect[3],"Long row should grow without inflating the short row: {:?} {:?}",a.rect,short.rect);
        let (x,y)=(a.rect[0]+a.rect[2]/2.,a.rect[1]+a.rect[3]/2.);rt.pointer_down(x,y);rt.frame(0.016);
        rt.update(|s,_|apply_visual_value(s,scope,"expanded".into(),RuntimeValue::Bool(false)));settle(&mut rt);
        assert!(canvas(&rt)[3]<wide[3]);rt.pointer_up(x,y);settle(&mut rt);assert_eq!(rt.state.visual.vars(scope,defaults)["clicks"].num(),Some(0.));
        rt.update(|s,_|apply_visual_value(s,scope,"expanded".into(),RuntimeValue::Bool(true)));settle(&mut rt);check(&rt);
        rt.set_viewport((350.,900.),1.);settle(&mut rt);check(&rt);
        let narrow=canvas(&rt);assert!(narrow[3]>wide[3]);
        let e=find(&rt,"Serving");let (x,y)=(e.rect[0]+e.rect[2]/2.,e.rect[1]+e.rect[3]/2.);
        rt.pointer_down(x,y);rt.pointer_up(x,y);settle(&mut rt);
        assert_eq!(rt.state.visual.vars(scope,defaults)["picked"],RuntimeValue::Text("d".into()));assert_eq!(rt.state.visual.vars(scope,defaults)["clicks"].num(),Some(1.));
        rt.set_viewport((700.,900.),1.);settle(&mut rt);check(&rt);assert!((canvas(&rt)[3]-wide[3]).abs()<1.);
    }
    #[test]
    fn native_dense_tile_flow_preserves_text_and_bottom_target(){
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v72_audit/checklist.jsx"),"\n```"));}
        let root=dsl::parse(include_str!("../tests/fixtures/v72_audit/checklist.jsx")).unwrap();
        let Node::Document{state:defaults,..}=&root else{panic!()};
        let scope=Scope{message:72,block:0};let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let state=State::new(store,"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(72,s,&kit(),"test")),(300.,1600.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..8{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);};
        let canvas=|rt:&rune::Runtime<State>|rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("scene-key-72-0-"))).unwrap().rect;
        let find=|rt:&rune::Runtime<State>,caption:&str|rt.elements().into_iter().find(|e|!e.exiting&&e.text.as_deref()==Some(caption)).unwrap();
        settle(&mut rt);
        let wide=canvas(&rt);assert!(wide[3]>600.&&wide[2]<=300.,"{wide:?}");
        let first=find(&rt,"Schema agreement");let last=find(&rt,"Final publication audit");
        assert!(last.rect[1]-first.rect[1]>900.);
        for name in ["Schema agreement","Native inverse reference index","Final publication audit"]{
            let e=find(&rt,name);assert!(!e.text_cut);assert!((e.text_style.unwrap().size-15.).abs()<0.5);
            let size=e.text_size.unwrap();assert!(size[0]<=e.rect[2]+1.&&size[1]<=e.rect[3]+1.,"{name}: {size:?} > {:?}",e.rect);
        }
        let [x,y,w,h]=last.rect;rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(&mut rt);
        let v=rt.state.visual.vars(scope,defaults);let checks=&v["checks"];
        assert_eq!(checks.array_at(17).unwrap().fields().unwrap()["done"],RuntimeValue::Bool(true));
        assert_eq!(checks.array_at(0).unwrap().fields().unwrap()["done"],RuntimeValue::Bool(false));
        rt.update(|s,_|apply_visual_value(s,scope,"pendingOnly".into(),RuntimeValue::Bool(true)));settle(&mut rt);
        assert!(canvas(&rt)[3]<wide[3]);assert!(!rt.elements().into_iter().any(|e|!e.exiting&&e.text.as_deref()==Some("Final publication audit")));
        rt.set_viewport((700.,1600.),1.);settle(&mut rt);assert!(canvas(&rt)[3]<600.);
    }
    #[test]
    fn graphical_keyboard_and_accesskit_actions_follow_current_keyed_identity(){
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v68_flow/benchmark.jsx"),"\n```"));}
        let Node::Document{state:defaults,..}=dsl::parse(include_str!("../tests/fixtures/v68_flow/benchmark.jsx")).unwrap()else{panic!()};
        let scope=Scope{message:77,block:0};let state=State::new(crate::store::Store::open(std::path::Path::new(":memory:")).unwrap(),"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(77,s,&kit(),"test")),(600.,600.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..6{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);};
        let key=|rt:&mut rune::Runtime<State>,key:rune::Key|{rt.key(rune::KeyEvent{key,mods:Default::default()});settle(rt);};
        settle(&mut rt);
        let scene=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("scene-key-77-0-"))).unwrap().key.unwrap();
        let actions=|rt:&rune::Runtime<State>|rt.accessibility_tree().nodes.into_iter().find(|(_,n)|n.author_id()==Some(&scene)).unwrap().1.custom_actions().to_vec();
        let selected=|rt:&rune::Runtime<State>|rt.state.visual.vars(scope,&defaults)["picked"].display();
        let clicks=|rt:&rune::Runtime<State>|rt.state.visual.vars(scope,&defaults)["clicks"].num().unwrap();
        let original=actions(&rt);assert_eq!(original.len(),3);assert!(original[0].description.contains("Alpha: 4"),"{original:?}");assert!(original[1].description.contains("Beta: 8"));
        for _ in 0..8{if rt.presented_focus_key()==Some(scene.as_str()){break;}key(&mut rt,rune::Key::Tab);}
        assert_eq!(rt.presented_focus_key(),Some(scene.as_str()));assert_eq!(clicks(&rt),0.);
        key(&mut rt,rune::Key::Right);key(&mut rt,rune::Key::Enter);assert_eq!(selected(&rt),"b");assert_eq!(clicks(&rt),1.);
        let enter=rune::KeyEvent{key:rune::Key::Enter,mods:Default::default()};
        rt.physical_key_input(rune::PhysicalInput::Key{key:rune::PhysicalKeyCode::Enter,mods:Default::default(),pressed:true,repeat:true,text:None,consumed_mods:Default::default()},enter,None);settle(&mut rt);assert_eq!(clicks(&rt),1.);
        rt.update(|s,_|apply_visual_value(s,scope,"reverse".into(),RuntimeValue::Bool(true)));settle(&mut rt);
        let reordered=actions(&rt);assert_eq!(reordered[1].id,original[1].id);assert_eq!(reordered[2].id,original[0].id);
        key(&mut rt,rune::Key::Text(" ".into()));assert_eq!(selected(&rt),"b");assert_eq!(clicks(&rt),2.);
        rt.update(|s,_|apply_visual_value(s,scope,"limit".into(),RuntimeValue::Num(6.)));settle(&mut rt);assert_eq!(actions(&rt).len(),1);
        key(&mut rt,rune::Key::Enter);assert_eq!(clicks(&rt),2.,"Removed target cannot activate the replacement");
        assert!(!rt.accessibility_action(&scene,rune::a11y::Action::CustomAction,Some(rune::a11y::ActionData::CustomAction(original[1].id))));
        let remaining=actions(&rt);assert_eq!(remaining[0].id,original[0].id);
        assert!(rt.accessibility_action(&scene,rune::a11y::Action::CustomAction,Some(rune::a11y::ActionData::CustomAction(remaining[0].id))));settle(&mut rt);
        assert_eq!(selected(&rt),"a");assert_eq!(clicks(&rt),3.);
        key(&mut rt,rune::Key::Tab);assert_ne!(rt.presented_focus_key(),Some(scene.as_str()));
        let snapshot=rt.state.visual.snapshot(77).unwrap();assert!(!snapshot.contains("keyboard_focus"));
    }
    #[test]
    fn scoped_graphical_keyboard_actions_keep_component_locals_isolated(){
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v75_scoped/review.jsx"),"\n```"));}
        let Node::Document{state:defaults,datasets,..}=dsl::parse(include_str!("../tests/fixtures/v75_scoped/review.jsx")).unwrap()else{panic!()};
        let scope=Scope{message:77,block:0};let state=State::new(crate::store::Store::open(std::path::Path::new(":memory:")).unwrap(),"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(77,s,&kit(),"test")),(700.,900.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..6{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);};
        let scenes=|rt:&rune::Runtime<State>|{let mut items=rt.elements().into_iter().filter(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("scene-key-77-0-"))).collect::<Vec<_>>();items.sort_by(|a,b|a.rect[0].total_cmp(&b.rect[0]));items.into_iter().map(|e|e.key.unwrap()).collect::<Vec<_>>()};
        let press=|rt:&mut rune::Runtime<State>,key|{rt.key(rune::KeyEvent{key,mods:Default::default()});settle(rt);};
        settle(&mut rt);let ids=scenes(&rt);assert_eq!(ids.len(),2);
        rt.update(|_,tx|tx.focus(ids[0].clone(),true));settle(&mut rt);press(&mut rt,rune::Key::Enter);
        let id=rt.accessibility_tree().nodes.into_iter().find(|(_,n)|n.author_id()==Some(&ids[1])).unwrap().1.custom_actions()[0].id;
        assert!(rt.accessibility_action(&ids[1],rune::a11y::Action::CustomAction,Some(rune::a11y::ActionData::CustomAction(id))));settle(&mut rt);
        press(&mut rt,rune::Key::Enter);
        let rows=rt.state.visual.dataset_rows(scope,"runs",&datasets["runs"]);assert_eq!(rows[0].values["score"].num(),Some(5.));assert_eq!(rows[1].values["score"].num(),Some(9.));assert_eq!(rt.state.visual.vars(scope,&defaults)["changes"].num(),Some(3.));
        let payload=rt.state.visual.snapshot(77).unwrap();let persisted:serde_json::Value=serde_json::from_str(&payload).unwrap();let locals=persisted[0]["instance_vars"].as_object().unwrap();assert_eq!(locals.len(),2);assert!(locals.iter().any(|(k,v)|k.starts_with("@runs/61/")&&v.as_f64()==Some(1.)));assert!(locals.iter().any(|(k,v)|k.starts_with("@runs/62/")&&v.as_f64()==Some(2.)));
    }
    #[test]
    fn dense_dag_viewport_scrolls_without_shrinking_text_and_reveals_keyboard_target(){
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v77_keyboard/dense.jsx"),"\n```"));}
        let Node::Document{state:defaults,..}=dsl::parse(include_str!("../tests/fixtures/v77_keyboard/dense.jsx")).unwrap()else{panic!()};
        let scope=Scope{message:77,block:0};let state=State::new(crate::store::Store::open(std::path::Path::new(":memory:")).unwrap(),"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(77,s,&kit(),"test")),(320.,760.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..8{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);};
        let key=|rt:&mut rune::Runtime<State>,key:rune::Key|{rt.key(rune::KeyEvent{key,mods:Default::default()});settle(rt);};
        settle(&mut rt);
        let scene=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("scene-key-77-0-"))).expect("scene");
        let view=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("scene-viewport-77-0-"))).expect("viewport");
        eprintln!("DAG scene {:?}, viewport {:?}",scene.rect,view.rect);assert!(scene.rect[2]>view.rect[2]+20.);assert!(scene.rect[3]>view.rect[3]+10.);assert!(view.rect[3]<=440.1);
        let scene_id=scene.key.unwrap();let find=|rt:&rune::Runtime<State>,name:&str|rt.elements().into_iter().find(|e|!e.exiting&&e.text.as_deref()==Some(name)).unwrap();
        let a=find(&rt,"Source A");let e=find(&rt,"Source E");assert!((a.text_style.unwrap().size-15.).abs()<0.5);assert!(e.visible[2]<e.rect[2]);
        rt.update(|_,tx|tx.focus(scene_id.clone(),true));settle(&mut rt);key(&mut rt,rune::Key::Home);
        for _ in 0..4{key(&mut rt,rune::Key::Right);}let e=find(&rt,"Source E");assert!(e.visible[2]+1.>=e.rect[2],"E {:?} {:?}",e.rect,e.visible);
        key(&mut rt,rune::Key::Enter);assert_eq!(rt.state.visual.vars(scope,&defaults)["chosen"].display(),"E");
        key(&mut rt,rune::Key::End);let p=find(&rt,"Publish verified report");assert!(p.visible[3]+1.>=p.rect[3],"Publish {:?} {:?}",p.rect,p.visible);
        rt.pointer_down(p.rect[0]+p.rect[2]/2.,p.rect[1]+p.rect[3]/2.);rt.pointer_up(p.rect[0]+p.rect[2]/2.,p.rect[1]+p.rect[3]/2.);settle(&mut rt);
        let vars=rt.state.visual.vars(scope,&defaults);assert_eq!(vars["chosen"].display(),"Publish");assert_eq!(vars["clicks"].num(),Some(2.));
    }
    #[test]
    fn native_content_aware_dag_resizes_text_frames_and_rejects_stale_clicks(){
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v71_dag/pipeline.jsx"),"\n```"));}
        let root=dsl::parse(include_str!("../tests/fixtures/v71_dag/pipeline.jsx")).unwrap();
        let Node::Document{state:defaults,..}=&root else{panic!()};
        let scope=Scope{message:71,block:0};let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let state=State::new(store,"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(71,s,&kit(),"test")),(700.,900.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..8{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);};
        let find=|rt:&rune::Runtime<State>,caption:&str|rt.elements().into_iter().find(|e|!e.exiting&&e.text.as_deref().is_some_and(|t|t.starts_with(caption))).unwrap_or_else(||panic!("Missing {caption}"));
        let canvas=|rt:&rune::Runtime<State>|rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("scene-key-71-0-"))).unwrap().rect;
        let check=|rt:&rune::Runtime<State>|{
            for caption in ["Replay the immutable","Check all persistent","Validate recovered","Publish verified"]{
                let e=find(rt,caption);let size=e.text_size.unwrap();
                assert!(size[0]<=e.rect[2]+1.&&size[1]<=e.rect[3]+1.,"{caption}: {size:?} > {:?}",e.rect);
                assert!((e.text_style.unwrap().size-15.).abs()<0.5,"Text must retain its authored size");
                assert!(!e.text_cut,"{caption} clipped");
                assert!(e.visible[2]+1.>=e.rect[2]&&e.visible[3]+1.>=e.rect[3],"Label clipped: {caption}");
            }
        };
        settle(&mut rt);check(&rt);
        let wide=canvas(&rt);let a=find(&rt,"Replay the immutable");let short=find(&rt,"Check all persistent");let merge=find(&rt,"Validate recovered");
        assert!(a.rect[2]>short.rect[2]&&a.rect[3]>short.rect[3]&&a.rect[3]>merge.rect[3],"{:?} {:?} {:?}",a.rect,short.rect,merge.rect);
        let (x,y)=(merge.rect[0]+merge.rect[2]/2.,merge.rect[1]+merge.rect[3]/2.);rt.pointer_down(x,y);rt.frame(0.016);
        rt.update(|s,_|apply_visual_value(s,scope,"expanded".into(),RuntimeValue::Bool(false)));settle(&mut rt);
        assert!(canvas(&rt)[3]<wide[3]);rt.pointer_up(x,y);settle(&mut rt);assert_eq!(rt.state.visual.vars(scope,defaults)["clicks"].num(),Some(0.));
        rt.update(|s,_|apply_visual_value(s,scope,"expanded".into(),RuntimeValue::Bool(true)));settle(&mut rt);check(&rt);
        rt.set_viewport((350.,900.),1.);settle(&mut rt);check(&rt);
        let narrow=canvas(&rt);assert!(narrow[3]>wide[3]);
        let e=find(&rt,"Publish verified");let (x,y)=(e.rect[0]+e.rect[2]/2.,e.rect[1]+e.rect[3]/2.);
        rt.pointer_down(x,y);rt.pointer_up(x,y);settle(&mut rt);
        assert_eq!(rt.state.visual.vars(scope,defaults)["picked"],RuntimeValue::Text("Publish".into()));assert_eq!(rt.state.visual.vars(scope,defaults)["clicks"].num(),Some(1.));
        rt.set_viewport((700.,900.),1.);settle(&mut rt);check(&rt);assert!((canvas(&rt)[3]-wide[3]).abs()<1.);
    }
    #[test]
    fn native_flow_layout_reflows_and_compacts_without_retargeting_held_click(){
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v68_flow/benchmark.jsx"),"\n```"));}
        let root=dsl::parse(include_str!("../tests/fixtures/v68_flow/benchmark.jsx")).unwrap();
        let Node::Document{state:defaults,..}=&root else{panic!()};
        let scope=Scope{message:68,block:0};let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let state=State::new(store,"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(68,s,&kit(),"test")),(700.,600.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..8{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);};
        let find=|rt:&rune::Runtime<State>,caption:&str|rt.elements().into_iter().find(|e|!e.exiting&&e.text.as_deref()==Some(caption)).unwrap_or_else(||panic!("Missing {caption}"));
        let canvas=|rt:&rune::Runtime<State>|rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("scene-key-68-0-"))).unwrap().rect;
        let button=|rt:&rune::Runtime<State>,caption:&str|rt.elements().into_iter().find(|e|!e.exiting&&e.role=="button"&&e.label.as_deref()==Some(caption)).unwrap().rect;
        settle(&mut rt);
        let wide=canvas(&rt);let a=find(&rt,"Alpha: 4");let b=find(&rt,"Beta: 8");let c=find(&rt,"Gamma: 12");
        assert!(wide[2]>640.&& (wide[3]-64.).abs()<1.,"{wide:?}");
        assert!((a.rect[1]-b.rect[1]).abs()<1.&& (b.rect[1]-c.rect[1]).abs()<1.);
        let font=a.text_style.unwrap().size;
        let actions=button(&rt,"Reverse order");assert!((actions[0]-wide[0]).abs()<2.,"Actions and scene should share a start edge: {actions:?} {wide:?}");
        let (x,y)=(a.rect[0]+a.rect[2]/2.,a.rect[1]+a.rect[3]/2.);rt.pointer_down(x,y);rt.frame(0.016);
        rt.set_viewport((350.,600.),1.);settle(&mut rt);
        let narrow=canvas(&rt);let a=find(&rt,"Alpha: 4");let b=find(&rt,"Beta: 8");let c=find(&rt,"Gamma: 12");
        eprintln!("flow wide {wide:?} narrow {narrow:?} labels {:?} {:?} {:?}",a.rect,b.rect,c.rect);
        assert!(narrow[2]<wide[2]&&narrow[3]>wide[3]);assert!(c.rect[1]>a.rect[1]+20.);
        assert!((font-a.text_style.unwrap().size).abs()<0.5,"Text must not shrink on ordinary reflow");
        rt.pointer_up(x,y);settle(&mut rt);assert_eq!(rt.state.visual.vars(scope,defaults)["clicks"].num(),Some(0.));
        let (x,y)=(c.rect[0]+c.rect[2]/2.,c.rect[1]+c.rect[3]/2.);rt.pointer_down(x,y);rt.pointer_up(x,y);settle(&mut rt);
        assert_eq!(rt.state.visual.vars(scope,defaults)["picked"],RuntimeValue::Text("c".into()));
        rt.update(|s,_|apply_visual_value(s,scope,"limit".into(),RuntimeValue::Num(6.)));settle(&mut rt);
        let single=canvas(&rt);assert!((single[2]-264.).abs()<1.&& (single[3]-64.).abs()<1.,"{single:?}");
        rt.update(|s,_|apply_visual_value(s,scope,"limit".into(),RuntimeValue::Num(0.)));settle(&mut rt);
        find(&rt,"No items to display");assert!(!rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("scene-key-68-0-"))));
        rt.update(|s,_|apply_visual_value(s,scope,"limit".into(),RuntimeValue::Num(20.)));settle(&mut rt);assert!((canvas(&rt)[3]-narrow[3]).abs()<1.);
    }
    #[test]
    fn native_nested_scene_hit_targets_follow_geometry_and_visibility(){
        thread_local! { static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v52_groups.jsx"),"\n```")); }
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let state=State::new(store,"test".into());
        let root=dsl::parse(include_str!("../tests/fixtures/v52_groups.jsx")).unwrap();
        let Node::Document{state:defaults,..}=&root else{panic!()};
        let scope=Scope{message:1,block:0};
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(1,s,&kit(),"test")),(700.,600.),rune::Env::new(true,1.));
        rt.frame(0.);
        let click=|rt:&mut rune::Runtime<State>,x:f32,y:f32|{rt.pointer_down(x,y);rt.pointer_up(x,y);rt.frame(0.016);};
        let scene=|rt:&mut rune::Runtime<State>,x:f32,y:f32|{
            let canvas=rt.elements().into_iter().find(|e|e.key.as_deref().is_some_and(|k|k.starts_with("scene-key-1-0-"))).expect("scene");
            let [sx,sy,w,h]=canvas.rect;
            assert!(w>0.&&h>0.);
            click(rt,sx+x*w/480.,sy+y*h/300.);
        };
        let button=|rt:&mut rune::Runtime<State>,caption:&str|{
            let e=rt.elements().into_iter().find(|e|e.role=="button"&&e.label.as_deref()==Some(caption)).unwrap_or_else(||panic!("Missing {caption}"));
            let [x,y,w,h]=e.rect;click(rt,x+w/2.,y+h/2.);
        };
        scene(&mut rt,328.,90.);
        assert_eq!(rt.state.visual.vars(scope,defaults)["clicks"],RuntimeValue::Num(1.));
        assert_eq!(rt.state.visual.vars(scope,defaults)["picked"],RuntimeValue::Text("tool".into()));
        button(&mut rt,"Rotate joint");
        assert_eq!(rt.state.visual.vars(scope,defaults)["turned"],RuntimeValue::Bool(true));
        scene(&mut rt,328.,90.);assert_eq!(rt.state.visual.vars(scope,defaults)["clicks"],RuntimeValue::Num(1.));
        scene(&mut rt,218.,200.);assert_eq!(rt.state.visual.vars(scope,defaults)["clicks"],RuntimeValue::Num(2.));
        button(&mut rt,"Toggle tool");
        assert_eq!(rt.state.visual.vars(scope,defaults)["toolVisible"],RuntimeValue::Bool(false));
        scene(&mut rt,218.,200.);assert_eq!(rt.state.visual.vars(scope,defaults)["clicks"],RuntimeValue::Num(2.));
        button(&mut rt,"Toggle tool");scene(&mut rt,218.,200.);
        assert_eq!(rt.state.visual.vars(scope,defaults)["clicks"],RuntimeValue::Num(3.));
        let payload=rt.state.visual.snapshot(1).unwrap();let mut restored=VisualState::default();restored.restore(1,&payload);
        assert_eq!(restored.vars(scope,defaults),rt.state.visual.vars(scope,defaults));
    }
    #[test]
    #[ignore = "manual CPU frame profile, run alone"]
    fn profile_grouped_graphics_frames(){
        use serde_json::json;
        fn make(grouped:bool)->Presentation{
            let mut shapes=vec![];let mut groups=vec![];
            for i in 0..4{
                let mut shape=json!({"id":format!("row{i}"),"repeat":{"count":16,"limit":16},"geometry":{"kind":"circle","center":[{"op":"add","args":[-120,{"op":"mul","args":[16,{"var":"shape_index"}]}]},0],"radius":5},"fill":"#628cae"});
                let translation=json!([240,65+55*i]);
                let rotation=json!({"op":"mul","args":[0.18,{"op":"sin","args":[{"var":"phase"}]}]});
                if grouped{groups.push(json!({"translate":translation,"rotation":rotation,"shapes":[shape]}));}
                else{shape["translate"]=translation;shape["rotation"]=rotation;shapes.push(shape);}
            }
            let doc=json!({"type":"document","state":{"phase":0},"children":[{"type":"graphics","spec":{"width":480,"height":300,"shapes":shapes,"groups":groups}}]});
            let source=doc.to_string();assert!(dsl::parse(&source).is_ok());
            Presentation::parse(&format!("```agent-ui\n{source}\n```"))
        }
        thread_local! { static PROFILE_FIXTURE:std::cell::RefCell<Option<Presentation>>=const{std::cell::RefCell::new(None)}; }
        fn run(grouped:bool)->Vec<f64>{
            PROFILE_FIXTURE.with(|p|*p.borrow_mut()=Some(make(grouped)));
            let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
            let state=State::new(store,"test".into());
            let mut rt=rune::Runtime::new(state,|s:&State,_|PROFILE_FIXTURE.with(|p|p.borrow().as_ref().unwrap().render(1,s,&kit(),"test")),(700.,600.),rune::Env::new(true,1.));
            rt.frame(0.);
            let scope=Scope{message:1,block:0};reset_render_build_counts();
            let mut times=vec![];
            for i in 0..100{
                let t=std::time::Instant::now();
                rt.update(|s,_|apply_visual_value(s,scope,"phase".into(),RuntimeValue::Num((i+1) as f64/20.)));
                std::hint::black_box(rt.frame(1./60.));
                if i>=20{times.push(t.elapsed().as_secs_f64()*1000.);}
            }
            assert_eq!(render_build_counts().get("root-0").copied(),Some(100),"every sample must rebuild the changing scene");
            times
        }
        let mut a=vec![];let mut b=vec![];
        for grouped in [false,true,true,false]{let samples=run(grouped);if grouped{b.extend(samples);}else{a.extend(samples);}}
        for (name,times) in [("flat",&mut a),("grouped",&mut b)]{
            times.sort_by(f64::total_cmp);let n=times.len();
            println!("{name}: samples={n} median_ms={:.4} p95_ms={:.4}",times[n/2],times[(n*95/100).min(n-1)]);
        }
    }
    #[test]
    fn native_mixed_change_commits_binding_and_collection_or_neither(){
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v59_change.jsx"),"\n```"));}
        let root=dsl::parse(include_str!("../tests/fixtures/v59_change.jsx")).unwrap();
        let Node::Document{state:defaults,datasets,..}=&root else{panic!()};
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let state=State::new(store,"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(59,s,&kit(),"test")),(700.,600.),rune::Env::new(true,1.));rt.frame(0.);
        let scope=Scope{message:59,block:0};
        let rect=|rt:&rune::Runtime<State>,key:&str|rt.elements().into_iter().find(|e|e.key.as_deref()==Some(key)).unwrap_or_else(||panic!("Missing {key}")).rect;
        let click=|rt:&mut rune::Runtime<State>,x:f32,y:f32|{rt.pointer_down(x,y);rt.pointer_up(x,y);rt.frame(0.016);};
        let [x,y,w,h]=rect(&rt,"v-59-0-root-0-0");let knob=rect(&rt,"knob");
        click(&mut rt,x+knob[2]/2.+0.7*(w-knob[2]),y+h/2.);
        let values=rt.state.visual.vars(scope,defaults);
        assert_eq!(values["threshold"],RuntimeValue::Num(7.));assert_eq!(values["count"],RuntimeValue::Num(1.));assert_eq!(values["previous"],RuntimeValue::Num(2.));
        let rows=rt.state.visual.collection_rows(scope,"rows",datasets["rows"].reactive().unwrap());assert_eq!(rows[1].id,"a");assert_eq!(rows[1].values["score"],RuntimeValue::Num(7.));
        let before=rt.state.visual.snapshot(59).unwrap();
        let checkbox=rt.elements().into_iter().find(|e|e.role=="checkbox"&&e.label.as_deref()==Some("Reject this change")).expect("checkbox");let [x,y,w,h]=checkbox.rect;click(&mut rt,x+w/2.,y+h/2.);
        assert_eq!(rt.state.visual.snapshot(59).unwrap(),before);assert_eq!(rt.state.visual.vars(scope,defaults)["enabled"],RuntimeValue::Bool(false));
        let [x,y,w,h]=rect(&rt,"v-59-0-root-0-2");click(&mut rt,x+w/2.,y+h/2.);rt.ime(rune::Ime::Commit("Reviewed".into()));rt.frame(0.016);
        assert_eq!(rt.state.visual.vars(scope,defaults)["note"],RuntimeValue::Text("Reviewed".into()));assert_eq!(rt.state.visual.collection_rows(scope,"rows",datasets["rows"].reactive().unwrap())[1].values["label"],RuntimeValue::Text("Reviewed".into()));
        let payload=rt.state.visual.snapshot(59).unwrap();let mut restored=VisualState::default();restored.restore(59,&payload);assert_eq!(restored.snapshot(59).unwrap(),payload);
        for width in [700.,320.] {
            rt.set_viewport((width,650.),1.);rt.frame(0.016);rt.settle_all();rt.frame(0.016);
            let table="v-59-0-root-0-4";
            for i in 0..2 {
                let a=rect(&rt,&format!("{table}-header-{i}"));let b=rect(&rt,&format!("{table}-row-61-cell-{i}"));let c=rect(&rt,&format!("{table}-row-62-cell-{i}"));
                assert!((a[0]-b[0]).abs()<1.&&(a[2]-b[2]).abs()<1.&&(a[0]-c[0]).abs()<1.&&(a[2]-c[2]).abs()<1.,"Misaligned tracks at {width}: {a:?} {b:?} {c:?}");
            }
        }
        let before=rt.state.visual.snapshot(59).unwrap();
        rt.update(|s,_|apply_visual_value(s,scope,"query".into(),RuntimeValue::Text("no such row".into())));rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert_eq!(rt.state.visual.vars(scope,defaults)["query"],RuntimeValue::Text("no such row".into()));
        assert!(rt.elements().iter().all(|e|e.key.as_deref()!=Some("v-59-0-root-0-4-row-61")),"Remaining rows: {:?}",rt.elements().iter().filter_map(|e|e.key.as_deref()).filter(|k|k.contains("row-")).collect::<Vec<_>>());
        assert_ne!(rt.state.visual.snapshot(59).unwrap(),before);
    }
    #[test]
    fn native_reactive_range_preserves_value_and_rejects_stale_events() {
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v62_numeric.jsx"),"\n```"));}
        let root=dsl::parse(include_str!("../tests/fixtures/v62_numeric.jsx")).unwrap();
        let Node::Document{state:defaults,derived,children,..}=&root else{panic!()};
        let Node::Card{children,..}=&children[0]else{panic!()};
        let Node::Slider{var,min,max,step,on_change,..}=&children[3]else{panic!()};
        let scope=Scope{message:62,block:0};let derived_plan=crate::data_ui::DerivedPlan::compile(defaults,derived).unwrap();
        let (vars,err)=crate::data_ui::DerivedCache::default().evaluate(defaults.clone(),&derived_plan);assert!(err.is_empty());
        let old=SliderEvent{control:ControlEvent{scope,variable:var.clone(),target:var.clone(),extra:Some(std::rc::Rc::new(ControlEventContext{defaults:Rc::new(defaults.clone()),bindings:Rc::new(BTreeMap::new()),lexical:vec![].into(),handler:on_change.clone(),plan:crate::render_plan::RenderPlan::new(root.clone()),derived_plan}))},props:std::rc::Rc::new([min.clone(),max.clone(),step.clone()]),rendered:crate::numeric_prop::SliderRange::resolve(min,max,step,&vars).unwrap()};
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let state=State::new(store,"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(62,s,&kit(),"test")),(700.,850.),rune::Env::new(true,1.));rt.frame(0.);
        let click=|rt:&mut rune::Runtime<State>,caption:&str|{let [x,y,w,h]=rt.elements().into_iter().find(|e|e.role=="button"&&e.label.as_deref()==Some(caption)).unwrap_or_else(||panic!("Missing {caption}")).rect;rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);rt.frame(0.016);rt.settle_all();rt.frame(0.016);};
        let knob=rt.elements().into_iter().find(|e|e.key.as_deref()==Some("knob")).unwrap().rect;
        let x=knob[0]+knob[2]/2.;let y=knob[1]+knob[3]/2.;
        rt.pointer_down(x,y);rt.frame(0.016);
        let old_key=rt.elements().into_iter().find_map(|e|e.key.filter(|k|k.starts_with("v-62-0-root-0-3-range-"))).unwrap();
        rt.update(|s,_|apply_visual_value(s,scope,"limit".into(),RuntimeValue::Num(4.)));rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert!(!rt.elements().iter().any(|e|e.key.as_deref()==Some(old_key.as_str())),"A changed native range must replace the old drag target");
        rt.pointer_move(x-100.,y);rt.pointer_up(x-100.,y);rt.frame(0.016);
        let v=rt.state.visual.vars(scope,defaults);assert_eq!(v["sample"],RuntimeValue::Num(8.));assert_eq!(v["count"],RuntimeValue::Num(0.));
        click(&mut rt,"Reset range");
        click(&mut rt,"Narrow");let v=rt.state.visual.vars(scope,defaults);assert_eq!(v["sample"],RuntimeValue::Num(8.));assert_eq!(v["limit"],RuntimeValue::Num(4.));assert_eq!(v["count"],RuntimeValue::Num(0.));
        let before=rt.state.visual.snapshot(62).unwrap();assert!(old.commit(&mut rt.state,3.).is_err());assert_eq!(rt.state.visual.snapshot(62).unwrap(),before);
        let rect=|rt:&rune::Runtime<State>,key:&str|rt.elements().into_iter().find(|e|e.key.as_deref()==Some(key)).unwrap_or_else(||panic!("Missing {key}")).rect;
        let [x,y,w,h]=rect(&rt,"v-62-0-root-0-3");let knob=rect(&rt,"knob");
        let x=x+knob[2]/2.+0.625*(w-knob[2]);rt.pointer_down(x,y+h/2.);rt.pointer_up(x,y+h/2.);rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        let v=rt.state.visual.vars(scope,defaults);assert_eq!(v["sample"],RuntimeValue::Num(2.5));assert_eq!(v["previous"],RuntimeValue::Num(8.));assert_eq!(v["count"],RuntimeValue::Num(1.));
        click(&mut rt,"Invalid range");assert!(!rt.elements().iter().any(|e|e.key.as_deref()==Some("v-62-0-root-0-3")));let v=rt.state.visual.vars(scope,defaults);assert_eq!(v["sample"],RuntimeValue::Num(2.5));assert_eq!(v["count"],RuntimeValue::Num(1.));
        let before=rt.state.visual.snapshot(62).unwrap();assert!(old.commit(&mut rt.state,3.).is_err());assert_eq!(rt.state.visual.snapshot(62).unwrap(),before);
        click(&mut rt,"Reset range");assert!(rect(&rt,"v-62-0-root-0-3")[2]>0.);assert_eq!(rt.state.visual.vars(scope,defaults)["sample"],RuntimeValue::Num(2.5));
        let payload=rt.state.visual.snapshot(62).unwrap();let mut restored=VisualState::default();restored.restore(62,&payload);assert_eq!(restored.snapshot(62).unwrap(),payload);
    }
    #[test]
    fn native_dynamic_choices_keep_keyed_selection_and_atomic_events(){
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v61_choices.jsx"),"\n```"));}
        let root=dsl::parse(include_str!("../tests/fixtures/v61_choices.jsx")).unwrap();
        let Node::Document{state:defaults,derived,children,..}=&root else{panic!()};
        let Node::Card{children,..}=&children[0]else{panic!()};
        let Node::Radio{options,on_change,..}=&children[1]else{panic!()};
        let scope=Scope{message:61,block:0};
        let stale=ChoiceEvent{control:ControlEvent{scope,variable:"selected".into(),target:"selected".into(),extra:Some(std::rc::Rc::new(ControlEventContext{defaults:Rc::new(defaults.clone()),bindings:Rc::new(BTreeMap::new()),lexical:vec![].into(),handler:on_change.clone(),plan:crate::render_plan::RenderPlan::new(root.clone()),derived_plan:crate::data_ui::DerivedPlan::compile(defaults,derived).unwrap()}))},options:std::rc::Rc::new(options.clone()),max:8};
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let state=State::new(store,"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(61,s,&kit(),"test")),(700.,600.),rune::Env::new(true,1.));rt.frame(0.);
        let click=|rt:&mut rune::Runtime<State>,key:&str|{
            let [x,y,w,h]=rt.elements().into_iter().find(|e|e.key.as_deref()==Some(key)).unwrap_or_else(||panic!("Missing {key}")).rect;
            rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        };
        let radio=|id:&str|format!("v-61-0-root-0-1-option-{}",crate::collection::row_key(id));
        let v=rt.state.visual.vars(scope,defaults);assert_eq!(v["selected"],RuntimeValue::Text("a".into()));
        click(&mut rt,&radio("b"));
        let v=rt.state.visual.vars(scope,defaults);assert_eq!(v["selected"],RuntimeValue::Text("b".into()));assert_eq!(v["previous"],RuntimeValue::Text("a".into()));assert_eq!(v["count"],RuntimeValue::Num(1.));
        rt.update(|s,_|apply_visual_value(s,scope,"reverse".into(),RuntimeValue::Bool(true)));rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert_eq!(rt.state.visual.vars(scope,defaults)["count"],RuntimeValue::Num(1.));
        click(&mut rt,"option-61");
        let v=rt.state.visual.vars(scope,defaults);assert_eq!(v["selected"],RuntimeValue::Text("a".into()));assert_eq!(v["previous"],RuntimeValue::Text("b".into()));assert_eq!(v["count"],RuntimeValue::Num(2.));
        rt.update(|s,_|apply_visual_value(s,scope,"threshold".into(),RuntimeValue::Num(8.)));rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert!(!rt.elements().iter().any(|e|e.key.as_deref()==Some("option-61")));
        let before=rt.state.visual.snapshot(61).unwrap();assert!(stale.commit(&mut rt.state,"a").is_err());assert_eq!(rt.state.visual.snapshot(61).unwrap(),before);
        click(&mut rt,"option-63");let v=rt.state.visual.vars(scope,defaults);assert_eq!(v["selected"],RuntimeValue::Text("c".into()));assert_eq!(v["previous"],RuntimeValue::Text("a".into()));assert_eq!(v["count"],RuntimeValue::Num(3.));
        rt.update(|s,_|apply_visual_value(s,scope,"threshold".into(),RuntimeValue::Num(0.)));rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert!(!rt.elements().iter().any(|e|e.key.as_deref()==Some("option-63")));
        let payload=rt.state.visual.snapshot(61).unwrap();assert!(stale.commit(&mut rt.state,"b").is_err());assert_eq!(rt.state.visual.snapshot(61).unwrap(),payload);
        let mut restored=VisualState::default();restored.restore(61,&payload);assert_eq!(restored.snapshot(61).unwrap(),payload);
    }
    #[test]
    fn native_reactive_layout_updates_flex_and_grid_tracks() {
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v63_layout.jsx"),"\n```"));}
        let root=dsl::parse(include_str!("../tests/fixtures/v63_layout.jsx")).unwrap();
        let Node::Document{state:defaults,..}=&root else{panic!()};let scope=Scope{message:63,block:0};
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let state=State::new(store,"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.render(63,s,&kit(),"test")),(440.,760.),rune::Env::new(true,1.));rt.frame(0.);
        let rect=|rt:&rune::Runtime<State>,path:&str|rt.presented(&format!("visual-63-0-root-0-{path}")).unwrap_or_else(||panic!("Missing {path}")).0;
        let click=|rt:&mut rune::Runtime<State>,caption:&str|{let e=rt.elements().into_iter().find(|e|e.role=="button"&&e.label.as_deref()==Some(caption)).unwrap_or_else(||panic!("Missing {caption}"));let [x,y,w,h]=e.rect;rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);rt.frame(0.016);rt.settle_all();rt.frame(0.016);};
        let left=rect(&rt,"1-0");let right=rect(&rt,"1-1");assert!((left[2]/right[2]-2.).abs()<0.05,"{left:?} {right:?}");
        let a=rect(&rt,"2-0");let b=rect(&rt,"2-1");assert!((a[1]-b[1]).abs()<1.&&b[0]>a[0],"{a:?} {b:?}");
        click(&mut rt,"Toggle density");let vars=rt.state.visual.vars(scope,defaults);assert_eq!(vars["compact"],RuntimeValue::Bool(true));assert_eq!(vars["trackCount"],RuntimeValue::Num(1.));
        let left=rect(&rt,"1-0");let right=rect(&rt,"1-1");assert!((left[2]-right[2]).abs()<1.,"{left:?} {right:?}");
        let a=rect(&rt,"2-0");let b=rect(&rt,"2-1");assert!((a[0]-b[0]).abs()<1.&&b[1]>a[1],"{a:?} {b:?}");
        click(&mut rt,"Invalid bounds");assert_eq!(rt.state.visual.vars(scope,defaults)["low"],RuntimeValue::Num(500.));
        let parent=rect(&rt,"1");let left=rect(&rt,"1-0");let right=rect(&rt,"1-1");
        assert!(left[2]>0.&&right[2]>0.&&right[0]+right[2]<=parent[0]+parent[2]+1.&&left[0]+left[2]<=right[0]+1.,"{parent:?} {left:?} {right:?}");
        click(&mut rt,"Reset bounds");assert_eq!(rt.state.visual.vars(scope,defaults)["low"],RuntimeValue::Num(30.));
        let left=rect(&rt,"1-0");let right=rect(&rt,"1-1");assert!((left[2]-right[2]).abs()<1.,"{left:?} {right:?}");
    }
    #[test]
    fn navigation_controls_share_atomic_change_events() {
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let state=State::new(store,"test".into());
        let root=dsl::parse(include_str!("../tests/fixtures/v50_navigation.jsx")).unwrap();
        let Node::Document{state:defaults,..}=&root else{panic!()};
        let scope=Scope{message:1,block:0};
        let mut rt=rune::Runtime::new(state,|s:&State,_|Presentation::parse(concat!("```agent-ui\n",include_str!("../tests/fixtures/v50_navigation.jsx"),"\n```")).render(1,s,&kit(),"test"),(700.,600.),rune::Env::new(true,1.));
        rt.frame(0.);
        let click=|rt:&mut rune::Runtime<State>,key:&str| {
            let field=rt.elements().into_iter().find(|e|e.key.as_deref()==Some(key)).unwrap_or_else(||panic!("Missing {key}"));
            let [x,y,w,h]=field.rect;
            rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);rt.frame(0.016);
        };
        click(&mut rt,"v-1-0-root-0-0-tab-1");
        let v=rt.state.visual.vars(scope,defaults);
        assert_eq!(v["page"],RuntimeValue::Text("b".into()));assert_eq!(v["last"],RuntimeValue::Text("a".into()));assert_eq!(v["events"],RuntimeValue::Num(1.));
        click(&mut rt,"v-1-0-root-0-0-tab-1");assert_eq!(rt.state.visual.vars(scope,defaults)["events"],RuntimeValue::Num(1.));
        click(&mut rt,"v-1-0-root-0-1-next");
        let v=rt.state.visual.vars(scope,defaults);
        assert_eq!(v["slide"],RuntimeValue::Text("b".into()));assert_eq!(v["last"],RuntimeValue::Text("b".into()));assert_eq!(v["events"],RuntimeValue::Num(2.));
        click(&mut rt,"trigger");
        let v=rt.state.visual.vars(scope,defaults);
        assert_eq!(v["expanded"],RuntimeValue::Bool(true));assert_eq!(v["last"],RuntimeValue::Text("open".into()));assert_eq!(v["events"],RuntimeValue::Num(3.));
    }
    #[test]
    fn control_event_reads_current_row_and_recomputes_derived_state(){
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();let mut s=State::new(store,"test".into());
        let root=dsl::parse(r#"{"type":"document","state":{"total":0},"derived":{"double":{"op":"mul","args":[{"var":"total"},2]}},"datasets":{"runs":{"schema":{"weight":"number"},"capacity":2,"rows":[{"id":"a","values":{"weight":3}}]}},"children":[]}"#).unwrap();
        let Node::Document{state,derived,datasets,..}=&root else{panic!()};let plan=crate::data_ui::DerivedPlan::compile(state,derived).unwrap();let spec=datasets["runs"].reactive().unwrap().clone();let mut defaults=state.clone();defaults.insert("enabled".into(),RuntimeValue::Bool(false));defaults.insert("count".into(),RuntimeValue::Num(0.));
        let scope=Scope{message:5,block:0};let prefix=instance_row_prefix("runs","a");let enabled=instance_cell_key(&prefix,"root","enabled");let count=instance_cell_key(&prefix,"root","count");
        let event=ControlEvent{scope,variable:"enabled".into(),target:enabled.clone(),extra:Some(std::rc::Rc::new(ControlEventContext{defaults:Rc::new(defaults),bindings:Rc::new(BTreeMap::from([("enabled".into(),enabled.clone()),("count".into(),count.clone())])),lexical:vec![LexicalFrame::Row{source:crate::collection::RowSource::Dataset("runs".into()),id:"a".into(),prefix:"item_".into(),filter:None}].into(),handler:dsl::ChangeHandler{values:serde_json::from_str(r#"{"count":{"op":"add","args":[{"var":"count"},{"var":"item_weight"}]},"total":{"op":"add","args":[{"var":"double"},1]}}"#).unwrap(),edits:vec![]},plan:crate::render_plan::RenderPlan::new(root),derived_plan:plan}))};
        event.fire(&mut s,RuntimeValue::Bool(true));assert_eq!(s.visual.bound_value(scope,&count,&RuntimeValue::Num(0.)),RuntimeValue::Num(3.));assert_eq!(s.visual.bound_value(scope,"total",&RuntimeValue::Num(0.)),RuntimeValue::Num(1.));
        s.visual.edit_collection(scope,"runs",&spec,&ResolvedEdit::Update{id:"a".into(),values:Vars::from([("weight".into(),RuntimeValue::Num(5.))])}).unwrap();
        event.fire(&mut s,RuntimeValue::Bool(false));assert_eq!(s.visual.bound_value(scope,&count,&RuntimeValue::Num(0.)),RuntimeValue::Num(8.));assert_eq!(s.visual.bound_value(scope,"total",&RuntimeValue::Num(0.)),RuntimeValue::Num(3.));
        s.visual.edit_collection(scope,"runs",&spec,&ResolvedEdit::Remove{id:"a".into()}).unwrap();let before=s.visual.snapshot(5).unwrap();event.fire(&mut s,RuntimeValue::Bool(true));assert_eq!(s.visual.snapshot(5).unwrap(),before);
    }

    #[test]
    fn native_projection_memo_reuses_render_and_event_sources_v86(){
        const SOURCE:&str=concat!("```agent-ui\n",include_str!("../tests/fixtures/v86_projections/review.jsx"),"\n```");
        thread_local!{static FIXTURE:Presentation=Presentation::parse(SOURCE);}
        let Node::Document{state:defaults,..}=dsl::parse(include_str!("../tests/fixtures/v86_projections/review.jsx")).unwrap()else{panic!()};
        let scope=Scope{message:86,block:0};let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut rt=rune::Runtime::new(State::new(store,"test".into()),|s:&State,_|FIXTURE.with(|p|p.render(86,s,&kit(),"test")),(850.,1000.),rune::Env::new(true,1.));
        let stats=||FIXTURE.with(|p|{
            let Segment::Visual(Ok(v),_,_)=&p.segments[0]else{panic!("fixture failed")};
            let Node::Document{children,..}=v.render_plan.root()else{panic!()};let Node::Card{children,..}=&children[0]else{panic!()};
            let Node::DataTable{source:crate::collection::RowSource::Expression(table),..}=&children[2]else{panic!()};
            let Node::Repeat{source:crate::collection::RowSource::Expression(repeat),..}=&children[3]else{panic!()};
            let Node::Graphics{spec}=&children[4]else{panic!()};let crate::graphics_model::SceneNode::Group(g)=&spec.nodes[0]else{panic!()};
            (table.projection_count(),repeat.projection_count(),g.repeat.as_ref().unwrap().each.computations())
        });
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..8{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);};
        let click_rect=|rt:&mut rune::Runtime<State>,[x,y,w,h]:[f32;4]|{rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);};
        let click=|rt:&mut rune::Runtime<State>,caption:&str|{let rect=rt.elements().into_iter().find(|e|!e.exiting&&e.label.as_deref()==Some(caption)&&e.role=="button").unwrap_or_else(||panic!("Missing {caption}")).rect;click_rect(rt,rect);};
        settle(&mut rt);assert_eq!(stats(),(1,1,1));
        click(&mut rt,"Unrelated");assert_eq!(stats(),(1,1,1));
        click(&mut rt,"Use a");assert_eq!(stats(),(1,1,1));assert_eq!(rt.state.visual.vars(scope,&defaults)["total"].num(),Some(12.));
        let row=rt.elements().into_iter().find(|e|!e.exiting&&e.role=="button"&&e.key.as_deref().is_some_and(|k|k.ends_with("-row-62"))).unwrap().rect;click_rect(&mut rt,row);assert_eq!(stats(),(1,1,1));assert_eq!(rt.state.visual.vars(scope,&defaults)["selected"].display(),"b");
        let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("scene-key-86-0-"))).unwrap().rect;
        click_rect(&mut rt,[x,y,w/2.,h]);assert_eq!(rt.state.visual.vars(scope,&defaults)["picked"].display(),"b");assert_eq!(stats(),(1,1,1));
        click(&mut rt,"Reverse");assert_eq!(stats(),(2,2,2));
        click(&mut rt,"Narrow");assert_eq!(stats(),(3,3,3));assert!(!rt.elements().iter().any(|e|!e.exiting&&e.label.as_deref()==Some("Use a")));
        click(&mut rt,"Improve A");assert_eq!(stats(),(4,4,4));click(&mut rt,"Use a");assert_eq!(stats(),(4,4,4));assert_eq!(rt.state.visual.vars(scope,&defaults)["total"].num(),Some(25.));
        click(&mut rt,"Widen");assert_eq!(stats(),(5,5,5));
        let snapshot=rt.state.visual.snapshot(86).unwrap();let mut restored=VisualState::default();restored.restore(86,&snapshot);assert_eq!(restored.vars(scope,&defaults),rt.state.visual.vars(scope,&defaults));
        println!("Table, Repeat, Graphics: one projection per distinct current dependency vector; zero on unrelated, local, table and scene events");
    }

    #[test]
    fn expression_row_event_rechecks_identity_and_current_query() {
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut s=State::new(store,"test".into());
        let root=dsl::parse(include_str!("../tests/fixtures/v55_query_rows.jsx")).unwrap();
        let Node::Document{state,derived,..}=&root else{panic!()};
        let plan=crate::data_ui::DerivedPlan::compile(state,derived).unwrap();
        let mut defaults=state.clone();
        defaults.insert("enabled".into(),RuntimeValue::Bool(false));
        let scope=Scope{message:55,block:0};
        let prefix=instance_row_prefix("!0123456789abcdef0123456789abcdef","a");
        let enabled=instance_cell_key(&prefix,"root","enabled");
        let event=ControlEvent{scope,variable:"enabled".into(),target:enabled.clone(),extra:Some(std::rc::Rc::new(ControlEventContext{
            defaults:Rc::new(defaults),bindings:Rc::new(BTreeMap::from([("enabled".into(),enabled.clone())])),
            lexical:vec![LexicalFrame::Row{source:serde_json::from_str(r#"{"items":{"var":"visible"},"capacity":3}"#).unwrap(),id:"a".into(),prefix:"item_run_".into(),filter:None}].into(),
            handler:dsl::ChangeHandler{values:serde_json::from_str(r#"{"total":{"op":"add","args":[{"var":"total"},{"var":"item_run_ms"}]}}"#).unwrap(),edits:vec![]},
            plan:crate::render_plan::RenderPlan::new(root),derived_plan:plan,
        }))};
        event.commit(&mut s,RuntimeValue::Bool(true)).unwrap();
        assert_eq!(s.visual.bound_value(scope,"total",&RuntimeValue::Num(0.)),RuntimeValue::Num(12.));
        s.visual.set(scope,"threshold".into(),RuntimeValue::Num(10.));
        let before=s.visual.snapshot(55).unwrap();
        assert!(event.commit(&mut s,RuntimeValue::Bool(false)).is_err());
        assert_eq!(s.visual.snapshot(55).unwrap(),before);
        let runs:RuntimeValue=serde_json::from_str(r#"[{"record":{"id":"a","ms":5,"name":"Baseline"}},{"record":{"id":"b","ms":8,"name":"Candidate"}}]"#).unwrap();
        s.visual.checked_batch(scope,Vars::from([("runs".into(),runs)])).unwrap();
        event.commit(&mut s,RuntimeValue::Bool(false)).unwrap();
        assert_eq!(s.visual.bound_value(scope,"total",&RuntimeValue::Num(0.)),RuntimeValue::Num(17.));
    }

    #[test]
    fn immutable_event_paths_share_prefixes_and_replay_outer_to_inner(){
        let mut outer=LexicalPath::default();outer.push(LexicalFrame::PopupGuard{path:"outer".into()});
        let mut left=outer.clone();left.push(LexicalFrame::PopupGuard{path:"left".into()});
        let mut right=outer.clone();right.push(LexicalFrame::PopupGuard{path:"right".into()});
        assert!(Rc::ptr_eq(left.0.as_ref().unwrap().parent.0.as_ref().unwrap(),right.0.as_ref().unwrap().parent.0.as_ref().unwrap()));
        let collect=|p:&LexicalPath|{let mut names=vec![];p.try_visit(&mut |f|{if let LexicalFrame::PopupGuard{path}=f{names.push(path.clone());}Ok(())}).unwrap();names};
        assert_eq!(collect(&outer),["outer"]);assert_eq!(collect(&left),["outer","left"]);assert_eq!(collect(&right),["outer","right"]);
        let mut visits=0;assert!(left.try_visit(&mut |_|{visits+=1;Err("stale".into())}).is_err());assert_eq!(visits,1);
    }
    #[test]
    fn borrowed_document_bindings_match_owned_validation_and_hide_unknown_overrides(){
        let defaults=Vars::from([("n".into(),RuntimeValue::Num(0.)),("label".into(),RuntimeValue::Text("baseline".into()))]);
        let scope=Scope{message:1,block:0};let mut s=VisualState::default();
        s.overrides.insert(scope,Vars::from([("n".into(),RuntimeValue::Num(-0.)),("label".into(),RuntimeValue::Bool(true)),("unknown".into(),RuntimeValue::Num(7.))]));
        let env=BoundEnvironment{defaults:&defaults,overrides:s.overrides.get(&scope)};
        let expected=s.vars(scope,&defaults);let flat=env.materialize();
        assert_eq!(flat.len(),expected.len());assert!(flat.iter().all(|(k,v)|v.same_bits(&expected[k])));
        assert!(env.get("n").unwrap().same_bits(&RuntimeValue::Num(-0.)));assert_eq!(env.get("label"),defaults.get("label"));assert!(env.get("unknown").is_none());
        assert!(std::ptr::eq(env.get("n").unwrap(),&s.overrides[&scope]["n"]));
    }

    #[test]
    #[ignore = "manual paired complete Rune CPU frame allocation profile"]
    fn profile_scoped_frames_v87(){
        use serde_json::json;
        thread_local!{static FIXTURE:std::cell::RefCell<Option<Presentation>>=const{std::cell::RefCell::new(None)};}
        let mixed=include_str!("../tests/fixtures/v86_projections/review.jsx");
        let mut state=serde_json::Map::new();state.insert("phase".into(),json!(0));
        for i in 0..24{state.insert(format!("v{i}"),json!("a moderately long string in the parent environment"));}
        let groups=(0..4).map(|i|json!({"type":"group","translate":[240,65+55*i],"rotation":{"var":"phase"},"nodes":[{"type":"shape","id":format!("row{i}"),"repeat":{"count":16,"limit":16},"geometry":{"kind":"circle","center":[{"op":"add","args":[-120,{"op":"mul","args":[16,{"var":"shape_index"}]}]},0],"radius":5},"fill":"#628cae"}]})).collect::<Vec<_>>();
        let dense=json!({"type":"document","state":state,"children":[{"type":"graphics","spec":{"width":480,"height":300,"nodes":groups}}]}).to_string();
        fn run(source:&str,key:&str){
            assert!(dsl::parse(source).is_ok(),"{:?}",dsl::parse(source).err());
            FIXTURE.with(|p|*p.borrow_mut()=Some(Presentation::parse(&format!("```agent-ui\n{source}\n```"))));
            let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
            let mut rt=rune::Runtime::new(State::new(store,"test".into()),|s:&State,_|FIXTURE.with(|p|p.borrow().as_ref().unwrap().render(87,s,&kit(),"test")),(850.,900.),rune::Env::new(true,1.));
            let scope=Scope{message:87,block:0};
            let change=|rt:&mut rune::Runtime<State>,i:usize|{let v=if key=="reverse"{RuntimeValue::Bool(i%2==0)}else{RuntimeValue::Num((i+1) as f64/20.)};rt.update(|s,_|apply_visual_value(s,scope,key.to_owned(),v));std::hint::black_box(rt.frame(1./60.));};
            for i in 0..20{change(&mut rt,i);}
            let mut samples=Vec::with_capacity(80);let mut stats=Vec::with_capacity(80);
            for i in 20..100{let now=std::time::Instant::now();let a=crate::test_alloc::measure(||change(&mut rt,i));samples.push(now.elapsed().as_secs_f64()*1000.);stats.push(a);}
            samples.sort_by(f64::total_cmp);
            let n=samples.len();let allocations=stats.iter().map(|s|s.allocations).sum::<usize>();let requested=stats.iter().map(|s|s.requested).sum::<usize>();let reallocations=stats.iter().map(|s|s.reallocations).sum::<usize>();let peak=stats.iter().map(|s|s.peak_delta).max().unwrap();let live=stats.iter().map(|s|s.live_delta).sum::<i64>();
            println!("frame {key}: n={n} median_ms={:.4} p95_ms={:.4} allocations={allocations} reallocations={reallocations} requested={requested} peak_frame_delta={peak} live_delta={live}",samples[n/2],samples[n*95/100]);
        }
        run(mixed,"other");run(mixed,"reverse");run(&dense,"phase");
    }

    #[test]
    #[ignore = "manual paired geometry CPU-frame profile"]
    fn profile_geometry_frames_v89(){
        use serde_json::json;
        thread_local!{static FIXTURE:std::cell::RefCell<Option<Presentation>>=const{std::cell::RefCell::new(None)};}
        fn run(mode:&str){
            let phase=json!({"var":"phase"});
            let groups=(0..4).map(|i|json!({"type":"group","translate":[240,65+55*i],"rotation":if mode=="transform"{phase.clone()}else{json!(0)},"nodes":[{"type":"shape","id":format!("row{i}"),"repeat":{"count":16,"limit":16},"geometry":{"kind":"circle","center":[{"op":"add","args":[-120,{"op":"mul","args":[16,{"var":"shape_index"}]}]},0],"radius":if mode=="geometry"{json!({"op":"add","args":[5,phase.clone()]})}else{json!(5)}},"fill":if mode=="paint"{json!({"op":"if","args":[{"op":"gt","args":[phase.clone(),0.5]},"#628cae","#ab825a"]})}else{json!("#628cae")}}]})).collect::<Vec<_>>();
            let dense=json!({"type":"document","state":{"phase":0},"children":[{"type":"graphics","spec":{"width":480,"height":300,"nodes":groups}}]}).to_string();
            assert!(dsl::parse(&dense).is_ok(),"{:?}",dsl::parse(&dense).err());
            FIXTURE.with(|p|*p.borrow_mut()=Some(Presentation::parse(&format!("```agent-ui\n{dense}\n```"))));
            let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
            let mut rt=rune::Runtime::new(State::new(store,"test".into()),|s:&State,_|FIXTURE.with(|p|p.borrow().as_ref().unwrap().render(89,s,&kit(),"test")),(850.,900.),rune::Env::new(true,1.));
            let scope=Scope{message:89,block:0};
            let change=|rt:&mut rune::Runtime<State>,i:usize|{let v=if mode=="paint"{(i%2) as f64}else{i as f64/100.};rt.update(|s,_|apply_visual_value(s,scope,"phase".to_owned(),RuntimeValue::Num(v)));std::hint::black_box(rt.frame(1./60.));};
            for i in 0..20{change(&mut rt,i);}
            let mut samples=Vec::with_capacity(80);let mut stats=Vec::with_capacity(80);
            for i in 20..100{let now=std::time::Instant::now();let a=crate::test_alloc::measure(||change(&mut rt,i));samples.push(now.elapsed().as_secs_f64()*1000.);stats.push(a);}
            samples.sort_by(f64::total_cmp);let n=samples.len();let allocations=stats.iter().map(|s|s.allocations).sum::<usize>();let requested=stats.iter().map(|s|s.requested).sum::<usize>();let reallocations=stats.iter().map(|s|s.reallocations).sum::<usize>();let peak=stats.iter().map(|s|s.peak_delta).max().unwrap();let live=stats.iter().map(|s|s.live_delta).sum::<i64>();
            println!("geometry {mode}: n={n} median_ms={:.4} p95_ms={:.4} allocations={allocations} reallocations={reallocations} requested={requested} peak_frame_delta={peak} live_delta={live}",samples[n/2],samples[n*95/100]);
        }
        for mode in ["paint","transform","geometry"]{run(mode);}
    }

    #[test]
    #[ignore = "manual paired release CPU-frame and RSS profile"]
    fn profile_geometry_frames_v90(){
        use serde_json::json;
        thread_local!{static FIXTURE:std::cell::RefCell<Option<Presentation>>=const{std::cell::RefCell::new(None)};}
        fn run(mode:&str){
            let phase=json!({"var":"phase"});
            let groups=(0..4).map(|i|json!({"type":"group","translate":if mode=="translation"{json!([{"op":"add","args":[240,phase.clone()]},65+55*i])}else{json!([240,65+55*i])},"rotation":if mode=="transform"{phase.clone()}else{json!(0)},"nodes":[{"type":"shape","id":format!("row{i}"),"repeat":{"count":16,"limit":16},"geometry":{"kind":"circle","center":[{"op":"add","args":[-120,{"op":"mul","args":[16,{"var":"shape_index"}]}]},0],"radius":if mode=="geometry"{json!({"op":"add","args":[5,phase.clone()]})}else{json!(5)}},"fill":if mode=="paint"{json!({"op":"if","args":[{"op":"gt","args":[phase.clone(),0.5]},"#628cae","#ab825a"]})}else{json!("#628cae")}}]})).collect::<Vec<_>>();
            let dense=json!({"type":"document","state":{"phase":0},"children":[{"type":"graphics","spec":{"width":480,"height":300,"nodes":groups}}]}).to_string();
            assert!(dsl::parse(&dense).is_ok(),"{:?}",dsl::parse(&dense).err());
            FIXTURE.with(|p|*p.borrow_mut()=Some(Presentation::parse(&format!("```agent-ui\n{dense}\n```"))));
            let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
            let mut rt=rune::Runtime::new(State::new(store,"test".into()),|s:&State,_|FIXTURE.with(|p|p.borrow().as_ref().unwrap().render(89,s,&kit(),"test")),(850.,900.),rune::Env::new(true,1.));
            let scope=Scope{message:89,block:0};
            let change=|rt:&mut rune::Runtime<State>,i:usize|{let v=if mode=="paint"{(i%2) as f64}else{i as f64/100.};rt.update(|s,_|apply_visual_value(s,scope,"phase".to_owned(),RuntimeValue::Num(v)));std::hint::black_box(rt.frame(1./60.));};
            for i in 0..20{change(&mut rt,i);}
            let rss=||std::fs::read_to_string("/proc/self/status").ok().map(|s|s.lines().filter(|l|l.starts_with("VmRSS:")||l.starts_with("VmHWM:")).collect::<Vec<_>>().join("; ")).unwrap_or_default();
            let before=rss();
            let mut samples=Vec::with_capacity(80);let mut stats=Vec::with_capacity(80);
            for i in 20..100{let now=std::time::Instant::now();let a=crate::test_alloc::measure(||change(&mut rt,i));samples.push(now.elapsed().as_secs_f64()*1000.);stats.push(a);}
            samples.sort_by(f64::total_cmp);let n=samples.len();let allocations=stats.iter().map(|s|s.allocations).sum::<usize>();let requested=stats.iter().map(|s|s.requested).sum::<usize>();let reallocations=stats.iter().map(|s|s.reallocations).sum::<usize>();let peak=stats.iter().map(|s|s.peak_delta).max().unwrap();let live=stats.iter().map(|s|s.live_delta).sum::<i64>();
            println!("geometry {mode}: n={n} median_ms={:.4} p95_ms={:.4} allocations={allocations} reallocations={reallocations} requested={requested} peak_frame_delta={peak} live_delta={live}",samples[n/2],samples[n*95/100]);
            println!("rss {mode}: before=[{before}] after=[{}]",rss());
        }
        for mode in ["paint","translation","transform","geometry"]{run(mode);}
    }

    #[test]
    #[ignore = "manual paired partial scene and mixed interface release frame profile"]
    fn profile_partial_scene_frames_v91(){
        use serde_json::json;
        thread_local!{static FIXTURE:std::cell::RefCell<Option<Presentation>>=const{std::cell::RefCell::new(None)};}
        fn run(source:&str,key:&str,disabled:bool){
            assert!(dsl::parse(source).is_ok(),"{:?}",dsl::parse(source).err());
            FIXTURE.with(|p|*p.borrow_mut()=Some(Presentation::parse(&format!("```agent-ui\n{source}\n```"))));
            let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
            let mut state=State::new(store,"test".into());state.visual.graphics.disable_projection_memo=disabled;
            let mut rt=rune::Runtime::new(state,|s:&State,_|FIXTURE.with(|p|p.borrow().as_ref().unwrap().render(91,s,&kit(),"test")),(850.,900.),rune::Env::new(true,1.));
            let scope=Scope{message:91,block:0};
            let change=|rt:&mut rune::Runtime<State>,i:usize|{let v=if key=="reverse"{RuntimeValue::Bool(i%2==0)}else{RuntimeValue::Num((i+1) as f64/100.)};rt.update(|s,_|apply_visual_value(s,scope,key.to_owned(),v));std::hint::black_box(rt.frame(1./60.));};
            for i in 0..20{change(&mut rt,i);}
            let retained=||FIXTURE.with(|p|{
                let p=p.borrow();let p=p.as_ref().unwrap();let mut total=(0usize,0usize,0usize);
                for segment in &p.segments{if let Segment::Visual(Ok(v),_,_)=segment{
                    if let Node::Document{children,..}=v.render_plan.root(){for child in children{if let Node::Graphics{spec}=child{for shape in spec.all_shapes(){if let Some(m)=shape.projection.get(){let (hits,entries,bytes)=m.stats();total.0+=hits;total.1+=entries;total.2+=bytes;}}}}}
                }}total
            });
            let before=retained();
            let mut samples=Vec::with_capacity(80);let mut stats=Vec::with_capacity(80);
            for i in 20..100{let now=std::time::Instant::now();let a=crate::test_alloc::measure(||change(&mut rt,i));samples.push(now.elapsed().as_secs_f64()*1000.);stats.push(a);}
            samples.sort_by(f64::total_cmp);let n=samples.len();let allocations=stats.iter().map(|s|s.allocations).sum::<usize>();let requested=stats.iter().map(|s|s.requested).sum::<usize>();let reallocations=stats.iter().map(|s|s.reallocations).sum::<usize>();let peak=stats.iter().map(|s|s.peak_delta).max().unwrap();let live=stats.iter().map(|s|s.live_delta).sum::<i64>();
            let after=retained();let hits=after.0-before.0;
            if key=="phase"{assert_eq!(hits,if disabled{0}else{48*80});assert_eq!(after.1,if disabled{0}else{48});}
            println!("partial {key} memo={} n={n} median_ms={:.4} p95_ms={:.4} allocations={allocations} reallocations={reallocations} requested={requested} peak_frame_delta={peak} live_delta={live} retained_hits={hits} retained_entries={} retained_charge={}",!disabled,samples[n/2],samples[n*95/100],after.1,after.2);
            drop(rt);FIXTURE.with(|p|*p.borrow_mut()=None);
        }
        let phase=json!({"var":"phase"});
        let groups=(0..4).map(|i|json!({"type":"group","translate":[240,65+55*i],"rotation":if i==0{phase.clone()}else{json!(0)},"nodes":[{"type":"shape","id":format!("row{i}"),"repeat":{"count":16,"limit":16},"geometry":{"kind":"circle","center":[{"op":"add","args":[-120,{"op":"mul","args":[16,{"var":"shape_index"}]}]},0],"radius":5},"fill":if i==1{json!({"op":"if","args":[{"op":"gt","args":[phase.clone(),0.5]},"#628cae","#ab825a"]})}else{json!("#628cae")}}]})).collect::<Vec<_>>();
        let dense=json!({"type":"document","state":{"phase":0},"children":[{"type":"graphics","spec":{"width":480,"height":300,"nodes":groups}}]}).to_string();
        let mixed=include_str!("../tests/fixtures/v86_projections/review.jsx");
        for disabled in [true,false,false,true]{run(&dense,"phase",disabled);run(mixed,"other",disabled);run(mixed,"reverse",disabled);}
    }
    #[test]
    fn instance_key_codec_matches_original_v92(){
        fn reference_valid_instance_key(key:&str)->bool{
            let Some(key)=key.strip_prefix('@')else{return false;};
            let parts=key.split('/').collect::<Vec<_>>();
            let ident=|s:&str|!s.is_empty()&&s.len()<=48&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_');
            let hex=|s:&str|s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b));
            if !matches!(parts.len(),4|6|8){return false;}
            let tail=parts.len()-2;
            parts[..tail].chunks_exact(2).all(|p|(ident(p[0])||p[0].strip_prefix('!').is_some_and(|s|s.len()==32&&hex(s)))&&!p[1].is_empty()&&p[1].len()<=160&&p[1].len()%2==0&&hex(p[1]))&&parts[tail].len()==64&&hex(parts[tail])&&ident(parts[tail+1])
        }
        fn reference_instance_contains_row(key:&str,row_prefix:&str)->bool{
            if !reference_valid_instance_key(key){return false;}
            let parts=key[1..].split('/').collect::<Vec<_>>();
            let row=row_prefix.trim_start_matches('@').trim_end_matches('/');
            parts[..parts.len()-2].chunks_exact(2).any(|p|row.split('/').eq(p.iter().copied()))
        }
        let mut keys=vec!["".to_owned(),"@".into(),"@a/61/".into(),"@a/61/hash/n".into()];
        for depth in 1..=4 {
            let mut prefix=String::new();
            for i in 0..depth {prefix=nested_row_prefix((!prefix.is_empty()).then_some(prefix.as_str()),if i%2==0{"runs"}else{"!1234567890abcdef1234567890abcdef"},&format!("row/{i}🦀"));}
            let key=instance_cell_key(&prefix,"root-path","value");
            let digest=ring::digest::digest(&ring::digest::SHA256,b"root-path");
            let expected=format!("{prefix}{}/value",digest.as_ref().iter().map(|b|format!("{b:02x}")).collect::<String>());
            assert_eq!(key,expected);keys.push(key.clone());
            keys.push(key.replace("/value","/"));keys.push(key.replace("runs",""));keys.push(format!("{key}/"));keys.push(key.replace("runs","RUNS"));
            for offset in 0..key.len(){if key.is_char_boundary(offset){keys.push(key[..offset].to_owned());}}
        }
        for key in keys {
            assert_eq!(valid_instance_key(&key),reference_valid_instance_key(&key),"{key}");
            for i in 0..4 {let prefix=instance_row_prefix(if i%2==0{"runs"}else{"!1234567890abcdef1234567890abcdef"},&format!("row/{i}🦀"));assert_eq!(instance_contains_row(&key,&prefix),reference_instance_contains_row(&key,&prefix),"{key}");}
        }
    }
    #[test]
    fn table_and_read_only_repeat_memos_reuse_and_invalidate_v92(){
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",r#"
            collection runs={schema:{score:'number',label:'text'},capacity:4,rows:[{id:'a',values:{score:1,label:'Alpha'}},{id:'b',values:{score:2,label:'Beta'}}]};
            state other=0;state threshold=0;state selected='';state sort='';state unit=' pts';
            <Card title='Retained views'>
              <Button onClick={()=>setOther(other+1)}>Unrelated</Button>
              <DataTable each={runs} columns={[{field:'label',label:'Run'},{field:'score',label:'Score',unit:unit}]} selection='selected' sort='sort'/>
              <For each={runs} as='run' filter={run.score>=threshold}><Value label={run.label} value={run.score} unit=' pts'/></For>
              <Value label='Unrelated count' value={other}/>
            </Card>
        "#, "\n```"));}
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut rt=rune::Runtime::new(State::new(store,"test".into()),|s:&State,_|FIXTURE.with(|p|p.render(92,s,&kit(),"test")),(850.,900.),rune::Env::new(true,1.));
        let scope=Scope{message:92,block:0};
        let change=|rt:&mut rune::Runtime<State>,key:&str,v:RuntimeValue|{rt.update(|s,_|apply_visual_value(s,scope,key.into(),v));rt.frame(0.);rt.settle_all();rt.frame(0.);};
        rt.frame(0.);rt.settle_all();rt.frame(0.);reset_render_build_counts();
        change(&mut rt,"other",RuntimeValue::Num(2.));
        let counts=render_build_counts();assert_eq!(counts.get("root-0-1"),None,"{counts:?}");assert_eq!(counts.get("root-0-2"),None,"{counts:?}");
        let row=rt.elements().into_iter().find(|e|!e.exiting&&e.role=="button"&&e.key.as_deref().is_some_and(|k|k.ends_with("-row-62"))).expect("reused table row").rect;
        let [x,y,w,h]=row;rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);for _ in 0..8{rt.frame(0.016);}rt.settle_all();rt.frame(0.016);assert_eq!(rt.state.visual.bound_value(scope,"selected",&RuntimeValue::Text(String::new())).display(),"b");
        let counts=render_build_counts();assert!(counts.contains_key("root-0-1"));assert!(!counts.contains_key("root-0-2"));
        reset_render_build_counts();change(&mut rt,"threshold",RuntimeValue::Num(2.));
        let counts=render_build_counts();assert!(!counts.contains_key("root-0-1"));assert!(counts.contains_key("root-0-2"));
        reset_render_build_counts();
        rt.update(|s,_|{
            let spec:CollectionSpec=serde_json::from_str(r#"{"schema":{"score":"number","label":"text"},"capacity":4,"rows":[{"id":"a","values":{"score":1,"label":"Alpha"}},{"id":"b","values":{"score":2,"label":"Beta"}}]}"#).unwrap();
            s.visual.edit_collection(scope,"runs",&spec,&ResolvedEdit::Update{id:"a".into(),values:Vars::from([("score".into(),RuntimeValue::Num(3.))])}).unwrap();
        });rt.frame(0.);rt.settle_all();rt.frame(0.);
        let counts=render_build_counts();assert!(counts.contains_key("root-0-1"));assert!(counts.contains_key("root-0-2"));
        reset_render_build_counts();change(&mut rt,"unit",RuntimeValue::Text(" ticks".into()));
        let counts=render_build_counts();assert!(counts.contains_key("root-0-1"));assert!(!counts.contains_key("root-0-2"));
    }

    #[test]
    fn retained_table_rows_follow_exact_displayed_values_and_current_selection_v93(){
        RECORD_ITEM_BUILDS.with(|v|v.set(true));
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",r#"
            collection runs={schema:{score:'number',label:'text',tag:'text'},capacity:4,rows:[{id:'a',values:{score:1,label:'Alpha',tag:'x'}},{id:'b',values:{score:2,label:'Beta',tag:'x'}},{id:'c',values:{score:3,label:'Gamma',tag:'x'}}]};
            state query='';state selected='';state sort='';state unit=' pts';state heading='Score';
            <Card title='Retained rows'><DataTable each={runs} columns={[{field:'id',label:'ID'},{field:'label',label:'Run'},{field:'score',label:heading,unit:unit}]} query='query' selection='selected' sort='sort'/></Card>
        "#, "\n```"));}
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut rt=rune::Runtime::new(State::new(store,"test".into()),|s:&State,_|FIXTURE.with(|p|p.render(93,s,&kit(),"test")),(850.,900.),rune::Env::new(true,1.));
        let scope=Scope{message:93,block:0};
        let settle=|rt:&mut rune::Runtime<State>|{rt.frame(0.);rt.settle_all();rt.frame(0.);};
        let change=|rt:&mut rune::Runtime<State>,key:&str,v:RuntimeValue|{reset_render_build_counts();rt.update(|s,_|apply_visual_value(s,scope,key.into(),v));settle(rt);};
        let spec:CollectionSpec=serde_json::from_str(r#"{"schema":{"score":"number","label":"text","tag":"text"},"capacity":4,"rows":[{"id":"a","values":{"score":1,"label":"Alpha","tag":"x"}},{"id":"b","values":{"score":2,"label":"Beta","tag":"x"}},{"id":"c","values":{"score":3,"label":"Gamma","tag":"x"}}]}"#).unwrap();
        let edit=|rt:&mut rune::Runtime<State>,edit:ResolvedEdit|{reset_render_build_counts();rt.update(|s,_|s.visual.edit_collection(scope,"runs",&spec,&edit).unwrap());settle(rt);};
        let built=||{let counts=render_build_counts();["61","62","63"].map(|id|counts.iter().filter(|(k,_)|k.ends_with(&format!("-row-{id}"))).map(|(_,n)|*n).sum::<usize>())};
        let position=|rt:&rune::Runtime<State>,id:&str|rt.elements().into_iter().find(|e|!e.exiting&&e.role=="button"&&e.key.as_deref().is_some_and(|k|k.ends_with(&format!("-row-{id}")))).map(|e|e.rect);
        settle(&mut rt);
        change(&mut rt,"heading",RuntimeValue::Text("New heading".into()));assert_eq!(built(),[0,0,0]);
        change(&mut rt,"sort",RuntimeValue::Text("score:desc".into()));assert_eq!(built(),[0,0,0]);assert!(position(&rt,"63").unwrap()[1]<position(&rt,"61").unwrap()[1]);
        edit(&mut rt,ResolvedEdit::Update{id:"a".into(),values:Vars::from([("tag".into(),RuntimeValue::Text("hidden".into()))])});assert_eq!(built(),[0,0,0]);
        edit(&mut rt,ResolvedEdit::Update{id:"b".into(),values:Vars::from([("score".into(),RuntimeValue::Num(9.))])});assert_eq!(built(),[0,1,0]);assert!(position(&rt,"62").unwrap()[1]<position(&rt,"63").unwrap()[1]);
        change(&mut rt,"selected",RuntimeValue::Text("a".into()));assert_eq!(built(),[1,0,0]);
        change(&mut rt,"selected",RuntimeValue::Text("c".into()));assert_eq!(built(),[1,0,1]);
        change(&mut rt,"unit",RuntimeValue::Text(" ms".into()));assert_eq!(built(),[1,1,1]);
        change(&mut rt,"query",RuntimeValue::Text("Beta".into()));assert_eq!(built(),[0,0,0]);assert!(position(&rt,"61").is_none());assert!(position(&rt,"63").is_none());
        let [x,y,w,h]=position(&rt,"62").unwrap();rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(&mut rt);
        assert_eq!(rt.state.visual.bound_value(scope,"selected",&RuntimeValue::Text(String::new())).display(),"b");
        change(&mut rt,"query",RuntimeValue::Text(String::new()));assert!(position(&rt,"61").is_some());assert!(position(&rt,"63").is_some());
        edit(&mut rt,ResolvedEdit::Remove{id:"b".into()});assert!(position(&rt,"62").is_none());assert_eq!(built()[0],0);assert_eq!(built()[2],0);
    }

    #[test]
    fn retained_repeat_items_follow_child_dependencies_and_stable_keys_v93(){
        RECORD_ITEM_BUILDS.with(|v|v.set(true));
        thread_local!{static FIXTURE:Presentation=Presentation::parse(concat!("```agent-ui\n",r#"
            collection runs={schema:{score:'number',label:'text',tag:'text'},capacity:4,rows:[{id:'a',values:{score:1,label:'Alpha',tag:'x'}},{id:'b',values:{score:2,label:'Beta',tag:'x'}},{id:'c',values:{score:3,label:'Gamma',tag:'x'}}]};
            state threshold=0;state unit=' pts';state other=0;
            <Card title='Retained items'><For each={runs} as='run' filter={run.score>=threshold}><Value label={concat(run.label,unit)} value={run.score}/><Text>{run.id}</Text></For><Value label='Other' value={other}/></Card>
        "#, "\n```"));}
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut rt=rune::Runtime::new(State::new(store,"test".into()),|s:&State,_|FIXTURE.with(|p|p.render(94,s,&kit(),"test")),(850.,900.),rune::Env::new(true,1.));
        let scope=Scope{message:94,block:0};
        let settle=|rt:&mut rune::Runtime<State>|{rt.frame(0.);rt.settle_all();rt.frame(0.);};
        let change=|rt:&mut rune::Runtime<State>,key:&str,v:RuntimeValue|{reset_render_build_counts();rt.update(|s,_|apply_visual_value(s,scope,key.into(),v));settle(rt);};
        let spec:CollectionSpec=serde_json::from_str(r#"{"schema":{"score":"number","label":"text","tag":"text"},"capacity":4,"rows":[{"id":"a","values":{"score":1,"label":"Alpha","tag":"x"}},{"id":"b","values":{"score":2,"label":"Beta","tag":"x"}},{"id":"c","values":{"score":3,"label":"Gamma","tag":"x"}}]}"#).unwrap();
        let edit=|rt:&mut rune::Runtime<State>,edit:ResolvedEdit|{reset_render_build_counts();rt.update(|s,_|s.visual.edit_collection(scope,"runs",&spec,&edit).unwrap());settle(rt);};
        let built=||{let counts=render_build_counts();["61","62","63"].map(|id|counts.iter().filter(|(k,_)|k.ends_with(&format!("-item-{id}"))).map(|(_,n)|*n).sum::<usize>())};
        let position=|rt:&rune::Runtime<State>,id:&str|rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.ends_with(&format!("-item-{id}")))).map(|e|e.rect);
        settle(&mut rt);
        change(&mut rt,"other",RuntimeValue::Num(2.));assert_eq!(built(),[0,0,0]);
        edit(&mut rt,ResolvedEdit::Move{id:"c".into(),before:Some("a".into())});assert_eq!(built(),[0,0,0]);assert!(position(&rt,"63").unwrap()[1]<position(&rt,"61").unwrap()[1]);
        edit(&mut rt,ResolvedEdit::Update{id:"a".into(),values:Vars::from([("tag".into(),RuntimeValue::Text("hidden".into()))])});assert_eq!(built(),[0,0,0]);
        edit(&mut rt,ResolvedEdit::Update{id:"b".into(),values:Vars::from([("score".into(),RuntimeValue::Num(9.))])});assert_eq!(built(),[0,1,0]);
        change(&mut rt,"threshold",RuntimeValue::Num(2.));assert_eq!(built(),[0,0,0]);assert!(position(&rt,"61").is_none());
        change(&mut rt,"unit",RuntimeValue::Text(" ms".into()));assert_eq!(built(),[0,1,1]);
        change(&mut rt,"threshold",RuntimeValue::Num(0.));assert!(position(&rt,"61").is_some());assert_eq!(built()[1..],[0,0]);
        edit(&mut rt,ResolvedEdit::Remove{id:"b".into()});assert!(position(&rt,"62").is_none());assert_eq!(built(),[0,0,0]);
    }

    #[test]
    #[ignore="manual paired complete table and repeat frame profile"]
    fn profile_retained_items_v93(){
        use serde_json::json;
        thread_local!{static FIXTURE:std::cell::RefCell<Option<Presentation>>=const{std::cell::RefCell::new(None)};}
        fn run(enabled:bool,mode:&str){
            ITEM_MEMO_ENABLED.with(|v|v.set(enabled));
            let count=if mode=="table"{48}else{12};
            let rows=(0..count).map(|i|json!({"id":format!("r{i:02}"),"values":{"label":format!("Benchmark {i:02}"),"score":i,"tag":"stable"}})).collect::<Vec<_>>();
            let decl=json!({"schema":{"label":"text","score":"number","tag":"text"},"capacity":count,"rows":rows});
            let mut source=format!("collection runs={decl};state selected='';state sort='';state unit=' ms';");
            source.push_str(if mode=="table"{"<DataTable each={runs} columns={[{field:'id',label:'ID'},{field:'label',label:'Name'},{field:'score',label:'Score',unit:unit}]} selection='selected' sort='sort'/>"}else{"<For each={runs} as='run'><Value label={concat(run.label,unit)} value={run.score}/><Text>{run.tag}</Text></For>"});
            assert!(dsl::parse(&source).is_ok(),"{:?}",dsl::parse(&source).err());
            let spec:CollectionSpec=serde_json::from_value(decl).unwrap();
            FIXTURE.with(|p|*p.borrow_mut()=Some(Presentation::parse(&format!("```agent-ui\n{source}\n```"))));
            let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
            let mut rt=rune::Runtime::new(State::new(store,"test".into()),|s:&State,_|FIXTURE.with(|p|p.borrow().as_ref().unwrap().render(93,s,&kit(),"test")),(850.,2400.),rune::Env::new(true,1.));
            let scope=Scope{message:93,block:0};
            let change=|rt:&mut rune::Runtime<State>,i:usize|{
                rt.update(|s,_|s.visual.edit_collection(scope,"runs",&spec,&ResolvedEdit::Update{id:"r00".into(),values:Vars::from([("score".into(),RuntimeValue::Num((100+i) as f64))])}).unwrap());
                std::hint::black_box(rt.frame(1./60.));
            };
            for i in 0..20{change(&mut rt,i);}
            let mut samples=Vec::with_capacity(80);let mut stats=Vec::with_capacity(80);
            for i in 20..100{let now=std::time::Instant::now();let a=crate::test_alloc::measure(||change(&mut rt,i));samples.push(now.elapsed().as_secs_f64()*1000.);stats.push(a);}
            samples.sort_by(f64::total_cmp);let n=samples.len();let allocations=stats.iter().map(|s|s.allocations).sum::<usize>();let requested=stats.iter().map(|s|s.requested).sum::<usize>();let reallocations=stats.iter().map(|s|s.reallocations).sum::<usize>();let peak=stats.iter().map(|s|s.peak_delta).max().unwrap();
            println!("items {mode} memo={enabled}: n={n} median_ms={:.4} p95_ms={:.4} allocations={allocations} reallocations={reallocations} requested={requested} peak_frame_delta={peak}",samples[n/2],samples[n*95/100]);
        }
        for mode in ["table","repeat"] {for enabled in [false,true,true,false]{run(enabled,mode);}}
        ITEM_MEMO_ENABLED.with(|v|v.set(true));
    }

    #[test]
    fn immutable_chat_segments_retain_and_invalidate_by_source_v94(){
        RECORD_ITEM_BUILDS.with(|v|v.set(true));reset_render_build_counts();
        thread_local!{static FIXTURE:std::cell::RefCell<Presentation>=std::cell::RefCell::new(Presentation::parse("## Static report\n\nRead [source](src/module.rs).\n\n```rust\nlet n = 1;\n```"));}
        FIXTURE.with(|p|assert_eq!(p.borrow().retained,[true]));
        for source in ["![preview](local.png)","Equation $x^2$","```math\nx^2\n```","```rust src/a.rs\nlet x=1;\n```","<img src=x>"]{
            let p=Presentation::parse(source);assert!(p.retained.iter().all(|retain|!*retain),"{source}");
        }
        let store=crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut rt=rune::Runtime::new(State::new(store,"test".into()),|s:&State,_|FIXTURE.with(|p|p.borrow().render_chat(94,s,&kit(),"test")),(850.,900.),rune::Env::new(true,1.));
        rt.frame(0.);rt.settle_all();rt.frame(0.);
        let counts=render_build_counts();assert_eq!(counts.get("message-94-static-0"),Some(&1));assert!(!counts.contains_key("message-94-static-1"));
        let scope=Scope{message:94,block:0};
        rt.update(|s,_|s.visual.set(scope,"unrelated".into(),RuntimeValue::Num(1.)));rt.frame(0.);rt.settle_all();rt.frame(0.);
        assert_eq!(render_build_counts(),counts);
        FIXTURE.with(|p|*p.borrow_mut()=Presentation::parse("New source\n\n```rust\nlet n = 2;\n```"));
        rt.update(|s,_|s.visual.set(scope,"unrelated".into(),RuntimeValue::Num(2.)));rt.frame(0.);rt.settle_all();rt.frame(0.);
        let counts=render_build_counts();assert_eq!(counts.get("message-94-static-0"),Some(&2));assert!(!counts.contains_key("message-94-static-1"));
    }

}


/// Static preview of one validated reply using the actual chat renderer.
/// The runtime owns only a synthetic empty store; no UI callbacks are run.
pub(crate) fn render_mcp_preview(source:&str,width:u32,height:u32)->Result<(Vec<u8>,usize,agent_chat_presentation::dsl::VisualBudget),String>{
    let (framed,budget)=crate::message_format::frame_jsx_flow_with_budget(source)?;
    let (png,cut_labels)=capture_native_message(&framed,width,height)?;
    Ok((png,cut_labels,budget))
}

fn capture_native_message(source:&str,width:u32,height:u32)->Result<(Vec<u8>,usize),String>{
    use image::ImageEncoder;
    let document=Presentation::parse(source);
    let state=State::new(crate::store::Store::open(std::path::Path::new(":memory:"))?,String::new());
    let pending=std::rc::Rc::new(std::cell::Cell::new(false));
    let mut runtime=rune::Runtime::new((state,document,pending.clone()),|(s,document,pending_view):&(State,Presentation,std::rc::Rc<std::cell::Cell<bool>>),cx|{
        rune_kit::math::set_flow_scale(cx.env().scale);
        let (body,waiting)=rune_kit::math::collect_pending(||document.render_chat(1,s,&kit(),"preview"));
        pending_view.set(waiting);
        col().w_full().h_full().fill(c(BG)).clip_rounded(0.).key("mcp-preview").child(body)
    },
        (width as f32,height as f32),rune::Env::new(true,1.));
    for _ in 0..8{runtime.frame(0.016);}
    runtime.settle_all();runtime.frame(0.016);
    // Static previews are executed on a bounded blocking worker, not the live UI thread.
    // Keep this preview's Client alive and settle only its equations before taking the pixels.
    let deadline=std::time::Instant::now()+std::time::Duration::from_millis(750);
    while pending.get() && std::time::Instant::now()<deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
        runtime.update(|(s,_,_),_|{s.math.changed();});
        runtime.frame(0.016);runtime.settle_all();runtime.frame(0.016);
    }
    let cut_labels=runtime.elements().iter().filter(|e|e.text_cut&&!e.exiting).count();
    let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
    let shot=painter.capture_subtree(&mut runtime,"mcp-preview").map_err(|_|"Rune preview capture failed")?;
    let png=shot.with_rgba(|w,h,bytes|{
        let mut png=Vec::new();
        image::codecs::png::PngEncoder::new(&mut png).write_image(bytes,w,h,image::ExtendedColorType::Rgba8)
            .map(|_|png)
    }).ok_or("Rune preview pixels unavailable")?.map_err(|_|"Rune preview PNG encoding failed")?;
    Ok((png,cut_labels))
}

/// Debug-only regression witness. Fixed synthetic source, no user DB,
/// MCP, window, or input path. Capture waits for the real math worker.
#[cfg(debug_assertions)]
pub(crate) fn inline_math_smoke(jsx:bool)->Result<Vec<u8>,String> {
    let text=r"Inline formula $n \le p,\; p \mid m,\; \rho_i,\; a/e,\; \theta^2 + \sqrt{x}$ between words.";
    let framed;
    let source=if jsx {
        framed=crate::message_format::frame_jsx_flow(&format!("<Document><Markdown text={}/></Document>",
            serde_json::to_string(text).unwrap()))?;
        framed.as_str()
    }else{text};
    capture_native_message(source,500,86).map(|p|p.0)
}
