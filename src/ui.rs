use crate::ui::action_style::{ChromeControl,HoverSkin};
mod tool_timeline_ui;
mod tool_viewport;
mod pass_ui;
mod developer_tools;
mod conversation_controls;
mod global_search;
mod changes;
mod composer;
mod artifacts;
mod goal_plan;
mod action_style;
mod user_message_fold;
mod reply_reference;
mod local_navigation;
#[cfg(test)]
mod switch_profile;
mod history_motion;
mod agent_pool;
mod icons;
mod i18n;
mod codex_mcp_settings;
mod settings_page;
mod projects;
mod speech_ui;
use i18n::{UiLanguage, tr};
use icons::Icon;
use conversation_controls::Tab as ControlTab;
use crate::{
    presentation::{
        self, ACCENT, BG, EDGE, INK, MUTED, PANEL, Presentation, SURFACE, VisualState, c,
        label as l,
    },
    store::{Agent, Message, Store, HistoryRequest, HistoryMatch, HistoryProjection, HistoryChange, LiveWindowPolicy, SearchLane, SearchScope},
};
use rune::{
    App, AppSpec, Cx, El, ScrollSpec, Shape, TextEdit, TextStyle, canvas, col, row,
    spacer, text_input,
};
use rune_kit::{Kit, math, ScrollBar, ScrollBarStyle};
const RULE: &str = "#292929";
const HOVER: &str = "#222222";
const SELECTED: &str = "#252525";
const BUBBLE: &str = "#303030";
const DIM: &str = "#9f9f9f";
const CONTENT_WIDTH: f32 = 846.;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

pub(crate) struct State {
    store: Store,
    endpoint: String,
    language: UiLanguage,
    agents: Vec<Agent>,
    /// A conversation selection; does not choose or own a runtime.
    active: Option<String>,
    pool_ui: agent_pool::PoolUi,
    codex_mcp: codex_mcp_settings::Pane,
    history: HistoryProjection,
    history_visibility: crate::history_visibility::HistoryVisibility,
    active_message_ids: HashSet<i64>,
    draft: TextEdit,
    speech: speech_ui::SpeechUi,
    drafts: HashMap<String, String>,
    draft_attachments: Vec<String>,
    attachment_drafts: HashMap<String,Vec<String>>,
    artifacts: artifacts::Artifacts,
    questions: Vec<crate::store::QuestionRequest>,
    question_draft: TextEdit,
    question_draft_id: Option<String>,
    question_drafts: HashMap<String,(String,String)>,
    error: String,
    parsed: HashMap<i64, Presentation>,
    reply_references: reply_reference::Projection,
    expanded_user_messages: HashSet<i64>,
    image_previews: HashMap<i64, rune::Image>,
    expanded_image: Option<i64>,
    expanded_tools: HashMap<i64,i64>,
    tool_output_pages: HashMap<i64,[Vec<u64>;2]>,
    expanded_tool_groups: HashSet<i64>,
    expanded_runtime_notices: HashSet<i64>,
    tool_timeline: Vec<crate::tool_timeline::Entry>,
    pass_by_row:HashMap<i64,crate::store::AgentPass>,
    quiet_passes:HashMap<i64,crate::store::AgentPass>,
    collapsed_passes:HashSet<i64>,
    expanded_completed_passes:HashSet<i64>,
    inner_requests:HashMap<i64,crate::store::InnerRequest>,
    visible_inner_edges:Vec<(i64,crate::store::HistoryEdge)>,
    visible_inner_anchors:HashSet<i64>,
    recent_inner_edges:Vec<(i64,crate::store::HistoryEdge)>,
    inner_range:Option<(crate::history_visibility::ViewToken,std::ops::Range<usize>)>,
    pass_clocks:pass_ui::PassClocks,
    pass_generation:u64,
    task_plan:crate::task_plan::Plan,
    goal_board:Option<crate::store::goal_store::GoalBoard>,
    goal_chat:Option<String>,
    plan_generation:u64,
    plan_chat:Option<String>,
    plan_open:bool,
    plan_open_row:Option<(i64,usize)>,
    plan_keyboard_row:Option<(i64,usize)>,
    plan_cancel_confirm:Option<(String,i64)>,
    diagnostic_preview:Option<crate::compiler_diagnostics::Preview>,
    timeline_epoch:u64,
    history_structure_version:u64,
    detail_version:u64,
    flat_history:std::cell::RefCell<FlatHistoryCache>,
    history_view_epoch:u64,
    history_motion:history_motion::HistoryMotion,
    last_data_revision:Option<crate::store::UiRevision>,
    next_data_deadline:Option<std::time::Instant>,
    last_unsaved:bool,
    #[cfg(feature="rune-native-history")]
    history_selection:Option<crate::store::HistorySelectionWitness>,
    history_request: HistoryRequest,
    history_search: bool,
    global_search: global_search::GlobalSearch,
    changes: changes::Changes,
    search_input: TextEdit,
    search_phrase: String,
    search_results: Vec<HistoryMatch>,
    search_cursors: Vec<Option<i64>>,
    search_more: bool,
    search_cursor: Option<usize>,
    search_arrive: Option<bool>,
    search_lane: Option<SearchLane>,
    search_pending: Option<PendingSearch>,
    search_scope: Option<SearchScope>,
    tool_viewport: tool_viewport::ToolViewport,
    image_pick_open: bool,
    attachment_menu: bool,
    pub(crate) visual: VisualState,
    #[cfg(test)]
    pub(crate) visual_submission_attempts: Vec<String>,
    pub(crate) math: math::Client,
    controls: Option<ControlTab>,
    drop_over: bool,
    permission_requests: Vec<crate::store::PermissionRequest>,
    projects: projects::ProjectUi,
    pin: Option<crate::approval::Pin>,
    pending_pin: Option<crate::approval::Pin>,
    approval: Option<crate::approval::Approval>,
    approval_seconds: u64,
    identity: Option<crate::identity::Record>,
    owner_signing_remaining: u64,
    managed_sign_request: Option<crate::store::DeviceSignRequest>,
    managed_write_forbidden: Option<bool>,
    managed_access_full:bool,
    hello_job: crate::owner_worker::Worker<HelloResult>,
    last_incoming: i64,
    reply_reveals:HashMap<i64,ReplyReveal>,
    reply_history_floor:i64,
    focused: bool,
    visible: bool,
    preferences_generation:u64,
    unread_total: i64,
    title_unread: Option<i64>,
    unread_final_badge: Option<i64>,
    last_taskbar_progress: Option<crate::taskbar_badge::Progress>,
}
fn agents_visible_eq(a:&[Agent],b:&[Agent])->bool{
    a.len()==b.len()&&a.iter().zip(b).all(|(a,b)|{
        a.id==b.id&&a.name==b.name&&a.online==b.online&&a.listening==b.listening
            &&a.unread==b.unread&&a.activity==b.activity&&a.project_root==b.project_root
            &&a.steering_mode==b.steering_mode&&a.steering_paused==b.steering_paused
            &&a.pending_inbox==b.pending_inbox
            &&a.observation.active_rpcs==b.observation.active_rpcs
            &&a.observation.active_local_operations==b.observation.active_local_operations
            &&a.observation.pending_local_approvals==b.observation.pending_local_approvals
            &&a.pending_operation_permissions==b.pending_operation_permissions
            &&a.pending_questions==b.pending_questions
            &&a.managed==b.managed&&a.is_main==b.is_main&&a.archived==b.archived
            &&a.execution_access==b.execution_access
    })
}
fn snapshot_visible_view(s:&crate::pool::Snapshot,panel:bool,detail:bool)->crate::pool::Snapshot{
    let mut view=s.clone();
    for slot in &mut view.slots{slot.last_seen=None;}
    if !panel||!detail{view.recent.clear();}
    // These legacy control/recovery projections are not rendered by the desktop UI.
    view.recovery_requests.clear();
    view.control.clear();
    view
}
const REPLY_REVEAL_MS:u128=240;
struct ReplyReveal {
    start:std::time::Instant,
    original:String,
    boundaries:Vec<usize>,
    live:rune::LiveText,
    shown:usize,
}
impl ReplyReveal {
    fn new(text:&str,start:std::time::Instant)->Self{
        use unicode_segmentation::UnicodeSegmentation;
        let mut boundaries=text.grapheme_indices(true).map(|(i,_)|i).skip(1).chain([text.len()]).collect::<Vec<_>>();
        let count=boundaries.len();
        if count>96{
            boundaries=boundaries.into_iter().enumerate().filter_map(|(i,end)|
                ((i+1)%count.div_ceil(96)==0 || i+1==count).then_some(end)).collect();
        }
        let live=rune::LiveText::new(&text[..boundaries[0]]);
        Self{start,original:text.to_owned(),boundaries,live,shown:1}
    }
    fn advance(&mut self, now:std::time::Instant,visible:bool)->bool{
        let total=self.boundaries.len();
        let elapsed=now.saturating_duration_since(self.start).as_millis();
        let n=if visible {1+(elapsed.min(REPLY_REVEAL_MS)*(total.saturating_sub(1) as u128)/REPLY_REVEAL_MS) as usize}else{total};
        if n>self.shown{
            self.shown=n;
            self.live.set_instant(&self.original[..self.boundaries[n-1]]);
        }
        n<total
    }
}
struct PendingSearch { generation:u64, agent:String, scope:SearchScope, phrase:String, cursors:Vec<Option<i64>> }
enum HelloResult { Enrollment(crate::approval::Pin), Completed }
impl State {
    fn set_ui_language(&mut self, language: UiLanguage) {
        match self.store.set_desktop_language(language.code()) {
            Ok(()) => { self.language=language; self.error.clear(); },
            Err(e) => { self.error=e; },
        }
    }
    pub(crate) fn comparison_mut(&mut self, scope: presentation::Scope) -> Option<&mut crate::image_comparison_ui::ComparisonView> {
        self.visual.comparison.as_mut().filter(|v|v.scope==scope)
    }
    pub(crate) fn open_comparison(&mut self,scope:presentation::Scope,spec:&crate::image_comparison::ComparisonSpec) {
        if !self.history.rows.iter().any(|m|m.id==scope.message&&m.role=="agent"){return;}
        match self.store.comparison_images(scope.message,spec) {
            Ok(photos)=>{self.visual.comparison=Some(crate::image_comparison_ui::ComparisonView::new(scope,photos));self.error.clear();},
            Err(e)=>self.error=e,
        }
    }
    pub(crate) fn review_store(&self) -> Store { self.store.clone() }
    pub(crate) fn review_file(&self,message:i64,key:&str,index:usize)->Result<crate::workspace_model::DiffFile,String>{self.store.message_diff_file(message,key,index)}
    pub(crate) fn artifact_store(&self) -> &Store { &self.store }
    pub(crate) fn copy_review_hunks(&mut self,message:i64,key:&str,index:usize,tx:&mut rune::Tx){match self.review_file(message,key,index){Ok(f)=>tx.copy(f.patch),Err(e)=>self.error=e}}
    pub(crate) fn navigate(&mut self, url:&str,tx:&mut rune::Tx) {
        local_navigation::navigate(self,url,tx);
    }

    fn open_controls(&mut self, tab:ControlTab) {
        self.pool_ui.access_picker=false;
        self.pool_ui.timeout_picker=false;
        self.visual.active_popup=None;
        self.controls=Some(tab);
    }
    fn close_controls(&mut self) {
        self.speech.close_popup();
        self.pool_ui.access_picker=false;
        self.pool_ui.timeout_picker=false;
        self.controls=None;
    }
    pub(crate) fn new(store: Store, endpoint: String) -> Self {
        let mut s = Self {
            last_incoming: store.incoming_head().unwrap_or(0),
            reply_reveals:HashMap::new(),
            reply_history_floor:0,
            focused: false,
            visible: true,
            preferences_generation:store.desktop_preferences_generation(),
            unread_total: 0,
            title_unread:None,
            unread_final_badge:None,
            last_taskbar_progress:None,
            language: UiLanguage::with_default(store.desktop_language().ok().flatten().as_deref(),store.desktop_locale_default()),
            store,
            endpoint,
            agents: vec![],
            active: None,
            pool_ui: Default::default(),
            codex_mcp: Default::default(),
            history: HistoryProjection::default(),
            history_visibility: Default::default(),
            active_message_ids: HashSet::new(),
            draft: TextEdit::new(""),speech:Default::default(),
            drafts: HashMap::new(),
            draft_attachments:vec![],attachment_drafts:HashMap::new(),artifacts:artifacts::Artifacts::default(),questions:vec![],question_draft:TextEdit::new(""),question_draft_id:None,question_drafts:HashMap::new(),
            error: String::new(),
            parsed: HashMap::new(),
            reply_references: Default::default(),
            expanded_user_messages: HashSet::new(),
            image_previews: HashMap::new(),
            expanded_image: None,
            expanded_tools: HashMap::new(),
            tool_output_pages: HashMap::new(),
            expanded_tool_groups: HashSet::new(),
            expanded_runtime_notices: HashSet::new(),
            pass_by_row:HashMap::new(),quiet_passes:HashMap::new(),collapsed_passes:HashSet::new(),expanded_completed_passes:HashSet::new(),inner_requests:HashMap::new(),visible_inner_edges:Vec::new(),visible_inner_anchors:HashSet::new(),recent_inner_edges:Vec::new(),inner_range:None,pass_clocks:Default::default(),pass_generation:0,
            tool_timeline: Vec::new(),
            task_plan:Default::default(),goal_board:None,goal_chat:None,plan_generation:0,plan_chat:None,plan_open:false,plan_open_row:None,plan_keyboard_row:None,plan_cancel_confirm:None,
            diagnostic_preview:None,
            timeline_epoch:0,
            history_structure_version:0,
            detail_version:0,
            flat_history:std::cell::RefCell::new(FlatHistoryCache::default()),
            history_view_epoch:0,history_motion:Default::default(),
            last_data_revision:None,
            next_data_deadline:None,
            last_unsaved:false,
            #[cfg(feature="rune-native-history")]
            history_selection:None,
            history_request: HistoryRequest::Latest,
            history_search: false,
            global_search: global_search::GlobalSearch::default(),
            changes: changes::Changes::default(),
            search_input: TextEdit::new(""),
            search_phrase: String::new(),
            search_results: Vec::new(),
            search_cursors: Vec::new(),
            search_more: false,
            search_cursor:None, search_arrive:None,
            search_lane:None, search_pending:None, search_scope:None,
            tool_viewport: Default::default(),
            image_pick_open: false,attachment_menu:false,
            visual: VisualState::default(),
            #[cfg(test)]
            visual_submission_attempts: Vec::new(),
            math: math::Client::default(),
            controls:None, drop_over:false, permission_requests:vec![], projects:Default::default(),
            pin: None, pending_pin: None, approval: None, approval_seconds: 0, identity:None,owner_signing_remaining:0,managed_sign_request:None,managed_write_forbidden:None,managed_access_full:false,hello_job:crate::owner_worker::Worker::new(),
        };
        s.refresh();
        s.refresh_artifact_browser();
        let preferences=s.store.desktop_preferences_file().map(std::path::Path::to_path_buf);
        s.speech.configure(preferences.as_deref());
        s
    }
    fn begin_reply_reveals(&mut self,after:i64,through:i64,now:std::time::Instant){
        let after=after.max(self.reply_history_floor);
        if !self.visible||self.history_visibility.preserve_window()||self.history.bounds.has_newer||through<=after{return;}
        for m in self.history.rows.iter().rev().take_while(|m|m.id>after)
            .filter(|m|m.id<=through&&m.role=="agent"&&m.image.is_none()&&m.document.is_none()
                &&m.attachments.is_empty()&&m.text.len()>=8&&m.text.len()<=16_384&&plain_user_text(&m.text)).take(4){
            self.reply_reveals.entry(m.id).or_insert_with(||ReplyReveal::new(&m.text,now));
        }
    }

    fn taskbar_progress(&self)->crate::taskbar_badge::Progress{
        if !self.error.is_empty(){return crate::taskbar_badge::Progress::Error;}
        let needs_user=!self.questions.is_empty()||!self.permission_requests.is_empty()
            ||self.approval.as_ref().is_some_and(|a|a.status=="pending")
            ||self.agents.iter().any(|a|a.pending_questions>0||a.pending_operation_permissions>0);
        if needs_user{return crate::taskbar_badge::Progress::Paused;}
        let working=self.pool_ui.snapshot.slots.iter().any(|slot|
                slot.phase=="connected"&&!slot.stale&&(
                    slot.managed_operations_running>0||slot.active_tool.is_some()||slot.active_reads>0
                    ||slot.worker_state.as_deref()==Some("working")
                    ||slot.logical_turn_state.as_deref()==Some("active")))
            ||self.agents.iter().any(|a|a.observation.active_local_operations>0);
        if working{crate::taskbar_badge::Progress::Busy}else{crate::taskbar_badge::Progress::None}
    }
    fn refresh(&mut self) -> bool { self.refresh_with_follow(false) }
    fn refresh_with_follow(&mut self, force_follow:bool) -> bool { self.refresh_history(force_follow,None) }
    fn refresh_from_poll(&mut self,tx:&mut rune::Tx)->bool { self.refresh_history(false,Some(tx)) }
    #[cfg_attr(not(feature="rune-native-history"),allow(unused_mut))]
    fn refresh_history(&mut self,force_follow:bool,mut tx:Option<&mut rune::Tx>)->bool {
        let _refresh_profile=crate::history_profile::phase("refresh");
        // Capture before reading so a concurrent write during refresh is
        // observed by the next poll instead of being lost.
        self.last_data_revision=Some(self.store.ui_revision());
        let prev = (
            self.active.clone(),self.pin.clone(),self.approval.clone(),self.approval_seconds,self.identity.clone(),self.owner_signing_remaining>0,self.permission_requests.clone(),self.questions.clone(),self.managed_sign_request.clone(),self.managed_write_forbidden,self.managed_access_full,
        );
        let agents_changed=match self.store.agents() {
            Ok(next) => {
                let changed=!agents_visible_eq(&self.agents,&next);
                self.agents = next;
                changed
            }
            Err(e) => { self.error=e;return true; }
        };
        let project_changed=match self.store.local_projects(){Ok(next) if next!=self.projects.catalog=>{self.projects.catalog=next;true},Ok(_)=>false,Err(e)=>{self.error=e;true}};
        let recipient_changed=match self.store.chat_recipient_selections(){
            Ok(next) if next!=self.pool_ui.selected_identity=>{self.pool_ui.selected_identity=next;true},
            Ok(_)=>false,
            Err(e)=>{self.error=e;true},
        };
        let enrollment_changed=match self.store.list_agent_identities(){
            Ok(next) if next!=self.pool_ui.enrolled_identities=>{self.pool_ui.enrolled_identities=next;true},
            Ok(_)=>false,
            Err(e)=>{self.error=e;true},
        };
        let pool_changed=project_changed | recipient_changed | enrollment_changed | match self.store.pool_snapshot(){
            Ok(next) => {
                let changed=next!=self.pool_ui.snapshot
                    && snapshot_visible_view(&next,self.pool_ui.panel,self.pool_ui.detail.is_some())
                        !=snapshot_visible_view(&self.pool_ui.snapshot,self.pool_ui.panel,self.pool_ui.detail.is_some());
                self.pool_ui.snapshot=next;
                changed
            }
            Err(e)=>{self.error=e;true},
        };
        if self.active.as_ref().is_some_and(|id| !self.is_draft_chat(id)&&!self.agents.iter().any(|a| &a.id == id)) {
            if let Some(id)=&self.active {self.artifacts.clear_draft(id);}
            self.artifacts.close();
            self.artifacts.invalidate();
            self.active = None; self.close_controls(); self.reset_history(); self.draft.replace_text(""); self.draft_attachments.clear();
        }
        if self.active.is_none() {
            self.active = self.agents.iter().find(|a|!a.archived).map(|a| a.id.clone());
        }
        let plan_generation=self.store.plan_generation();
        let new_plan_scope=self.plan_chat!=self.active;
        let mut plan_changed=new_plan_scope||self.plan_generation!=plan_generation;
        if plan_changed||self.task_plan.owner_message_id.is_some(){
            if new_plan_scope{self.plan_open=false;self.plan_open_row=None;self.plan_keyboard_row=None;self.plan_cancel_confirm=None;self.diagnostic_preview=None;}
            self.plan_chat=self.active.clone();
            self.plan_generation=plan_generation;
            let plan=self.active.as_deref().and_then(|id|self.store.local_plan(id).ok()).unwrap_or_default();
            plan_changed|=self.task_plan!=plan;
            self.task_plan=plan;
            let prior_goal=(self.goal_chat.clone(),self.goal_board.clone());
            let goal=self.active.as_deref().and_then(|id|self.store.visible_local_goal(id).ok().flatten());
            self.goal_chat=goal.as_ref().map(|(chat,_)|chat.clone());
            self.goal_board=goal.map(|(_,g)|g);
            plan_changed|=prior_goal!=(self.goal_chat.clone(),self.goal_board.clone());
        }
        #[cfg(feature="rune-native-history")]
        let selected=self.window_selected_message(tx.as_deref());
        #[cfg(feature="rune-native-history")]
        let mut selection_invalidated=self.check_window_selection(selected.as_ref().map(|(mid,_)|*mid),tx.as_deref_mut());
        #[cfg(not(feature="rune-native-history"))]
        let selection_invalidated=false;
        let mut history_change=HistoryChange::Unchanged;
        let mut history_error=false;
        let prior_tail=self.history.bounds.last;let mut inner_navigated=false;
        let missing_inner_tail=self.missing_inner_tail().is_some();
        let at_global_tail=self.history_visibility.at_bottom()&&!self.history.bounds.has_newer&&!missing_inner_tail;
        if let Some(id) = self.active.clone().filter(|id|!self.is_draft_chat(id)) {
            // A scrolled archive can end at the actual current tail. On a new
            // arrival, resume live mode only if that exact end was visible;
            // do not jump from an older retained page or a reading position.
            if !self.live_history()&&at_global_tail&&prior_tail>0
                &&self.store.history_page_available(&id,HistoryRequest::After(prior_tail)).unwrap_or(false) {
                self.history_request=HistoryRequest::Latest;
                self.history_visibility.reset();
                self.history_motion.discard_intent();
            }
            let expanded=self.expanded_tools.iter().filter_map(|(id,group)|(self.expanded_tool_groups.contains(group)&&!self.pass_by_row.get(id).is_some_and(|p|self.pass_is_closed(p))).then_some(*id)).collect::<Vec<_>>();
            self.tool_output_pages.retain(|mid,_|self.expanded_tools.contains_key(mid));
            let details=||crate::store::ToolDetails::new(expanded.clone(),Vec::new());
            // Consume only an actual scroll gesture with a currently mounted
            // inner boundary. The outer cursor remains independent.
            let inner_move=if !force_follow&&tx.is_some()&&self.history_motion_allowed(){
                self.history_motion.take_inner_direction().and_then(|edge|{
                    let mut edges=self.recent_inner_edges.iter().chain(self.visible_inner_edges.iter());
                    if edge==crate::store::HistoryEdge::Older{edges.rev().find(|(_,e)|*e==edge).copied()}else{edges.find(|(_,e)|*e==edge).copied()}
                })
            }else{None};
            self.recent_inner_edges.clear();
            if let Some((pass,edge))=inner_move {
                let older=edge==crate::store::HistoryEdge::Older;
                if let Some(tx)=tx.as_deref_mut(){inner_navigated=self.advance_inner(pass,older,tx);}
            }
            let spec=crate::store::DesktopPassSpec{expanded:self.expanded_completed_passes.clone(),collapsed:self.collapsed_passes.clone(),requests:self.inner_requests.clone(),expanded_groups:self.expanded_tool_groups.clone(),expanded_details:self.expanded_tools.keys().copied().collect(),expanded_users:self.expanded_user_messages.clone(),generation:self.store.agent_pass_generation()};
            let observed=self.history_visibility.frontier(self.history_request==HistoryRequest::Latest&&self.focused&&self.visible&&self.visual.comparison.is_none()&&!self.pool_ui.panel&&!self.pool_ui.chat_list&&self.pool_ui.modal.is_none()&&self.pool_ui.settings_page.is_none());
            let policy=if !force_follow&&(self.history_visibility.preserve_window()||missing_inner_tail||inner_navigated
                ||(self.live_history()&&self.history.bounds.has_newer)) {LiveWindowPolicy::Preserve}else{LiveWindowPolicy::FollowTail};
            // The observed outer edge is consumed once per refresh, never inside layout feedback.
            let slide=if !force_follow&&self.history_motion_allowed() {
                if tx.is_some() {self.history_motion.candidate(self.history_visibility.view_token(self.timeline_epoch),self.history.bounds,&self.tool_timeline,&self.history.rows)}else{None}
            }else{self.history_motion.discard_intent();None};
            #[cfg(feature="rune-native-history")]
            let witness=if slide.is_some() && !selection_invalidated {
                selected.as_ref().and_then(|(mid,_)|self.parsed.get(mid).filter(|p|p.supports_window_selection()).and_then(|_|self.history.selection_witness(*mid)))
            }else{None};
            let mut adopted=false;
            let projection_profile=crate::history_profile::phase("projection");
            let result=if let Some(slide)=slide {
                match self.history.refresh_desktop(&self.store,&id,self.history_request,details(),None,policy,spec.clone(),Some(slide)) {
                    Ok(change) if change.changed()=>{adopted=true;Ok(change)},
                    Ok(_)=>self.history.refresh_desktop(&self.store,&id,self.history_request,details(),observed,policy,spec.clone(),None),
                    Err(e)=>Err(e),
                }
            }else{self.history.refresh_desktop(&self.store,&id,self.history_request,details(),observed,policy,spec.clone(),None)};
            drop(projection_profile);
            if adopted {
                #[cfg(feature="rune-native-history")]
                if let Some(w)=witness && self.history.rows.binary_search_by_key(&w.mid,|m|m.id).is_err()
                    && w.unchanged(&self.store).unwrap_or(false)
                    && let (Some((_,range)),Some(tx))=(selected.as_ref(),tx.as_deref_mut()) {
                    tx.retain_virtual_selection_for_window(range.clone());
                    self.history_selection=Some(w);
                }
                // A passive archive slide never grants a receipt. Preserve the viewport key,
                // but invalidate the independent receipt generation on leaving live mode.
                if self.live_history(){self.history_visibility.reset();}
                let bounds=self.history.bounds;
                self.history_request=HistoryRequest::Fixed{first:bounds.first,last:bounds.last};
            }
            match result {
                Ok(change) => {
                    history_change=change;
                    let bounds=self.history.bounds;
                    if self.history_request!=HistoryRequest::Latest && bounds.first>0 {
                        self.history_request=HistoryRequest::Fixed{first:bounds.first,last:bounds.last};
                    }
                    if let Some(a)=self.agents.iter_mut().find(|a|a.id==id){a.unread=self.history.unread;}
                    let rows=&self.history.rows;
                    self.history_visibility.retain(|mid| rows.binary_search_by_key(&mid,|m|m.id).is_ok_and(|i|rows[i].role=="agent"&&!rows[i].read));
                }
                Err(e) => {self.error=e;history_error=true;}
            }
        }
        #[cfg(feature="rune-native-history")]
        {
            selection_invalidated|=self.check_window_selection(selected.as_ref().map(|(mid,_)|*mid),tx.as_deref_mut());
            if self.history_selection.as_ref().is_some_and(|w|self.history.rows.binary_search_by_key(&w.mid,|m|m.id).is_ok()) {self.history_selection=None;}
        }
        self.unread_total=self.agents.iter().map(|a|a.unread).sum();
        self.pin = self.store.pin().unwrap_or(None);
        self.approval = self.active.as_ref().and_then(|id| self.store.latest_approval(id).ok().flatten());
        self.approval_seconds = self.approval.as_ref().filter(|a|a.status=="pending").map(|a|a.request.expires_at.saturating_sub(crate::approval::now())).unwrap_or(0);
        self.identity=self.active.as_ref().and_then(|id|self.store.latest_identity(id).ok().flatten());
        self.permission_requests=self.active.as_ref().and_then(|id|self.store.local_permissions(id).ok()).unwrap_or_default();
        self.questions=self.active.as_ref().and_then(|id|self.store.local_questions(id).ok()).unwrap_or_default();
        let current=self.questions.first().map(|q|q.question_id.clone());
        if self.question_draft_id!=current {
            let saved=self.active.as_ref().and_then(|id|self.question_drafts.remove(id)).filter(|(qid,_)|current.as_ref()==Some(qid));
            self.question_draft.replace_text(saved.map(|(_,text)|text).unwrap_or_default());
            self.question_draft_id=current;
        }
        self.question_drafts.retain(|id,_|self.agents.iter().any(|a|&a.id==id&&a.pending_questions>0));
        self.store.prune_message_signing();
        self.owner_signing_remaining=if self.active_draft().is_some(){self.store.local_draft_signing_remaining()}else{self.active.as_ref().map(|id|self.store.local_message_signing_remaining(id)).unwrap_or(0)};
        let managed_chat=self.active.as_ref().filter(|id|self.agents.iter().any(|a|&a.id==*id&&a.managed));
        self.managed_sign_request=managed_chat.and_then(|id|self.store.local_managed_sign_request(id).ok().flatten());
        self.managed_write_forbidden=managed_chat.and_then(|id|self.store.local_pool_project_write_forbidden(id).ok());
        self.managed_access_full=if let Some(d)=self.active_draft(){d.profile.as_deref().map(|p|p=="full").unwrap_or_else(||self.store.default_chat_access().is_ok_and(|(p,_)|p=="full"))}else{managed_chat.is_some_and(|id|self.store.local_composer_full_access(id).unwrap_or(false))};
        let preferences_generation=self.store.desktop_preferences_generation();
        let preferences_changed=self.preferences_generation!=preferences_generation;
        if preferences_changed {
            self.preferences_generation=preferences_generation;
            if let Ok(value)=self.store.desktop_language(){
                self.language=UiLanguage::with_default(value.as_deref(),self.store.desktop_locale_default());
            }
        }
        let metadata_changed=preferences_changed || agents_changed || pool_changed || prev!=(self.active.clone(),self.pin.clone(),self.approval.clone(),self.approval_seconds,self.identity.clone(),self.owner_signing_remaining>0,self.permission_requests.clone(),self.questions.clone(),self.managed_sign_request.clone(),self.managed_write_forbidden,self.managed_access_full);
        let timeline_profile=crate::history_profile::phase("timeline");
        let prior_open_groups=if history_change.changed()&&self.history.desktop_spec.is_some(){self.tool_timeline.iter().filter_map(|entry|match entry{crate::tool_timeline::Entry::Tools(g) if self.expanded_tool_groups.contains(&g.id())=>Some((g.calls.first()?.id,g.calls.last()?.id)),_=>None}).collect::<Vec<_>>()}else{vec![]};
        match &history_change {
            HistoryChange::Unchanged=>{},
            HistoryChange::Replaced=>{
                self.timeline_epoch=self.timeline_epoch.wrapping_add(1);
                self.tool_timeline=crate::tool_timeline::group(&self.history.rows);
                self.active_message_ids=self.history.rows.iter().map(|m|m.id).collect();
            },
            HistoryChange::Rebased{modified,..}=>{
                self.timeline_epoch=self.timeline_epoch.wrapping_add(1);
                crate::tool_timeline::rebase_group(&mut self.tool_timeline,&self.history.rows,modified);
                self.active_message_ids=self.history.rows.iter().map(|m|m.id).collect();
            },
            HistoryChange::Delta{previous_len,modified,..}=>{
                crate::tool_timeline::update_group(&mut self.tool_timeline,&self.history.rows,*previous_len,modified);
                self.active_message_ids.extend(self.history.rows.iter().skip(*previous_len).map(|m|m.id));
            }
        }
        if history_change.changed() {
            self.history_structure_version=self.history_structure_version.wrapping_add(1);
            self.detail_version=self.detail_version.wrapping_add(1);
        }
        let mut passes_changed=false;
        let pass_generation=self.store.agent_pass_generation();
        if history_change.changed()||self.pass_generation!=pass_generation {
            self.pass_generation=pass_generation;
            let ids=self.history.rows.iter().map(|m|m.id).collect::<Vec<_>>();
            let passes=self.active.as_deref().and_then(|chat|self.store.agent_passes_for_rows(chat,&ids).ok()).unwrap_or_default();
            let quiet=if self.history.desktop_spec.is_some(){
                let represented=passes.values().map(|p|p.id).collect::<HashSet<_>>();
                let mut all=self.active.as_deref().and_then(|chat|self.store.agent_passes_by_owner(chat,&ids).ok()).unwrap_or_default();all.retain(|_,p|!represented.contains(&p.id));all
            }else{self.active.as_deref().and_then(|chat|self.store.agent_passes_without_members(chat,&ids).ok()).unwrap_or_default()};
            passes_changed=self.pass_by_row!=passes||self.quiet_passes!=quiet;
            self.pass_by_row=passes;
            self.quiet_passes=quiet;
            if passes_changed {
                self.history_structure_version=self.history_structure_version.wrapping_add(1);
                self.detail_version=self.detail_version.wrapping_add(1);
            }
            // Returning to the real end of an active inner history restores
            // its live tail on subsequent appends; a search/older window does not.
            let active=self.pass_by_row.values().filter(|p|p.ended_ms.is_none()).map(|p|p.id).collect::<HashSet<_>>();
            self.inner_requests.retain(|id,request|!(active.contains(id)&&matches!(request,crate::store::InnerRequest::From(_))&&self.history.inner_pages.get(id).is_some_and(|p|!p.has_newer)));
            if passes_changed {
                self.timeline_epoch=self.timeline_epoch.wrapping_add(1);
                self.pass_clocks.prune(|id|self.pass_by_row.values().any(|p|p.id==id&&p.outcome=="active"));
            }
            if passes_changed||history_change.changed(){
                crate::tool_timeline::split_pass_groups(&mut self.tool_timeline,&self.pass_by_row);
            }
        }
        if history_change.changed()||passes_changed {
            // A stable group carries exact whole-run metadata and a bounded
            // visual child index; representative summaries are never children.
            for entry in &mut self.tool_timeline{if let crate::tool_timeline::Entry::Tools(g)=entry{let meta=self.history.inner_pages.values().find_map(|p|p.groups.get(&g.id())).cloned();g.apply_projection(meta);}}
        }
        if history_change.changed() {
            if !prior_open_groups.is_empty(){for entry in &self.tool_timeline{if let crate::tool_timeline::Entry::Tools(g)=entry{
                let first=g.id();let last=g.calls.last().unwrap().id;
                if prior_open_groups.iter().any(|(a,b)|*a<=last&&first<=*b){self.expanded_tool_groups.insert(first);for c in &g.calls{if self.expanded_tools.contains_key(&c.id){self.expanded_tools.insert(c.id,first);}}}
            }}}
            if self.history.desktop_spec.is_some(){
                let selected=self.history.rows.iter().map(|m|m.id).collect::<HashSet<_>>();
                self.expanded_tools.retain(|mid,gid|selected.contains(mid)&&self.tool_timeline.iter().any(|e|matches!(e,crate::tool_timeline::Entry::Tools(g) if g.id()==*gid&&g.child_index(*mid).is_some())));self.tool_output_pages.retain(|mid,_|self.expanded_tools.contains_key(mid));
                // Disclosure is a small durable-ID set; eviction of a visual
                // page must not collapse a group the user explicitly opened.
                // Raw detail bodies and per-call output page state are evicted above.
            }
            let mut viewport=std::mem::take(&mut self.tool_viewport);
            viewport.retain(|surface| tool_viewport::surface_is_running(self,surface));
            viewport.prune_clocks(|mid| crate::tool_timeline::find_tool(&self.tool_timeline,&self.history.rows,mid).is_some_and(|entry|entry.running()));
            self.tool_viewport=viewport;
        }
        drop(timeline_profile);
        self.history_motion.sync(self.history_visibility.view_token(self.timeline_epoch),self.history.bounds);
        let content_changed=match &history_change {
            HistoryChange::Unchanged=>false,
            HistoryChange::Replaced|HistoryChange::Rebased{..}=>true,
            HistoryChange::Delta{previous_len,modified,..}=>self.history.rows[*previous_len..].iter().any(|m|m.role!="tool")||modified.iter().any(|i|self.history.rows[*i].role!="tool"),
        };
        if content_changed||passes_changed {
            self.reply_references.refresh(&self.store,self.active.as_deref(),&self.history.rows);
            self.refresh_pass_summaries();
        }
        if content_changed {
            let _presentation_profile=crate::history_profile::phase("presentation");
            self.refresh_images();
            for m in &self.history.rows {
                if m.role!="tool" && !self.parsed.contains_key(&m.id){
                    let display=self.message_display_text(m);
                    if user_message_fold::long_user(m,display)&&!self.expanded_user_messages.contains(&m.id){continue;}
                    self.parsed.insert(m.id,Presentation::parse_for_message(display,m.id,&self.store));
                    if let Ok(Some(state))=self.store.load_visual(m.id){self.visual.restore(m.id,&state);}
                }
            }
            let keep=&self.active_message_ids;
            if self.visual.active_popup.as_ref().is_some_and(|(sc,_)|!keep.contains(&sc.message)){self.visual.active_popup=None;}
            self.expanded_runtime_notices.retain(|id|keep.contains(id));
            self.parsed.retain(|id,p|keep.contains(id)||(self.history.desktop_spec.is_none()&&!p.has_stored_diff()));
            self.visual.review_cache.get_mut().retain(keep);
            if self.visual.comparison.as_ref().is_some_and(|v|!keep.contains(&v.scope.message)){self.visual.comparison=None;}
            if self.parsed.len() > 1200 {
                if let Err(e)=self.visual.flush(&self.store){self.error=e;return true;}
                self.parsed.retain(|id, _| keep.contains(id));
                self.visual.prune(keep);
            }
        }
        // Native allocation estimates can move the virtual tail during a
        // structural update (e.g. completed pass collapses). Honor the prior
        // proven tail position, not a transient layout gap after the append.
        if at_global_tail&&!inner_navigated&&self.live_history()&&!self.history.bounds.has_newer
            &&self.history.bounds.last>prior_tail&&history_change.changed()
            &&let Some(tx)=tx.as_deref_mut(){tx.scroll_to_bottom_instant(self.history_key());}
        let search_invalidated=self.reconcile_search_scope();
        self.next_data_deadline=self.compute_data_deadline(std::time::Instant::now());
        metadata_changed||history_change.changed()||history_error||selection_invalidated||search_invalidated||plan_changed||passes_changed
    }
    /// Earliest time a visible fact can change without another write:
    /// approval/lease/queue/permission expiry in SQLite plus in-memory
    /// activity, wait and signing deadlines. Caller wakes at this boundary.
    fn compute_data_deadline(&self,now:std::time::Instant)->Option<std::time::Instant>{
        let mut deadline:Option<std::time::Instant>=None;
        let mut add_at=|at:std::time::Instant|{deadline=Some(deadline.map_or(at,|old:std::time::Instant|old.min(at)));};
        let now_unix=crate::approval::now();
        if let Some(secs)=self.store.next_ui_deadline_unix() {
            if secs>now_unix { add_at(now+Duration::from_secs(secs-now_unix)+Duration::from_millis(50)); }
        }
        for agent in &self.agents {
            if agent.wait_remaining_ms>0 {
                add_at(now+Duration::from_millis(agent.wait_remaining_ms)+Duration::from_millis(10));
            }
            if let Some(activity)=agent.activity.as_ref() {
                let ms=activity.remaining_ms(now);
                if ms>0 { add_at(now+Duration::from_millis(ms)+Duration::from_millis(10)); }
            }
        }
        if self.owner_signing_remaining>0 {
            add_at(now+Duration::from_secs(self.owner_signing_remaining)+Duration::from_millis(100));
        }
        if self.approval.as_ref().is_some_and(|approval|approval.status=="pending") {
            add_at(now+Duration::from_millis(1000));
        }
        deadline
    }
    /// In-memory workers only. No SQLite query runs on these wakeups.
    fn worker_poll_delay(&self)->Option<Duration>{
        let mut delay:Option<Duration>=None;
        let mut add=|d:Duration|{delay=Some(delay.map_or(d,|old:Duration|old.min(d)));};
        if self.hello_job.busy(){add(Duration::from_millis(50));}
        if self.codex_mcp.busy(){add(Duration::from_millis(100));}
        if self.handoff_busy(){add(Duration::from_millis(50));}
        if let Some(d)=self.artifacts.worker_poll_delay(){add(d);}
        if let Some(d)=self.speech.poll_delay(){add(d);}
        if self.visual.review_cache.borrow().busy(){add(Duration::from_millis(50));}
        delay
    }
    fn reset_history(&mut self) {
        self.visual.active_popup=None;
        self.history_request=HistoryRequest::Latest;
        self.history.clear();
        self.inner_requests.clear();self.visible_inner_edges.clear();self.visible_inner_anchors.clear();self.recent_inner_edges.clear();self.inner_range=None;
        self.history_visibility.reset();
        self.reset_history_motion();
        self.active_message_ids.clear();
        self.tool_timeline.clear();
        self.tool_viewport=Default::default();
        self.timeline_epoch=self.timeline_epoch.wrapping_add(1);
        self.history_structure_version=self.history_structure_version.wrapping_add(1);
        self.detail_version=self.detail_version.wrapping_add(1);
        self.expanded_image=None;
        self.image_previews.clear();
        self.visual.comparison=None;
        self.visual.review_cache.get_mut().retain(&self.active_message_ids);
        self.close_history_search();
        if let Some(lane)=&self.search_lane {lane.discard();}
        self.search_input.replace_text("");
    }
    fn missing_inner_tail(&self)->Option<(i64,bool)>{
        self.history.inner_pages.iter().find_map(|(&id,page)|{
            if !page.has_newer{return None;}
            let p=self.pass_by_row.values().find(|p|p.id==id).or_else(||self.quiet_passes.values().find(|p|p.id==id))?;
            (p.final_message_id.is_none()&&p.last_row_id.max(p.last_steering_id)==Some(self.history.bounds.last)).then_some((id,p.ended_ms.is_some()))
        })
    }
    fn jump_to_true_tail(&mut self,tx:&mut rune::Tx){
        let mut inner_changed=false;
        if let Some((pass,ended))=self.missing_inner_tail(){
            if ended{self.inner_requests.insert(pass,crate::store::InnerRequest::Through(i64::MAX));inner_changed=true;}
        }
        // A search anchored an archived outer window before an active pass
        // appended. Its recorded last member is now beyond that window's last
        // raw ID, so missing_inner_tail() alone cannot identify it. An explicit
        // latest jump always returns active passes to their default live tail.
        for p in self.pass_by_row.values().chain(self.quiet_passes.values()) {
            if p.ended_ms.is_none(){inner_changed|=self.inner_requests.remove(&p.id).is_some();}
        }
        if !self.live_history()||self.history.bounds.has_newer{self.change_history(HistoryRequest::Latest,tx);}
        else{if inner_changed{self.refresh_with_follow(true);}self.history_motion.discard_intent();tx.scroll_to_bottom(self.history_key());}
    }
    fn live_history(&self)->bool {self.history_request==HistoryRequest::Latest}
    fn history_motion_allowed(&self)->bool {
        self.visible&&self.active.is_some()
            &&self.controls.is_none()&&self.visual.comparison.is_none()&&self.visual.active_popup.is_none()
    }
    #[cfg(feature="rune-native-history")]
    fn window_selected_message(&self,tx:Option<&rune::Tx>)->Option<(i64,rune::VirtualDocumentCopyRange)> {
        let range=tx?.virtual_document_selection()?;
        let key=self.history_key();
        if range.start().row_key()!=range.end().row_key() || !range.list_path().ends_with("/history-rows")
            || !range.list_path().split('/').any(|p|p==key) {return None;}
        let mid=range.start().row_key().strip_prefix("entry-")?.parse().ok()?;
        Some((mid,range.clone()))
    }
    #[cfg(feature="rune-native-history")]
    fn check_window_selection(&mut self,selected:Option<i64>,tx:Option<&mut rune::Tx>)->bool {
        let Some(w)=self.history_selection.as_ref()else{return false;};
        if tx.is_some() && selected!=Some(w.mid) {self.history_selection=None;return false;}
        if w.unchanged(&self.store).unwrap_or(false) {return false;}
        self.history_selection=None;
        if let Some(tx)=tx {tx.clear_text_selection();}else{self.reset_history_motion();}
        true
    }
    fn reset_history_motion(&mut self) {
        #[cfg(feature="rune-native-history")]
        {self.history_selection=None;}
        self.history_motion.reset();self.visible_inner_edges.clear();self.visible_inner_anchors.clear();self.recent_inner_edges.clear();self.inner_range=None;
        self.tool_viewport.retain(|_|false);
        self.history_view_epoch=self.history_view_epoch.wrapping_add(1);
    }
    fn set_history_request(&mut self,request:HistoryRequest) {
        if self.history_request!=request {self.reset_history_motion();}
        if self.live_history()!=(request==HistoryRequest::Latest) {self.history_visibility.reset();}
        self.history_request=request;
    }
    fn history_key(&self)->String {
        let agent=self.active.as_deref().unwrap_or("empty");
        format!("history-{agent}-continuous-{}",self.history_view_epoch)
    }
    fn message_display_text<'a>(&self,m:&'a Message)->&'a str{
        self.active.as_deref().filter(|_|m.role=="user").map_or(m.text.as_str(),|chat|
            artifacts::owner_display_text(&self.store,chat,m.id,&m.text))
    }
    fn parse_expanded_user_message(&mut self,mid:i64) {
        if !self.expanded_user_messages.contains(&mid)||self.parsed.contains_key(&mid){return;}
        let Some(m)=self.history.rows.iter().find(|m|m.id==mid)else{return;};
        let display=self.message_display_text(m);
        if !user_message_fold::long_user(m,display){return;}
        self.parsed.insert(mid,Presentation::parse_for_message(display,mid,&self.store));
        if let Ok(Some(state))=self.store.load_visual(mid){self.visual.restore(mid,&state);}
    }
    fn change_history(&mut self,request:HistoryRequest,tx:&mut rune::Tx) {
        let _op=matches!(request,HistoryRequest::Around(_)|HistoryRequest::Window(_)).then(||crate::history_profile::operation("reveal"));
        let Some(agent)=self.active.clone() else{return;};
        if let HistoryRequest::Around(mid)|HistoryRequest::Window(mid)=request{self.prepare_inner_hit(mid);}
        let availability_profile=crate::history_profile::phase("availability");
        match self.store.history_page_available(&agent,request) {
            Ok(false)=>return,
            Err(e)=>{self.error=e;return;},_=>{}
        }
        drop(availability_profile);
        self.visual.active_popup=None;
        if self.history_request==request {self.reset_history_motion();}
        self.set_history_request(request);
        let first_profile=crate::history_profile::phase("initial_refresh");
        self.refresh_with_follow(true);
        drop(first_profile);
        let key=self.history_key();
        match request {
            HistoryRequest::After(_)=>tx.scroll_to_instant(key,0.,0.),
            HistoryRequest::Around(mid)|HistoryRequest::Window(mid)=>self.scroll_to_history_hit(mid,tx),
            _=>tx.scroll_to_bottom_instant(key),
        }
    }
    fn advance_inner(&mut self,pass:i64,older:bool,tx:&mut rune::Tx)->bool{
        let Some(page)=self.history.inner_pages.get(&pass) else{return false;};
        let Some(request)=page.advance(older)else{return false;};
        let overlap=page.overlap(older);
        let anchor=overlap.iter().copied().find(|id|self.visible_inner_anchors.contains(id)).and_then(|id|{
            if let Some(entry)=crate::tool_timeline::find_tool(&self.tool_timeline,&self.history.rows,id){
                let group=self.tool_timeline.iter().find_map(|e|if let crate::tool_timeline::Entry::Tools(g)=e{g.calls.binary_search_by_key(&id,|c|c.id).is_ok().then_some(g)}else{None})?;
                if self.expanded_tool_groups.contains(&group.id()){Some(entry.row_key().to_owned())}
                else if overlap.contains(&group.id()){Some(format!("tool-group-{}",group.id()))}else{None}
            }else{Some(format!("entry-{id}"))}
        }).unwrap_or_else(||format!("pass-inner-edge-{pass}-{}",if older{"older"}else{"newer"}));
        tx.release_stick_bottom(self.history_key());tx.keep_on_screen(anchor);
        self.inner_requests.insert(pass,request);self.history_motion.discard_intent();true
    }
    fn prepare_inner_hit(&mut self,mid:i64){
        let Some(chat)=self.active.as_deref()else{return;};
        if let Ok(Some((pass,_,ended)))=self.store.desktop_pass_for_inner(chat,mid){
            if ended{self.expanded_completed_passes.insert(pass);}else{self.collapsed_passes.remove(&pass);}
            self.history_structure_version=self.history_structure_version.wrapping_add(1);
            self.detail_version=self.detail_version.wrapping_add(1);
            let mut seek=self.history.rows.binary_search_by_key(&mid,|m|m.id).is_err();
            if let Ok(Some(gid))=self.store.desktop_tool_group_for_inner(chat,pass,mid){
                seek|=self.expanded_tool_groups.insert(gid)||self.history.inner_pages.get(&pass).and_then(|p|p.groups.get(&gid)).is_none_or(|g|g.children.binary_search(&mid).is_err());
            }
            if seek{self.inner_requests.insert(pass,crate::store::InnerRequest::Around(mid));}
        }
    }
    fn scroll_to_history_hit(&mut self,mid:i64,tx:&mut rune::Tx) {
        let key=self.history_key();self.prepare_inner_hit(mid);
        if self.history.rows.binary_search_by_key(&mid,|m|m.id).is_err(){self.refresh();}
        if let Some(pass)=self.pass_by_row.get(&mid)
            && pass.final_message_id!=Some(mid) {
            if pass.ended_ms.is_some(){self.expanded_completed_passes.insert(pass.id);}
            else{self.collapsed_passes.remove(&pass.id);}
            self.history_structure_version=self.history_structure_version.wrapping_add(1);
            self.detail_version=self.detail_version.wrapping_add(1);
        }
        let long_user=self.history.rows.binary_search_by_key(&mid,|m|m.id).ok()
            .is_some_and(|i|{let m=&self.history.rows[i];user_message_fold::long_user(m,self.message_display_text(m))});
        let mut target=if long_user {
            format!("history-rows/entry-{mid}/user-message-start-{mid}")
        } else {format!("history-rows/entry-{mid}")};
        for entry in &self.tool_timeline {
            if let crate::tool_timeline::Entry::Tools(group)=entry && group.calls.iter().any(|call|call.id==mid) {
                let gid=group.id();self.expanded_tool_groups.insert(gid);self.expanded_tools.insert(mid,gid);
                self.history_structure_version=self.history_structure_version.wrapping_add(1);
                self.detail_version=self.detail_version.wrapping_add(1);
                target=format!("history-rows/tool-entry-{mid}");break;
            }
        }
        let detail_profile=crate::history_profile::phase("detail_refresh");
        self.refresh();
        drop(detail_profile);
        // An explicit reveal is a jump, not a spring through unrelated history.
        tx.instant();
        tx.release_stick_bottom(key.clone());
        tx.scroll_center_unless_visible_in_instant(key,target);
    }
    fn reveal_history_search_result(&mut self,mid:i64,tx:&mut rune::Tx) {
        self.prepare_inner_hit(mid);
        let mounted=self.history.rows.binary_search_by_key(&mid,|m|m.id).is_ok();
        // A hit already in the current projection only needs a scroll. For an
        // older hit, load context on both sides and let ordinary scrolling
        // extend the bounded projection after the search popover is dismissed.
        if mounted {self.scroll_to_history_hit(mid,tx);}
        else {self.change_history(HistoryRequest::Window(mid),tx);}
    }
    fn clear_search_page(&mut self) {
        self.search_phrase.clear();self.search_results.clear();self.search_cursors.clear();self.search_more=false;self.search_scope=None;self.search_cursor=None;self.search_arrive=None;
    }
    fn cancel_search(&mut self) {
        if let Some(lane)=&self.search_lane {lane.cancel();}
        self.search_pending=None;
    }
    fn close_history_search(&mut self) {
        self.history_search=false;self.cancel_search();self.clear_search_page();
    }
    fn toggle_history_search(&mut self) {
        if self.history_search {self.close_history_search();}else{self.history_search=true;}
    }
    fn search_page(&mut self,phrase:String,cursors:Vec<Option<i64>>) {
        self.submit_search_page(phrase,cursors,None);
    }
    fn submit_search_page(&mut self,phrase:String,cursors:Vec<Option<i64>>,expected:Option<SearchScope>) {
        let _op=crate::history_profile::operation("search_submit");
        let Some(agent)=self.active.clone() else{return;};
        if phrase.is_empty()||phrase.chars().count()>256 {self.error="Enter a search phrase of 1–256 characters".into();return;}
        self.cancel_search();self.clear_search_page();
        let result=(|| {
            let scope=self.store.history_search_scope(&agent)?.ok_or("Conversation no longer exists")?;
            if expected.as_ref().is_some_and(|prior|prior!=&scope){return Err("Conversation history changed; search again".into());}
            if self.search_lane.is_none(){self.search_lane=Some(self.store.history_search_lane()?);}
            let generation=self.search_lane.as_ref().unwrap().submit(agent.clone(),scope.clone(),phrase.clone(),cursors.last().copied().flatten())?;
            Ok::<_,String>(PendingSearch{generation,agent,scope,phrase,cursors})
        })();
        match result {Ok(pending)=>{self.search_pending=Some(pending);self.error.clear();},Err(e)=>self.error=e}
    }
    fn reconcile_search_scope(&mut self)->bool {
        let expected=self.search_pending.as_ref().map(|p|&p.scope).or(self.search_scope.as_ref());
        let Some(expected)=expected else{return false;};
        let valid=self.active.as_deref().is_some_and(|agent|self.store.history_search_scope(agent).is_ok_and(|scope|scope.as_ref()==Some(expected)));
        if valid{return false;}
        self.cancel_search();if let Some(lane)=&self.search_lane {lane.discard();}
        self.clear_search_page();self.error="Conversation history changed; search again".into();true
    }
    fn poll_history_search(&mut self,tx:&mut rune::Tx)->bool {
        if self.search_pending.is_none(){return false;}
        let Some(reply)=self.search_lane.as_ref().and_then(SearchLane::take) else{return false;};
        if !self.search_pending.as_ref().is_some_and(|p|p.generation==reply.generation){return false;}
        let pending=self.search_pending.take().unwrap();
        if !self.history_search||self.active.as_deref()!=Some(pending.agent.as_str()){return false;}
        let _op=crate::history_profile::operation("search_adopt");
        crate::history_profile::search_worker(reply.queue_time,reply.reader_time,reply.sql_time);
        match self.store.history_search_scope(&pending.agent) {
            Ok(Some(scope)) if scope==pending.scope=>match reply.result {
                Ok((hits,more))=>{self.search_phrase=pending.phrase;self.search_cursors=pending.cursors;self.search_results=hits;self.search_more=more;self.search_scope=Some(scope);self.error.clear();},
                Err(e)=>self.error=e,
            },
            Ok(_)=>self.error="Conversation history changed; search again".into(),Err(e)=>self.error=e,
        }
        if let Some(last)=self.search_arrive.take().filter(|_|!self.search_results.is_empty()){
            self.search_cursor=Some(if last {self.search_results.len()-1}else{0});
            self.navigate_search_hit(self.search_results[self.search_cursor.unwrap()].id,tx);
        }
        tx.instant();true
    }
    fn navigate_search_hit(&mut self,mid:i64,tx:&mut rune::Tx) {
        if !self.history_search||self.search_pending.is_some()||self.reconcile_search_scope()
            ||!self.search_results.iter().any(|h|h.id==mid){return;}
        self.reveal_history_search_result(mid,tx);
    }
    #[cfg(test)]
    fn reveal_search_hit(&mut self,mid:i64,tx:&mut rune::Tx){
        self.expanded_user_messages.insert(mid);
        self.parse_expanded_user_message(mid);
        self.navigate_search_hit(mid,tx);
        self.close_history_search();
    }
    fn search_submit(&mut self,tx:&mut rune::Tx) {
        self.search_page(self.search_input.text.trim().to_owned(),vec![None]);
        if self.search_pending.is_some(){self.search_arrive=Some(false);}
        tx.instant();tx.wake_after(Duration::from_millis(16));
    }
    fn search_step(&mut self,forward:bool,tx:&mut rune::Tx) {
        if self.search_pending.is_some()||self.reconcile_search_scope(){return;}
        if self.search_input.text.trim()!=self.search_phrase {
            self.search_submit(tx);return;
        }
        if self.search_results.is_empty(){return;}
        let index=self.search_cursor.unwrap_or(0);
        let next=if forward {index.checked_add(1).filter(|i|*i<self.search_results.len())} else {index.checked_sub(1)};
        if let Some(i)=next {
            self.search_cursor=Some(i);
            self.navigate_search_hit(self.search_results[i].id,tx);
        } else {
            if forward && !self.search_more {
                if self.search_cursors.len()>1 {
                    self.submit_search_page(self.search_phrase.clone(),vec![None],self.search_scope.clone());
                    tx.wake_after(Duration::from_millis(16));
                }else{
                    self.search_cursor=Some(0);
                    self.navigate_search_hit(self.search_results[0].id,tx);
                }
            }else if forward{self.search_next(tx);}else{self.search_previous(tx);}
            if self.search_pending.is_some(){self.search_arrive=Some(!forward);}
        }
    }
    fn search_next(&mut self,tx:&mut rune::Tx) {
        if self.search_pending.is_some()||!self.search_more||self.reconcile_search_scope(){return;}
        let Some(mid)=self.search_results.last().map(|h|h.id) else{return;};
        let mut cursors=self.search_cursors.clone();cursors.push(Some(mid));
        self.submit_search_page(self.search_phrase.clone(),cursors,self.search_scope.clone());
        tx.instant();tx.wake_after(Duration::from_millis(16));
    }
    fn search_previous(&mut self,tx:&mut rune::Tx) {
        if self.search_pending.is_some()||self.search_cursors.len()<2||self.reconcile_search_scope(){return;}
        let mut cursors=self.search_cursors.clone();cursors.pop();
        self.submit_search_page(self.search_phrase.clone(),cursors,self.search_scope.clone());
        tx.instant();tx.wake_after(Duration::from_millis(16));
    }
    fn refresh_images(&mut self) {
        let mut keep: HashSet<i64> = self.history.rows.iter().rev().filter(|m|m.image.is_some()).take(6).map(|m|m.id).collect();
        if let Some(mid)=self.expanded_image {
            if self.history.rows.iter().any(|m|m.id==mid && m.image.is_some()){keep.insert(mid);}else{self.expanded_image=None;}
        }
        self.image_previews.retain(|mid,_|keep.contains(mid));
        for mid in keep {
            if !self.image_previews.contains_key(&mid) {
                match self.store.image_bytes(mid) {
                    Ok(bytes)=>{self.image_previews.insert(mid,crate::inline_image::attachment_preview(bytes));},
                    Err(e)=>self.error=e,
                }
            }
        }
    }
    fn append_file_paths(&mut self,paths:&[std::path::PathBuf]) {
        self.capture_pool_draft_target();
        if self.active.is_none(){return;}
        match crate::store::merge_paths(&self.draft_attachments,paths) {
            Ok(items)=>{self.draft_attachments=items;self.error.clear();}, Err(e)=>self.error=e,
        }
        self.drop_over=false;
    }
    fn pick_files(&mut self,tx:&mut rune::Tx) {
        if self.image_pick_open{return;}
        let Some(agent)=self.active.clone() else{return;};
        self.image_pick_open=true;
        let options=rune::FileDialogOptions{title:tr("Attach path").into(),..Default::default()}.add_to_recent(false);
        tx.open_files(options,move|s:&mut State,result,_|{
            s.image_pick_open=false;
            if s.active.as_deref()!=Some(&agent){return;}
            match result{Ok(Some(paths))=>s.append_file_paths(&paths),Ok(None)=>{},Err(e)=>s.error=e.to_string()}
        });
    }
    fn paste_attachment(&mut self,content:&rune::ClipboardContent)->bool{
        if !content.files().is_empty(){self.attach_artifact_files(content.files());return true;}
        let Some(image)=content.image() else{return false;};
        self.paste_image_payload(image)
    }
    fn paste_image_payload(&mut self,image:&rune::clipboard::ClipboardImage)->bool {
        self.attach_artifact_clipboard_png(image.png().to_vec());
        true
    }
    fn paste_current_clipboard_image(&mut self,tx:&mut rune::Tx) {
        self.attachment_menu=false;
        let Some(chat)=self.active.clone() else{return};
        let route=self.current_managed_assignment(&chat).map(str::to_owned);
        tx.read_clipboard(move|s:&mut State,content,_|{
            if s.active.as_deref()!=Some(&chat)
                || s.current_managed_assignment(&chat)!=route.as_deref()
                || (!s.is_draft_chat(&chat)&&s.agents.iter().find(|a|a.id==chat).is_none_or(|a|a.archived)) {
                return;
            }
            // Explorer copies can offer both CF_HDROP and raster preview.
            // Always retain the file links when actual files are present.
            if !s.paste_attachment(&content){s.error=tr("No image in the current clipboard selection.").into();}
        });
    }
    fn select(&mut self, id: String) {
        if self.active.as_deref()!=Some(id.as_str()){self.speech.cancel_recording();self.changes.close();}
        if self.active.as_ref() == Some(&id) {
            return;
        }
        self.close_controls();
        self.global_search.target=None;
        self.artifacts.close();
        self.pool_ui.chat_list=false;
        self.attachment_menu=false;
        if let Some(root)=self.agents.iter().find(|a|a.id==id).and_then(|a|a.project_root.as_deref()) {
            self.pool_ui.collapsed_projects.remove(root);
        }
        self.pool_ui.pick_chat=None;
        self.pool_ui.chat_menu=false;
        self.pool_ui.sidebar_menu=false;
        self.pool_ui.row_menu=None;
        self.pool_ui.slot_menu=None;
        self.drop_over=false;
        self.expanded_image=None;
        if let Some(old) = self.active.take() {
            if let Some(qid)=self.question_draft_id.take(){if !self.question_draft.text.trim().is_empty(){self.question_drafts.insert(old.clone(),(qid,self.question_draft.text.clone()));}}
            self.question_draft.replace_text("");
            self.attachment_drafts.insert(old.clone(),std::mem::take(&mut self.draft_attachments));
            self.drafts.insert(old, self.draft.text.clone());
        }
        self.draft
            .replace_text(self.drafts.remove(&id).unwrap_or_default());
        self.draft_attachments=self.attachment_drafts.remove(&id).unwrap_or_default();
        self.active = Some(id.clone());
        self.artifacts.invalidate();
        self.refresh_artifact_browser();
        self.reply_reveals.clear();
        self.reply_history_floor=self.store.incoming_head().unwrap_or(self.last_incoming);
        self.reset_history();
        self.expanded_runtime_notices.clear();
        self.refresh();
    }


    fn start_hello(&mut self, work:impl FnOnce(crate::owner_platform::Parent,Store)->crate::store::Result<HelloResult>+Send+'static) {
        if self.hello_job.busy(){return;}
        let parent=match crate::owner_platform::capture_parent(){Ok(p)=>p,Err(e)=>{self.error=e;return;}};
        let store=self.store.clone();
        match self.hello_job.start(move||work(parent,store)){Ok(())=>self.error.clear(),Err(e)=>self.error=e}
    }
    fn poll_hello(&mut self)->bool {
        let Some(result)=self.hello_job.poll() else{return false;};
        match result{Ok(HelloResult::Enrollment(pin))=>{self.pending_pin=Some(pin);self.error.clear();},Ok(HelloResult::Completed)=>self.error.clear(),Err(e)=>self.error=e};self.refresh();true
    }
    fn enroll_owner(&mut self) {
        self.start_hello(|parent,store|Ok(HelloResult::Enrollment(crate::owner_platform::enroll(parent,store.device_id())?)));
    }
    fn commit_owner(&mut self) {
        if self.hello_job.busy(){return;}
        if let Some(pin)=self.pending_pin.take() {
            match self.store.install_pin(&pin) { Ok(()) => { self.error.clear(); self.refresh(); }, Err(e)=>self.error=e }
        }
    }
    fn revoke_owner(&mut self) {
        let Some(pin)=self.pin.clone() else{return;};
        self.start_hello(move|parent,store|{let challenge=crate::approval::nonce()?;let assertion=crate::owner_platform::assertion(parent,&pin,&challenge)?;store.revoke_pin(&pin,&challenge,&assertion)?;Ok(HelloResult::Completed)});
    }
    fn approve_selected(&mut self, agent:&str, request_id:&str) {
        if self.active.as_deref()!=Some(agent) { return; }
        let agent=agent.to_owned();let request_id=request_id.to_owned();
        self.start_hello(move|parent,store|{
            let a=store.latest_approval(&agent)?.ok_or("No approval")?;
            if a.request.request_id!=request_id || a.status!="pending" {return Err("Approval changed".into());}
            let pin=store.pin()?.ok_or("Pair the owner in Trusted device first")?;
            let assertion=crate::owner_platform::assertion(parent,&pin,&a.request.challenge()?)?;
            store.approve(&agent,&request_id,&crate::approval::Proof{request:a.request,assertion})?;
            Ok(HelloResult::Completed)
        });
    }
    fn confirm_identity(&mut self,agent:&str,rid:&str){
        if self.active.as_deref()!=Some(agent){return;}
        let agent=agent.to_owned();let rid=rid.to_owned();self.start_hello(move|parent,store|{
            let row=store.latest_identity(&agent)?.ok_or("No identity request")?;
            if row.status!="pending"||row.request.request_id!=rid{return Err("Identity request changed".into());}
            let pin=match store.pin()?{Some(pin)=>pin,None if matches!(row.request.kind,crate::identity::Kind::Register)=>crate::owner_platform::create_credential(parent,store.device_id())?,None=>return Err("No owner binding".into())};
            row.request.validate(crate::approval::now())?;
            let assertion=crate::owner_platform::assertion(parent,&pin,&row.request.challenge(&pin)?)?;
            store.complete_identity(&agent,&rid,&crate::identity::Evidence{request:row.request,pin,assertion})?;
            Ok(HelloResult::Completed)
        });
    }
    pub(crate) fn interrupt_active_turn(&mut self){
        let Some(chat)=self.active.clone() else{return;};
        match self.store.cancel_active_work_turn(&chat){Ok(_)=>{self.error.clear();self.refresh();},Err(e)=>self.error=tr(&e).into()}
    }
    fn send_from_ui(&mut self,tx:&mut rune::Tx) {
        let before=self.history.bounds.last;
        let follow=!self.history_visibility.preserve_window()&&!self.history.bounds.has_newer&&self.missing_inner_tail().is_none();
        self.send();
        if follow&&self.live_history()&&self.history.bounds.last>before{tx.scroll_to_bottom_instant(self.history_key());}
    }
    fn send(&mut self) {
        if self.speech.recording(){return;}
        if self.image_pick_open{return;}
        let active=self.active.as_deref().unwrap_or("");
        if self.artifacts.importing(active){return;}
        if self.draft.text.trim().is_empty() && self.draft_attachments.is_empty() && self.artifacts.draft(active).is_empty(){return;}
        if let Some(objective)=self.draft.text.trim().strip_prefix("/goal ") {
            if !self.draft_attachments.is_empty()||!self.artifacts.draft(active).is_empty(){self.error="Goal objectives must be text; send attachments separately".into();return;}
            match self.store.create_local_goal(active,objective){Ok(())=>{self.draft.replace_text("");self.error.clear();self.refresh();changes::open_goal(self);},Err(e)=>self.error=e}return;
        }
        self.capture_pool_draft_target();
        if let Some(id) = &self.active {
            if !self.draft_agent().as_ref().or_else(||self.agents.iter().find(|a|&a.id==id)).is_some_and(|a|self.can_send_chat(a)) {
                self.error=tr("Choose or confirm an available recipient before sending.").into();return;
            }
            let expected=self.outbound_recipient(id);
            let worker=expected.and_then(crate::store::OutboundRecipient::worker_run).map(str::to_owned);
            let result=if let Some(d)=self.active_draft(){
                let _locale=i18n::enter(self.language);self.store.send_new_chat(id,tr("New chat"),d.project.as_deref(),d.profile.as_deref(),expected.unwrap(),&self.draft.text,&self.draft_attachments,self.artifacts.draft(id))
            }else{self.store.send_user_to_recipient_with_artifacts(id,expected,&self.draft.text,&self.draft_attachments,None,self.artifacts.draft(id))};
            match result {
                Ok(_) => {
                    if self.is_draft_chat(id){
                        let d=self.projects.draft.take().unwrap();
                        if let Some(p)=self.projects.catalog.iter().find(|p|Some(&p.id)==d.project.as_ref()){self.pool_ui.collapsed_projects.remove(&p.root);}
                    }
                    self.draft.replace_text("");
                    self.draft_attachments.clear();
                    self.artifacts.clear_draft(id);
                    self.artifacts.invalidate();
                    self.pool_ui.draft_recipient.remove(id);
                    if let Some(run)=worker{self.pool_ui.preferred_worker.insert(id.clone(),run);}
                    self.error.clear();
                    let follow=self.live_history()&&!self.history_visibility.preserve_window()&&!self.history.bounds.has_newer&&self.missing_inner_tail().is_none();
                    self.refresh_with_follow(follow);
                    self.refresh_artifact_browser();
                }
                Err(e) => self.error = tr(&e).into(),
            }
        }
    }
    fn answer_question(&mut self,agent:&str,qid:&str,option:Option<usize>){
        if self.active.as_deref()!=Some(agent)||self.question_draft_id.as_deref()!=Some(qid)
            ||!self.agents.iter().any(|a|a.id==agent&&a.managed){return;}
        match self.store.answer_question(agent,qid,option,&self.question_draft.text){Ok(_)=>{self.question_draft.replace_text("");self.error.clear();self.set_history_request(HistoryRequest::Latest);self.refresh();},Err(e)=>self.error=e}
    }
    pub(crate) fn visual_error(&mut self,error:String){self.error=error;}
    pub(crate) fn send_visual(&mut self, id: &str, _message: &str) {
        if self.active.as_deref() != Some(id) {
            return;
        }
        // A stored visual action must not become a new send route. Current
        // managed replies go through the exact recipient in the composer.
        #[cfg(test)]
        self.visual_submission_attempts.push(_message.to_owned());
        self.error=if self.agents.iter().any(|a|a.id==id&&a.managed){
            tr("Use the composer to send to the current managed recipient.").into()
        }else{tr("Sending is unavailable in this conversation.").into()};
    }
}
fn transcript_agent_icon(name: &str, leader: bool) -> El {
    col().size(27.,27.).shrink().radius(7.).items_center().justify_center()
        .fill(c(PANEL)).label(name).child(if leader { Icon::Leader } else { Icon::Bot }.draw(18.,MUTED))
}


fn presence(a: &Agent) -> (&'static str, &'static str) {
    if a.listening { (tr("Waiting for input"), ACCENT) }
    else if a.observation.active_local_operations>0 {(tr("Local tools active"),ACCENT)}
    else if a.observation.active_rpcs>0 {(tr("MCP call active"),ACCENT)}
    else if !a.online { (tr("Session closed"), MUTED) }
    else { (tr("No observed activity"), MUTED) }
}
fn presence_dot(a: Option<&Agent>) -> El {
    col().size(6.,6.).radius(3.).fill(c(a.map(presence).map(|p| p.1).unwrap_or(MUTED)))
}
fn chat_working(s:&State,a:&Agent)->bool {
    if a.observation.active_local_operations>0{return true;}
    s.pool_slot_for_chat(&a.id).is_some_and(|slot|
        slot.phase=="connected"&&!slot.stale&&(
            slot.managed_operations_running>0||slot.active_tool.is_some()||slot.active_reads>0
                ||slot.worker_state.as_deref()==Some("working")
                ||slot.logical_turn_state.as_deref()==Some("active")))
}
fn tab(s:&State,a:&Agent,active:bool,nested:bool,k:&Kit)->El {
    let id=a.id.clone(); let right=id.clone(); let more=id.clone();
    let open=s.pool_ui.row_menu.as_ref().is_some_and(|(chat,_)|chat==&id);
    let name=a.name.clone();
    let busy=chat_working(s,a);
    let overflow=rune_kit::Menu::new(format!("sidebar-row-actions-{id}")).open(open)
        .trigger(Icon::More.button(&format!("{} · {name}",tr("Chat actions"))).size(24.,26.)
            .key(format!("chat-row-more-{id}")).group_opacity(if open {1.} else {0.},1.)
            .on_press(move|s:&mut State|conversation_controls::open_row_menu(s,&more,None))).build_trigger(k);
    let action_slot=col().key(format!("chat-row-action-{id}")).size(24.,26.).shrink()
        .children(busy.then(||col().key(format!("chat-row-busy-{id}")).absolute(0.,0.).size(24.,26.)
            .items_center().justify_center().inert().group_opacity(1.,0.)
            .child(rune_kit::Spinner::new().size(14.).color(c(MUTED)).build(k).key(format!("chat-row-spinner-{id}")))))
        .child(col().absolute(0.,0.).size(24.,26.).items_center().justify_center().child(overflow));
    let main=row().key(format!("agent-{id}")).grow(1.).min_w(0.).h_full().gap(8.).items_center()
        .pl(if nested {31.} else {7.}).chrome_button().label(&name).focusable(true).help(&name)
        .children((!nested).then(||Icon::Chat.draw(16.,if active {INK} else {MUTED})))
        .child(l(&name,12.5,if active {560.} else {450.},if active {INK} else {"#d0d0d0"}).truncate().grow(1.).min_w(0.))
        .children((a.unread>0).then(||col().px(5.).py(1.).radius(8.).fill(c("#373737")).child(l(a.unread.to_string(),10.,630.,INK))))
        .children((a.pending_operation_permissions>0||a.pending_questions>0).then(||col().size(6.,6.).radius(3.).fill(c("#d8b87c")).help(tr("A question or confirmation is waiting"))))
        .on_press(move|s:&mut State|{s.select(id.clone());s.pool_ui.chat_list=false;s.pool_ui.row_menu=None;});
    row().key(format!("sidebar-chat-{}",a.id)).w_full().min_w(0.).h(if nested {29.} else {31.}).pr(3.).gap(3.)
        .items_center().radius(8.).fill(c(if active {SELECTED} else {SURFACE}))
        .hover(c(if active {"#2b2b2b"} else {HOVER})).press(c(EDGE)).hover_group()
        .on_secondary_press(move|s:&mut State,pt,_|conversation_controls::open_row_menu(s,&right,Some(pt)))
        .child(main).child(action_slot)
}


fn message_time(m: &Message) -> Option<El> {
    let full = m.sent_at_local.as_deref()?;
    let time = full.get(11..16)?;
    Some(l(time,10.5,450.,MUTED).key("message-time").shrink().help(format!("Sent {full} · local time")))
}
fn receipt(m: &Message) -> El {
    let read=m.read||m.delivered;
    let (label,reason,color,icon,checking)=match m.signature_check.as_deref(){
        Some("checking")=>("Checking signature","Agent is independently checking the signature.","#f4ce65",Some(Icon::Shield),true),
        Some("verified")=>("Verified","Agent reported successful independent verification.","#b6ed70",Some(Icon::ShieldVerified),false),
        Some("unsigned")=>("Not verified","Not signed","#f68d91",Some(Icon::Shield),false),
        Some("failed")=>("Not verified","Verification failed","#f68d91",Some(Icon::Shield),false),
        Some("superseded")=>("Superseded","Previous signature unavailable; superseded by a newer verified owner instruction.","#f4ce65",Some(Icon::Shield),false),
        Some("unavailable")=>("Not verified","Verification unavailable","#f68d91",Some(Icon::Shield),false),
        _ if read=>("Read","Returned to the agent. Signature verification and ACK are separate.",ACCENT,None,false),
        _=>("Not delivered","Persisted locally, not yet included in a tool response.",MUTED,None,false),
    };
    let icon=if let Some(icon)=icon{icon.draw(13.,color)}else{
        let color=c(color);
        let shape=if read{Shape::new().stroke(vec![[1.,8.],[5.,12.],[13.,4.]],1.5,color).stroke(vec![[8.,11.],[10.,12.],[18.,4.]],1.5,color)}
        else{Shape::new().stroke(vec![[9.,2.],[13.,3.],[16.,7.],[15.,12.],[12.,15.],[7.,15.],[3.,12.],[2.,7.],[5.,3.],[9.,2.]],1.25,color).stroke(vec![[9.,5.],[9.,9.],[12.,10.]],1.35,color)};
        canvas(shape.view_box(20.,17.)).size(15.,13.).shrink()
    };
    let status=row().key("message-receipt").min_w(0.).shrink().h(16.).gap(4.).items_center()
        .label(tr(label)).help(format!("{}: {}",tr(label),tr(reason)))
        .child(icon).child(l(tr(label),10.5,450.,color).key("message-receipt-label").min_w(0.).truncate());
    let status=if checking{status.clip_rounded(2.).child(col()
        .key("signature-check-sweep").absolute(0.,0.).w_frac(0.28).h_full().inert()
        .linear_gradient(std::f32::consts::FRAC_PI_2,[(0.,c("#f4ce6500")),(0.5,c("#fff3ad45")),(1.,c("#f4ce6500"))])
        .looping(rune::LoopSpec::slide(0.62,[-1.,0.],[4.2,0.]).easing(rune::Easing::LINEAR))
        .loop_times(1))}else{status};
    row().key("message-receipt-metadata").max_w_full().min_w(0.).shrink().h(16.).gap(6.).items_center()
        .children(message_time(m)).child(status)
}
fn message_receipt_footer(m:&Message)->El {
    row().key("message-receipt-footer").w_full().min_w(0.).items_center().justify_end().child(receipt(m))
}
fn user_message_bubble(m:&Message,content:El,compact:bool)->El {
    user_message_bubble_with_footer(m,content,compact,message_receipt_footer(m),user_message_fold::long_user(m,&m.text))
}
fn user_message_bubble_with_footer(m:&Message,content:El,compact:bool,footer:El,long:bool)->El {
    let bubble=col().key("outgoing-message-bubble").min_w(0.).max_w_full().shrink().gap(3.)
        .px(13.).pt(8.).pb(6.).radius(15.).fill(c(BUBBLE));
    let bubble=if compact {bubble}else{bubble.w_full()};
    bubble.children(long.then(||col().key(format!("user-message-start-{}",m.id)).min_w(0.).w_full().h(1.)))
        .child(col().key("outgoing-message-body").min_w(0.).w_full().child(content))
        .child(footer)
}
fn outgoing_path_chip(path:&str)->El {
    let name=std::path::Path::new(path).file_name().and_then(|n|n.to_str()).unwrap_or(path).to_owned();
    let target=path.to_owned();
    row().key(format!("outgoing-path-{path}")).max_w(210.).min_w(0.).px(8.).py(5.)
        .gap(6.).items_center().radius(7.).fill(c(SURFACE)).chrome_hover(HoverSkin::Soft)
        .chrome_button().focusable(true).press_on_return().label(format!("{}: {name}",tr("Path")))
        .help(path).child(Icon::File.draw(14.,MUTED))
        .child(l(name,12.,550.,INK).truncate().min_w(0.))
        .on_press(move|s:&mut State,tx:&mut rune::Tx|{if let Err(e)=tx.reveal_path(&target){s.error=e.to_string();}})
}
fn outgoing_user(m:&Message,s:&State,agent:&str,body:El,compact:bool,long:bool,expanded:bool)->El {
    let files=s.artifacts.for_message(agent,m.id).collect::<Vec<_>>();
    let native_image=m.image.as_ref().filter(|i|!files.iter().any(|a|a.sha256==i.sha256));
    let chips=(!files.is_empty()||!m.attachments.is_empty()).then(||row().w_full().min_w(0.)
        .key(format!("outgoing-chips-{}",m.id)).flex_wrap().justify_end().items_center().gap(6.)
        .children(files.into_iter().map(|a|artifacts::message_link(agent,a)))
        .children(m.attachments.iter().map(|p|outgoing_path_chip(p))));
    let content=col().min_w(0.).w_full().gap(3.)
        .child(col().key("outgoing-text").w_full().min_w(0.).child(body));
    let footer=if long{
        row().key("message-receipt-footer").w_full().min_w(0.).items_center().gap(6.)
            .child(spacer().w(0.).min_w(0.).grow(1.))
            .child(user_message_fold::disclosure(m,expanded))
            .child(row().w(0.).min_w(0.).grow(1.).items_center().justify_end().child(receipt(m)))
    }else{message_receipt_footer(m)};
    let column=col().min_w(0.).max_w(590.).shrink().items_end().gap(5.);
    let column=if compact {column}else{column.w_full()};
    row().key(format!("msg-{}",m.id)).w_full().justify_end().items_start()
        .child(column.children(chips)
            .children(native_image.map(|info|attachment_card(m.id,info,s)))
            .child(global_search::emphasize(s,m.id,user_message_bubble_with_footer(m,content,compact,footer,long)))
            .children(long.then(||user_message_fold::copy_control(m))))
}
fn plain_user_text(text:&str)->bool {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
    if text.is_empty() || text.contains(['\n','\r','\t']) || text.trim()!=text || crate::navigation::link_prose(text)!=text {return false;}
    let mut events=Parser::new_ext(text,Options::ENABLE_TABLES|Options::ENABLE_MATH|Options::ENABLE_STRIKETHROUGH);
    matches!(events.next(),Some(Event::Start(Tag::Paragraph))) && matches!(events.next(),Some(Event::Text(t)) if t.as_ref()==text) && matches!(events.next(),Some(Event::End(TagEnd::Paragraph))) && events.next().is_none()
}
fn runtime_notice_summary(m:&Message)->String {
    match m.kind.as_str(){
        "permission_decision"=>m.text.strip_prefix("[Agent Chat runtime permission decision] ").and_then(|v|{if let Some((head,action))=v.split_once(". Action: "){let status=head.rsplit_once(": ").map(|(_,status)|status).unwrap_or("decision");let title=action.split_once(". Reason: ").map(|(title,_)|title).unwrap_or(action);Some(format!("{} · {}",match status{"approved"=>"Approved","declined"=>"Declined","revoked"=>"Revoked",_=>"Decision"},title))}else{v.split_once(". Use fresh requests").map(|(summary,_)|summary.to_owned())}}).unwrap_or_else(||"Permission decision".into()),
        "workspace_change"=>m.text.strip_prefix("[Agent Chat runtime notice] Managed operation #").and_then(|v|v.split_once(" changed or may have changed")).map(|(id,_)|format!("Workspace changed or may have changed · #{id}")).unwrap_or_else(||"Workspace change notice".into()),
        _=>tr("Runtime notice").into(),
    }
}
fn reply_copy_button(m:&Message,language:UiLanguage)->Option<El>{
    if m.role!="agent" || m.kind!="final" || m.text.is_empty(){return None;}

    let original=m.text.clone();
    Some(row().key(format!("copy-reply-{}",m.id)).gap(5.).items_center().px(7.).py(3.)
        .radius(5.).chrome_hover(HoverSkin::Soft).chrome_button().focusable(true).press_on_return()
        .label(tr("Copy reply"))
        .child(Icon::Copy.draw(13.,MUTED)).child(l(if language==UiLanguage::Russian{"Скопировать"}else{"Copy"},11.5,500.,MUTED))
        .on_press(move|_:&mut State,tx:&mut rune::Tx|{
            let content=crate::message_format::jsx_flow_copy_text(&original).unwrap_or_else(||original.clone());
            if !content.is_empty(){tx.copy(content);}
        }))
}
fn message(m: &Message, name: &str, s: &State, k: &Kit, agent: &str, first_agent:bool, in_pass:bool, reference_hoisted:bool) -> El {
    let user = m.role == "user";
    let display=s.message_display_text(m);
    let long=user_message_fold::long_user(m,display);
    let expanded=long&&s.expanded_user_messages.contains(&m.id);
    if user && m.kind=="dot" && m.origin.as_ref().is_some_and(|o|o.source=="dot") {
        let content=col().w_full().min_w(0.).gap(4.)
            .child(l(tr("Dot"),11.5,650.,ACCENT).key("delegated-dot-author")
                .help(tr("Message from Dot. Not signed by the owner.")))
            .child(if long&&!expanded {user_message_fold::excerpt(m,display,k)} else {
                agent_chat_presentation::message_prose(&m.text,400.,INK).selectable(true).wrap_anywhere()
            });
        return outgoing_user(m,s,agent,content,false,long,expanded);
    }
    let runtime = user && matches!(m.kind.as_str(),"workspace_change"|"permission_decision");
    let choice = (user&&!long).then(||crate::choice_ui::response_summary(&m.text)).flatten();
    let body = if long&&!expanded {
        user_message_fold::excerpt(m,display,k)
    }else if let Some(reveal)=s.reply_reveals.get(&m.id).filter(|_|!user) {
        agent_chat_presentation::message_prose("",400.,INK).live_text_reflow(&reveal.live).key(format!("reply-reveal-{}",m.id)).wrap_anywhere().selectable(true).min_w(0.)
    } else if let Some(answer)=m.question_answer.as_ref() {
        col().gap(4.).child(l(&answer.question,11.5,450.,MUTED).wrap()).child(agent_chat_presentation::message_prose(&answer.answer,450.,INK).wrap().selectable(true))
    } else if let Some((id, selected)) = choice.as_ref() {
        l(selected,14.,450.,INK).selectable(true).help(format!("Selection · {id}"))
    } else {
        s.parsed.get(&m.id).map(|p|{
            if user&&expanded {
                p.render_long_user(m.id,s,k,agent,display)
            }else{p.render_chat(m.id,s,k,agent)}
        }).unwrap_or_else(||agent_chat_presentation::message_prose(display,400.,INK).selectable(true))
    };
    if runtime {
        let mid=m.id;
        let expanded=s.expanded_runtime_notices.contains(&mid);
        let summary=runtime_notice_summary(m);
        return col().key(format!("msg-{}",m.id)).w_full().gap(4.).items_center()
            .child(col().max_w(650.).min_w(0.).gap(1.).px(7.).py(3.).radius(6.).chrome_hover(HoverSkin::Soft)
                .chrome_button().focusable(true).label(tr("Runtime notice"))
                .child(row().w_full().min_w(0.).gap(6.).items_center()
                    .child(l(if expanded{"▾"}else{"›"},13.,500.,MUTED))
                    .child(l(summary,11.5,450.,MUTED).truncate().min_w(0.)))
                .child(message_receipt_footer(m))
                .on_press(move|s:&mut State|{if !s.expanded_runtime_notices.remove(&mid){s.expanded_runtime_notices.insert(mid);}}))
            .children(expanded.then(||col().w_full().max_w(650.).padding(10.).radius(7.).fill(c(SURFACE))
                .child(l(&m.text,12.,400.,MUTED).selectable(true))));
    }
    if user {
        let compact=!long&&choice.is_none()&&m.image.is_none()&&m.attachments.is_empty()&&m.question_answer.is_none()&&plain_user_text(display)
            &&s.artifacts.for_message(agent,m.id).next().is_none();
        let body=if compact {
            agent_chat_presentation::message_prose(display,400.,INK).selectable(true).min_w(0.).wrap_anywhere()
        }else if !long && (display.trim().is_empty()||m.image.as_ref().is_some_and(|i|i.local_path.as_ref()
            .is_some_and(|p|m.text==format!("Image attached: {}\nLocal path: {}\nSHA-256: {}",i.name,p,i.sha256)))) {
            col()
        }else{
            body
        };
        return outgoing_user(m,s,agent,body,compact,long,expanded);
    }
    let body=global_search::emphasize(s,m.id,body);
    let reference=if reference_hoisted{None}else{reply_reference::render(m,s,agent)};
    let response_files=s.artifacts.for_message(agent,m.id).collect::<Vec<_>>();
    let legacy_image=m.image.as_ref().filter(|i|!response_files.iter().any(|a|a.sha256==i.sha256));
    let legacy_document=m.document.as_ref().filter(|d|!response_files.iter().any(|a|a.sha256==d.sha256));
    let response_chips=(!response_files.is_empty()).then(||row().min_w(0.).w_full()
        .key(format!("response-chips-{}",m.id)).gap(6.).items_center().flex_wrap()
        .children(response_files.into_iter().map(|a|artifacts::message_link(agent,a))));
    let standalone_final=m.kind=="final"&&!in_pass;
    if in_pass {
        return row().key(format!("msg-{}",m.id)).w_full().gap(10.).items_start()
            .child(col().key("work-message-gutter").size(27.,1.).shrink())
            .child(col().key("work-message-content").grow(1.).min_w(0.).gap(5.)
                .child(body)
                .children(response_chips)
                .children(changes::pass_diff_attachment(s,m.id))
                .children(legacy_image.map(|info|attachment_card(m.id,info,s)))
                .children(legacy_document.map(|info|document_card(m.id,agent,info)))
                .children(reply_copy_button(m,s.language).map(|button|row().child(button))));
    }
    let first_agent=first_agent||standalone_final;
    col().key(format!("msg-{}",m.id)).w_full().min_w(0.).gap(5.)
        .children(reference.map(|link|row().key("message-reply-wrap").w_full().min_w(0.).pl(38.).child(link)))
        .child(row().key("message-identity-content-row").w_full().gap(10.).items_start()
        .child(if first_agent {transcript_agent_icon(name,m.origin.as_ref().is_some_and(|o|o.role==crate::pool::LEADER)).help(if m.kind=="intermediate"{format!("{name} · Progress report")}else{name.into()})}else{col().size(28.,1.).shrink()})
        .child(col().grow(1.).min_w(0.).gap(6.)
            .children(m.origin.as_ref().filter(|_|first_agent).map(|o|l(pass_ui::transcript_author(name,&o.role),11.5,650.,ACCENT).key(format!("message-author-{}",m.id))))
            .child(body).children(response_chips)
            .children(changes::pass_diff_attachment(s,m.id))
            .children(legacy_image.map(|info|attachment_card(m.id,info,s)))
            .children(legacy_document.map(|info|document_card(m.id,agent,info)))
            .children((!in_pass).then(||message_time(m)).flatten())
            .children(reply_copy_button(m,s.language).map(|button|row().child(button)))))
}
fn document_card(mid:i64,chat:&str,info:&crate::store::DocumentInfo)->El{
    let chat=chat.to_owned();
    row().key(format!("markdown-attachment-{mid}")).min_w(0.).max_w(430.).gap(8.).px(8.).py(5.)
        .items_center().radius(8.).fill(c(SURFACE))
        .child(Icon::File.draw(18.,MUTED))
        .child(col().grow(1.).min_w(0.)
            .child(l(&info.name,12.5,600.,INK).truncate().min_w(0.))
            .child(l(format!("Markdown · {} {}",info.size_bytes,tr("bytes")),11.,420.,MUTED)))
        .child(action_style::text_button(tr("Save Markdown"),false).key(format!("save-markdown-{mid}")).press_on_return()
            .on_press(move|s:&mut State,tx:&mut rune::Tx|{
                if s.active.as_deref()!=Some(chat.as_str()){return;}
                let (info,bytes)=match s.store.desktop_pool_document(&chat,mid){
                    Ok(value)=>value,Err(e)=>{s.error=e;return;}
                };
                let options=rune::FileDialogOptions{title:tr("Save Markdown").into(),file_name:Some(info.name),..Default::default()}
                    .filter("Markdown",&["md"]).add_to_recent(false);
                tx.save_file(options,move |s:&mut State,result,_| match result {
                    Ok(Some(path))=>{
                        use std::io::Write;
                        match std::fs::OpenOptions::new().create_new(true).write(true).open(path)
                            .and_then(|mut file|file.write_all(&bytes).and_then(|()|file.sync_all())) {
                            Ok(())=>s.error.clear(),
                            Err(e)=>s.error=format!("{}: {e}",tr("Could not save Markdown to a new file")),
                        }
                    },
                    Ok(None)=>{},
                    Err(e)=>s.error=e.to_string(),
                });
            }))
}
fn attachment_card(mid:i64, info:&crate::attachments::ImageInfo, s:&State)->El {
    let expanded=s.expanded_image==Some(mid);
    let mut root=col().w_full().gap(8.).padding(8.).radius(10.).fill(c(SURFACE)).border(1.,c(EDGE));
    if let Some(image)=s.image_previews.get(&mid) {
        if let Some(err)=image.error(){root=root.child(l(format!("Preview unavailable: {err}"),12.,400.,MUTED));}
        else if image.is_ready(){
            let height=(info.height as f32 / info.width as f32 * if expanded {800.}else{560.}).clamp(72.,if expanded{560.}else{310.});
            root=root.child(col().w_full().h(height).radius(7.).fill(c(BG)).pixels_fit(image.pixels(),rune::SurfaceFit::Fit).role("image").label(info.name.clone()).on_press(move|s:&mut State|{s.expanded_image=if s.expanded_image==Some(mid){None}else{Some(mid)};s.refresh_images();}));
        }else{root=root.child(l("Loading image…",12.,400.,MUTED));}
    }else{root=root.child(action_style::owner_confirmation("Show image",false).on_press(move|s:&mut State|{s.expanded_image=Some(mid);s.refresh_images();}));}
    let size=if info.size_bytes>=1024*1024{format!("{:.1} MiB",info.size_bytes as f64/1048576.)}else{format!("{:.1} KiB",info.size_bytes as f64/1024.)};
    let mut actions=row().items_center().gap(6.);
    if let Some(image)=s.image_previews.get(&mid).filter(|image|image.is_ready()&&image.error().is_none()) {
        let image=image.clone();actions=actions.child(action_style::owner_confirmation(if expanded{"Collapse"}else{"Expand"},false).on_press(move|s:&mut State|{s.expanded_image=if s.expanded_image==Some(mid){None}else{Some(mid)};s.refresh_images();})).child(action_style::owner_confirmation("Copy preview",false).on_press(move|_:&mut State,tx: &mut rune::Tx|tx.copy_image(&image)));
    }
    if let Some(path)=&info.local_path{let path=path.clone();let nav=crate::navigation::code_target(&path).unwrap_or_else(||path.clone());actions=actions.child(action_style::owner_confirmation("Reveal",false).on_press(move|s:&mut State,tx: &mut rune::Tx|s.navigate(&nav,tx))).child(action_style::owner_confirmation("Copy path",false).on_press(move|_:&mut State,tx: &mut rune::Tx|tx.copy(path.clone())));}
    root.child(l(&info.name,13.,550.,INK)).child(l(format!("{} × {} · {} · {}",info.width,info.height,size,info.mime),11.,400.,MUTED)).child(actions)
}
// Tight toolbar text uses the same optical center as the icon ink. Rune
// centers line boxes; the UI font's cap/digit ink sits about 1 pt higher.
fn composer_label(value:impl Into<String>,size:f32,weight:f32,ink:&str)->El{
    l(value,size,weight,ink).pt(1.)
}
fn signing_icon(remaining:u64,hello:Option<&crate::pool::DeviceView>)->El {
    let active=remaining>0;
    let attention=hello.and_then(|device|{
        let now=crate::approval::now() as i64;
        if active && device.lease_expires_at.is_some_and(|t|t>now){return None;}
        Some(tr(if !device.enrolled {
            "Windows Hello is not configured. Open app settings to connect it."
        }else if device.authorization_expired || device.lease_expires_at.is_some_and(|t|t<=now){
            "Your Windows Hello authorization expired. Open app settings to renew it."
        }else{
            "Windows Hello is paired but not authorized for this app session."
        }))
    });
    let (button,tip)=if let Some(hint)=attention {
        let warning=col().size(11.,11.).absolute(action_style::COMPOSER_SECONDARY-12.,1.).radius(5.5).fill(c("#d71935"))
            .items_center().justify_center().key("composer-hello-badge").a11y_hidden()
            .child(rune::canvas(rune::Shape::new()
                .stroke(vec![[5.5,2.8],[5.5,6.1]],1.2,c("#ffffff"))
                .rounded_rect([4.9,7.2,1.2,1.2],0.6,c("#ffffff")).view_box(11.,11.))
                .size(11.,11.).key("composer-hello-exclamation").a11y_hidden());
        let button=action_style::composer_icon(&format!("{}: {hint}",tr("Message signing")))
            .child(Icon::Shield.composer_glyph(action_style::COMPOSER_GLYPH,"#ff565f").key("composer-signing-glyph")).child(warning);
        (button,hint.to_owned())
    }else{
        let tip=if active {
            match hello.and_then(|device|device.lease_expires_local.as_deref()){
                Some(until)=>format!("{} {until}",tr("Signing active until")),
                None=>tr("Signing active. Open app signing settings.").into(),
            }
        }else{
            tr("Messages are unsigned. Open app signing settings.").into()
        };
        ((if active{Icon::ShieldVerified}else{Icon::Shield}).composer_button(tr("Message signing")),tip)
    };
    button.key("composer-signing").help(tip).help_above().on_press(|s: &mut State| {
            s.open_settings(settings_page::Section::Signatures);
        })
}



fn approval_panel(s:&State,agent:&str,a:&crate::approval::Approval)->El {
    let id=a.request.request_id.clone();let who=agent.to_owned();let deny_id=id.clone();let deny_who=who.clone();
    let mut panel=col().key(format!("local-approval-{id}")).w_full().max_w(620.).padding(12.).gap(6.).radius(12.).fill(c(PANEL)).border(1., c(EDGE))
        .child(l("Owner approval · trusted local control",12.,650.,ACCENT))
        .child(l("Close this Agent Chat instance gracefully",16.,650.,INK))
        .child(l("Agents disconnect; saved history remains. Unsaved drafts prevent closing.",12.,400.,MUTED))
        .child(l(format!("{} · {}",a.status,a.detail),12.,550.,INK));
    if a.status=="pending" {
        panel=panel.child(l(format!("Expires in {} s",a.request.expires_at.saturating_sub(crate::approval::now())),11.,400.,MUTED))
            .child(row().gap(8.).child(action_style::owner_confirmation(if !s.store.owner_available(){"Windows Hello unavailable"}else if s.pin.is_none(){"Pair owner first"}else{"Allow once · Windows Hello"},s.pin.is_some()&&s.store.owner_available()).disabled(s.pin.is_none()||!s.store.owner_available()||s.hello_job.busy()).on_press(move |s:&mut State|s.approve_selected(&who,&id)))
            .child(action_style::owner_confirmation(tr("Cancel"),false).on_press(move |s:&mut State|{if let Err(e)=s.store.deny_approval(&deny_who,&deny_id){s.error=e;}s.refresh();})));
    } else if a.status=="authorized" || a.status=="running" {
        panel=panel.child(action_style::owner_confirmation("Revoke approval",false).on_press(move |s:&mut State|{if let Err(e)=s.store.deny_approval(&deny_who,&deny_id){s.error=e;}s.refresh();}));
    }
    panel
}
fn identity_card(s: &State, agent: &str, r: &crate::identity::Record, show_source: bool) -> El {
    use crate::identity::{Kind, LocalAction, StatusScope};
    let (title, effect) = match &r.request.kind {
        Kind::DelegateMessages { .. } => ("Sign messages for this chat?", "Windows Hello unlocks temporary signing for what you send in this chat, for at most 1 hour. It does not approve any action or grant access."),
        Kind::Register => ("Confirm your public key", "Shares proof that you control this key with the named verifier. It is separate from tool access."),
        Kind::ConfirmMessage { .. } => ("Confirm this message", "Signs this exact message only. It does not authorize an action."),
        Kind::ApproveProposal { .. } => ("Confirm this exact proposal?", "This signs the proposal shown below. It runs nothing and does not change external permissions."),
        Kind::ApproveAction { action: LocalAction::ReadConnectionStatus { scope: StatusScope::ThisAgentSession }, .. } =>
            ("Allow a connection status check?", "The agent can verify whether this chat session is connected or waiting. Nothing is changed or closed."),
        Kind::ApproveAction { action: LocalAction::CloseGracefully { .. }, .. } =>
            ("Allow Agent Chat to close normally?", "This window would close and disconnect its agents. Saved history stays; unsaved drafts block closing. This confirmation signs the request and does not close the app by itself."),
    };
    let card = col().key(format!("owner-request-{}", r.request.request_id)).w_full().max_w(620.)
        .padding(12.).gap(6.).radius(12.).fill(c(PANEL)).border(1., c(EDGE));
    if r.status != "pending" {
        if matches!(&r.request.kind,Kind::DelegateMessages{..})&&s.owner_signing_remaining==0&&r.status=="proof_ready"{
            return card.child(l("Message signing is off.",12.,500.,MUTED));
        }
        if matches!(&r.request.kind,Kind::DelegateMessages{..})&&s.owner_signing_remaining>0{
            return card.child(l("Messages are signed in this session.",12.,500.,ACCENT));
        }
        let status = match r.status.as_str() {
            "proof_ready" => match &r.request.kind {
                Kind::ApproveAction { .. } | Kind::ApproveProposal { .. } => "Action signed; not executed.",
                _ => "Signed proof ready.",
            },
            "revoked" => "Confirmation ended with the session.",
            "expired" => "Confirmation expired.",
            "denied" => "Confirmation declined.",
            "close_reserved" => "Signed close requested; awaiting the app.",
            "close_blocked_by_draft" => "Not closed: an unsaved draft is open.",
            "close_dispatched" => "Graceful close requested.",
            _ => "Confirmation unavailable.",
        };
        return card.child(l(status,12.,500.,MUTED));
    }
    let who=agent.to_owned(); let id=r.request.request_id.clone();
    let cancel_who=who.clone(); let cancel_id=id.clone();
    let allow=if s.hello_job.busy() {"Windows Hello in progress"} else if !s.store.owner_available() {"Windows Hello unavailable"} else if matches!(&r.request.kind, Kind::ApproveAction { .. }) {"Allow once with Windows Hello"} else {"Confirm with Windows Hello"};
    let mut card=card.child(l(title,15.,650.,INK)).child(l(effect,12.,400.,MUTED));
    if let Kind::ApproveProposal { proposal, .. } = &r.request.kind {
        card=card.child(l(format!("Tool: {}",proposal.tool),13.,600.,INK).selectable(true))
            .child(l(format!("Target: {}",proposal.target),13.,500.,INK).selectable(true))
            .child(l(format!("Effect: {}",proposal.effect),12.,500.,INK).selectable(true));
        for (key,value) in &proposal.args {
            if let Ok(value)=serde_json::to_string(value) {
                card=card.child(l(format!("{key}: {value}"),12.,400.,INK).selectable(true));
            }
        }
        if proposal.args.is_empty() {card=card.child(l("No arguments",12.,400.,MUTED));}
        card=card.child(l(format!("Verifier: {}",r.request.audience),12.,400.,MUTED).selectable(true));
    }
    if show_source {
        if let Some(text)=&r.message {
            card=card.child(l(text.clone(),13.,400.,INK).selectable(true));
        }
    }
    if matches!(&r.request.kind, Kind::Register | Kind::DelegateMessages{..}) {
        card=card.child(l(format!("Verifier: {}",r.request.audience),12.,500.,MUTED));
    }
    card.child(row().gap(8.).items_center()
        .child(action_style::owner_confirmation(allow,true).disabled(s.hello_job.busy()||!s.store.owner_available()).on_press(move |s:&mut State|s.confirm_identity(&who,&id)))
        .child(action_style::owner_confirmation(tr("Cancel"),false).on_press(move |s:&mut State| {
            if let Err(e)=s.store.deny_identity(&cancel_who,&cancel_id) {s.error=e;}
            s.refresh();
        })))
}
fn sensitive_request_card(agent:&str,r:&crate::store::PermissionRequest)->El {
    let id=agent.to_owned();let key=r.request_id.clone();let decline_id=id.clone();let decline_key=key.clone();
    col().key(format!("sensitive-request-{}",r.request_id)).w_full().gap(7.).padding(12.).radius(12.).fill(c(PANEL)).border(1.,c(EDGE))
        .child(row().items_center().gap(6.).child(l("Confirmation requested",11.,550.,"#e4bf87")).child(spacer()).child(l("Sensitive action",11.,400.,MUTED)))
        .child(l(&r.title,15.,600.,INK).wrap().selectable(true))
        .child(l(&r.reason,13.,400.,MUTED).wrap().selectable(true))
        .child(row().items_center().justify_end().gap(7.)
            .child(action_style::owner_confirmation("Decline",false).on_press(move|s:&mut State|{if let Err(e)=s.store.decide_operation_permission(&decline_id,&decline_key,"declined"){s.error=e;}else{s.error.clear();}s.refresh();}))
            .child(action_style::owner_confirmation(tr("Approve"),true).help(tr("Confirms this action only; does not grant OS or platform permissions")).on_press(move|s:&mut State|{if let Err(e)=s.store.decide_operation_permission(&id,&key,"connection"){s.error=e;}else{s.error.clear();}s.refresh();})))
}
fn managed_hello_card(s:&State,agent:&str,request:&crate::store::DeviceSignRequest)->El {
    let chat=agent.to_owned(); let captured=request.clone();
    let has_lease=s.pool_ui.snapshot.device.lease_expires_at.is_some();
    let target=format!("composer-{agent}");
    let action=if has_lease {"Return to chat"}else if s.pin.is_some() {"Authorize with Windows Hello"}else{"Set up Windows Hello"};
    col().key("managed-hello-request").w_full().gap(6.).padding(10.).radius(10.).fill(c(PANEL)).border(1.,c(EDGE))
        .child(l(tr("Agent requests Windows Hello"),13.,630.,INK))
        .child(l(tr(if has_lease {"New messages are signed automatically. Previous messages do not change."}
            else {"Verify your identity to sign new messages automatically. This does not approve any task."}),12.,450.,MUTED).wrap())
        .child(row().items_center().justify_end().gap(6.)
            .child(action_style::text_button(tr("Dismiss"),false).key("managed-hello-dismiss").on_press(move|s:&mut State|{
                if let Err(e)=s.store.dismiss_managed_sign_request(&chat,&captured){s.error=e;}else{s.refresh();}
            }))
            .child(action_style::text_button(tr(action),true).key("managed-hello-action")
                .disabled(!has_lease&&(s.hello_job.busy()||!s.store.owner_available()))
                .on_press(move|s:&mut State,tx:&mut rune::Tx|{
                    if has_lease {tx.focus(target.clone(),true);}
                    else if s.pin.is_some(){s.authorize_device();}
                    else{s.open_settings(settings_page::Section::Signatures);}
                })))
}
fn composer_requests(s:&State,agent:&str)->Option<El> {
    let mut cards=Vec::new();
    if let Some(r)=&s.managed_sign_request {cards.push(managed_hello_card(s,agent,r));}
    if let Some(r)=s.approval.as_ref().filter(|r|r.status=="pending"){cards.push(approval_panel(s,agent,r));}
    if let Some(r)=s.identity.as_ref().filter(|r|r.status=="pending"){cards.push(identity_card(s,agent,r,true));}
    let mut pending=s.permission_requests.iter().filter(|r|r.mode=="sensitive"&&r.status=="pending");
    if let Some(r)=pending.next(){cards.push(sensitive_request_card(agent,r));let remaining=pending.count();if remaining>0{cards.push(l(format!("{remaining} more confirmation(s) waiting"),11.,400.,MUTED));}}
    if let Some(q)=s.questions.first(){cards.push(composer::question(s,agent,q));}
    if cards.is_empty(){None}else{Some(col().w_full().max_w(820.).max_h(300.).gap(6.).scroll(ScrollSpec{stick_bottom:false}).children(cards))}
}
fn history_button(title:&str)->El {
    col().px(9.).py(5.).radius(6.).chrome_hover(HoverSkin::Soft).chrome_button().focusable(true).child(l(title,12.,550.,INK))
}
fn history_search_button(s:&State,viewport:(f32,f32),k:&Kit,layer:&mut Vec<El>)->El {
    use rune_kit::{headless::Popover,Placement,popover};
    let label=tr("Search conversation");
    let trigger=Icon::Search.button(label).key("history-search-toggle").press_on_return()
        .on_press(|s:&mut State,tx:&mut rune::Tx|{
            s.toggle_history_search();
            if s.history_search{tx.focus("history-search-input",true);}
        });
    Popover::new("local-chat-search").trigger(trigger).open(s.history_search)
        .placement(Placement::BottomEnd).gap(7.).label(label)
        .on_close(|s:&mut State|s.close_history_search())
        .content_with(||{
            let same=s.search_input.text.trim()==s.search_phrase;
            let has=!s.search_results.is_empty();
            let index=s.search_cursor.unwrap_or(0);
            let count=if s.search_pending.is_some(){"…".to_owned()}else if has&&same{
                let offset=(s.search_cursors.len().saturating_sub(1))*6;
                format!("{}/{}{}",offset+index+1,offset+s.search_results.len(),if s.search_more{"+"}else{""})
            }else if same&&!s.search_phrase.is_empty(){"0".into()}else{String::new()};
            let arrow=|forward:bool|{
                let icon=if forward{Icon::Down}else{Icon::Up};
                let title=tr(if forward{"Next match"}else{"Previous match"});
                let disabled=s.search_input.text.trim().is_empty() || s.search_pending.is_some() || (same && (!has || if forward{
                    s.search_results.len()==1&&!s.search_more&&s.search_cursors.len()<2
                }else{index==0&&s.search_cursors.len()<2}));
                action_style::toolbar_button(title,25.).key(if forward{"history-search-next"}else{"history-search-prev"})
                    .press_on_return().disabled(disabled)
                    .child(icon.draw(16.,if disabled{DIM}else{INK})).on_press(move|s:&mut State,tx:&mut rune::Tx|s.search_step(forward,tx))
            };
            let input=text_input(&s.search_input,TextStyle::new(13.,450.)).key("history-search-input")
                .label(label).grow(1.).min_w(0.).px(2.).color(c(INK)).placeholder(label,c(MUTED))
                .on_edit(|s:&mut State|&mut s.search_input)
                .on_input_key(|s:&mut State,e,tx|{
                    match e.key{
                        rune::Key::Enter=>{
                            if !tx.key_repeat(){
                                if s.search_input.text.trim()==s.search_phrase && !s.search_results.is_empty(){
                                    s.search_step(!e.mods.shift,tx);
                                }else if !s.search_input.text.trim().is_empty(){s.search_submit(tx);}
                            }true
                        },
                        rune::Key::Up|rune::Key::Down=>{s.search_step(e.key==rune::Key::Down,tx);true},
                        rune::Key::Escape=>{s.close_history_search();tx.focus("history-search-toggle",true);true},
                        _=>false,
                    }
                });
            popover::raised(k,row().key("history-search-bar").w((viewport.0-20.).clamp(218.,330.))
                .h(37.).px(8.).gap(3.).min_w(0.).items_center()
                .child(Icon::Search.draw(15.,MUTED)).child(input)
                .children((!count.is_empty()).then(||l(count,11.,500.,MUTED)))
                .child(arrow(false)).child(arrow(true)),17.).fill(c(PANEL))
        }).build(layer)
}
fn observe_history_row(s:&State,m:&Message,entry:El)->El {
    if !s.live_history()||m.role!="agent"||m.read {return entry;}
    let generation=s.history_visibility.generation();let mid=m.id;
    entry.on_visible(move|s:&mut State,on,tx|{
        if s.live_history(){s.history_visibility.observe(generation,mid,on);}
        tx.live_only();
    })
}
fn history_message_row(s:&State,index:usize,i:usize,k:&Kit,reference_hoisted:bool)->El {
    use crate::tool_timeline::Entry;
    let m=&s.history.rows[i];
    let agent=s.active.as_deref().unwrap_or("");
    let name=m.origin.as_ref().map(|o|crate::pool::model_label(&o.model)).or_else(||s.agents.iter().find(|a|a.id==agent).map(|a|a.name.as_str())).unwrap_or(tr("No conversation"));
    let previous_agent=index.checked_sub(1).is_some_and(|prev|match &s.tool_timeline[prev] {
        Entry::Message(i)=>s.history.rows[*i].role=="agent"&&s.history.rows[*i].origin.as_ref().map(|o|o.assignment_id.as_str())==m.origin.as_ref().map(|o|o.assignment_id.as_str()),Entry::Tools(_)=>false,
    });
    let bubble=message(m,name,s,k,agent,!previous_agent,s.pass_by_row.contains_key(&m.id),reference_hoisted);
    observe_history_row(s,m,col().key(format!("entry-{}",m.id)).w_full().gap(8.).child(bubble))
}

// A virtual row can disappear without a false visibility notification. The range
// may revoke observations, but only observe_history_row can grant a read observation.
fn retain_visible_history(s:&mut State,token:crate::history_visibility::ViewToken,range:std::ops::Range<usize>)->bool {
    let rows=&s.history.rows;
    let entries=s.tool_timeline.get(range).unwrap_or_default();
    let pass_by_row=&s.pass_by_row;
    let collapsed_passes=&s.collapsed_passes;
    let expanded_completed_passes=&s.expanded_completed_passes;
    let contains=|mid|crate::tool_timeline::contains_message(entries,rows,mid)
        &&!pass_by_row.get(&mid).is_some_and(|p|
            (if p.ended_ms.is_some(){!expanded_completed_passes.contains(&p.id)}else{collapsed_passes.contains(&p.id)})
                &&p.final_message_id!=Some(mid));
    if !s.history_visibility.retain_in_view(token,s.timeline_epoch,contains){return false;}
    s.tool_viewport.retain(|surface|crate::tool_timeline::find_group(entries,rows,surface.group).is_some());
    s.history_motion.observe_range(token,entries,rows);
    if s.visual.active_popup.as_ref().is_some_and(|(scope,_)|!contains(scope.message)) {
        s.visual.active_popup=None;
        return true;
    }
    false
}

/// Compact prefix sums map a single visual list onto the logical timeline.
/// No per-call presentation descriptors are allocated here.
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq,Hash)]
struct PassOverlay { head:Option<i64>, tail:Option<i64>, quiet:Option<i64>, quiet_footer:bool, before:bool, after:bool, hidden:bool, reference:Option<usize>, hoisted:bool }
#[derive(Default)]
struct FlatHistoryCache { structure:Option<(u64,u64)>, rows:Option<std::rc::Rc<FlatHistoryRows>> }
impl State {
    fn flat_structure_token(&self)->u64 {
        let mut x=self.timeline_epoch.wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ self.history_structure_version.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x^=x>>32;x
    }
    fn flat_estimate_version(&self)->u64 {
        let mut x=self.flat_structure_token().wrapping_add(self.detail_version.wrapping_mul(0x94D0_49BB_1331_11EB));
        if self.language==UiLanguage::Russian{x^=0x5255_5353;}
        x
    }
    /// One immutable flat projection per structural timeline change. Lazy
    /// virtual-row callbacks compare its scalar version and never rebuild it.
    fn flat_history(&self)->std::rc::Rc<FlatHistoryRows> {
        let structure=(self.timeline_epoch,self.history_structure_version);
        let mut cache=self.flat_history.borrow_mut();
        if cache.structure!=Some(structure)||cache.rows.is_none() {
            cache.rows=Some(std::rc::Rc::new(FlatHistoryRows::new(self)));
            cache.structure=Some(structure);
        }
        cache.rows.clone().expect("flat history cache populated")
    }
}
#[derive(Clone,Debug,PartialEq,Eq,Hash)]
struct FlatHistoryRows { ends:Vec<usize>, pass:Vec<PassOverlay> }
#[derive(Clone,Copy)]
enum FlatPart { Reference(usize), Header(i64), Footer(i64), Earlier, Later, Body(usize) }
impl FlatHistoryRows {
    fn new(s:&State)->Self {
        let grouped=!s.pass_by_row.is_empty()||!s.quiet_passes.is_empty();
        let mut seen=HashSet::new();
        let mut end=0;
        let mut pass=Vec::new();
        let mut ends:Vec<usize>=s.tool_timeline.iter().map(|entry|{
            let id=entry.id(&s.history.rows);
            let mut overlay=PassOverlay::default();
            if let Some(p)=s.pass_by_row.get(&id){
                if seen.insert(p.id){overlay.head=Some(id);overlay.before=s.history.inner_pages.get(&p.id).is_some_and(|page|page.has_older);}
                let last=match entry{crate::tool_timeline::Entry::Tools(g)=>g.calls.last().unwrap().id,_=>id};
                let inner=s.history.inner_pages.get(&p.id);
                let selected_last=inner.and_then(|page|page.units.last()).map(|u|u.id);
                let final_unit=selected_last.is_some_and(|mid|mid>=id&&mid<=last);
                overlay.after=inner.is_some_and(|page|page.has_newer&&final_unit);
                if p.ended_ms.is_some()&&p.final_message_id.is_none()&&inner.is_none_or(|page|!page.has_newer)&&p.last_row_id.max(p.last_steering_id)==Some(last){overlay.tail=Some(id);}
                overlay.hidden=s.pass_is_closed(p)&&p.final_message_id!=Some(id);
            }
            if let Some(p)=s.quiet_passes.get(&id){overlay.quiet=Some(id);overlay.quiet_footer=p.ended_ms.is_some()&&p.final_message_id.is_none();}
            end+=usize::from(overlay.head.is_some())+usize::from(overlay.tail.is_some())+usize::from(overlay.quiet.is_some())+usize::from(overlay.quiet_footer)+usize::from(overlay.before)+usize::from(overlay.after);
            if !overlay.hidden{
                end+=1+match entry{crate::tool_timeline::Entry::Tools(g) if s.expanded_tool_groups.contains(&g.id())=>g.child_count(),_=>0};
            }
            if grouped {pass.push(overlay);}
            end
        }).collect();
        // Every completed pass hoists its final reference above the single shared author,
        // independently of disclosure.
        let mut hoists=Vec::new();
        for (i,p) in pass.iter().enumerate(){
            let Some(head)=p.head else{continue;};
            let record=&s.pass_by_row[&head];
            let candidate=record.final_message_id.and_then(|id|s.tool_timeline.binary_search_by_key(&id,|entry|entry.id(&s.history.rows)).ok());
            let Some(j)=candidate else{continue;};
            let crate::tool_timeline::Entry::Message(msg)=s.tool_timeline[j] else{continue;};
            if s.history.rows[msg].role=="agent" && s.history.rows[msg].kind=="final" && s.history.rows[msg].reply_to.is_some(){
                hoists.push((i,j,msg));
            }
        }
        for (i,j,msg) in hoists{pass[i].reference=Some(msg);pass[j].hoisted=true;}
        let mut refs=0;
        for (i,p) in pass.iter().enumerate(){refs+=usize::from(p.reference.is_some());ends[i]+=refs;}
        Self{ends,pass}
    }
    fn len(&self)->usize {self.ends.last().copied().unwrap_or(0)}
    fn base(&self,logical:usize)->usize{logical.checked_sub(1).map_or(0,|i|self.ends[i])}
    fn overlay(&self,i:usize)->PassOverlay{self.pass.get(i).copied().unwrap_or_default()}
    fn at(&self,index:usize)->(usize,usize) {
        let logical=self.ends.partition_point(|end|*end<=index);
        (logical,index-self.base(logical))
    }
    fn part(&self,i:usize,mut n:usize)->FlatPart{
        let p=self.overlay(i);
        if let Some(msg)=p.reference{if n==0{return FlatPart::Reference(msg);}n-=1;}
        if let Some(id)=p.head{
            if n==0{return FlatPart::Header(id);} n-=1;
        }
        if p.before{if n==0{return FlatPart::Earlier;}n-=1;}
        let length=self.ends[i]-self.base(i)-usize::from(p.head.is_some())-usize::from(p.reference.is_some())
            -usize::from(p.tail.is_some())-usize::from(p.quiet.is_some())-usize::from(p.quiet_footer)-usize::from(p.before)-usize::from(p.after);
        if n<length{return FlatPart::Body(n);}
        n-=length;
        if p.after{if n==0{return FlatPart::Later;}n-=1;}
        if let Some(id)=p.tail{
            if n==0{return FlatPart::Footer(id);} n-=1;
        }
        let id=p.quiet.expect("valid quiet-pass row");
        if n==0{FlatPart::Header(id)}else{FlatPart::Footer(id)}
    }
    fn record<'a>(&self,s:&'a State,key:i64)->&'a crate::store::AgentPass {
        s.pass_by_row.get(&key).or_else(||s.quiet_passes.get(&key)).expect("pass row is scoped to the current view")
    }
    fn logical_range(&self,range:std::ops::Range<usize>)->std::ops::Range<usize> {
        if range.is_empty()||range.end>self.len(){return 0..0;}
        self.at(range.start).0..self.at(range.end-1).0+1
    }
    fn tool_index(&self,entries:&[crate::tool_timeline::Entry],messages:&[Message],surface:&tool_viewport::Surface)->Option<usize>{
        let i=entries.binary_search_by_key(&surface.group,|entry|entry.id(messages)).ok()?;
        let p=self.overlay(i);
        if p.hidden{return None;}
        let base=self.base(i)+usize::from(p.head.is_some())+usize::from(p.reference.is_some())+usize::from(p.before);
        if surface.headline{return Some(base);}
        let crate::tool_timeline::Entry::Tools(group)=&entries[i] else{return None};
        let call=group.child_index(surface.message)?;
        let row=base+1+call;
        (row<self.ends[i]-usize::from(p.tail.is_some())-usize::from(p.quiet.is_some())-usize::from(p.quiet_footer)-usize::from(p.after)).then_some(row)
    }
    fn key(&self,s:&State,index:usize)->String {
        let (i,sub)=self.at(index);
        match self.part(i,sub) {
            FlatPart::Reference(msg)=>format!("pass-reply-row-{}",s.history.rows[msg].id),
            FlatPart::Header(id)=>pass_ui::header_key(self.record(s,id).id,self.overlay(i).reference.is_some()),
            FlatPart::Footer(id)=>format!("pass-footer-{}",self.record(s,id).id),
            FlatPart::Earlier|FlatPart::Later=>format!("pass-inner-edge-{}-{}",self.record(s,s.tool_timeline[i].id(&s.history.rows)).id,if matches!(self.part(i,sub),FlatPart::Earlier){"older"}else{"newer"}),
            FlatPart::Body(sub)=>match &s.tool_timeline[i] {crate::tool_timeline::Entry::Tools(g) if sub>0=>g.child(sub-1).row_key().to_owned(),entry=>entry.view_key(&s.history.rows)},
        }
    }
    fn build(&self,s:&State,index:usize,k:&Kit)->El {
        let (i,sub)=self.at(index);
        match self.part(i,sub){
            FlatPart::Reference(msg)=>row().w_full().min_w(0.).pl(37.)
                .children(reply_reference::render(&s.history.rows[msg],s,s.active.as_deref().unwrap_or(""))),
            FlatPart::Header(id)=>pass_ui::header(s,self.record(s,id),self.overlay(i).reference.is_some()),
            FlatPart::Footer(id)=>{
                let record=self.record(s,id);
                col().w_full().min_w(0.).child(pass_ui::footer(record))
                    .children(changes::ended_pass_diff_attachment(s,record.id)).mb(13.)
            },
            FlatPart::Earlier|FlatPart::Later=>{
                let id=self.record(s,s.tool_timeline[i].id(&s.history.rows)).id;
                let older=matches!(self.part(i,sub),FlatPart::Earlier);
                pass_ui::inner_edge(s,id,older)
            },
            FlatPart::Body(sub)=>{
                let row=match &s.tool_timeline[i]{
                    crate::tool_timeline::Entry::Tools(g) if sub==0=>tool_timeline_ui::flat_header(g,s),
                    crate::tool_timeline::Entry::Tools(g)=>tool_timeline_ui::flat_call(g,sub-1,s),
                    crate::tool_timeline::Entry::Message(msg)=>history_message_row(s,i,*msg,k,self.overlay(i).hoisted),
                };
                // Margin was not part of Rune's measured virtual row height. Keep the
                // intended spacing in both mounted geometry and offscreen estimates.
                row.pb(self.body_spacing(s,index,i,sub))
            }
        }
    }
    fn body_spacing(&self,s:&State,index:usize,i:usize,sub:usize)->f32{
        if index+1==self.len(){return 0.;}
        let member=s.pass_by_row.get(&s.tool_timeline[i].id(&s.history.rows));
        let next_same=member.is_some_and(|p|{
            let (j,n)=self.at(index+1);
            match self.part(j,n){
                FlatPart::Body(_)=>s.pass_by_row.get(&s.tool_timeline[j].id(&s.history.rows)).is_some_and(|next|p.id==next.id),
                FlatPart::Footer(id)=>self.record(s,id).id==p.id,
                _=>false,
            }
        });
        if next_same{if index+1==self.ends[i]{8.}else{2.}}
        else if index+1==self.ends[i]{21.}else if sub==0{2.}else{1.}
    }
    fn estimate(&self,s:&State,index:usize)->f32{
        let (i,sub)=self.at(index);
        match self.part(i,sub){
            FlatPart::Reference(_)=>22.,FlatPart::Header(_)=>28.,FlatPart::Footer(_)=>38.,FlatPart::Earlier|FlatPart::Later=>1.,
            FlatPart::Body(sub)=>{
                let height=match &s.tool_timeline[i]{
                    crate::tool_timeline::Entry::Tools(g) if sub>0&&s.expanded_tools.contains_key(&g.child(sub-1).id)=>tool_timeline_ui::expanded_height_estimate(g.child(sub-1)),
                    crate::tool_timeline::Entry::Tools(_)=>28.,crate::tool_timeline::Entry::Message(idx)=>{let m=&s.history.rows[*idx];let text=&m.text;crate::store::visible_prose_weight(text.len() as u64,1+text.bytes().filter(|b|*b==b'\n').count() as u64,user_message_fold::long_user(m,text)&&!s.expanded_user_messages.contains(&m.id)) as f32},
                };
                height+self.body_spacing(s,index,i,sub)
            }
        }
    }
}

fn continuous_history_rows(s:&State,k:&Kit,body:El)->El {
    let rows=s.flat_history();
    let structure=s.flat_structure_token();let epoch=s.history_view_epoch;let k=k.clone();
    let key_rows=rows.clone();let build_rows=rows.clone();let estimate_rows=rows.clone();let observe_rows=rows.clone();
    let view_token=s.history_visibility.view_token(s.timeline_epoch);
    // Keep inter-row space stable when the flat projection gains tool rows.
    // Lazy builders run after view() returns and must re-enter the UI locale.
    let body=body.gap(0.).growth(rune::GrowthSpec::default())
        .virtual_rows(rows.len(),96.,move|s:&State,i|std::borrow::Cow::Owned(key_rows.key(s,i)),move|s:&State,i|{
            let _language=i18n::enter(s.language);
            build_rows.build(s,i,&k)
        })
        .virtual_rows_version((structure,s.language.code()))
        .virtual_row_estimates(move|s:&State,i|estimate_rows.estimate(s,i))
        .virtual_row_estimates_version(s.flat_estimate_version());
    body.on_visible_rows(move|s:&mut State,range|{
            if epoch!=s.history_view_epoch||view_token!=s.history_visibility.view_token(s.timeline_epoch)||structure!=s.flat_structure_token(){return false;}
            // Rune may report the previously mounted range on the first frame
            // after a fold reduced the flat row count. The current projection
            // owns all row indices; never interpret an outgoing row as data.
            let len=observe_rows.len();let range=range.start.min(len)..range.end.min(len);
            let entries=&s.tool_timeline;let messages=&s.history.rows;
            let edge_at=|row|{if row>=len{return None;}let (i,sub)=observe_rows.at(row);let edge=match observe_rows.part(i,sub){FlatPart::Earlier=>crate::store::HistoryEdge::Older,FlatPart::Later=>crate::store::HistoryEdge::Newer,_=>return None};Some((observe_rows.record(s,entries[i].id(messages)).id,edge))};
            // Fast wheel/drag may cross a 24px inner boundary between two
            // reported ranges. Remember the crossed boundaries, not merely
            // the ones still mounted after the gesture. A real scroll source
            // is still required by the consumer.
            let crossed=s.inner_range.as_ref().filter(|(t,_)|*t==view_token).map_or(range.clone(),|(_,old)|old.start.min(range.start).min(len)..old.end.max(range.end).min(len));
            let crossed=crossed.filter_map(&edge_at).collect::<Vec<_>>();
            let visible=range.clone().filter_map(edge_at).collect();
            for edge in crossed{if !s.recent_inner_edges.contains(&edge){s.recent_inner_edges.push(edge);}}
            s.inner_range=Some((view_token,range.clone()));
            s.visible_inner_edges=visible;
            s.history_motion.note_inner_edges(&s.visible_inner_edges);
            s.visible_inner_anchors=range.clone().filter_map(|row|{let (i,sub)=observe_rows.at(row);match observe_rows.part(i,sub){FlatPart::Body(n)=>match &entries[i]{crate::tool_timeline::Entry::Tools(g) if n>0=>(n<=g.child_count()).then(||g.child(n-1).id),e=>Some(e.id(messages))},_=>None}}).collect();
            if !observe_rows.pass.is_empty(){
                let ids=range.clone().filter_map(|row|{
                    let (i,sub)=observe_rows.at(row);
                    if let FlatPart::Header(id)=observe_rows.part(i,sub){Some(observe_rows.record(s,id).id)}else{None}
                }).collect::<HashSet<_>>();
                s.pass_clocks.retain_visible(|id|ids.contains(&id));
            }
            s.tool_viewport.retain(|surface|observe_rows.tool_index(entries,messages,surface)
                .is_some_and(|row|range.contains(&row)));
            retain_visible_history(s,view_token,observe_rows.logical_range(range))
        })
}

fn history_rows(s:&State,k:&Kit)->El {
    let body=col().key("history-rows").w_full().max_w(CONTENT_WIDTH).gap(21.);
    if s.tool_timeline.is_empty() {
        return body.child(col().w_full().padding(38.).gap(5.).items_center()
            .child(l(tr("No messages yet"), 17.,600.,INK))
            .child(l(if s.active.as_deref().is_some_and(|id|s.agents.iter().any(|a|a.id==id&&a.managed)) {
                tr("Choose a worker in the composer to get started.")
            } else {tr("Conversations are listed in the sidebar.")}, 13.,400.,MUTED).wrap()));
    }
    continuous_history_rows(s,k,body)
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let _language = i18n::enter(s.language);
    math::set_flow_scale(cx.env().scale);
    use crate::frame_profile::{ViewPart,view_part};
    let phase=view_part(ViewPart::Kit);
    let k = presentation::kit();
    drop(phase);
    let phase=view_part(ViewPart::Chrome);
    cx.help_look(rune::HelpLook::system(true).fill(c(PANEL)).ink(c(INK)).ring(1.,c(EDGE)).radius(7.).padding(8.,5.).on_focus(true));
    let draft_agent=s.draft_agent();
    let selected = draft_agent.as_ref().or_else(||s.agents.iter().find(|a| Some(&a.id) == s.active.as_ref()));
    let agent = s.active.as_deref().unwrap_or("");
    let mut overlays=Vec::new();
    let (width, height)=cx.window_size();
    if let Some(section)=s.pool_ui.settings_page {
        let page=settings_page::view(s,section,width,&k,&mut overlays);
        return rune_kit::root(page,overlays);
    }
    let narrow=width<870.;
    let header = conversation_controls::header(s,selected.filter(|a|!s.is_draft_chat(&a.id)),narrow,(width,height),&k,&mut overlays);
    drop(phase);
    let phase=view_part(ViewPart::Timeline);
    let generation=s.history_visibility.generation();
    let mut history = col()
        .key(s.history_key())
        .w_full()
        .grow(1.)
        .min_h(0.)
        .scroll(ScrollSpec { stick_bottom: s.live_history() && !(s.history.bounds.has_newer) })
        .on_at_bottom_if(move|s:&mut State,at|s.history_visibility.report_at_bottom(generation,at))
        .on_scroll_tail_gap_if(64.,move|s:&mut State,far|s.history_visibility.report_tail_gap(generation,far))
        .child(
            col().w_full().px(if narrow { 17. } else { 34. }).py(26.).items_center().child(
                history_rows(s,&k),
            ),
        );
    {
        history=history.on_scroll_offset(s.history_motion.observer(s.history_visibility.view_token(s.timeline_epoch),s.history.bounds));
        #[cfg(feature="rune-native-history")]
        {history=history.on_vertical_wheel_exhausted(s.history_motion.exhaustion_observer(s.history_visibility.view_token(s.timeline_epoch),s.history.bounds,s.history_motion_allowed()));}
    }
    let history=col().key("conversation-messages").w_full().grow(1.).min_h(0.)
        .child(history.scroll_bar_styled(ScrollBarStyle::native(c("#494949"),c("#777777")).inside().always_visible().thumb_only().width(5.).hover_width(7.)))
        .children(conversation_controls::latest_button(s,selected));
    drop(phase);
    let phase=view_part(ViewPart::Composer);
    let input = text_input(&s.draft, TextStyle::new(14.5, 400.).lh(22.))
        .key(format!("composer-{agent}"))
        .label(tr("Message the selected agent"))
        .w_full()
        .color(c(INK))
        .placeholder(tr("Write a message…"), c(DIM))
        .disabled(selected.is_none_or(|a|a.archived))
        .on_edit(|s: &mut State|{s.capture_pool_draft_target(); &mut s.draft})
        .on_input_paste(|s:&mut State,content,_|s.paste_attachment(content))
        .on_input_key(|s: &mut State, e, tx| {
            if e.key == rune::Key::Enter && !e.mods.shift {
                if !tx.key_repeat() {
                    s.send_from_ui(tx)
                }
                true
            } else {
                false
            }
        });
    let artifact_drafts=s.artifacts.draft(agent);
    let importing_artifacts=s.artifacts.importing(agent);
    let can_send = selected.is_some_and(|a|s.can_send_chat(a)) && !s.speech.recording() && !s.image_pick_open && !importing_artifacts
        && (!s.draft.text.trim().is_empty() || !s.draft_attachments.is_empty() || !artifact_drafts.is_empty());
    let empty_composer = s.draft.text.trim().is_empty() && s.draft_attachments.is_empty() && artifact_drafts.is_empty() && !s.speech.recording();
    let active_turn = selected.is_some_and(|a|a.managed&&!a.archived) && s.pass_by_row.values().any(|p|p.ended_ms.is_none());
    let show_interrupt = empty_composer && active_turn;
    let attach = composer::attachment_menu(s,selected,&k,&mut overlays);
    use action_style::{COMPOSER_CONTROL,COMPOSER_GAP,COMPOSER_INSET,COMPOSER_RADIUS,COMPOSER_VERTICAL_GAP};
    let editor = col().key("composer-frame").w_full().max_w(CONTENT_WIDTH).min_w(0.).min_h(88.).pt(10.).pb(COMPOSER_INSET).gap(COMPOSER_VERTICAL_GAP).corners(if s.goal_board.as_ref().is_some_and(|g|!matches!(g.state.as_str(),"done"|"cancelled")){[0.,0.,COMPOSER_RADIUS,COMPOSER_RADIUS]}else{[COMPOSER_RADIUS;4]})
        .fill(c(PANEL)).border(1., c(if s.drop_over { ACCENT } else { EDGE }))
        .child(col().min_h(34.).min_w(0.).px(13.).pt(3.).child(rune::auto_grow(input, 1, 6)))
        .children((!s.draft_attachments.is_empty()||!artifact_drafts.is_empty()||importing_artifacts).then(||col().w_full().px(13.).max_h(126.).gap(6.).scroll(ScrollSpec{stick_bottom:false})
            .children(importing_artifacts.then(||l(tr("Preparing attachments"),11.,400.,MUTED)))
            .children((!artifact_drafts.is_empty()).then(||artifacts::draft_strip(agent,artifact_drafts)))
            .child(composer::files(&s.draft_attachments,true))))
        .child(row().key("composer-actions").w_full().min_w(0.).h(COMPOSER_CONTROL).px(COMPOSER_INSET).items_center().gap(COMPOSER_GAP)
            .child(attach)
            .children(selected.filter(|a|a.managed&&!a.archived&&!s.is_leader_chat(&a.id)).map(|a|conversation_controls::composer_access(s,a,width<610.,&k,&mut overlays)))
            .child(spacer().grow(1.))
            .child(signing_icon(s.owner_signing_remaining,selected.filter(|a|a.managed).map(|_|&s.pool_ui.snapshot.device)))
            .children(selected.map(|a|agent_pool::recipient_picker(s,a,&k,&mut overlays)))
            .child(speech_ui::microphone(s,selected.is_some_and(|a|a.managed&&!a.archived),&k,&mut overlays))
            .child(col().w(6.).min_w(6.).h(0.).shrink_by(0.))
            .child(if show_interrupt{composer::interrupt_button()}else{composer::send_button(can_send)}));
    let composer = col().w_full().px(if narrow { 14. } else { 32. }).pt(7.).pb(10.).items_center().gap(4.)
        .children(composer_requests(s,agent))
        .children(selected.and_then(|a|agent_pool::draft_confirm(s,a)).map(|button|row().w_full().max_w(CONTENT_WIDTH).items_center().child(button)))
        .child(col().w_full().max_w(CONTENT_WIDTH).min_w(0.).gap(0.).children(goal_plan::goal_summary(s)).child(editor))
        .children(selected.filter(|a|s.is_draft_chat(&a.id)).map(|a| row().w_full().max_w(CONTENT_WIDTH).min_w(0.)
            .child(conversation_controls::project_trigger(s,a,&k,&mut overlays))))
        .children((!s.error.is_empty() && s.controls.is_none() && !s.pool_ui.panel && s.pool_ui.modal.is_none()).then(||row().w_full().max_w(CONTENT_WIDTH).items_center().gap(8.).child(l(&s.error,12.,450.,"#f0a8a9").grow(1.).min_w(0.)).child(history_button(tr("Dismiss")).on_press(|s:&mut State|s.error.clear()))));
    drop(phase);
    let _phase=view_part(ViewPart::Root);
    let sidebar = (!narrow).then(||conversation_controls::sidebar(s,false,&k,&mut overlays).key("chat-sidebar"));
    agent_pool::overlays(s,&k,narrow,width,height,&mut overlays);
    global_search::dialog(s,(width,height),&k,&mut overlays);
    let fresh=s.active_draft().is_some();
    let center=col().key("chat-center").grow(1.).min_w(0.).h_full()
            .children(developer_tools::source(s));
    let center=if fresh{
        center.child(spacer().grow(1.))
            .child(col().key("new-chat-centered-composer").w_full().items_center().gap(10.)
                .child(l(tr("New chat"),23.,650.,INK)).child(composer))
            .child(spacer().grow(1.))
    }else{center.child(history).child(composer)};
    let center=center
            .on_drop_files(|s:&mut State,paths,_|s.attach_artifact_files(paths))
            .on_drop_hover(|s:&mut State,over,_|s.drop_over=over&&s.active.is_some());
    let workspace = col().grow(1.).min_w(0.).h_full().child(header)
        .child(row().key("chat-workspace").w_full().grow(1.).min_h(0.).clip_x()
            .child(center).child(changes::dock(s,width,if narrow {0.} else {272.},&mut overlays)));
    let base=row().key("chat-shell").w_full().h_full().fill(c(BG))
        .children(sidebar).child(workspace);

    rune_kit::root(base,std::iter::once(presentation::message_popup_host()).chain(overlays)).on_paste_content(|s:&mut State,content,_|{if s.controls.is_none(){s.paste_attachment(content);}})
}

fn poll_ui(s:&mut State,_frame_time:f64,tx:&mut rune::Tx)->bool {
    #[cfg(feature="ui-turn-diagnostic-snapshot")]
    if std::env::args().any(|a| a=="--ui-turn-snapshot") {
        thread_local! { static ANCHORED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
        if s.active.is_some() && !ANCHORED.with(|done|done.replace(true)) {
            if let Some(mid)=std::env::var("AGENT_CHAT_TURN_SCENE").ok().and_then(|v|v.parse::<i64>().ok()) {
                s.change_history(HistoryRequest::Around(mid),tx);
                return true;
            }
        }
    }
    let now=std::time::Instant::now();
    let visual_animate=s.visual.graphics.active(s.visible,&s.active_message_ids);
    let animate=visual_animate;
    let speech_changed=s.poll_speech();
    let search_changed=s.poll_history_search(tx)|global_search::poll(s,tx);
    s.pass_clocks.tick(s.visible);
    const REPLY_WAKE:rune::WakeKey=rune::WakeKey::new(0x41435f52504c59);
    let show=s.visible&&s.focused&&!s.history_visibility.preserve_window();
    let reply_paint=!s.reply_reveals.is_empty();
    s.reply_reveals.retain(|id,r|r.advance(now,show&&s.active_message_ids.contains(id)));
    if s.reply_reveals.is_empty(){tx.cancel_wake(REPLY_WAKE);}
    else{tx.wake_after_key(REPLY_WAKE,Duration::from_millis(16));}
    const TOOL_CLOCK_WAKE:rune::WakeKey=rune::WakeKey::new(0x41435f54494d45);
    if let Some(after)=s.tool_viewport.tick(now,s.visible) {
        tx.wake_after_key(TOOL_CLOCK_WAKE,after);
    }else{tx.cancel_wake(TOOL_CLOCK_WAKE);}
    const PASS_CLOCK_WAKE:rune::WakeKey=rune::WakeKey::new(0x41435f50415353);
    if s.visible&&s.pass_clocks.has_visible(){tx.wake_after_key(PASS_CLOCK_WAKE,Duration::from_millis(250));}
    else{tx.cancel_wake(PASS_CLOCK_WAKE);}

    // Channel and in-memory worker polls never query SQLite. They run on
    // ordinary frames and on their own short keyed wake while active.
    let mut changed=speech_changed | s.poll_hello() | s.poll_codex_mcp() | s.poll_private_handoff() | s.poll_artifact_import() | s.poll_artifact_io(tx) | s.visual.review_cache.get_mut().poll() | s.math.changed() | crate::inline_image::changed();
    if let Err(e)=s.visual.flush(&s.store){s.error=e;changed=true;}
    let unsaved=!s.draft.text.trim().is_empty()||s.drafts.values().any(|d|!d.trim().is_empty())||!s.draft_attachments.is_empty()||s.attachment_drafts.values().any(|d|!d.is_empty())||!s.question_draft.text.trim().is_empty()||s.question_drafts.values().any(|(_,d)|!d.trim().is_empty())||s.image_pick_open||s.artifacts.unsaved();
    let unsaved_changed=s.last_unsaved!=unsaved;
    let revision=s.store.ui_revision();
    let revision_changed=s.last_data_revision!=Some(revision);
    let deadline_due=s.next_data_deadline.is_some_and(|deadline|now>=deadline);
    let data_due=revision_changed||deadline_due;
    if data_due||unsaved_changed {
        s.last_unsaved=unsaved;
        match s.store.take_close(unsaved) {Ok(true)=>{tx.quit();return true;},Ok(false)=>{},Err(e)=>s.error=e}
    }
    let mut incoming=(s.last_incoming,0,0);
    if data_due {
        let prior_incoming=s.last_incoming;
        let prior_chat=s.active.clone();
        incoming=s.store.incoming_since(s.last_incoming).unwrap_or((s.last_incoming,0,0));
        s.last_incoming=incoming.0;
        changed|=s.refresh_from_poll(tx);
        if incoming.1>0 {
            if s.focused&&prior_chat.is_some() && prior_chat==s.active {
                let prior_reveals=s.reply_reveals.len();
                s.begin_reply_reveals(prior_incoming,incoming.0,now);
                changed|=prior_reveals!=s.reply_reveals.len();
                if !s.reply_reveals.is_empty(){tx.wake_after_key(REPLY_WAKE,Duration::from_millis(16));}
            }
        }
        // Coalesce turns arriving in the same poll, never replay historical alerts.
        if incoming.2>0 {
            crate::notifications::sound_if_final(incoming.2,s.store.desktop_sound());
        }
        changed|=changes::poll(s);
    }
    // One coalesced background query per changed DB revision; the GUI receives
    // both artifact views together and never blocks on the catalog scan.
    changed|=s.poll_artifact_browser();
    // Badge is independently derived from durable unread final replies; progress
    // and tool events do not increment it and no receipt is synthesized here.
    if s.unread_final_badge.is_none()||s.title_unread!=Some(s.unread_total)||incoming.1>0 {
        if let Ok(count)=s.store.unread_final_reply_count(){
            if s.unread_final_badge!=Some(count){s.unread_final_badge=Some(count);crate::notifications::badge(count);}
        }
    }
    if s.title_unread!=Some(s.unread_total) {
        s.title_unread=Some(s.unread_total);
        tx.set_title(if s.unread_total>0{format!("Agent Chat ({})",s.unread_total)}else{"Agent Chat".into()});
    }
    let progress=s.taskbar_progress();
    if s.last_taskbar_progress!=Some(progress) {
        s.last_taskbar_progress=Some(progress);
        crate::notifications::progress(progress);
    }
    const DATA_DEADLINE_WAKE:rune::WakeKey=rune::WakeKey::new(0x41435f44454144);
    if let Some(deadline)=s.next_data_deadline {
        let delay=deadline.saturating_duration_since(std::time::Instant::now()).max(Duration::from_millis(1));
        tx.wake_after_key(DATA_DEADLINE_WAKE,delay);
    }else{tx.cancel_wake(DATA_DEADLINE_WAKE);}
    const WORKER_WAKE:rune::WakeKey=rune::WakeKey::new(0x41435f574f524b);
    if let Some(delay)=s.worker_poll_delay(){tx.wake_after_key(WORKER_WAKE,delay);}
    else{tx.cancel_wake(WORKER_WAKE);}
    const ANIMATION_WAKE:rune::WakeKey=rune::WakeKey::new(0x41435f414e494d);
    if animate{tx.wake_after_key(ANIMATION_WAKE,Duration::from_millis(33));}
    else{tx.cancel_wake(ANIMATION_WAKE);}
    const SEARCH_WAKE:rune::WakeKey=rune::WakeKey::new(0x41435f53454152);
    if s.search_pending.is_some(){tx.wake_after_key(SEARCH_WAKE,Duration::from_millis(16));}
    else{tx.cancel_wake(SEARCH_WAKE);}
    changed || reply_paint || animate || search_changed
}
// Rune selects rasterization at the window/app level, not per text element.
// This keeps the existing typography and lets opaque text use Windows' native LCD path.
fn chat_font_smoothing()->rune::FontSmoothing {
    if cfg!(windows) { rune::FontSmoothing::ClearType } else { rune::FontSmoothing::default() }
}

pub fn run(store: Store, endpoint: String, enable_codex_settings:bool) {
    rune::orderly_exit();
    #[cfg(windows)] rune::set_app_icon_resource(101);
    if let Err(e)=store.create_pool_chat("Main",true){eprintln!("Managed chat startup: {e}");}
    let mut spec=AppSpec::new("Agent Chat",(1200.,850.),||panic!("initialized by app"),view);
    spec.on_key=Some(global_search::key);
    spec.poll=Some(poll_ui);
    spec.setup=Some(|s,waker|{
        s.math.set_waker(waker.clone());
        crate::inline_image::set_waker(waker);
    });
    let mut app=App::new(spec).font_smoothing(chat_font_smoothing()).on_key_capture(speech_ui::key_capture).on_focus(|s,focused,tx|{
        s.focused=focused;s.last_data_revision=None;
        poll_ui(s,0.,tx);
    }).on_visibility(|s,visible,tx|{s.visible=visible;s.last_data_revision=None;poll_ui(s,0.,tx);}).on_quit(|s,_|{s.speech.shutdown();s.store.begin_app_shutdown();let _=s.visual.flush(&s.store);});
    if std::env::var_os("AGENT_CHAT_CPU_ONLY").is_some(){app=app.cpu_first(rune::CpuFirst::Only);}
    app=crate::frame_profile::attach(app);
    let h=app.handle();let notify=store.notifier();let wake_store=store.clone();
    let stop=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));let running=stop.clone();
    let thread=std::thread::spawn(move||{
        let rt=tokio::runtime::Builder::new_current_thread().enable_time().build().expect("GUI wake runtime");
        let mut last=wake_store.ui_revision();
        rt.block_on(async move{
            while !running.load(std::sync::atomic::Ordering::Acquire){
                let _=tokio::time::timeout(Duration::from_millis(200),notify.notified()).await;
                let revision=wake_store.ui_revision();
                if revision!=last {last=revision;h.wake();}
            }
        });
    });
    app.init(move|| {
        let mut state=State::new(store,endpoint);
        state.codex_mcp.enabled=enable_codex_settings;
        state
    }).run();
    stop.store(true,std::sync::atomic::Ordering::Release);let _=thread.join();
}

#[cfg(test)]
mod tool_render_regression {
    use super::*;
    use serde_json::json;
    use std::{cell::Cell,time::Instant};

    thread_local! { static VIEW_CALLS: Cell<u32> = const { Cell::new(0) }; }

    fn counted_view(s:&State,cx:&mut Cx<State>)->El {
        VIEW_CALLS.with(|count|count.set(count.get()+1));
        view(s,cx)
    }
    fn settle(rt:&mut rune::Runtime<State>) {for _ in 0..28{rt.frame(0.016);}}
    fn visible_text(rt:&rune::Runtime<State>,text:&str)->bool{
        rt.elements().iter().any(|e|!e.exiting&&e.text.as_ref().is_some_and(|t|t.contains(text)))
    }
    #[test]
    fn native_history_prose_spacing_preserves_width_and_chrome(){
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let credential=store.connect("prose-fixture","Reply",None).unwrap();
        let plain="User prose: A readable paragraph with several ordinary sentences. Each line should keep a comfortable interval even when the window is narrow. The text must not be clipped or change its content as it wraps.";
        store.send_user("prose-fixture",plain).unwrap();
        let md="## Markdown heading\n\nMarkdown prose: A readable paragraph with several ordinary sentences. The agent can explain its work without a tight wall of words. Width must still wrap normally.\n\n```text\nCode witness\nSecond code line\n```";
        store.send_agent("prose-fixture",&credential.session_token,md,"markdown-prose").unwrap();
        let jsx=crate::message_format::frame_jsx_flow("<Document><Text text='JSX prose: A readable paragraph with several ordinary sentences. The same text treatment applies to an ordinary JSX Text message.'/></Document>").unwrap();
        store.send_agent("prose-fixture",&credential.session_token,&jsx,"jsx-prose").unwrap();
        let mut rt=rune::Runtime::new(State::new(store,"prose fixture".into()),view,(1100.,950.),rune::Env::new(true,1.));
        for width in [1100.,760.] {
            rt.set_viewport((width,950.),1.);rt.settle_all();rt.frame(0.016);
            let elements=rt.elements();
            for marker in ["User prose:","Markdown prose:","JSX prose:"]{
                let el=elements.iter().find(|e|!e.exiting&&e.text.as_deref().is_some_and(|t|t.starts_with(marker))).unwrap_or_else(||panic!("missing {marker}"));
                assert_eq!(el.text_style.as_ref().unwrap().size,16.);assert_eq!(el.text_style.as_ref().unwrap().line_height,26.);assert_eq!(el.text_style.as_ref().unwrap().family.as_deref(),Some("Segoe UI"));
                assert!(el.rect[3]>26.,"{marker} must wrap, {width}: {:?}",el.rect);
                assert!(el.rect[0]+el.rect[2]<=width+0.5,"{marker} overflows {width}");
            }
            let heading=elements.iter().find(|e|e.text.as_deref()==Some("Markdown heading")).unwrap();
            assert_eq!(heading.text_style.as_ref().unwrap().line_height,24.);
            let code=elements.iter().find(|e|e.text.as_deref()==Some("Code witness")).unwrap();
            assert_eq!(code.text_style.as_ref().unwrap().line_height,18.);
            if let Some(dir)=std::env::var_os("AGENT_CHAT_PROSE_PNG_DIR"){
                let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
                painter.capture_subtree(&mut rt,"kit-root").unwrap().with_rgba(|w,h,b|image::save_buffer(std::path::Path::new(&dir).join(format!("chat-prose-16px-{width}.png")),b,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
            }
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires native GPU and real-time LCD shader warmup"]
    fn native_history_cleartype_rgb_startup_scroll_and_selection(){
        use rune::render::{Gpu,OFFSCREEN_FORMAT,Offscreen,Renderer};
        let gpu=Gpu::test_headless().expect("native GPU");
        eprintln!("GPU {:?}",gpu.adapter.get_info());
        let samples=["Плавный текст помогает читать длинные сообщения без напряжения.","Шрифт должен сохранять ясность, естественный ритм и мягкие края.","Маленькие буквы, точки и цифры: 01010101, 1234567890."];
        let dest=std::env::var_os("AGENT_CHAT_LCD_EVIDENCE");
        for scale in [1.,1.25] {
            let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
            let a=store.connect("lcd-fixture","Reply",None).unwrap();
            let group=|name:&str| {
                let u=store.send_user("lcd-fixture",samples[0]).unwrap();
                let m=store.send_agent("lcd-fixture",&a.session_token,samples[1],&format!("md-{name}")).unwrap();
                let jsx=crate::message_format::frame_jsx_flow(&format!("<Document><Text text={}/></Document>",serde_json::to_string(samples[2]).unwrap())).unwrap();
                let j=store.send_agent("lcd-fixture",&a.session_token,&jsx,&format!("jsx-{name}")).unwrap();
                [u,m,j]
            };
            let early=group("early");
            for i in 0..14 {store.send_agent("lcd-fixture",&a.session_token,&format!("Message {i}\n\n{}",("A separate paragraph.\n\n").repeat(5)),&format!("filler-{i}")).unwrap();}
            store.send_agent("lcd-fixture",&a.session_token,"## Heading witness\n\n```text\nCode witness\n```","lcd-chrome-witness").unwrap();
            let late=group("late");
            let startup=Instant::now();
            let size=(760.,950.);let spec=AppSpec::new("LCD fixture",size,||panic!("fixture init"),view);
            let mut rt=App::new(spec).font_smoothing(chat_font_smoothing()).init(move||State::new(store,"lcd fixture".into())).headless_runtime(size,rune::Env::new(true,scale));
            assert_eq!(rt.font_smoothing(),rune::FontSmoothing::ClearType);
            let (w,h)=((size.0*scale) as u32,(size.1*scale) as u32);let target=Offscreen::new(&gpu.device,w,h);
            let mut renderer=Renderer::new(&gpu.device,OFFSCREEN_FORMAT);
            let draw=|rt:&mut rune::Runtime<State>,r:&mut Renderer|{rt.frame(0.016);r.render_runtime_to_offscreen(&gpu.device,&gpu.queue,&target,rt);};
            let capture=|rt:&mut rune::Runtime<State>,r:&mut Renderer,label:&str|{
                draw(rt,r);let mut enc=gpu.device.create_command_encoder(&Default::default());target.copy(&mut enc);gpu.queue.submit([enc.finish()]);let rgba=target.read(&gpu.device);
                if let Some(dir)=&dest{image::save_buffer(std::path::Path::new(dir).join(format!("history-{label}-{scale}.png")),&rgba,w,h,image::ColorType::Rgba8).unwrap();}
                let mut coverage=Vec::new();
                for sample in samples {
                    let e=rt.elements().into_iter().find(|e|!e.exiting&&e.text.as_deref()==Some(sample)).unwrap_or_else(||panic!("{label}: missing {sample}"));
                    let style=e.text_style.unwrap();assert_eq!(style.family.as_deref(),Some("Segoe UI"));assert_eq!((style.size,style.line_height),(16.,26.));
                    let x0=(e.rect[0]*scale).ceil().max(0.) as u32;let y0=(e.rect[1]*scale).ceil().max(0.) as u32;
                    let x1=((e.rect[0]+e.rect[2])*scale).floor().min(w as f32) as u32;let y1=((e.rect[1]+e.rect[3])*scale).floor().min(h as f32) as u32;
                    let mut rgb=0;let mut ink=0;
                    for y in y0..y1{for x in x0..x1{let p=&rgba[((y*w+x)*4) as usize..][..3];let mn=*p.iter().min().unwrap();let mx=*p.iter().max().unwrap();if mx>75{ink+=1;if mx-mn>2{rgb+=1;}}}}
                    eprintln!("{label} scale={scale} text={sample} rect={:?} ink={ink} rgb={rgb}",e.rect);coverage.push((ink,rgb));
                }
                coverage
            };
            for _ in 0..12{draw(&mut rt,&mut renderer);}
            rt.update(|s,tx|tx.scroll_to_bottom_instant(s.history_key()));
            for _ in 0..16{draw(&mut rt,&mut renderer);}
            let cold=capture(&mut rt,&mut renderer,"cold");
            let started=Instant::now();
            while started.elapsed()<std::time::Duration::from_secs(8) && !rt.core_mut().text.atlas.lcd {draw(&mut rt,&mut renderer);std::thread::sleep(std::time::Duration::from_millis(16));}
            eprintln!("scale {scale}: LCD warmup after cold capture {:.3}s total startup {:.3}s active={}",started.elapsed().as_secs_f32(),startup.elapsed().as_secs_f32(),rt.core_mut().text.atlas.lcd);
            for _ in 0..24{draw(&mut rt,&mut renderer);}
            let settled=capture(&mut rt,&mut renderer,"settled");
            let els=rt.elements();
            let heading=els.iter().find(|e|e.text.as_deref()==Some("Heading witness")).unwrap().text_style.as_ref().unwrap();
            let code=els.iter().find(|e|e.text.as_deref()==Some("Code witness")).unwrap().text_style.as_ref().unwrap();
            assert_eq!((heading.size,heading.line_height,heading.family.as_deref()),(18.,24.,Some("Inter")));
            assert_eq!((code.size,code.line_height),(12.,18.));assert_ne!(code.family.as_deref(),Some("Segoe UI"));
            let composer=els.iter().find(|e|e.key.as_deref()==Some("composer-lcd-fixture")).unwrap().text_style.as_ref().unwrap();
            assert_eq!((composer.size,composer.line_height),(14.5,22.));
            eprintln!("chrome witness heading={heading:?}, code={code:?}, composer={composer:?}");
            assert!(settled.iter().all(|(ink,rgb)|*ink>100&&*rgb>100),"real history has grayscale fallback: cold={cold:?}, settled={settled:?}");
            let key=format!("entry-{}",early[1]);
            rt.update(|s,tx|tx.scroll_center_in_instant(s.history_key(),format!("history-rows/{key}")));for _ in 0..32{draw(&mut rt,&mut renderer);}
            assert!(rt.find(&format!("entry-{}",late[1])).is_none(),"late row must virtual-unmount");
            let scrolled=capture(&mut rt,&mut renderer,"scrolled");assert!(scrolled.iter().all(|(ink,rgb)|*ink>100&&*rgb>100),"RGB lost after scroll: {scrolled:?}");
            let el=rt.elements().into_iter().find(|e|e.text.as_deref()==Some(samples[1])).unwrap();let clipboard=rune::clipboard::memory();rt.use_clipboard(&clipboard);
            rt.update(|_,tx|tx.select_text(el.path,0..samples[1].len()));for _ in 0..8{draw(&mut rt,&mut renderer);}
            rt.update(|s,tx|tx.scroll_to_bottom_instant(s.history_key()));for _ in 0..32{draw(&mut rt,&mut renderer);}
            assert!(rt.find(&key).is_none(),"early row must virtual-unmount");
            rt.key(rune::KeyEvent{key:rune::Key::Command('c'),mods:rune::Mods{cmd:true,..Default::default()}});for _ in 0..8{draw(&mut rt,&mut renderer);}
            assert_eq!(clipboard.text().as_deref().map(String::as_str),Some(samples[1]));
        }
    }

    #[test]
    fn native_jsx_entities_render_and_copy_once(){
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let credential=store.connect("entities-fixture","Reply",None).unwrap();
        let raw="ui;<Document><Section title='Research &amp; Development'><Text>R&amp;D &lt;Tag&gt; &amp;amp; &#x1F600;</Text><Text text='R&D'/><Text>{'R&amp;D'}</Text><Markdown text='&amp;amp;'/></Section></Document>";
        let framed=crate::message_format::frame_jsx_flow(raw).unwrap();
        let mid=store.send_agent("entities-fixture",&credential.session_token,&framed,"entities-final").unwrap();
        let mut rt=rune::Runtime::new(State::new(store,"render fixture".into()),view,(950.,720.),rune::Env::new(true,1.));
        let board=rune::clipboard::memory();rt.use_clipboard(&board);settle(&mut rt);
        for expected in ["Research & Development","R&D <Tag> &amp; 😀","R&D","R&amp;D","&amp;"]{assert!(visible_text(&rt,expected),"native missing {expected}");}
        let key=format!("copy-reply-{mid}");let [x,y,w,h]=rt.elements().iter().find(|e|e.key.as_deref()==Some(key.as_str())).unwrap().rect;
        rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);rt.frame(0.016);
        assert_eq!(board.text().as_deref().map(String::as_str),Some("Research & Development\n\nR&D <Tag> &amp; 😀\n\nR&D\n\nR&amp;D\n\n&amp;"));
        if let Some(dir)=std::env::var_os("AGENT_CHAT_JSX_ENTITIES_DIR"){
            let mut painter=rune::render::cpu_boot::CpuPainter::new(1);painter.capture_subtree(&mut rt,"kit-root").unwrap().with_rgba(|w,h,b|image::save_buffer(std::path::Path::new(&dir).join("jsx-entities.png"),b,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
        }
    }

    #[test]
    fn native_rune_final_jsx_flow_copies_readable_text() {
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let credential=store.connect("flow-fixture","Reply",None).unwrap();
        let raw="ui; <Document><Section title='Comparison'><Markdown text='**Candidate passes.**'/></Section></Document>";
        let framed=crate::message_format::frame_jsx_flow(raw).unwrap();
        let mid=store.send_agent("flow-fixture",&credential.session_token,&framed,"flow-final").unwrap();
        let state=State::new(store,"render fixture".into());
        let mut rt=rune::Runtime::new(state,counted_view,(1120.,900.),rune::Env::new(true,1.));
        let board=rune::clipboard::memory();rt.use_clipboard(&board);
        settle(&mut rt);
        assert!(visible_text(&rt,"Candidate passes."));
        let key=format!("copy-reply-{mid}");
        let [x,y,w,h]=rt.elements().iter().find(|e|e.key.as_deref()==Some(key.as_str())).unwrap().rect;
        rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);rt.frame(0.016);
        assert_eq!(board.text().as_deref().map(String::as_str),Some("Comparison\n\nCandidate passes."));
    }

    #[test]
    fn native_rune_new_plain_reply_reveals_once_and_leaves_markdown_intact(){
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let credential=store.connect("reply-fixture","Reply",None).unwrap();
        let old=store.send_agent("reply-fixture",&credential.session_token,"Existing history stays complete.","old").unwrap();
        let state=State::new(store.clone(),"render fixture".into());
        let mut rt=rune::Runtime::new(state,counted_view,(1120.,900.),rune::Env::new(true,1.));
        settle(&mut rt);
        assert!(visible_text(&rt,"Existing history stays complete."));
        let progress=store.send_agent_kind("reply-fixture",&credential.session_token,
            "Checking which diagnostic fields are available.","progress","intermediate").unwrap();
        let fresh=store.send_agent("reply-fixture",&credential.session_token,"A newly delivered plain reply.","new").unwrap();
        let markdown=store.send_agent("reply-fixture",&credential.session_token,"**Structured Markdown**","md").unwrap();
        // Freeze the reveal clock while exercising pointer hit-testing at the first state.
        let start=std::time::Instant::now()+Duration::from_secs(60);
        rt.update(|st,_|{st.refresh();st.begin_reply_reveals(old,markdown,start);});
        settle(&mut rt);
        let key=format!("reply-reveal-{fresh}");
        assert!(visible_text(&rt,"Checking")||rt.state.reply_reveals.contains_key(&progress));
        assert!(rt.elements().iter().all(|e|e.key.as_deref()!=Some(format!("copy-reply-{progress}").as_str())));

        assert!(rt.elements().iter().any(|e|e.key.as_deref()==Some(key.as_str())&&e.text.as_deref()==Some("A")));
        assert!(visible_text(&rt,"Structured Markdown"));
        let board=rune::clipboard::memory();
        rt.use_clipboard(&board);
        let button=format!("copy-reply-{fresh}");
        let [x,y,w,h]=rt.elements().iter().find(|e|!e.exiting&&e.key.as_deref()==Some(button.as_str())).unwrap().rect;
        rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);rt.frame(0.016);
        assert_eq!(board.text().as_deref().map(String::as_str),Some("A newly delivered plain reply."),"copy during reveal must preserve full original");
        assert!(rt.elements().iter().any(|e|e.key.as_deref()==Some(key.as_str())&&e.text.as_deref()==Some("A")));
        use rune::render::{Gpu,OFFSCREEN_FORMAT,Offscreen,Renderer};
        let gpu=std::env::var_os("AGENT_CHAT_REPLY_REVEAL_PNG").map(|_|Gpu::test_headless().expect("offscreen Rune GPU"));
        let mut renderer=gpu.as_ref().map(|g|Renderer::new(&g.device,OFFSCREEN_FORMAT));
        let target=gpu.as_ref().map(|g|Offscreen::new(&g.device,1120,900));
        let mut capture=|rt:&mut rune::Runtime<State>,file:&'static str|{
            let (Some(gpu),Some(renderer),Some(target))=(gpu.as_ref(),renderer.as_mut(),target.as_ref()) else{return;};
            for _ in 0..28{
                rt.frame(0.016);
                renderer.render_runtime_to_offscreen(&gpu.device,&gpu.queue,target,rt);
            }
            rt.update(|_,tx|tx.capture_frame(move |_:&mut State,result,_|{
                let frame=result.unwrap();
                image::save_buffer(file,&frame.rgba,frame.width,frame.height,image::ColorType::Rgba8).unwrap();
            }));
            rt.frame(0.016);
            renderer.render_runtime_to_offscreen(&gpu.device,&gpu.queue,target,rt);
            rt.frame(0.016);
        };
        rt.state.reply_reveals.get_mut(&fresh).unwrap().advance(start+Duration::from_millis(100),true);
        capture(&mut rt,"target/agent-chat-reveal-start.png");
        assert!(!rt.state.reply_reveals.contains_key(&old));
        assert!(!rt.state.reply_reveals.contains_key(&markdown));
        rt.state.reply_reveals.get_mut(&fresh).unwrap().advance(start+Duration::from_millis(240),true);
        rt.frame(0.016);
        assert!(visible_text(&rt,"A newly delivered plain reply."));
        capture(&mut rt,"target/agent-chat-reveal-end.png");
        settle(&mut rt);
        for (mid,full) in [(old,"Existing history stays complete."),(fresh,"A newly delivered plain reply."),(markdown,"**Structured Markdown**")]{
            let button=format!("copy-reply-{mid}");
            let entry=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(button.as_str())).expect("reply copy button");
            assert_eq!(entry.role,"button");
            assert!(entry.focusable);
            let [x,y,w,h]=entry.rect;
            assert!(y>=0.&&y+h<=900.,"copy target {mid}: {:?}",entry.rect);
            rt.pointer_down(x+w/2.,y+h/2.);
            rt.pointer_up(x+w/2.,y+h/2.);
            rt.frame(0.016);
            assert_eq!(board.text().as_deref().map(String::as_str),Some(full),"copy button {mid} at {:?}",entry.rect);
        }

        rt.update(|st,_|st.set_ui_language(UiLanguage::Russian));
        settle(&mut rt);
        assert!(visible_text(&rt,"Скопировать"));
        capture(&mut rt,"target/agent-chat-reply-copy.png");
        rt.update(|st,_|{st.reply_reveals.clear();st.refresh();st.begin_reply_reveals(markdown,markdown,start);});
        settle(&mut rt);
        assert!(rt.state.reply_reveals.is_empty());
        assert!(visible_text(&rt,"A newly delivered plain reply."));
        let unicode="👩🏽‍💻".repeat(1200);
        let mut long=ReplyReveal::new(&unicode,start);
        assert!(long.boundaries.len()<=96);
        assert!(!long.advance(start+Duration::from_millis(240),true));
        assert_eq!(long.live.get().as_ref(),unicode);
    }
    fn compose_fixture()->(State,i64){
        let s=Store::open(std::path::Path::new(":memory:")).unwrap();
        let agent=s.connect("small-render-fixture","Render fixture",None).unwrap();
        let snippet=json!({"type":"tabs","var":"tab","tabs":[
            {"value":"notes","label":"Notes","children":[
                {"type":"markdown","text":"Render fixture prose.\n\n- Fast preview\n- Original retained"},
                {"type":"metrics","items":[{"label":"Fixture checks","value":12,"unit":"OK"}]}
            ]},
            {"value":"details","label":"Details","children":[
                {"type":"markdown","text":"Alternate tab content.\n\n~~~text\nfirst line\nsecond line\n~~~"}
            ]}
        ]});
        let mut inner=snippet;
        for i in 0..5{
            inner=if i%2==0 {json!({"type":"card","title":format!("Fixture layer {i}"),"children":[inner]})}
                else {json!({"type":"column","gap":5,"children":[inner]})};
        }
        let doc=json!({"type":"document","state":{"tab":"notes"},"children":[inner]});
        let message=s.send_agent("small-render-fixture",&agent.session_token,
            &format!("\x60\x60\x60agent-ui\n{doc}\n\x60\x60\x60"),"render-regression").unwrap();
        (State::new(s,"render fixture".into()),message)
    }
    fn exercise_composition()->rune::Runtime<State>{
        let (state,mid)=compose_fixture();
        let mut rt=rune::Runtime::new(state,counted_view,(1120.,900.),rune::Env::new(true,1.));
        settle(&mut rt);
        assert!(visible_text(&rt,"Render fixture prose."));
        assert!(visible_text(&rt,"Fixture checks"));
        assert!(!visible_text(&rt,"Alternate tab content."));
        let tab=rt.elements().into_iter()
            .find(|e|!e.exiting&&e.key.as_ref().is_some_and(|key|key.starts_with(&format!("v-{mid}-0-"))&&key.ends_with("-tab-1")))
            .expect("second native tab").rect;
        rt.pointer_down(tab[0]+tab[2]/2.,tab[1]+tab[3]/2.);
        rt.pointer_up(tab[0]+tab[2]/2.,tab[1]+tab[3]/2.);
        settle(&mut rt);
        assert!(visible_text(&rt,"Alternate tab content."));
        assert!(visible_text(&rt,"first line"));
        assert!(rt.portal_warnings().is_empty());
        rt
    }
    #[test]
    fn native_small_composition_fits_default_windows_stack_and_tabs_still_work() {
        // Model the standard Win32 stack reserve; never run the old build or
        // read the incident transcript. The fixture is a generic safe document.
        std::thread::Builder::new().name("ordinary-rune-document".into()).stack_size(1<<20)
            .spawn(||drop(exercise_composition())).unwrap().join().unwrap();
        if std::env::var_os("AGENT_CHAT_RENDER_REGRESSION_PNG").is_some(){
            use rune::render::{Gpu,OFFSCREEN_FORMAT,Offscreen,Renderer};
            let mut rt=exercise_composition();
            if let Some(gpu)=Gpu::test_headless(){
                let mut renderer=Renderer::new(&gpu.device,OFFSCREEN_FORMAT);
                let target=Offscreen::new(&gpu.device,1120,900);
                rt.update(|_,tx|tx.capture_frame(|_:&mut State,result,_|{
                    let frame=result.unwrap();
                    image::save_buffer("target/agent-chat-native-render-regression.png",
                        &frame.rgba,frame.width,frame.height,image::ColorType::Rgba8).unwrap();
                }));
                rt.frame(0.016);
                renderer.render_runtime_to_offscreen(&gpu.device,&gpu.queue,&target,&mut rt);
                rt.frame(0.016);
            }
        }
    }

    #[test]
    fn visible_tool_clock_repaints_without_recomposing_and_closed_rows_do_not_load_output() {
        use crate::local_tool::{Call,Operation};
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();
        store.connect("clock-fixture","Clock fixture",None).unwrap();
        let call=Call{operation:Operation::CodeMode{cell_id:"fixture".into(),code_bytes:26},
            root:"/fixture".into(),status:"running".into(),expires_at:u64::MAX,
            stdout:format!("{}\nLatest live marker", "earlier previews\n".repeat(1850)),
            stderr:String::new(),exit_code:None,elapsed_ms:Some(0),output:None,
            cancel_requested:false,trace:None,diagnostics:vec![]};
        let ids=store.fixture_history_tool_run("clock-fixture",&serde_json::to_string(&call).unwrap(),4);
        let gid=ids[0];let mid=ids[3];
        let mut s=State::new(store,"clock fixture".into());s.focused=false;

        let mut rt=rune::Runtime::new(s,counted_view,(1060.,810.),rune::Env::new(true,1.));
        settle(&mut rt);
        assert_eq!(rt.state.tool_viewport.live_details(),vec![mid]);
        assert!(rt.state.history.rows.iter().all(|m|!m.text.contains("Latest live marker")));
        let key=format!("tool-clock-{gid}-{mid}-true");
        let text=|rt:&rune::Runtime<State>|rt.elements().into_iter()
            .find(|e|!e.exiting&&e.key.as_deref()==Some(key.as_str())).unwrap().text;
        let initial=text(&rt);
        let generation=VIEW_CALLS.get();
        let now=Instant::now()+Duration::from_secs(2);
        // A timer-only wake cannot run any Store method. Rune's retained
        // LiveText channel must change the glyphs without entering view().
        assert!(!rt.update_if(move|s,tx|{
            assert!(s.tool_viewport.tick(now,true).is_some());
            tx.live_only();
            false
        }));
        settle(&mut rt);
        assert_ne!(text(&rt),initial);
        assert_eq!(VIEW_CALLS.get(),generation);
        assert!(rt.state.history.rows.iter().all(|m|!m.text.contains("Latest live marker")));
        let header=format!("tool-group-header-{gid}");
        let e=rt.elements().into_iter().find(|e|e.key.as_deref()==Some(header.as_str())).unwrap();
        rt.pointer_down(e.rect[0]+16.,e.rect[1]+12.);rt.pointer_up(e.rect[0]+16.,e.rect[1]+12.);
        settle(&mut rt);
        assert!(rt.state.expanded_tool_groups.contains(&gid));
        assert_eq!(rt.state.tool_viewport.live_details(),vec![ids[3],ids[2]]);
        rt.update(|s,tx|{s.refresh_from_poll(tx);});
        settle(&mut rt);
        assert!(rt.state.history.rows.iter().all(|m|!m.text.contains("Latest live marker")));
        assert!(!visible_text(&rt,"Latest live marker"));
        let row=format!("tool-line-{mid}");
        let e=rt.elements().into_iter().find(|e|e.key.as_deref()==Some(row.as_str())).unwrap();
        rt.pointer_down(e.rect[0]+16.,e.rect[1]+12.);rt.pointer_up(e.rect[0]+16.,e.rect[1]+12.);
        settle(&mut rt);
        assert!(rt.state.history.rows.iter().any(|m|m.id==mid&&m.text.contains("Latest live marker")));
    }
}

#[cfg(test)]
mod owner_card_tests {
    use super::*;

    #[test]
    fn compact_user_text_does_not_replace_markup_or_links() {
        assert!(plain_user_text("Continue with the current architecture."));
        assert!(plain_user_text("Продолжи пожалуйста"));
        for text in ["**bold**", "`src/main.rs`", "See src/main.rs", "a\nb", "$x^2$", "[link](https://example.com)", "- item", "# heading"] { assert!(!plain_user_text(text), "{text}"); }
    }
    #[test]
    fn multilingual_receipt_footer_stays_below_body_and_inside_narrow_bubble() {
        fn view(state:&(Message,UiLanguage),_:&mut rune::Cx<(Message,UiLanguage)>)->El {
            let _language=i18n::enter(state.1);
            let m=&state.0;
            row().w_full().justify_end().child(user_message_bubble(
                m,l(&m.text,14.,400.,INK).min_w(0.).wrap_anywhere().selectable(true),plain_user_text(&m.text)
            ))
        }
        let texts=[
            (UiLanguage::English,"Narrow windows must keep message text and delivery status separate.\nHere is a second line."),
            (UiLanguage::Russian,"Даже длинное русское сообщение должно помещаться в узком окне.\nЭто вторая строка, а статус доставки должен оставаться под текстом."),
            (UiLanguage::Russian,"Длинноеоднословона русском не выталкивает время и отметку о прочтении за края пузыря."),
        ];
        for (locale,text) in texts {
            for (read,delivered) in [(false,false),(false,true),(true,true)] {
                for width in [140.,215.,350.] {
                    let m=Message{reply_to:None,id:1,role:"user".into(),text:text.into(),read,delivered,signature_check:None,
                        kind:"final".into(),sent_at_local:Some("2026-12-09 19:42".into()),image:None,
                        attachments:vec![],question_answer:None,origin:None,document:None};
                    let mut rt=rune::Runtime::new((m,locale),view,(width,370.),rune::Env::new(true,1.));
                    rt.frame(0.);
                    let elements=rt.elements();
                    let rect=|key:&str|elements.iter().find(|e|e.key.as_deref()==Some(key)).unwrap().rect;
                    let bubble=rect("outgoing-message-bubble");
                    let body=rect("outgoing-message-body");
                    let footer=rect("message-receipt-footer");
                    assert!(bubble[0]>=-0.5&&bubble[0]+bubble[2]<=width+0.5,
                        "the entire bubble must fit in viewport {width}: {bubble:?}");
                    assert!(body[0]>=bubble[0]-0.5&&body[0]+body[2]<=bubble[0]+bubble[2]+0.5,
                        "the body escaped its bubble {bubble:?}: {body:?}");
                    let time=rect("message-time");let status=rect("message-receipt");
                    let label=rect("message-receipt-label");
                    assert!(footer[1]>=body[1]+body[3]-0.5,"footer overlaps body: {footer:?}, {body:?}");
                    assert!(time[0]+time[2]<=status[0]+0.5,"time overlaps status: {time:?}, {status:?}");
                    assert!(time[1]<status[1]+status[3]&&status[1]<time[1]+time[3]);
                    for item in [time,status,label] {
                        assert!(item[2]>0.&&item[0]>=bubble[0]-0.5&&item[0]+item[2]<=bubble[0]+bubble[2]+0.5
                            &&item[0]+item[2]<=width+0.5,"metadata escaped narrow {width}: {item:?}; {bubble:?}");
                    }
                    let received=elements.iter().find(|e|e.key.as_deref()==Some("message-receipt")).unwrap();
                    let _language=i18n::enter(locale);
                    assert_eq!(received.label.as_deref(),Some(tr(if read||delivered{"Read"}else{"Not delivered"})));
                }
            }
        }
    }

    #[test]
    fn signature_receipt_replaces_the_read_state_in_one_native_ru_en_row() {
        let view=|(m,locale):&(Message,UiLanguage),_:&mut rune::Cx<_>| {
            let _language=i18n::enter(*locale);
            user_message_bubble(m,l("Fixture",14.,400.,INK),false)
        };
        for locale in [UiLanguage::English,UiLanguage::Russian] {
            let mut original=None;
            for (state,en,ru) in [
                (None,"Read","Прочитано"),
                (Some("checking"),"Checking signature","Проверяется"),
                (Some("verified"),"Verified","Проверено"),
                (Some("unsigned"),"Not verified","Не проверено"),
                (Some("failed"),"Not verified","Не проверено"),
                (Some("unavailable"),"Not verified","Не проверено"),
                (Some("superseded"),"Superseded","Заменено"),
            ] {
                let label=if locale==UiLanguage::Russian{ru}else{en};
                let m=Message{reply_to:None,id:1,role:"user".into(),text:"Fixture".into(),read:false,delivered:true,
                    signature_check:state.map(str::to_owned),kind:"final".into(),sent_at_local:Some("2026-12-19 10:00".into()),image:None,
                    attachments:vec![],question_answer:None,origin:None,document:None};
                let mut rt=rune::Runtime::new((m,locale),view,(215.,250.),rune::Env::new(true,1.));
                rt.frame(0.);
                let elements=rt.elements();
                let statuses:Vec<_>=elements.iter().filter(|e|e.key.as_deref()==Some("message-receipt")).collect();
                assert_eq!(statuses.len(),1);
                let status=statuses[0];
                assert_eq!(status.label.as_deref(),Some(label));
                let rect=|key|elements.iter().find(|e|e.key.as_deref()==Some(key)).unwrap().rect;
                let time=rect("message-time");let footer=rect("message-receipt-footer");
                let bubble=rect("outgoing-message-bubble");
                assert!((time[1]+time[3]/2.-status.rect[1]-8.).abs()<=0.5);
                let geometry=(footer[1],footer[3],time[1],bubble[3]);
                assert_eq!(*original.get_or_insert(geometry),geometry,"status changed the bubble height or moved the time to another line");
                assert_eq!(elements.iter().any(|e|e.key.as_deref()==Some("signature-check-sweep")),state==Some("checking"));
            }
        }
        if let Some(path)=std::env::var_os("AGENT_CHAT_SIGNATURE_PREVIEW") {
            let mut rt=rune::Runtime::new((),|_,_:&mut rune::Cx<()>| {
                let _locale=i18n::enter(UiLanguage::Russian);
                let fixture=|id,state|Message{reply_to:None,id,role:"user".into(),text:"Fixture".into(),read:false,delivered:true,
                    signature_check:state,kind:"final".into(),sent_at_local:Some("2026-12-19 10:00".into()),
                    image:None,attachments:vec![],question_answer:None,origin:None,document:None};
                col().key("signature-preview").w_full().h_full().padding(16.).gap(8.).fill(c(BG))
                    .children([None,Some("checking"),Some("verified"),Some("failed"),Some("superseded")].into_iter().enumerate().map(|(i,state)|
                        user_message_bubble(&fixture(i as i64+1,state.map(str::to_owned)),l("Тестовое сообщение",14.,400.,INK),false)
                            .key(format!("signature-sample-{i}"))))
            },(430.,340.),rune::Env::new(true,1.));
            rt.frame(0.);
            rt.frame(0.20);
            let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
            painter.capture_subtree(&mut rt,"signature-preview").unwrap().with_rgba(|w,h,bytes|
                image::save_buffer(path,bytes,w as u32,h as u32,image::ColorType::Rgba8).unwrap()).unwrap();
        }
    }
    #[test]
    fn native_chat_artifacts_drop_preview_and_reopen() {
        let dir=std::env::current_dir().unwrap().join("target").join(format!("artifact-ui-{}",uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let png_path=dir.join("result.png");
        let md_path=dir.join("notes.md");
        let txt_path=dir.join("log.txt");
        let opaque_path=dir.join("data.bin");
        let opaque_bytes=b"\x00\xffhidden-binary-fixture";
        let mut png=std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(40,24,image::Rgba([0,217,129,255])))
            .write_to(&mut png,image::ImageFormat::Png).unwrap();
        std::fs::write(&png_path,png.get_ref()).unwrap();
        std::fs::write(&md_path,b"# Artifact test\n\nMarkdown snapshot.\n").unwrap();
        std::fs::write(&txt_path,b"Plain TXT snapshot.\n").unwrap();
        std::fs::write(&opaque_path,opaque_bytes).unwrap();
        let db=dir.join("artifact-test.sqlite");
        let store=Store::open_with_desktop(&db,true).unwrap();
        let chat=store.create_pool_chat("Artifact fixture",true).unwrap();
        let foreign=store.create_pool_chat("Other fixture",false).unwrap();
        let run=uuid::Uuid::new_v4().to_string();
        store.queue_pool_launch(&run,Some(&chat),None,"gpt-6.2-sol","worker",20).unwrap();
        let handoff=store.pool_handoff(&run).unwrap();
        let invitation=handoff["invitation"].as_str().unwrap();
        store.ack_pool_launch(&run,invitation,true).unwrap();
        let worker=store.connect_pool_runtime_fixture(&run,invitation).unwrap();

        let click=|rt:&mut rune::Runtime<State>,key:&str|{
            let e=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap_or_else(||panic!("Missing UI key: {key}"));
            let [x,y,w,h]=e.rect;rt.pointer_move(x+w/2.,y+h/2.);
            rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);
            rt.settle_all();rt.frame(0.016);
        };
        let mut rt=rune::Runtime::new(State::new(store.clone(),"fixture".into()),view,(1100.,740.),rune::Env::new(true,1.));
        rt.update(|s,_|s.select(chat.clone()));
        rt.frame(0.016);
        let composer=rt.elements().into_iter().find(|e|e.key.as_deref()==Some("composer-frame")).unwrap().rect;
        rt.drop_files(vec![png_path.clone(),md_path.clone(),txt_path.clone(),opaque_path.clone()],Some((composer[0]+4.,composer[1]+4.)));
        let deadline=std::time::Instant::now()+Duration::from_secs(8);
        while rt.state.artifacts.draft(&chat).is_empty() {
            rt.update(|s,_|{s.poll_artifact_import();});rt.frame(0.016);
            assert!(std::time::Instant::now()<deadline,"Artifact drop did not stage files: {}",rt.state.error);
            std::thread::sleep(Duration::from_millis(6));
        }
        assert_eq!(rt.state.artifacts.draft(&chat).len(),4);
        assert!(rt.state.draft_attachments.is_empty(),"artifact references are not workspace path grants");
        assert!(store.list_chat_artifacts(&chat).unwrap().is_empty(),"drafts must not publish");
        rt.update(|s,_|{s.draft.replace_text("Persist these snapshots.");s.send();});
        let entries=store.list_chat_artifacts(&chat).unwrap();
        assert_eq!(entries.len(),4,"{}",rt.state.error);
        assert!(entries.iter().all(|e|e.message_id.is_some()));
        let id=entries.iter().find(|e|e.mime=="image/png").unwrap().id.clone();
        let opaque_id=entries.iter().find(|e|e.name=="data.bin").unwrap().id.clone();
        let assignment=worker.assignment.as_ref().unwrap();
        store.managed_inbox(&run,&worker.runtime_token,&assignment.id).unwrap();
        let owner=entries[0].message_id.unwrap();
        store.ack_managed_message(&run,&worker.runtime_token,&assignment.id,owner).unwrap();
        let doc=crate::store::DocumentPayload{name:"report.md".into(),markdown:"# Exact report\r\n\r\nТест.\r\n".into()};
        store.send_pool_composed_bound(&run,&worker.runtime_token,&assignment.id,
            "Report with existing attachment","docs-only","intermediate",Some(&doc),None).unwrap();
        let projected=store.list_chat_artifacts(&chat).unwrap().into_iter().find(|a|a.name=="report.md").unwrap();
        // Same name and digest through the explicit publish route do not create
        // another visible row. Preserve this separately published ID.
        let duplicate=store.publish_managed_artifact(&run,&worker.runtime_token,&assignment.id,
            "duplicate.md",b"# Duplicate fixture\n".to_vec()).unwrap();
        let also_delivered=crate::store::DocumentPayload{name:"duplicate.md".into(),markdown:"# Duplicate fixture\n".into()};
        store.send_pool_composed_bound(&run,&worker.runtime_token,&assignment.id,
            "Same file attached to another reply","docs-duplicate","intermediate",Some(&also_delivered),None).unwrap();
        let target=store.image_target(&chat).unwrap();
        let persisted=crate::attachments::decode("clipboard.png",png.get_ref().clone()).unwrap();
        let image_mid=store.send_user_composed_to(&chat,Some(&assignment.id),"Clipboard fixture",
            &[],Some((&target,&persisted))).unwrap();
        let image_id=format!("message-image:{image_mid}");
        let dup_image=crate::attachments::decode("result.png",png.get_ref().clone()).unwrap();
        store.send_user_composed_to(&chat,Some(&assignment.id),"Duplicate native image",
            &[],Some((&target,&dup_image))).unwrap();
        drop(rt);drop(store);

        let store=Store::open_with_desktop(&db,true).unwrap();
        let reopened=store.list_chat_artifacts(&chat).unwrap();
        assert!(reopened.iter().any(|a|a.id==projected.id));
        assert_eq!(store.chat_artifact_blob(&chat,&projected.id).unwrap().1,doc.markdown.as_bytes());
        assert!(store.chat_artifact_blob(&foreign,&projected.id).is_err());
        assert_eq!(reopened.iter().filter(|a|a.name=="duplicate.md").count(),1);
        assert!(reopened.iter().any(|a|a.id==duplicate.id));
        assert_eq!(reopened.iter().filter(|a|a.name=="result.png").count(),1);
        assert!(reopened.iter().any(|a|a.id==image_id));
        let native_export=dir.join("native-export.png");
        let (_,native_bytes)=store.chat_artifact_blob(&chat,&image_id).unwrap();
        assert_eq!(native_bytes,*png.get_ref());
        store.export_chat_artifact(&chat,&image_id,&native_export).unwrap();
        assert_eq!(&std::fs::read(&native_export).unwrap(),png.get_ref());
        std::fs::remove_file(native_export).unwrap();
        assert!(store.chat_artifact_blob(&foreign,&image_id).is_err());
        assert_eq!(&store.chat_artifact_blob(&chat,&id).unwrap().1,png.get_ref());
        assert!(store.chat_artifact_blob(&foreign,&id).is_err());
        let (opaque,bytes)=store.chat_artifact_blob(&chat,&opaque_id).unwrap();
        assert_eq!(opaque.kind,crate::store::ArtifactKind::Opaque);
        assert_eq!(bytes,opaque_bytes);
        let binary_export=dir.join("export-data.bin");
        store.export_chat_artifact(&chat,&opaque_id,&binary_export).unwrap();
        assert_eq!(std::fs::read(&binary_export).unwrap(),opaque_bytes);
        std::fs::remove_file(binary_export).unwrap();
        assert!(store.chat_artifact_blob(&foreign,&opaque_id).is_err());
        for (name,expected) in [("notes.md",b"# Artifact test\n\nMarkdown snapshot.\n".as_slice()),("log.txt",b"Plain TXT snapshot.\n".as_slice())] {
            let id=&entries.iter().find(|e|e.name==name).unwrap().id;
            let (_,original)=store.chat_artifact_blob(&chat,id).unwrap();
            let export=dir.join(format!("export-{name}"));
            assert_eq!(original,expected);
            store.export_chat_artifact(&chat,id,&export).unwrap();
            assert_eq!(std::fs::read(&export).unwrap(),expected);
            assert!(store.export_chat_artifact(&chat,id,&export).is_err());
            assert_eq!(std::fs::read(&export).unwrap(),expected);
            std::fs::remove_file(export).unwrap();
        }
        let mut rt=rune::Runtime::new(State::new(store.clone(),"fixture".into()),view,(1100.,740.),rune::Env::new(true,1.));
        rt.update(|s,_|{s.language=UiLanguage::Russian;s.select(chat.clone());});
        rt.frame(0.016);
        let trigger=rt.elements().into_iter().find(|e|e.key.as_deref()==Some("chat-artifacts")).unwrap();
        assert!(trigger.rect[2]<=36.,"artifact trigger must be an icon, not a text button");
        let capture=|rt:&mut rune::Runtime<State>,name:&str|{
            let Some(dir)=std::env::var_os("AGENT_CHAT_ARTIFACT_CAPTURE_DIR") else{return};
            let dir=std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
            painter.capture_subtree(rt,"kit-root").unwrap().with_rgba(|w,h,rgba|
                image::save_buffer(dir.join(name),rgba,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
        };
        let settle_overlay=|rt:&mut rune::Runtime<State>|{
            for _ in 0..50{rt.frame(0.025);}
            rt.settle_all();rt.frame(0.025);
        };
        let closed_list=|rt:&mut rune::Runtime<State>|{
            settle_overlay(rt);
            let key=rune_kit::headless::content_key("chat-artifact-browser");
            assert!(!rt.elements().iter().any(|e|e.key.as_deref()==Some(key.as_str())),"artifact list must be absent, even as an exiting overlay");
        };
        click(&mut rt,"chat-artifacts");
        settle_overlay(&mut rt);
        capture(&mut rt,"artifact-list.png");
        click(&mut rt,&format!("artifact-actions-row-{opaque_id}-trigger"));
        click(&mut rt,&format!("artifact-actions-row-{opaque_id}-open"));
        let deadline=std::time::Instant::now()+Duration::from_secs(8);
        let requests=loop{
            rt.update(|s,tx|{s.poll_artifact_io(tx);});rt.frame(0.016);
            let requests=rt.take_path_requests();
            if !requests.is_empty(){break requests;}
            assert!(std::time::Instant::now()<deadline,"Artifact reveal worker did not finish: {}",rt.state.error);
            std::thread::sleep(Duration::from_millis(6));
        };
        assert_eq!(requests.len(),1,"Open file must queue exactly one Explorer reveal");
        assert_eq!(requests[0].action,rune::PathAction::Reveal);
        assert_eq!(std::fs::read(&requests[0].path).unwrap(),opaque_bytes);
        assert_eq!(requests[0].path,crate::project_context::canonical_existing(&opaque_path).unwrap(),"Explorer must reveal original file, not a stored copy");
        if !rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some(&format!("preview-artifact-{opaque_id}"))){
            click(&mut rt,"chat-artifacts");
        }
        click(&mut rt,&format!("preview-artifact-{opaque_id}"));
        assert!(rt.elements().iter().any(|e|e.key.as_deref()==Some("artifact-opaque-preview")));
        assert!(!rt.elements().iter().any(|e|e.text.as_deref().is_some_and(|t|t.contains("hidden-binary-fixture"))));
        assert!(artifacts::preview_tab_open(&rt.state,&opaque_id));
        assert!(!rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some("save-preview-artifact")));
        click(&mut rt,"chat-artifacts");
        rt.update(|_,tx|tx.scroll_into_view(format!("preview-artifact-{}",projected.id)));rt.settle_all();rt.frame(0.016);
        click(&mut rt,&format!("preview-artifact-{}",projected.id));
        assert!(artifacts::preview_tab_open(&rt.state,&opaque_id));
        assert!(artifacts::preview_tab_open(&rt.state,&projected.id));
        assert!(rt.elements().iter().any(|e|e.text.as_deref().is_some_and(|t|t.contains("Exact report"))));
        closed_list(&mut rt);
        let visible=rt.elements();
        assert!(visible.iter().any(|e|e.text.as_deref()==Some("Persist these snapshots.")));
        assert!(!visible.iter().any(|e|e.text.as_deref().is_some_and(|t|t.contains("sha256")||t.contains("agent-chat-artifacts"))));
        capture(&mut rt,"artifact-text.png");
        // Opening another artifact starts at the library; the previous
        // preview stays in the shared dock until the user picks a new file.
        click(&mut rt,"chat-artifacts");
        rt.update(|_,tx|tx.scroll_into_view(format!("preview-artifact-{image_id}")));rt.settle_all();rt.frame(0.016);
        click(&mut rt,&format!("preview-artifact-{image_id}"));
        assert!(artifacts::preview_tab_open(&rt.state,&opaque_id));
        assert!(artifacts::preview_tab_open(&rt.state,&projected.id));
        assert!(artifacts::preview_tab_open(&rt.state,&image_id));
        let deadline=std::time::Instant::now()+Duration::from_secs(8);
        while !rt.elements().iter().any(|e|e.key.as_deref()==Some("artifact-image-preview")) {
            rt.update(|_,_|{});
            rt.frame(0.016);
            assert!(std::time::Instant::now()<deadline,"PNG artifact did not reach native Rune preview: {}",rt.state.error);
            std::thread::sleep(Duration::from_millis(6));
        }
        rt.settle_all();rt.frame(0.20);
        closed_list(&mut rt);
        let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
        click(&mut rt,&format!("artifact-actions-preview-{image_id}-trigger"));
        assert!(rt.elements().iter().any(|e|e.key.as_deref()==Some(&format!("artifact-actions-preview-{image_id}-open"))));
        assert!(rt.elements().iter().any(|e|e.key.as_deref()==Some(&format!("artifact-actions-preview-{image_id}-download"))));
        capture(&mut rt,"artifact-preview-menu.png");
        rt.key(rune::KeyEvent{key:rune::Key::Escape,mods:Default::default()});
        settle_overlay(&mut rt);
        let menu_key=format!("artifact-actions-preview-{image_id}-download");
        assert!(!rt.elements().iter().any(|e|e.key.as_deref()==Some(menu_key.as_str())),"preview menu must be absent, even as an exiting overlay");
        assert!(artifacts::preview_open(&rt.state),"dismissing the menu must leave the dock preview");
        capture(&mut rt,"artifact-image.png");
        painter.capture_subtree(&mut rt,"chat-changes-panel").unwrap().with_rgba(|w,h,rgba|{
            if let Some(path)=std::env::var_os("AGENT_CHAT_ARTIFACT_UI_PNG") {
                image::save_buffer(path,rgba,w,h,image::ColorType::Rgba8).unwrap();
            }
            let witness=rgba.chunks_exact(4).filter(|p|p[1]>180&&p[0]<32&&p[2]>100).count();
            assert!(witness>100,"Expected green bitmap pixels, not placeholder; panel {w}×{h}, witness={witness}");
        }).unwrap();
        let report_tab=format!("t-artifact-{}",projected.id);
        let image_tab=format!("t-artifact-{image_id}");
        let opaque_tab=format!("t-artifact-{opaque_id}");
        for key in [&report_tab,&image_tab,&opaque_tab]{
            assert!(rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some(key.as_str())),"Retained document tab {key}");
        }
        click(&mut rt,&report_tab);
        settle_overlay(&mut rt);
        assert!(rt.elements().iter().any(|e|e.text.as_deref().is_some_and(|t|t.contains("Exact report"))));
        click(&mut rt,&opaque_tab);
        settle_overlay(&mut rt);
        assert!(rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some("artifact-opaque-preview")));
        assert!(artifacts::preview_tab_open(&rt.state,&image_id));
        rt.update(|s,_|s.select(foreign.clone()));
        rt.frame(0.016);
        assert!(!artifacts::preview_open(&rt.state));
        assert!(!rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some("artifact-image-preview")));
        // The reference survives as history but is no longer readable after
        // removal/changes. It must not be silently replaced by stored bytes.
        std::fs::write(&txt_path,b"changed fixture").unwrap();
        let text_id=&entries.iter().find(|e|e.name=="log.txt").unwrap().id;
        assert!(store.chat_artifact_blob(&chat,text_id).is_err());
        for path in [&png_path,&md_path,&txt_path,&opaque_path]{std::fs::remove_file(path).unwrap();}
        assert!(store.chat_artifact_blob(&chat,&opaque_id).is_err());
        assert!(store.chat_artifact_local_path(&chat,&opaque_id).is_err());

    }

    // Exercise the real Windows DROPFILES wire format and DragQueryFileW
    // without replacing the user's live system clipboard. Rune's native
    // CF_HDROP reader uses this same OS parser before producing file paths.
    #[cfg(windows)]
    fn decode_cf_hdrop_fixture(paths:&[std::path::PathBuf])->Vec<std::path::PathBuf>{
        use std::{ffi::{c_void,OsString},os::windows::ffi::{OsStrExt,OsStringExt}};
        #[link(name="kernel32")]
        unsafe extern "system"{
            fn GlobalAlloc(flags:u32,bytes:usize)->*mut c_void;
            fn GlobalLock(handle:*mut c_void)->*mut c_void;
            fn GlobalUnlock(handle:*mut c_void)->i32;
            fn GlobalFree(handle:*mut c_void)->*mut c_void;
        }
        #[link(name="shell32")]
        unsafe extern "system"{fn DragQueryFileW(hdrop:*mut c_void,index:u32,output:*mut u16,len:u32)->u32;}
        let mut bytes=vec![0u8;20];
        bytes[..4].copy_from_slice(&20u32.to_le_bytes());bytes[16..20].copy_from_slice(&1u32.to_le_bytes());
        for path in paths {for c in path.as_os_str().encode_wide().chain(std::iter::once(0)){bytes.extend_from_slice(&c.to_le_bytes());}}
        bytes.extend_from_slice(&0u16.to_le_bytes());
        struct Handle(*mut c_void);impl Drop for Handle{fn drop(&mut self){unsafe{GlobalFree(self.0);}}}
        let handle=Handle(unsafe{GlobalAlloc(0x0002,bytes.len())});assert!(!handle.0.is_null());
        let target=unsafe{GlobalLock(handle.0)};assert!(!target.is_null());
        unsafe{std::ptr::copy_nonoverlapping(bytes.as_ptr(),target.cast::<u8>(),bytes.len());GlobalUnlock(handle.0);}
        let count=unsafe{DragQueryFileW(handle.0,u32::MAX,std::ptr::null_mut(),0)};
        assert_eq!(count as usize,paths.len());
        (0..count).map(|i|{
            let len=unsafe{DragQueryFileW(handle.0,i,std::ptr::null_mut(),0)};
            let mut wide=vec![0u16;len as usize+1];
            assert_eq!(unsafe{DragQueryFileW(handle.0,i,wide.as_mut_ptr(),len+1)},len);
            std::path::PathBuf::from(OsString::from_wide(&wide[..len as usize]))
        }).collect()
    }
    #[cfg(not(windows))]
    fn decode_cf_hdrop_fixture(paths:&[std::path::PathBuf])->Vec<std::path::PathBuf>{paths.to_vec()}

    #[test]
    fn paste_routes_file_paths_and_image_without_sending_or_replacing_text(){
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let a=store.create_pool_chat("A",true).unwrap();
        let b=store.create_pool_chat("B",false).unwrap();
        let run=uuid::Uuid::new_v4().to_string();
        store.queue_pool_launch(&run,Some(&a),None,"gpt-6.2-sol","worker",20).unwrap();
        let handoff=store.pool_handoff(&run).unwrap();
        let invitation=handoff["invitation"].as_str().unwrap();
        store.ack_pool_launch(&run,invitation,true).unwrap();
        let worker=store.connect_pool_runtime_fixture(&run,invitation).unwrap();
        let assignment=worker.assignment.as_ref().unwrap().id.as_str();
        let mut s=State::new(store.clone(),"fixture".into());s.select(a.clone());s.draft.replace_text("draft");
        let fixture=crate::attachments::fixture();
        let path=std::env::current_dir().unwrap().join("target").join(format!("clipboard-{}.bin",uuid::Uuid::new_v4()));
        std::fs::write(&path,[0u8,31,255]).unwrap();
        let png_path=path.with_extension("png");
        let mut png=std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(8,8,image::Rgba([1,100,200,255])))
            .write_to(&mut png,image::ImageFormat::Png).unwrap();
        std::fs::write(&png_path,png.get_ref()).unwrap();
        let photo=rune::clipboard::ClipboardImage::from_png(fixture.bytes.clone()).unwrap();
        let wait=|s:&mut State|{
            let deadline=std::time::Instant::now()+Duration::from_secs(5);
            while !s.poll_artifact_import(){assert!(std::time::Instant::now()<deadline);std::thread::sleep(Duration::from_millis(5));}
        };
        assert!(!s.paste_attachment(&rune::ClipboardContent::new("ordinary text")));
        let files=decode_cf_hdrop_fixture(&[path.clone(),png_path.clone()]);assert_eq!(files,vec![path.clone(),png_path.clone()]);
        assert!(s.paste_attachment(&rune::ClipboardContent::new("file manager text").with_files(files).with_image(photo.clone())));
        wait(&mut s);
        assert!(s.draft_attachments.is_empty(),"file manager paste takes artifact references, not workspace path grants");
        assert_eq!(s.artifacts.draft(&a).len(),2);
        assert!(s.artifacts.draft(&a).iter().all(|a|a.is_reference()));
        assert!(s.paste_attachment(&rune::ClipboardContent::new("").with_image(photo)));
        s.select(b.clone());wait(&mut s);
        assert!(s.artifacts.draft(&b).is_empty());assert!(store.history(&a).unwrap().is_empty());
        s.select(a.clone());assert_eq!(s.draft.text,"draft");assert_eq!(s.artifacts.draft(&a).len(),3);
        assert_eq!(s.artifacts.draft(&a).iter().filter(|a|a.is_reference()).count(),2);
        // The user explicitly requests a path reference through the separate operation.
        s.append_file_paths(std::slice::from_ref(&path));
        s.send();assert!(s.artifacts.draft(&a).is_empty());assert!(s.draft_attachments.is_empty());
        let page=store.managed_inbox(&run,&worker.runtime_token,assignment).unwrap();
        let msg=&page[0];assert!(msg.text.starts_with("draft"));
        assert_eq!(msg.attachments,vec![path.to_str().unwrap()]);
        assert!(msg.image.is_none(),"clipboard must not write the retired image-specific route");
        assert_eq!(msg.artifacts.len(),3);
        let img=msg.artifacts.iter().find(|f| f.name=="Clipboard image.png").unwrap();
        let png_file=msg.artifacts.iter().find(|f|f.name==png_path.file_name().unwrap().to_str().unwrap()).unwrap();
        assert_eq!(store.chat_artifact_local_path(&a,&png_file.id).unwrap(),crate::project_context::canonical_existing(&png_path).unwrap());
        assert_eq!(store.chat_artifact_blob(&a,&png_file.id).unwrap().1,*png.get_ref());
        let opaque=msg.artifacts.iter().find(|f| f.mime=="application/octet-stream").unwrap();
        assert_eq!(store.chat_artifact_blob(&a,&img.id).unwrap().1,fixture.bytes);
        assert_eq!(store.chat_artifact_blob(&a,&opaque.id).unwrap().1,vec![0,31,255]);
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_file(&png_path).unwrap();
        assert!(store.chat_artifact_blob(&a,&opaque.id).is_err());
        assert!(store.chat_artifact_blob(&a,&png_file.id).is_err());
        assert_eq!(store.chat_artifact_blob(&a,&img.id).unwrap().1,fixture.bytes);
        assert!(store.history(&b).unwrap().is_empty());
    }
    #[test]
    fn harness_clipboard_routes_exact_image_through_ctrl_v_and_selected_item_button() {
        let s=Store::open(std::path::Path::new(":memory:")).unwrap();
        s.connect("a","A",None).unwrap();
        let image=crate::attachments::fixture();
        let photo=rune::clipboard::ClipboardImage::from_png(image.bytes.clone()).unwrap();
        let board=rune::clipboard::memory();
        let initial=rune::ClipboardContent::new("").with_image(photo.clone());
        board.set_content(initial);
        let mut rt=rune::Runtime::new(State::new(s.clone(),"https://example.test/mcp".into()),
            view,(1100.,740.),rune::Env::new(true,1.));
        rt.use_clipboard(&board);
        rt.update(|st,tx|{st.select("a".into());st.draft.replace_text("Keep the draft");tx.focus("composer-a",true);});
        rt.frame(0.016);
        let await_image=|rt:&mut rune::Runtime<State>|{
            let end=std::time::Instant::now()+Duration::from_secs(5);
            while rt.state.artifacts.draft("a").is_empty(){
                rt.update(|st,_|{st.poll_artifact_import();});rt.frame(0.016);
                assert!(std::time::Instant::now()<end,"clipboard image not attached");
                std::thread::sleep(Duration::from_millis(6));
            }
        };
        rt.key(rune::KeyEvent {key:rune::Key::Command('v'),mods:rune::Mods{cmd:true,ctrl:true,..Default::default()}});
        await_image(&mut rt);
        assert_eq!(rt.state.artifacts.draft("a")[0].size(),image.bytes.len());
        assert_eq!(rt.state.draft.text,"Keep the draft");
        assert!(s.history("a").unwrap().is_empty());

        // Simulate what the OS leaves as the current item after a user selection.
        // No OS clipboard/history access is made; never attach on focus alone.
        rt.update(|st,_|{st.artifacts.clear_draft("a");});
        rt.window_focus(false);
        board.set_content(rune::ClipboardContent::new("other format ignored").with_image(photo));
        rt.window_focus(true);
        rt.frame(0.016);
        assert!(rt.state.artifacts.draft("a").is_empty());
        let click=|rt:&mut rune::Runtime<State>,key:&str|{
            let e=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap();
            let [x,y,w,h]=e.rect;rt.pointer_move(x+w/2.,y+h/2.);
            rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);
            for _ in 0..24{rt.frame(0.016);}
        };
        click(&mut rt,"attach-files");
        click(&mut rt,"paste-clipboard-image");
        await_image(&mut rt);
        assert_eq!(rt.state.artifacts.draft("a")[0].size(),image.bytes.len());
        assert!(!rt.state.artifacts.draft("a")[0].is_reference());
        assert_eq!(rt.state.draft.text,"Keep the draft");
        assert!(s.history("a").unwrap().is_empty());
        // The same native Rune event path, but an OS-style clipboard file
        // list and its raster preview are both present. Prefer the file.
        let path=std::env::current_dir().unwrap().join("target").join(format!("clipboard-route-{}.png",uuid::Uuid::new_v4()));
        std::fs::write(&path,&image.bytes).unwrap();
        let form=rune::ClipboardContent::new("").with_files([path.clone()])
            .with_image(rune::clipboard::ClipboardImage::from_png(image.bytes.clone()).unwrap());
        board.set_content(form);
        rt.update(|st,tx|{st.artifacts.clear_draft("a");tx.focus("composer-a",true);});
        rt.key(rune::KeyEvent {key:rune::Key::Command('v'),mods:rune::Mods{cmd:true,ctrl:true,..Default::default()}});
        await_image(&mut rt);
        assert_eq!(rt.state.artifacts.draft("a").len(),1);
        assert!(rt.state.artifacts.draft("a")[0].is_reference());
        rt.update(|st,_|st.artifacts.clear_draft("a"));
        click(&mut rt,"attach-files");
        click(&mut rt,"paste-clipboard-image");
        await_image(&mut rt);
        assert_eq!(rt.state.artifacts.draft("a").len(),1);
        assert!(rt.state.artifacts.draft("a")[0].is_reference());
        rt.update(|st,_|st.artifacts.clear_draft("a"));
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn clipboard_raster_above_old_four_mib_cap_is_staged_as_owned_original(){
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();
        store.connect("large-image","Fixture",None).unwrap();
        let mut state=State::new(store,"fixture".into());
        state.select("large-image".into());
        let mut pixels=image::RgbaImage::new(1300,1300);
        let mut r=1u32;
        for px in pixels.pixels_mut(){
            r^=r<<13;r^=r>>17;r^=r<<5;
            *px=image::Rgba(r.to_le_bytes());
        }
        let mut encoded=std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(pixels).write_to(&mut encoded,image::ImageFormat::Png).unwrap();
        assert!(encoded.get_ref().len()>4*1024*1024);
        let len=encoded.get_ref().len();
        let photo=rune::clipboard::ClipboardImage::from_png(encoded.into_inner()).unwrap();
        assert!(state.paste_attachment(&rune::ClipboardContent::new("").with_image(photo)));
        let deadline=std::time::Instant::now()+Duration::from_secs(10);
        while !state.poll_artifact_import(){
            assert!(std::time::Instant::now()<deadline,"{}",state.error);
            std::thread::sleep(Duration::from_millis(6));
        }
        let drafts=state.artifacts.draft("large-image");
        assert_eq!(drafts.len(),1,"{}",state.error);
        assert_eq!(drafts[0].size(),len);
        let mid=state.store.send_user_to_recipient_with_artifacts("large-image",None,"Raster fixture",&[],None,drafts).unwrap();
        let meta=state.store.list_message_artifacts("large-image",mid).unwrap().pop().unwrap();
        assert_eq!(meta.storage,"owned");assert_eq!(meta.size,len);
        let object=state.store.chat_artifact_local_path("large-image",&meta.id).unwrap();
        assert_eq!(std::fs::metadata(object).unwrap().len(),len as u64);

        assert!(!drafts[0].is_reference());
    }

    #[test]
    fn file_paths_are_separate_and_preserve_unusual_names() {
        let root=std::env::temp_dir();
        let a=root.join("arbitrary archive.zip");let b=root.join("source with spaces.rs");
        let items=crate::store::merge_paths(&[],&[a.clone(),b.clone(),a.clone()]).unwrap();
        assert_eq!(items,vec![a.to_str().unwrap(),b.to_str().unwrap()]);
        assert!(crate::store::merge_paths(&items,&[std::path::PathBuf::from("relative")]).is_err());
    }
}

#[cfg(test)]
mod history_ui_tests {
    use super::*;
    use crate::{local_tool::{Call,Operation},tool_timeline};

    #[test]
    #[ignore = "explicit synthetic benchmark; outputs aggregate metrics only"]
    fn native_long_fence_replay() {
        use std::{time::Instant,fmt::Write};
        let token=char::from(96).to_string().repeat(3);
        let fixture:Vec<(String,String,bool)>={
            let mut t=format!("Fixture prose.\n\n{token}text\n");
            for i in 0..1275 {if i%3==0{let _=writeln!(t,"{i} The quick brown fox, кириллица; non-ASCII and normal wrapping, {i}.");}else{t.push('\n');}}
            t.push_str(&format!("{token}\n"));
            vec![("agent".into(),"Short neighbour.".into(),false),("user".into(),t,true),("agent".into(),"Another neighbour.".into(),false)]
        };
        assert_eq!(fixture.iter().filter(|x|x.2).count(),1);
        let stats=|xs:&mut Vec<f64>|{xs.sort_by(f64::total_cmp);[xs[xs.len()/2],xs[((xs.len() as f64*0.95).ceil() as usize).min(xs.len())-1]]};
        for plain in [false,true] {
            if plain&&std::env::var_os("AGENT_CHAT_FENCE_ORIGINAL_ONLY").is_some(){continue;}
            let (mut cold,mut expand,mut scroll,mut paint)=(Vec::new(),Vec::new(),Vec::new(),Vec::new());
            let mut counters=[0;4];let mut transitions=0;let mut frames=Vec::new();let mut expand_first=Vec::new();
            let repeat=std::env::var("AGENT_CHAT_FENCE_REPEATS").ok().and_then(|v|v.parse::<usize>().ok()).unwrap_or(9).clamp(3,30);
            for _ in 0..repeat {
                let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
                let fixture_credential=store.connect("fixture","Private replay",None).unwrap();
                let mut target=0;
                for (role,source,is_target) in &fixture {
                    if *is_target{
                        let transformed;
                        let source=if plain {transformed=source.lines().filter(|ln|!ln.trim_start().starts_with(&token)).collect::<Vec<_>>().join("\n");&transformed}else{source};
                        target=store.send_user("fixture",source).unwrap();
                    }else if role=="user"{store.send_user("fixture",source).unwrap();}
                    else if role=="agent"{store.send_agent("fixture",&fixture_credential.session_token,source,&uuid::Uuid::new_v4().to_string()).unwrap();}
                }
                let mut s=State::new(store,"probe".into());s.language=UiLanguage::Russian;
                let start=Instant::now();
                s.select("fixture".into());
                let mut rt=rune::Runtime::new(s,view,(1159.,760.),rune::Env::new(true,1.));
                rt.frame(0.016);rt.settle_all();rt.frame(0.016);
                cold.push(start.elapsed().as_secs_f64()*1000.);
                counters[0]=rt.elements().iter().filter(|e|e.key.as_deref().is_some_and(|k|k.starts_with("entry-"))).count();
                assert!(!rt.state.parsed.contains_key(&target));
                let key=format!("user-message-toggle-{target}");
                rt.update(|_,tx|tx.scroll_into_view(key.clone()));rt.settle_all();rt.frame(0.016);
                let [x,y,w,h]=rt.elements().iter().find(|e|e.key.as_deref()==Some(key.as_str())).expect("fold control").rect;
                let start=Instant::now();
                rt.pointer_move(x+w/2.,y+h/2.);rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);
                rt.frame(0.016);expand_first.push(start.elapsed().as_secs_f64()*1000.);
                rt.settle_all();rt.frame(0.016);expand.push(start.elapsed().as_secs_f64()*1000.);
                assert!(rt.state.expanded_user_messages.contains(&target));
                let es=rt.elements();
                counters[1]=es.len();
                counters[2]=es.iter().filter(|e|e.key.as_deref().is_some_and(|k|k.starts_with("code-line-"))).count();
                let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
                for i in 0..12 {
                    let start=Instant::now();
                    let before=rt.elements().iter().find(|e|e.key.as_deref()==Some("outgoing-message-body")).map(|e|e.rect[1]);
                    let frames_at=Instant::now();
                    rt.update(|s,tx|tx.scroll_to_instant(s.history_key(),0.,(96*(i%7)) as f32));rt.frame(0.016);
                    frames.push(frames_at.elapsed().as_secs_f64()*1000.);
                    scroll.push(start.elapsed().as_secs_f64()*1000.);
                    transitions+=usize::from(before!=rt.elements().iter().find(|e|e.key.as_deref()==Some("outgoing-message-body")).map(|e|e.rect[1]));
                    if i%3==0 {
                        let start=Instant::now();
                        let result=painter.capture_subtree(&mut rt,"chat-shell");
                        if result.is_ok(){paint.push(start.elapsed().as_secs_f64()*1000.);counters[3]+=1;}
                    }
                }
            }
            eprintln!("frames_without_inspection={:?} first_expand={:?}",stats(&mut frames),stats(&mut expand_first));
            eprintln!("mode={} cold={:?} expand={:?} scroll_with_probe={:?} cpu_raster={:?} counts={counters:?} scroll_changes={transitions}",if plain{"plain"}else{"fence"},stats(&mut cold),stats(&mut expand),stats(&mut scroll),if paint.is_empty(){[0.,0.]}else{stats(&mut paint)});
        }
    }

    #[test]
    fn native_windowed_user_message_keeps_disclosure_anchor_and_searches_unmounted_tail() {
        let db=std::env::current_dir().unwrap().join("target").join(format!("windowed-search-{}.sqlite",uuid::Uuid::new_v4()));
        let store=Store::open_with_desktop(&db,true).unwrap();
        store.connect("window","Window",None).unwrap();
        store.send_user("window","Before").unwrap();
        let body=(0..180).map(|i|format!("Paragraph **{i}**: Windowing does not change the stored source.\n\n"))
            .collect::<String>()+"WindowedTailWitness";
        let id=store.send_user("window",&body).unwrap();
        let mut s=State::new(store,"window".into());s.select("window".into());
        let mut rt=rune::Runtime::new(s,view,(1040.,740.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>| {rt.settle_all();rt.frame(0.016);};
        let rect=|rt:&rune::Runtime<State>,key:&str|rt.elements().into_iter()
            .find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap().rect;
        settle(&mut rt);
        let start=format!("user-message-start-{id}");
        let y=rect(&rt,&start)[1];
        let [x,y0,w,h]=rect(&rt,&format!("user-message-toggle-{id}"));
        let (x,y0)=(x+w/2.,y0+h/2.);
        rt.pointer_move(x,y0);rt.pointer_down(x,y0);rt.pointer_up(x,y0);settle(&mut rt);
        assert!(rt.state.expanded_user_messages.contains(&id));
        assert!(rect(&rt,"markdown-viewport")[3]>2000.);
        assert!((rect(&rt,&start)[1]-y).abs()<2.,"disclosure moved the visible anchor");
        assert!(!rt.elements().iter().any(|e|e.text.as_deref().is_some_and(|t|t.contains("WindowedTailWitness"))));
        rt.update(|s,tx|{s.history_search=true;s.search_input.replace_text("WindowedTailWitness");s.search_submit(tx);});
        wait_search(&mut rt);
        assert!(rt.state.search_results.iter().any(|h|h.id==id));
        rt.update(|s,tx|s.reveal_search_hit(id,tx));settle(&mut rt);
        assert!(rt.state.expanded_user_messages.contains(&id));
        // A windowed message can render several Markdown viewports. Which
        // segment mounts first depends on the scroll target, not text loss.
        let viewport=rt.state.history_key();
        assert!(rt.scroll_max_f64(&viewport).unwrap().1>2000.,"long message lost its scrollable extent");
        let body=rect(&rt,&start);
        let port=rect(&rt,&viewport);
        assert!(body[1]>=port[1]-1.&&body[1]<port[1]+port[3],"search must reveal the message start");
        rt.update(|s,tx|tx.scroll_to_bottom_instant(s.history_key()));settle(&mut rt);
        assert!(rt.elements().iter().any(|e|e.text.as_deref().is_some_and(|t|t.contains("WindowedTailWitness"))));
        drop(rt);std::fs::remove_file(db).unwrap();
    }

    #[test]
    fn native_numbered_fence_keeps_tail_and_exact_copy() {
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        store.connect("code","Code",None).unwrap();
        let data=(1..=1215).map(|i|format!("Line {i}: native wrapped UTF-8 test\n")).collect::<String>();
        let fence=char::from(96).to_string().repeat(3);
        let source=format!("Prose before the code.\n\n{fence}text\n{data}{fence}\n");
        let id=store.send_user("code",&source).unwrap();
        let mut s=State::new(store,"probe".into());s.select("code".into());
        let mut rt=rune::Runtime::new(s,view,(600.,810.),rune::Env::new(true,1.));
        let clipboard=rune::clipboard::memory();rt.use_clipboard(&clipboard);
        fn click(rt:&mut rune::Runtime<State>,r:[f32;4]) {
            let (x,y)=(r[0]+r[2]/2.,r[1]+r[3]/2.);
            rt.pointer_move(x,y);rt.pointer_down(x,y);rt.pointer_up(x,y);rt.settle_all();rt.frame(0.016);
        }
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        let toggle=format!("user-message-toggle-{id}");
        let r=rt.elements().iter().find(|e|e.key.as_deref()==Some(toggle.as_str())).unwrap().rect;
        click(&mut rt,r);
        let es=rt.elements();
        assert!(es.iter().any(|e|e.key.as_deref()==Some("gutter-numbers")&&e.text.as_deref().is_some_and(|t|t.lines().any(|l|l=="1215"))));
        let code=es.iter().find(|e|e.key.as_deref()==Some("code")&&e.text.as_deref().is_some_and(|t|t.contains("Line 1215:"))).unwrap();
        assert!(code.rect[3]>1215.*14.,"the tail must contribute to natural scroll height");
        assert!(!es.iter().any(|e|e.key.as_deref().is_some_and(|k|k.starts_with("code-line-"))));
        let r=es.iter().find(|e|e.text.as_deref()==Some("Copy")).unwrap().rect;
        click(&mut rt,r);
        assert!(clipboard.text().as_deref().is_some_and(|t|t==data.strip_suffix('\n').unwrap()));
    }

    #[test]
    fn native_long_user_message_is_lazy_copyable_and_search_reveals_it() {
        let db=std::env::current_dir().unwrap().join("target").join(format!("user-fold-{}.sqlite",uuid::Uuid::new_v4()));
        let store=Store::open_with_desktop(&db,true).unwrap();
        store.connect("fold","Fold fixture",None).unwrap();
        let short=store.send_user("fold","Short fixture message").unwrap();
        let whole=format!("**Длинное сообщение**\n\n{}\n\nTailWitnessQXZ",
            "Строка для проверки длинного текста 👩‍🔬\n".repeat(165));
        let snapshots=[
            crate::store::ArtifactDraft::new("diagram.png",crate::attachments::fixture().bytes).unwrap(),
            crate::store::ArtifactDraft::new("data.bin",vec![0,255,1,7]).unwrap(),
        ];
        let mid=store.send_user_composed_with_artifacts("fold",None,&whole,&[],None,&snapshots).unwrap();
        let medium=format!("**Длинное сообщение**\n\n{}\n\nЕсть ещё один абзац после превью.",
            "Строка для проверки длинного текста.\n\n".repeat(7));
        let medium_mid=store.send_user_composed_with_artifacts("fold",None,&medium,&[],None,&snapshots).unwrap();
        for i in 0..18 {store.send_user("fold",&format!("Later fixture {i}")).unwrap();}
        let mut s=State::new(store.clone(),"fixture".into());
        s.language=UiLanguage::Russian;
        s.select("fold".into());
        let narrow_fixture=std::env::var_os("AGENT_CHAT_USER_FOLD_NARROW").is_some();
        let viewport=if narrow_fixture{(420.,740.)}else{(1040.,740.)};
        let mut rt=rune::Runtime::new(s,view,viewport,rune::Env::new(true,1.));
        let clip=rune::clipboard::memory();rt.use_clipboard(&clip);
        let settle=|rt:&mut rune::Runtime<State>| {rt.settle_all();rt.frame(0.016);};
        let rect=|rt:&rune::Runtime<State>,key:&str|rt.elements().into_iter()
            .find(|e|!e.exiting&&e.key.as_deref()==Some(key)).map(|e|e.rect);
        let click=|rt:&mut rune::Runtime<State>,key:&str| {
            let [x,y,w,h]=rect(rt,key).unwrap_or_else(||panic!("missing {key}"));
            rt.pointer_move(x+w/2.,y+h/2.);
            rt.pointer_down(x+w/2.,y+h/2.);
            rt.pointer_up(x+w/2.,y+h/2.);
            settle(rt);
        };
        settle(&mut rt);
        rt.update(|s,tx|s.change_history(HistoryRequest::Around(mid),tx));settle(&mut rt);
        assert!(!rt.state.parsed.contains_key(&mid),"no full parse for a collapsed long message");
        assert!(rect(&rt,&format!("user-message-toggle-{short}")).is_none());
        assert!(rect(&rt,&format!("user-message-preview-{mid}")).is_some());
        assert!(!rt.elements().iter().any(|e|e.text.as_deref().is_some_and(|t|t.contains("TailWitnessQXZ"))));
        let attachments=store.list_message_artifacts("fold",mid).unwrap();
        assert_eq!(attachments.len(),2);
        let [a,b]=[0,1].map(|i|rect(&rt,&format!("message-artifact-{}",attachments[i].id)).unwrap());
        assert!((a[1]-b[1]).abs()<1.,"attachments must share a row when they fit");
        let bubble=rect(&rt,"outgoing-message-bubble").unwrap();
        let toggle=format!("user-message-toggle-{mid}");
        let disclosure=rect(&rt,&toggle).unwrap();
        let tagged=rt.elements();
        let scoped=format!("history-rows/entry-{mid}/");
        let collapsed_info=tagged.iter().find(|e|e.path.contains(&scoped)&&e.key.as_deref()==Some("message-receipt-metadata")).unwrap();
        let collapsed_button=tagged.iter().find(|e|e.key.as_deref()==Some(toggle.as_str())).unwrap();
        assert_eq!(collapsed_button.border_color,None);
        assert!(collapsed_button.accessible_name.is_some());
        assert!((disclosure[1]+disclosure[3]*0.5-collapsed_info.rect[1]-collapsed_info.rect[3]*0.5).abs()<1.);
        assert!(disclosure[0]+disclosure[2]<=collapsed_info.rect[0]);

        assert!(a[1]+a[3]<=disclosure[1]);
        let top=format!("user-message-start-{mid}");
        let start=rect(&rt,&top).unwrap();
        assert!(a[1]+a[3]<=start[1],"chips belong above the bubble");
        assert!((disclosure[0]+disclosure[2]/2.-(start[0]+start[2]/2.)).abs()<2.);
        assert!(bubble[2]>0.);
        if let Some(output)=std::env::var_os("AGENT_CHAT_USER_FOLD_CAPTURE") {
            let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
            painter.capture_subtree(&mut rt,"kit-root").unwrap().with_rgba(|w,h,bytes|
                image::save_buffer(output,bytes,w as u32,h as u32,image::ColorType::Rgba8).unwrap()).unwrap();
        }
        if narrow_fixture {
            rt.update(|s,tx|s.change_history(HistoryRequest::Around(medium_mid),tx));settle(&mut rt);
            let narrow_toggle=format!("user-message-toggle-{medium_mid}");
            click(&mut rt,&narrow_toggle);
            rt.update(|_,tx|tx.scroll_into_view(narrow_toggle.clone()));settle(&mut rt);
            let collapse=rect(&rt,&narrow_toggle).unwrap();
            let key=format!("history-rows/entry-{medium_mid}/");
            let metadata=rt.elements().into_iter().find(|e|e.path.contains(&key)&&e.key.as_deref()==Some("message-receipt-metadata")).unwrap().rect;
            assert!((collapse[1]+collapse[3]*0.5-metadata[1]-metadata[3]*0.5).abs()<1.);
            assert!(collapse[0]+collapse[2]<=metadata[0] && metadata[2]>85.);
            drop(rt);drop(store);std::fs::remove_file(db).unwrap();
            return;
        }
        let y=start[1];
        click(&mut rt,&format!("copy-user-message-{mid}"));
        assert_eq!(clip.text().as_deref().map(String::as_str),Some(whole.as_str()));
        click(&mut rt,&toggle);
        assert!(rt.state.parsed.contains_key(&mid));
        assert!(rt.elements().iter().any(|e|e.text.as_deref().is_some_and(|t|t.contains("TailWitnessQXZ"))));
        assert!((rect(&rt,&top).unwrap()[1]-y).abs()<2.,"expansion moved the visible start");
        rt.update(|_,tx|tx.scroll_into_view(toggle.clone()));settle(&mut rt);
        let collapse=rect(&rt,&toggle).unwrap();
        let key=format!("history-rows/entry-{mid}/");
        let metadata=rt.elements().into_iter().find(|e|e.path.contains(&key)&&e.key.as_deref()==Some("message-receipt-metadata")).unwrap().rect;
        assert!((collapse[1]+collapse[3]*0.5-metadata[1]-metadata[3]*0.5).abs()<1.);
        assert!(collapse[0]+collapse[2]<=metadata[0]);
        let expanded_button=rt.elements().into_iter().find(|e|e.key.as_deref()==Some(toggle.as_str())).unwrap();
        assert_eq!(expanded_button.border_color,None);
        assert!(expanded_button.accessible_name.is_some());
        assert!((collapse[2]-disclosure[2]).abs()<25. && collapse[3]>=24.);
        click(&mut rt,&toggle);
        assert!(!rt.state.parsed.contains_key(&mid));
        rt.update(|s,tx|{s.history_search=true;s.search_input.replace_text("TailWitnessQXZ");s.search_submit(tx);});
        wait_search(&mut rt);
        assert!(rt.state.search_results.iter().any(|h|h.id==mid));
        rt.update(|s,tx|s.reveal_search_hit(mid,tx));settle(&mut rt);
        assert!(rt.state.expanded_user_messages.contains(&mid));
        assert!(rt.state.parsed.contains_key(&mid));
        let stored=store.history("fold").unwrap().into_iter().find(|m|m.id==mid).unwrap().text;
        assert_eq!(artifacts::owner_display_text(&store,"fold",mid,&stored),whole);
        if let Some(output)=std::env::var_os("AGENT_CHAT_USER_EXPANDED_CAPTURE") {
            rt.update(|s,tx|{
                s.expanded_user_messages.remove(&mid);s.parsed.remove(&mid);
                s.change_history(HistoryRequest::Around(medium_mid),tx);
            });settle(&mut rt);
            click(&mut rt,&format!("user-message-toggle-{medium_mid}"));
            let button=format!("user-message-toggle-{medium_mid}");
            rt.update(|_,tx|tx.scroll_into_view(button.clone()));settle(&mut rt);
            let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
            painter.capture_subtree(&mut rt,"kit-root").unwrap().with_rgba(|w,h,bytes|
                image::save_buffer(output,bytes,w as u32,h as u32,image::ColorType::Rgba8).unwrap()).unwrap();
        }
        drop(rt);drop(store);
        let reopened=Store::open_with_desktop(&db,true).unwrap();
        let mut s=State::new(reopened,"reopened".into());
        s.select("fold".into());
        assert!(!s.expanded_user_messages.contains(&mid));
        assert!(!s.parsed.contains_key(&mid));
        drop(s);
        std::fs::remove_file(db).unwrap();
    }

    fn wait_search(rt:&mut rune::Runtime<State>){
        let deadline=std::time::Instant::now()+Duration::from_secs(10);
        while rt.state.search_pending.is_some(){
            rt.update(|s,tx|{s.poll_history_search(tx);});rt.frame(0.016);
            assert!(std::time::Instant::now()<deadline,"search did not complete");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(rt.state.error.is_empty(),"{}",rt.state.error);
    }
    pub(super) fn fixture_call(mid:i64)->Message {
        let call=Call{operation:Operation::GitStatus,root:"/fixture".into(),status:"succeeded".into(),expires_at:0,stdout:format!("fixture-output-{mid}"),stderr:String::new(),exit_code:Some(0),elapsed_ms:Some(4),output:None,cancel_requested:false, trace:None,diagnostics:vec![]};
        Message{reply_to:None,id:mid,role:"tool".into(),text:serde_json::to_string(&call).unwrap(),read:true,delivered:false,signature_check:None,kind:"final".into(),sent_at_local:None,image:None,attachments:vec![],question_answer:None,origin:None,document:None}
    }
    fn fixture_view(s:&State,_:&mut rune::Cx<State>)->El {
        col().key("fixture-scroll").w_full().h_full().scroll(ScrollSpec{stick_bottom:false})
            .child(col().w_full().padding(10.).child(l("Earlier message",14.,400.,INK)).child(history_rows(s,&presentation::kit())).child(l("Later message",14.,400.,INK)))
    }
    #[test]
    fn native_tool_cards_hold_one_line_and_copy_exact_command_and_output() {
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        store.connect("a","A",None).unwrap();
        let command=format!("Write-Output '{}'\nWrite-Output '\u{1f600}'\n", "punctuation:<[]> ".repeat(80));
        let output="First line\nsecond line \u{1f600}\n";
        let mut call:Call=serde_json::from_str(&fixture_call(0).text).unwrap();
        call.operation=Operation::Terminal{backend:crate::terminal::Backend::PowerShell,command:command.clone(),timeout_seconds:120};
        call.stdout=output.to_owned();
        let ids=store.fixture_history_tool_run("a",&serde_json::to_string(&call).unwrap(),1);
        let mut state=State::new(store,"tool-row-fixture".into());

        let mut rt=rune::Runtime::new(state,fixture_view,(365.,710.),rune::Env::new(true,1.));
        let clip=rune::clipboard::memory();rt.use_clipboard(&clip);
        let settle=|rt:&mut rune::Runtime<State>| {for _ in 0..28 {rt.frame(0.016);}};
        let rect=|rt:&rune::Runtime<State>,key:&str|rt.elements().into_iter()
            .find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap_or_else(||panic!("missing {key}")).rect;
        let click=|rt:&mut rune::Runtime<State>,key:&str| {
            let [x,y,w,h]=rect(rt,key);
            rt.pointer_down(x+w/2.,y+h/2.);
            rt.pointer_up(x+w/2.,y+h/2.);
            settle(rt);
        };
        settle(&mut rt);
        let mid=ids[0];
        let group=format!("tool-group-header-{mid}");
        let line=format!("tool-line-{mid}");
        let before=rect(&rt,&group);
        assert_eq!(before[3],28.);
        assert!(before[0]+before[2]<=365.);
        assert!(rt.find(&format!("tool-result-{mid}")).is_none());
        let mut running=call.clone();
        running.status="running".into();
        running.elapsed_ms=None;
        running.stdout.push_str(&"noisy output ".repeat(1100));
        rt.update(|s,_| {
            s.history.rows.iter_mut().find(|row|row.id==mid).unwrap().text=serde_json::to_string(&running).unwrap();
            s.tool_timeline=tool_timeline::group(&s.history.rows);
        });
        settle(&mut rt);
        assert_eq!(rect(&rt,&group),before);
        assert!(rt.find(&format!("tool-result-{mid}")).is_none());
        rt.update(|s,_| {
            s.history.rows.iter_mut().find(|row|row.id==mid).unwrap().text=serde_json::to_string(&call).unwrap();
            s.tool_timeline=tool_timeline::group(&s.history.rows);
        });
        settle(&mut rt);
        click(&mut rt,&group);
        assert_eq!(rect(&rt,&group),before);
        assert!(rt.find(&line).is_none(),"a single tool opens directly, without a duplicate row");
        assert_eq!(rect(&rt,&format!("tool-command-{mid}"))[3],112.);
        click(&mut rt,&format!("tool-copy-command-{mid}"));
        assert_eq!(clip.text().as_ref().map(|t|t.as_str()),Some(command.as_str()));
        click(&mut rt,&format!("tool-copy-{mid}"));
        let copied:serde_json::Value=serde_json::from_str(&clip.text().unwrap()).unwrap();
        assert_eq!(copied["stdout"],output);
        click(&mut rt,&group);
        assert_eq!(rect(&rt,&group),before);
        assert!(rt.find(&format!("tool-result-{mid}")).is_none());
    }

    #[test]
    fn native_dot_message_marks_runtime_provenance_not_text() {
        fn view(s:&(State,Message),_:&mut rune::Cx<(State,Message)>)->El {
            // The body shares the same presentation path as the real transcript.
            message(&s.1,"unused",&s.0,&presentation::kit(),"fixture",false,false,false)
        }
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let s=State::new(store,"fixture".into());
        let m=Message{reply_to:None,id:1,role:"user".into(),text:"Owner-like wording".into(),read:false,delivered:false,signature_check:None,
            kind:"dot".into(),sent_at_local:None,image:None,attachments:vec![],question_answer:None,
            origin:Some(crate::pool::Origin{run_id:"fixture-run".into(),assignment_id:"fixture-assignment".into(),
                model:"".into(),role:"controller".into(),source:"dot".into()}),document:None};
        let mut rt=rune::Runtime::new((s,m),view,(420.,310.),rune::Env::new(true,1.));
        for _ in 0..24{rt.frame(0.016);}
        let id=rt.elements().into_iter().find(|e|e.key.as_deref()==Some("delegated-dot-author")).unwrap();
        assert_eq!(id.text.as_deref(),Some("Dot"));
        assert!(rt.find("message-receipt").is_some());
        rt.update(|st,_|st.1.origin=None);
        for _ in 0..24{rt.frame(0.016);}
        assert!(rt.find("delegated-dot-author").is_none());
    }

    #[test]
    fn incoming_receipts_follow_drawn_history_not_loaded_rows() {
        fn settle(rt:&mut rune::Runtime<State>) {
            for _ in 0..12{rt.frame(0.016);}
            rt.update(|s,_|{s.refresh();});
            for _ in 0..12{rt.frame(0.016);}
        }
        { for scale in [1.0,1.25,2.0] {
            let store=Store::open(std::path::Path::new(":memory:")).unwrap();
            let a=store.connect("a","A",None).unwrap();
            let send=|i:usize|store.send_agent("a",&a.session_token,&format!("## Message {i}\n\n{}",("A separate paragraph in the history.\n\n").repeat(6)),&format!("msg-{i}")).unwrap();
            for i in 1..12{send(i);}
            let last=send(12);
            let mut s=State::new(store.clone(),"fixture".into());s.focused=true;
            let mut rt=rune::Runtime::new(s,view,(950.,720.),rune::Env::new(true,scale));
            settle(&mut rt);
            assert!(store.message_status("a",&a.session_token,last).unwrap(),"initial latest scale={scale}");
            rt.update(|s,tx|tx.scroll_to_instant(s.history_key(),0.,0.));
            settle(&mut rt);
            assert!(rt.state.history_visibility.tail_gap());
            let new=send(13);
            rt.update(|s,_|{s.refresh();});settle(&mut rt);
            assert!(!store.message_status("a",&a.session_token,new).unwrap(),"new offscreen scale={scale}");
            assert_eq!(rt.state.history.unread,1);assert!(rt.find("history-jump-latest").is_some());
            rt.update(|s,tx|s.change_history(HistoryRequest::Latest,tx));settle(&mut rt);
            assert!(store.message_status("a",&a.session_token,new).unwrap(),"jump to latest scale={scale}");
            assert_eq!(rt.state.history.unread,0);
            rt.update(|s,_|s.focused=false);
            let unfocused=send(14);
            rt.update(|s,_|{s.refresh();});settle(&mut rt);
            assert!(!store.message_status("a",&a.session_token,unfocused).unwrap());
            rt.update(|s,_|s.focused=true);settle(&mut rt);
            assert!(store.message_status("a",&a.session_token,unfocused).unwrap());
        }}
    }

    #[test]
    fn native_floating_latest_keeps_geometry_and_explicit_reveal() {
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let a=store.connect("a","Conversation A",None).unwrap();
        let b=store.connect("b","Conversation B",None).unwrap();
        let mut ids=Vec::new();
        for i in 0..180 {
            ids.push(store.send_agent("a",&a.session_token,&format!("A message number {i}\n\n{}", "History line\n\n".repeat(4)),&format!("a-{i}")).unwrap());
        }
        let tail_b=store.send_agent("b",&b.session_token,"Conversation B tail","b-tail").unwrap();
        let rect=|rt:&rune::Runtime<State>,key:&str|rt.elements().into_iter()
            .find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap_or_else(||panic!("missing {key}")).rect;
        for (size,scale) in [((1000.,650.),1.),((570.,670.),1.25)]{
            let mut s=State::new(store.clone(),"fixture".into());
            s.focused=true;s.select("a".into());s.set_ui_language(UiLanguage::Russian);s.refresh();
            let mut rt=rune::Runtime::new(s,view,size,rune::Env::new(true,scale));
            let settle=|rt:&mut rune::Runtime<State>| {for _ in 0..55{rt.frame(0.016);}};
            let layout=|rt:&rune::Runtime<State>|[rect(rt,&rt.state.history_key()),rect(rt,"composer-frame")];
            let bottom=|rt:&rune::Runtime<State>|{
                let key=rt.state.history_key();
                rt.scroll_max_f64(&key).unwrap().1-rt.scroll_offset_f64(&key).unwrap().1
            };
            let key=rt.state.history_key();
            settle(&mut rt);
            assert!(bottom(&rt)<=1.);
            assert_eq!(rt.state.history.bounds.last,*ids.last().unwrap());
            assert!(rt.find("history-jump-latest").is_none());
            let geometry=layout(&rt);
            for (gap,visible) in [(25.,false),(220.,true)] {
                let max=rt.scroll_max_f64(&key).unwrap().1;
                rt.update(|_,tx|tx.scroll_to_instant(key.clone(),0.,(max-gap) as f32));settle(&mut rt);
                assert_eq!(rt.find("history-jump-latest").is_some(),visible,"tail gap {}",bottom(&rt));
                assert_eq!(layout(&rt),geometry,"button is not a layout row");
            }
            if scale==1.&&std::env::var("AGENT_CHAT_LATEST_CAPTURE").as_deref()==Ok("1"){
                use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
                let gpu=Gpu::test_headless().expect("offscreen Rune GPU");
                let mut renderer=Renderer::new(&gpu.device,OFFSCREEN_FORMAT);
                let target=Offscreen::new(&gpu.device,1000,650);
                rt.update(|_,tx|{
                    tx.capture_frame(|_:&mut State,r,_| {
                        let p=r.unwrap();
                        image::save_buffer("target/Agent-Chat-latest.png",&p.rgba,p.width,p.height,image::ColorType::Rgba8).unwrap();
                    });
                });
                rt.frame(0.016);renderer.render_runtime_to_offscreen(&gpu.device,&gpu.queue,&target,&mut rt);
                rt.frame(0.016);
            }
            let [x,y,w,h]=rect(&rt,"history-jump-latest");
            assert!(y+h<geometry[1][1]&&w==h);
            rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(&mut rt);
            assert!(bottom(&rt)<=1.);
            assert_eq!(rt.scroll_pinned(&key),Some(true));
            assert!(rt.find("history-jump-latest").is_none());
            let target=ids[45];
            rt.update(|s,tx|s.change_history(HistoryRequest::Around(target),tx));settle(&mut rt);
            assert!(!rt.state.live_history());
            let pos=rect(&rt,&format!("entry-{target}"))[1];
            assert!(pos>0.&&pos<geometry[1][1]);
            rt.update(|s,_|{s.refresh();});settle(&mut rt);
            assert!((rect(&rt,&format!("entry-{target}"))[1]-pos).abs()<=0.75);
            assert!(rt.find("history-jump-latest").is_some());
            rt.update(|s,_|s.select("b".into()));settle(&mut rt);
            assert_eq!(rt.state.history.bounds.last,tail_b);
            rt.update(|s,_|s.select("a".into()));settle(&mut rt);
            assert!(rt.state.live_history()&&bottom(&rt)<=1.);
            assert_eq!(rt.state.history.bounds.last,*ids.last().unwrap());
        }
    }

    #[test]
    fn history_retains_page_at_eviction_boundary() {
        fn settle(rt:&mut rune::Runtime<State>) {
            for _ in 0..12{rt.frame(0.016);}
            rt.update(|s,_|{s.refresh();});
            for _ in 0..12{rt.frame(0.016);}
        }
        { for scale in [1.0,1.25,2.0] {
            let store=Store::open(std::path::Path::new(":memory:")).unwrap();
            let a=store.connect("a","A",None).unwrap();
            let send=|i:usize|store.send_agent("a",&a.session_token,&format!("## Message {i}\n\n{}",("A separate paragraph in the history.\n\n").repeat(6)),&format!("msg-{i}")).unwrap();
            let ids=(1..=32).map(&send).collect::<Vec<_>>();
            let mut s=State::new(store.clone(),"fixture".into());s.focused=true;
            let mut rt=rune::Runtime::new(s,view,(950.,720.),rune::Env::new(true,scale));settle(&mut rt);
            let key=rt.state.history_key();
            rt.update(|s,tx|tx.scroll_to_instant(s.history_key(),0.,150.));settle(&mut rt);
            assert!(rt.state.history_visibility.preserve_window());
            let before=rt.scroll_offset_f64(&key).unwrap();
            let first_key=format!("entry-{}",ids[0]);
            let before_rect=rt.elements().into_iter().find(|e|e.key.as_deref()==Some(first_key.as_str())).unwrap().rect;
            let new=send(33);
            rt.update(|s,_|{s.refresh();});settle(&mut rt);
            assert_eq!(rt.state.history.rows.iter().map(|m|m.id).collect::<Vec<_>>(),ids);
            assert_eq!(rt.scroll_offset_f64(&key),Some(before));
            assert_eq!(rt.elements().into_iter().find(|e|e.key.as_deref()==Some(first_key.as_str())).unwrap().rect,before_rect);
            assert!(rt.state.history.bounds.has_newer);assert!(!store.message_status("a",&a.session_token,new).unwrap());
            rt.update(|s,tx|s.change_history(HistoryRequest::Latest,tx));settle(&mut rt);settle(&mut rt);
            assert_eq!(rt.state.history.rows.last().unwrap().id,new);
            assert!(!rt.state.history.bounds.has_newer);assert!(store.message_status("a",&a.session_token,new).unwrap());
        }}
    }
    #[test]
    fn continuous_history_outer_wheel_slides_both_directions_without_losing_anchor() {
        continuous_history_outer_wheel_fixture(false,false);
    }
    #[cfg(feature="rune-native-history")]
    #[test]
    fn continuous_history_clamped_wheel_slides_both_directions_without_losing_anchor() {
        continuous_history_outer_wheel_fixture(true,false);
    }
    #[cfg(feature="rune-native-history")]
    #[test]
    fn continuous_history_elastic_edge_claim_slides_both_directions_without_losing_anchor() {
        continuous_history_outer_wheel_fixture(true,true);
    }
    // A scroll request is positioned against the current estimate; measuring newly
    // mounted tail rows can change the maximum. Set up a measured precondition
    // before delivering the fixture's single real wheel input.
    fn position_at_history_test_edge(rt:&mut rune::Runtime<State>,older:bool,gap:f64) {
        let key=rt.state.history_key();
        for _ in 0..5 {
            let max=rt.scroll_max_f64(&key).unwrap().1;
            assert!(max>500.,"fixture needs a scrollable history");
            rt.update(|_,tx|{
                if !older&&gap==0.{tx.scroll_to_bottom_instant(key.clone());}
                else{tx.scroll_to_instant_f64(key.clone(),0.,if older{gap}else{max-gap});}
            });
            for _ in 0..24{rt.frame(0.016);}
            let y=rt.scroll_offset_f64(&key).unwrap().1;
            let max=rt.scroll_max_f64(&key).unwrap().1;
            if ((if older{y}else{max-y})-gap).abs()<=0.01{return;}
        }
        panic!("fixture could not settle at a physical history edge: older={older}, gap={gap}");
    }
    fn continuous_history_outer_wheel_fixture(clamped:bool,elastic:bool) {
        fn settle(rt:&mut rune::Runtime<State>) {for _ in 0..24{rt.frame(0.016);}}
        fn viewport(rt:&rune::Runtime<State>)->[f32;4] {
            let key=rt.state.history_key();rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key.as_str())).expect("history viewport").rect
        }
        fn visible_rows(rt:&rune::Runtime<State>)->Vec<(String,[f32;4])> {
            let [_,y,_,h]=viewport(rt);
            let mut rows=rt.elements().into_iter().filter_map(|e|{
                let key=e.key?;
                (!e.exiting&&key.starts_with("entry-")&&e.rect[1]<y+h&&e.rect[1]+e.rect[3]>y).then_some((key,e.rect))
            }).collect::<Vec<_>>();rows.sort_by(|a,b|a.1[1].total_cmp(&b.1[1]));rows
        }
        fn move_to_edge(rt:&mut rune::Runtime<State>,older:bool,clamped:bool) {
            position_at_history_test_edge(rt,older,if clamped{0.}else{180.});
        }
        fn wheel_to_edge(rt:&mut rune::Runtime<State>,older:bool,clamped:bool,elastic:bool) {
            let key=rt.state.history_key();let old=rt.scroll_offset_f64(&key).unwrap().1;
            if clamped{let max=rt.scroll_max_f64(&key).unwrap().1;assert!((old-if older{0.}else{max}).abs()<=0.01,"fixture must be physically clamped: {old} / {max}");}
            let [x,y,w,h]=viewport(rt);
            if elastic{rt.wheel_event(rune::WheelEvent::new(0.,if older{230.}else{-230.}).at(x+w/2.,y+h/2.).precise(true).phase(rune::GesturePhase::Began));}
            else if clamped{rt.wheel_event(rune::WheelEvent::new(0.,if older{230.}else{-230.}).at(x+w/2.,y+h/2.).notch(true));}
            else{rt.wheel(x+w/2.,y+h/2.,if older{230.}else{-230.});}
            settle(rt);
            if clamped{
                assert!((rt.scroll_offset_f64(&key).unwrap().1-old).abs()<=0.75,"exhaustion must not move the old viewport");
                assert_eq!(rt.state.history_motion.pending_edge_for_test(),Some(if older{crate::store::HistoryEdge::Older}else{crate::store::HistoryEdge::Newer}),"routed exhaustion must arm the same scoped controller");
            }
        }
        fn refresh_slide(rt:&mut rune::Runtime<State>,older:bool,clamped:bool,elastic:bool) {
            let keep_held=|rt:&mut rune::Runtime<State>|{
                if elastic{let [x,y,w,h]=viewport(rt);rt.wheel_event(rune::WheelEvent::new(0.,if older{15.}else{-15.}).at(x+w/2.,y+h/2.).precise(true).phase(rune::GesturePhase::Moved));rt.frame(0.016);}
            };
            let before=rt.state.history.bounds;let key=rt.state.history_key();
            if clamped{println!("clamped direction={} before={before:?} motion={:?}",if older{"older"}else{"newer"},rt.state.history_motion);}
            keep_held(rt);rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(rt);assert_eq!(rt.state.history.bounds,before,"first poll only confirms geometry");
            let mut old=visible_rows(rt);assert!(!old.is_empty());let mut unread=rt.state.history.unread;
            for i in 0..3 {
                keep_held(rt);old=visible_rows(rt);assert!(!old.is_empty());unread=rt.state.history.unread;
                rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(rt);
                if rt.state.history.bounds!=before{if clamped{println!("clamped accepted after {} polls",i+2);}break;}
                if clamped{println!("clamped still pending after {} polls: {:?}, offset={:?}, max={:?}",i+2,rt.state.history_motion,rt.scroll_offset_f64(&key),rt.scroll_max_f64(&key));}
            }
            let after=rt.state.history.bounds;
            assert_eq!(rt.state.history.unread,unread,"slide must not advance the receipt frontier");
            assert_eq!(rt.state.history_key(),key,"passive slides must retain viewport identity");
            assert!(if older{after.first<before.first}else{after.last>before.last},"no edge progress: {before:?} -> {after:?}; motion={:?}",rt.state.history_motion);
            assert!(!rt.state.live_history());assert!(rt.state.history.rows.iter().filter(|m|m.role!="tool").count()<=64);
            let new=visible_rows(rt);
            for (key,rect) in &old {
                let now=new.iter().find(|(k,_)|k==key).unwrap_or_else(||panic!("lost visible {key}: {old:?} -> {new:?}"));
                assert!((rect[1]-now.1[1]).abs()<=0.75,"anchor {key}: {rect:?} -> {:?}",now.1);
            }
            if elastic {
                let offset=rt.scroll_offset_f64(&key).unwrap().1;
                keep_held(rt);settle(rt);
                assert!((rt.scroll_offset_f64(&key).unwrap().1-offset).abs()<=0.75,"claimed gesture must not re-route after rekey");
                let [x,y,w,h]=viewport(rt);rt.wheel_event(rune::WheelEvent::new(0.,0.).at(x+w/2.,y+h/2.).precise(true).phase(rune::GesturePhase::Ended));settle(rt);
                assert!((rt.scroll_offset_f64(&key).unwrap().1-offset).abs()<=0.75,"claimed gesture must not coast after release");
            }
            // No new edge input: another poll must not cascade into another slide.
            rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(rt);assert_eq!(rt.state.history.bounds,after);
        }
        for scale in [1.0,1.25,2.0] {
            let store=Store::open(std::path::Path::new(":memory:")).unwrap();let a=store.connect("a","A",None).unwrap();
            let ids=(0..180).map(|i|store.send_agent("a",&a.session_token,&format!("## Message {i}\n\n{}",("A separate paragraph in the history.\n\n").repeat(2+i%4)),&format!("continuous-{i}")).unwrap()).collect::<Vec<_>>();
            let mut s=State::new(store.clone(),"fixture".into());
            let mut rt=rune::Runtime::new(s,view,(950.,720.),rune::Env::new(true,scale));if elastic{rt.set_trackpad_momentum(true);}settle(&mut rt);
            let initial=rt.state.history.bounds;assert_eq!(initial.last,*ids.last().unwrap());
            // Initial mount and a programmatic jump to an edge cannot request a slide.
            rt.update(|s,tx|tx.scroll_to_instant(s.history_key(),0.,0.));settle(&mut rt);
            rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(&mut rt);rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(&mut rt);assert_eq!(rt.state.history.bounds,initial);
            move_to_edge(&mut rt,true,clamped);rt.update(|s,_|s.focused=true);settle(&mut rt);
            wheel_to_edge(&mut rt,true,clamped,elastic);refresh_slide(&mut rt,true,clamped,elastic);
            assert!(!store.message_status("a",&a.session_token,*ids.last().unwrap()).unwrap(),"offscreen live tail must remain unread");
            let unread=rt.state.history.unread;
            move_to_edge(&mut rt,true,clamped);wheel_to_edge(&mut rt,true,clamped,elastic);refresh_slide(&mut rt,true,clamped,elastic);
            assert!(rt.state.history.bounds.has_newer);
            move_to_edge(&mut rt,false,clamped);wheel_to_edge(&mut rt,false,clamped,elastic);refresh_slide(&mut rt,false,clamped,elastic);
            assert_eq!(rt.state.history.unread,unread);
            let before=rt.state.history.bounds;let new=store.send_agent("a",&a.session_token,"arrival","continuous-arrival").unwrap();
            rt.update(|s,_|{s.refresh();});settle(&mut rt);
            assert_eq!((rt.state.history.bounds.first,rt.state.history.bounds.last),(before.first,before.last));
            assert!(!store.message_status("a",&a.session_token,new).unwrap());
            let old_key=rt.state.history_key();
            rt.update(|s,tx|s.change_history(HistoryRequest::Latest,tx));settle(&mut rt);
            assert_ne!(rt.state.history_key(),old_key,"explicit Latest is a deliberate jump");
            assert!(rt.state.live_history());assert_eq!(rt.state.history.bounds.last,new);
            rt.update(|s,_|{s.refresh();});settle(&mut rt);
            assert!(store.message_status("a",&a.session_token,new).unwrap(),"actual live visibility grants receipt");
        }
    }

    #[test]
    fn continuous_history_retained_live_page_requires_guarded_slide_or_latest() {
        fn settle(rt:&mut rune::Runtime<State>) {for _ in 0..24{rt.frame(0.016);}}
        fn poll(rt:&mut rune::Runtime<State>){rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(rt);}
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();let a=store.connect("a","A",None).unwrap();
        let send=|i:usize|store.send_agent("a",&a.session_token,&format!("## Message {i}\n\n{}",("A separate paragraph in the history.\n\n").repeat(3)),&format!("retained-continuous-{i}")).unwrap();
        let ids=(0..32).map(&send).collect::<Vec<_>>();
        let mut s=State::new(store.clone(),"fixture".into());s.focused=true;
        let mut rt=rune::Runtime::new(s,view,(950.,720.),rune::Env::new(true,1.25));settle(&mut rt);
        let key=rt.state.history_key();rt.update(|s,tx|tx.scroll_to_instant(s.history_key(),0.,150.));settle(&mut rt);
        assert!(rt.state.history_visibility.preserve_window());
        let tail=(32..97).map(&send).last().unwrap();poll(&mut rt);
        let old=rt.state.history.bounds;assert_eq!((old.first,old.last),(ids[0],ids[31]));assert!(old.has_newer);
        rt.update(|s,tx|tx.scroll_to_bottom_instant(s.history_key()));settle(&mut rt);poll(&mut rt);poll(&mut rt);
        assert!(rt.state.live_history());assert_eq!(rt.state.history.bounds,old,"programmatic bottom is not global Latest");
        assert!(!store.message_status("a",&a.session_token,tail).unwrap());
        let max=rt.scroll_max_f64(&key).unwrap().1;
        rt.update(|s,tx|tx.scroll_to_instant(s.history_key(),0.,(max-180.) as f32));settle(&mut rt);
        let [x,y,w,h]=rt.elements().into_iter().find(|e|e.key.as_deref()==Some(key.as_str())).unwrap().rect;
        rt.wheel(x+w/2.,y+h/2.,-230.);settle(&mut rt);poll(&mut rt);assert_eq!(rt.state.history.bounds,old);
        poll(&mut rt);assert!(!rt.state.live_history(),"motion={:?}, bounds={:?}",rt.state.history_motion,rt.state.history.bounds);assert_eq!(rt.state.history_key(),key);
        assert!(rt.state.history.bounds.last>old.last&&rt.state.history.bounds.last<tail,"guarded overlap, not disjoint global tail");
        assert!(!store.message_status("a",&a.session_token,tail).unwrap());
        rt.update(|s,tx|s.change_history(HistoryRequest::Latest,tx));settle(&mut rt);poll(&mut rt);
        assert!(rt.state.live_history());assert_eq!(rt.state.history.bounds.last,tail);assert!(store.message_status("a",&a.session_token,tail).unwrap());
    }

    #[test]
    fn continuous_history_expanded_tool_run_keeps_nested_anchor_on_slide() {
        fn settle(rt:&mut rune::Runtime<State>) {for _ in 0..32{rt.frame(0.016);}}
        fn poll(rt:&mut rune::Runtime<State>){rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(rt);}
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();let a=store.connect("a","A",None).unwrap();
        let mut ids=Vec::new();let mut calls=Vec::new();
        for i in 0..120 {
            ids.push(store.send_agent("a",&a.session_token,&format!("Message {i}\n\n{}",("A paragraph.\n\n").repeat(2+i%4)),&format!("nested-continuous-{i}")).unwrap());
            if i==63 {
                let mut call=fixture_call(0);let mut decoded:Call=serde_json::from_str(&call.text).unwrap();decoded.stdout=(0..80).map(|n|format!("fixture-output line {n}\n")).collect();call.text=serde_json::to_string(&decoded).unwrap();
                calls=store.fixture_history_tool_run("a",&call.text,5000);
            }
        }
        let gid=calls[0];let last=*calls.last().unwrap();
        let mut s=State::new(store.clone(),"fixture".into());s.focused=true;
        s.set_history_request(HistoryRequest::Window(ids[31]));s.expanded_tool_groups.insert(gid);s.expanded_tools.insert(last,gid);s.refresh();
        assert_eq!(s.history.bounds.last,last);assert!(s.history.bounds.has_newer);
        let mut rt=rune::Runtime::new(s,view,(950.,720.),rune::Env::new(true,1.25));settle(&mut rt);
        let key=rt.state.history_key();let old=rt.state.history.bounds;
        rt.update(|s,tx|tx.scroll_center_in_instant(s.history_key(),format!("history-rows/tool-entry-{last}")));settle(&mut rt);
        rt.update(|s,tx|tx.scroll_to_bottom_instant(s.history_key()));settle(&mut rt);poll(&mut rt);poll(&mut rt);assert_eq!(rt.state.history.bounds,old);
        let [x,y,w,h]=rt.elements().into_iter().find(|e|e.key.as_deref()==Some(key.as_str())).unwrap().rect;
        let max=rt.scroll_max_f64(&key).unwrap().1;assert!(max>100000.,"expanded group max={max}");
        rt.update(|s,tx|tx.scroll_to_instant(s.history_key(),0.,(max-180.) as f32));settle(&mut rt);
        rt.wheel(x+6.,y+h/2.,-230.);settle(&mut rt);
        poll(&mut rt);assert_eq!(rt.state.history.bounds,old);
        let visible_calls=|rt:&rune::Runtime<State>|rt.elements().into_iter().filter_map(|e|{
            let key=e.key?;(!e.exiting&&key.starts_with("tool-entry-")&&e.rect[1]<y+h&&e.rect[1]+e.rect[3]>y).then_some((key,e.rect))
        }).collect::<Vec<_>>();
        let before=visible_calls(&rt);assert!(!before.is_empty(),"nested call must be visible at outer edge");
        poll(&mut rt);
        assert!(rt.state.history.bounds.last>last,"nested outer edge did not load newer page: {:?}",rt.state.history.bounds);
        assert_eq!(rt.state.history_key(),key);assert!(rt.state.history.bounds.first>old.first);
        let g=tool_timeline::find_group(&rt.state.tool_timeline,&rt.state.history.rows,gid).unwrap();assert_eq!(g.calls.len(),5000);assert_eq!(g.calls.last().unwrap().id,last);
        let after=visible_calls(&rt);
        for (k,r) in &before {
            let (_,n)=after.iter().find(|(key,_)|key==k).unwrap_or_else(||panic!("lost nested anchor {k}: {before:?} -> {after:?}"));
            assert!((r[1]-n[1]).abs()<=0.75,"nested anchor {k}: {r:?} -> {n:?}");
        }
        assert!(rt.state.expanded_tools.contains_key(&last));assert_eq!(rt.state.history.unread,120);assert!(rt.portal_warnings().is_empty());
        let new=rt.state.history.bounds;poll(&mut rt);assert_eq!(rt.state.history.bounds,new);
        let _=w;
    }

    #[test]
    fn continuous_history_flat_search_folds_and_routes_inner_output() {
        continuous_history_flat_search_fixture(false,false);
    }
    #[cfg(feature="rune-native-history")]
    #[test]
    fn continuous_history_clamped_wheel_keeps_flat_group_anchor() {
        continuous_history_flat_search_fixture(true,false);
    }
    #[cfg(feature="rune-native-history")]
    #[test]
    fn continuous_history_elastic_edge_claim_keeps_flat_group_anchor() {
        continuous_history_flat_search_fixture(true,true);
    }
    fn continuous_history_flat_search_fixture(clamped:bool,elastic:bool) {
        fn settle(rt:&mut rune::Runtime<State>){for _ in 0..32{rt.frame(0.016);}}
        fn poll(rt:&mut rune::Runtime<State>){rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(rt);}
        fn rect(rt:&rune::Runtime<State>,key:&str)->[f32;4]{rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap_or_else(||panic!("missing {key}")).rect}
        fn click(rt:&mut rune::Runtime<State>,key:&str){let [x,y,w,h]=rect(rt,key);rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);}
        fn inner_point(rt:&rune::Runtime<State>,inner:&str,outer:&str)->(f32,f32){
            let [x,y,w,h]=rect(rt,inner);let [ox,oy,ow,oh]=rect(rt,outer);
            let left=x.max(ox);let right=(x+w).min(ox+ow);let top=y.max(oy);let bottom=(y+h).min(oy+oh);
            assert!(bottom-top>8.&&right-left>8.,"inner is not visible: {x} {y} {w} {h} / {ox} {oy} {ow} {oh}");
            ((left+right)/2.,(top+bottom)/2.)
        }
        for scale in [1.,1.25,2.] {
            let dir=std::env::temp_dir().join(format!("ac-flat-search-{}",uuid::Uuid::new_v4()));std::fs::create_dir(&dir).unwrap();
            let store=Store::open(&dir.join("chat.sqlite3")).unwrap();let a=store.connect("a","A",None).unwrap();
            let mut calls=Vec::new();
            for i in 0..120 {
                store.send_agent("a",&a.session_token,&format!("Message {i}\n\n{}",("A paragraph.\n\n").repeat(2+i%4)),&format!("flat-search-{i}")).unwrap();
                if i==63 {
                    let mut call:Call=serde_json::from_str(&fixture_call(0).text).unwrap();call.stdout=(0..100).map(|n|format!("continuous-output line {n}\n")).collect();
                    calls=store.fixture_history_tool_run("a",&serde_json::to_string(&call).unwrap(),5000);
                }
            }
            let gid=calls[0];let mid=*calls.last().unwrap();
            let mut s=State::new(store.clone(),"fixture".into());s.focused=false;
            let mut rt=rune::Runtime::new(s,view,(950.,720.),rune::Env::new(true,scale));settle(&mut rt);
            assert!(!rt.state.history.rows.iter().any(|m|m.id==mid));
            rt.update(|s,_|{s.history_search=true;s.search_page("continuous-output".into(),vec![None]);});wait_search(&mut rt);
            assert_eq!(rt.state.search_results[0].id,mid);assert_eq!(rt.state.search_results[0].role,"tool");
            rt.update(|s,tx|s.reveal_search_hit(mid,tx));settle(&mut rt);
            let row_key=format!("tool-entry-{mid}");let group_header=format!("tool-group-header-{gid}");let inner=format!("tool-stdout-{mid}");
            let bounds=rt.state.history.bounds;assert!(bounds.last>mid);assert!(bounds.has_newer);assert!(!rt.state.live_history());
            let rows=rt.elements().iter().filter(|e|!e.exiting&&e.key.as_deref()==Some(row_key.as_str())).count();assert_eq!(rows,1,"flat row must have exactly one durable key");
            assert!(rt.state.expanded_tools.contains_key(&mid));assert!(rt.state.expanded_tool_groups.contains(&gid));
            assert!(rt.elements().iter().any(|e|e.text.as_ref().is_some_and(|t|t.contains("continuous-output line 99"))));
            assert!(rt.elements().iter().filter(|e|!e.exiting&&e.key.as_ref().is_some_and(|k|k.starts_with("tool-entry-"))).count()<200);
            rt.update(|s,tx|tx.scroll_center_in_instant(s.history_key(),format!("history-rows/tool-group-{gid}")));settle(&mut rt);
            click(&mut rt,&group_header);assert!(!rt.state.expanded_tool_groups.contains(&gid));assert!(rt.find(&row_key).is_none());
            assert_eq!(FlatHistoryRows::new(&rt.state).len(),rt.state.tool_timeline.len());
            click(&mut rt,&group_header);assert!(rt.state.expanded_tool_groups.contains(&gid));assert_eq!(FlatHistoryRows::new(&rt.state).len(),rt.state.tool_timeline.len()+5000);
            rt.update(|s,tx|tx.scroll_center_in_instant(s.history_key(),format!("history-rows/{row_key}")));settle(&mut rt);
            click(&mut rt,&format!("tool-line-{mid}"));assert!(!rt.state.expanded_tools.contains_key(&mid));assert!(rt.find(&inner).is_none());
            click(&mut rt,&format!("tool-line-{mid}"));assert!(rt.state.expanded_tools.contains_key(&mid));
            rt.update(|s,tx|s.change_history(HistoryRequest::Around(mid),tx));settle(&mut rt);
            let key=rt.state.history_key();
            let bounds=rt.state.history.bounds;assert_eq!(bounds.last,mid);
            rt.update(|s,tx|{s.focused=true;tx.scroll_to_bottom_instant(s.history_key());});settle(&mut rt);
            rt.update(|_,tx|tx.scroll_to_instant(inner.clone(),0.,0.));settle(&mut rt);
            let old_outer=rt.scroll_offset_f64(&key).unwrap().1;let old_inner=rt.scroll_offset_f64(&inner).unwrap().1;
            assert!(rt.scroll_max_f64(&inner).unwrap().1>500.);
            let (x,y)=inner_point(&rt,&inner,&key);rt.wheel(x,y,-90.);settle(&mut rt);
            assert!(rt.scroll_offset_f64(&inner).unwrap().1>old_inner+1.,"inner wheel did not scroll stdout scale={scale}");
            assert!((rt.scroll_offset_f64(&key).unwrap().1-old_outer).abs()<0.75,"inner wheel moved outer viewport scale={scale}");
            poll(&mut rt);poll(&mut rt);assert_eq!(rt.state.history.bounds,bounds);
            rt.update(|_,tx|tx.scroll_to_bottom_instant(inner.clone()));settle(&mut rt);
            if clamped {
                position_at_history_test_edge(&mut rt,false,0.);
                let before=rt.scroll_offset_f64(&key).unwrap().1;
                let inner_before=rt.scroll_offset_f64(&inner).unwrap().1;
                assert!((before-rt.scroll_max_f64(&key).unwrap().1).abs()<=0.01);
                assert!((inner_before-rt.scroll_max_f64(&inner).unwrap().1).abs()<=0.01);
                let (x,y)=inner_point(&rt,&inner,&key);
                if elastic{rt.set_trackpad_momentum(true);rt.wheel_event(rune::WheelEvent::new(0.,-90.).at(x,y).precise(true).phase(rune::GesturePhase::Began));}
                else{rt.wheel_event(rune::WheelEvent::new(0.,-90.).at(x,y).notch(true));}
                settle(&mut rt);
                assert!((rt.scroll_offset_f64(&key).unwrap().1-before).abs()<=0.75);
                assert!((rt.scroll_offset_f64(&inner).unwrap().1-inner_before).abs()<=0.75);
                assert_eq!(rt.state.history_motion.pending_edge_for_test(),Some(crate::store::HistoryEdge::Newer));
                assert_eq!(rt.state.history.bounds,bounds,"input alone must not replace the projection");
            }else{
                #[cfg(not(feature="rune-native-history"))]
                {
                    position_at_history_test_edge(&mut rt,false,0.);
                    let outer=rt.scroll_offset_f64(&key).unwrap().1;
                    let output=rt.scroll_offset_f64(&inner).unwrap().1;
                    assert!((outer-rt.scroll_max_f64(&key).unwrap().1).abs()<=0.01);
                    assert!((output-rt.scroll_max_f64(&inner).unwrap().1).abs()<=0.01);
                    let (x,y)=inner_point(&rt,&inner,&key);rt.wheel(x,y,-90.);settle(&mut rt);poll(&mut rt);poll(&mut rt);
                    assert_eq!(rt.state.history.bounds,bounds,"stock offset-only mode cannot observe a clamped attempt");
                }
                let max=rt.scroll_max_f64(&key).unwrap().1;
                rt.update(|s,tx|tx.scroll_to_instant(s.history_key(),0.,(max-140.) as f32));settle(&mut rt);
                rt.update(|_,tx|tx.scroll_to_bottom_instant(inner.clone()));settle(&mut rt);
                let before=rt.scroll_offset_f64(&key).unwrap().1;
                let (x,y)=inner_point(&rt,&inner,&key);rt.wheel(x,y,-220.);settle(&mut rt);
                assert!(rt.scroll_offset_f64(&key).unwrap().1>before+1.,"exhausted inner output did not chain to outer scale={scale}");
            }
            let visible=|rt:&rune::Runtime<State>|{
                let [_,y,_,h]=rect(rt,&key);
                rt.elements().into_iter().filter_map(|e|{
                    let k=e.key?;
                    (!e.exiting&&k.starts_with("tool-entry-")&&e.rect[1]<y+h&&e.rect[1]+e.rect[3]>y).then_some((k,e.rect))
                }).collect::<Vec<_>>()
            };
            let keep_held=|rt:&mut rune::Runtime<State>|{
                if elastic{let (x,y)=inner_point(rt,&inner,&key);rt.wheel_event(rune::WheelEvent::new(0.,-15.).at(x,y).precise(true).phase(rune::GesturePhase::Moved));rt.frame(0.016);}
            };
            for i in 0..4 {
                keep_held(&mut rt);let old=visible(&rt);assert!(!old.is_empty());poll(&mut rt);
                if rt.state.history.bounds.last>mid {
                    let new=visible(&rt);
                    for (k,r) in &old {
                        let (_,now)=new.iter().find(|(n,_)|n==k).unwrap_or_else(||panic!("lost visible {k} at scale {scale}"));
                        assert!((r[1]-now[1]).abs()<=0.75,"chained anchor {k} at scale {scale}: {r:?} -> {now:?}");
                    }
                    println!("scale={scale} accepted after {} polls; {} visible tool anchors retained",i+1,old.len());break;
                }
            }
            assert!(rt.state.history.bounds.last>mid,"outer movement should slide scale={scale}");
            assert_eq!(rt.state.history_key(),key);assert_eq!(rt.state.history.unread,120);assert!(rt.portal_warnings().is_empty());
            if elastic {
                let outer=rt.scroll_offset_f64(&key).unwrap().1;let inside=rt.scroll_offset_f64(&inner).unwrap().1;let admitted=rt.state.history.bounds;
                keep_held(&mut rt);settle(&mut rt);
                assert!((rt.scroll_offset_f64(&key).unwrap().1-outer).abs()<=0.75);assert!((rt.scroll_offset_f64(&inner).unwrap().1-inside).abs()<=0.75);
                let (x,y)=inner_point(&rt,&inner,&key);rt.wheel_event(rune::WheelEvent::new(0.,0.).at(x,y).precise(true).phase(rune::GesturePhase::Ended));settle(&mut rt);poll(&mut rt);poll(&mut rt);
                assert_eq!(rt.state.history.bounds,admitted);assert_eq!(rt.state.history.unread,120);
                assert!((rt.scroll_offset_f64(&key).unwrap().1-outer).abs()<=0.75);assert!((rt.scroll_offset_f64(&inner).unwrap().1-inside).abs()<=0.75);
            }
            drop(rt);drop(store);std::fs::remove_dir_all(dir).unwrap();
        }
    }
    #[test]
    fn native_message_one_markdown_selection_across_code_and_prose(){
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();
        let a=store.connect("a","A",None).unwrap();
        let source="Opening paragraph here.\n\n## Heading in the middle\n\n```rust\nlet value = 42;\nprintln!(\"value\");\n```\n\nClosing paragraph here.";
        store.send_agent("a",&a.session_token,source,"selection-mixed").unwrap();
        let mut rt=rune::Runtime::new(State::new(store,"fixture".into()),view,(950.,720.),rune::Env::new(true,1.));
        for _ in 0..32{rt.frame(0.016);}
        let start=rt.elements().into_iter().find(|e|e.text.as_deref()==Some("Opening paragraph here.")).unwrap().rect;
        let end=rt.elements().into_iter().find(|e|e.text.as_deref()==Some("Closing paragraph here.")).unwrap().rect;
        rt.pointer_move(start[0]+1.,start[1]+start[3]/2.);rt.pointer_down(start[0]+1.,start[1]+start[3]/2.);
        rt.pointer_move(end[0]+end[2]-1.,end[1]+end[3]/2.);rt.pointer_up(end[0]+end[2]-1.,end[1]+end[3]/2.);
        for _ in 0..12{rt.frame(0.016);}
        let board=rune::clipboard::memory();rt.use_clipboard(&board);
        rt.key(rune::KeyEvent{key:rune::Key::Command('c'),mods:rune::Mods{cmd:true,..Default::default()}});
        for _ in 0..12{rt.frame(0.016);}
        let copied=board.text().unwrap_or_default();
        assert!(copied.contains("Opening paragraph here.")&&copied.contains("Heading in the middle")&&copied.contains("let value = 42;")&&copied.contains("println!")&&copied.contains("Closing paragraph here."),"cross-block copy: {copied:?}");
        if let Some(dir)=std::env::var_os("AGENT_CHAT_PROJECTS_PNG_DIR"){
            let mut painter=rune::render::cpu_boot::CpuPainter::new(1);painter.capture_subtree(&mut rt,"kit-root").unwrap().with_rgba(|w,h,b|image::save_buffer(std::path::Path::new(&dir).join("message-selection.png"),b,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
        }
        rt.update(|_,tx|tx.clear_text_selection());rt.frame(0.5);
        // Select only the middle, across both prose boundaries and the code.
        rt.pointer_move(start[0]+45.,start[1]+start[3]/2.);rt.pointer_down(start[0]+45.,start[1]+start[3]/2.);
        rt.pointer_move(end[0]+65.,end[1]+end[3]/2.);rt.pointer_up(end[0]+65.,end[1]+end[3]/2.);
        for _ in 0..12{rt.frame(0.016);}
        let logical=rt.selection().unwrap().text().to_owned();
        assert!(!logical.starts_with("Opening")&&!logical.ends_with("here.")&&logical.contains("let value = 42;"),"{logical:?}");
        rt.key(rune::KeyEvent{key:rune::Key::Command('c'),mods:rune::Mods{cmd:true,..Default::default()}});
        for _ in 0..12{rt.frame(0.016);}
        assert_eq!(board.text().as_deref().map(String::as_str),Some(logical.as_str()),"clipboard expands beyond exact drag");
    }

    #[test]
    fn native_message_one_selection_through_visual_text(){
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();
        let a=store.connect("a","A",None).unwrap();
        let rich=crate::message_format::frame_jsx_flow("ui; <Document><Section title='Comparison'><Markdown text='Rich evidence in between.'/></Section></Document>").unwrap();
        let source=format!("Opening before visual.\n\n{rich}\n\nClosing after visual.");
        store.send_agent("a",&a.session_token,&source,"selection-rich").unwrap();
        let mut rt=rune::Runtime::new(State::new(store,"fixture".into()),view,(950.,720.),rune::Env::new(true,1.));
        for _ in 0..32{rt.frame(0.016);}
        let start=rt.elements().into_iter().find(|e|e.text.as_deref()==Some("Opening before visual.")).unwrap().rect;
        let end=rt.elements().into_iter().find(|e|e.text.as_deref()==Some("Closing after visual.")).unwrap().rect;
        rt.pointer_down(start[0]+1.,start[1]+start[3]/2.);rt.pointer_move(end[0]+end[2]-1.,end[1]+end[3]/2.);rt.pointer_up(end[0]+end[2]-1.,end[1]+end[3]/2.);
        for _ in 0..12{rt.frame(0.016);}
        let text=rt.selection().unwrap().text().to_owned();assert!(text.contains("Opening before visual.")&&text.contains("Comparison")&&text.contains("Rich evidence in between.")&&text.contains("Closing after visual."),"{text}");
        if let Some(dir)=std::env::var_os("AGENT_CHAT_PROJECTS_PNG_DIR"){
            let mut painter=rune::render::cpu_boot::CpuPainter::new(1);painter.capture_subtree(&mut rt,"kit-root").unwrap().with_rgba(|w,h,b|image::save_buffer(std::path::Path::new(&dir).join("message-rich-selection.png"),b,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
        }
    }

    #[test]
    fn continuous_history_markdown_selection_copies_after_virtual_unmount() {
        fn settle(rt:&mut rune::Runtime<State>){for _ in 0..32{rt.frame(0.016);}}
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();let a=store.connect("a","A",None).unwrap();
        let needle="Unique retained selection";
        let ids=(0..100).map(|i|store.send_agent("a",&a.session_token,&format!("{}\n\n{}",if i==48{needle.to_owned()}else{format!("Message {i}")},("A separate paragraph.\n\n").repeat(6)),&format!("selection-{i}")).unwrap()).collect::<Vec<_>>();
        let mid=ids[48];let mut s=State::new(store,"fixture".into());s.set_history_request(HistoryRequest::Window(mid));s.refresh();
        let mut rt=rune::Runtime::new(s,view,(950.,720.),rune::Env::new(true,1.25));settle(&mut rt);
        let key=format!("entry-{mid}");rt.update(|s,tx|tx.scroll_center_in_instant(s.history_key(),format!("history-rows/{key}")));settle(&mut rt);
        let text=rt.elements().into_iter().find(|e|e.text.as_deref()==Some(needle)).expect("mounted markdown text");
        rt.update(|_,tx|tx.select_text(text.path,0..needle.len()));settle(&mut rt);
        assert_eq!(rt.selection().map(|s|s.text().to_owned()).as_deref(),Some(needle));
        rt.update(|s,tx|tx.scroll_to_bottom_instant(s.history_key()));settle(&mut rt);assert!(rt.find(&key).is_none(),"source row should unmount");
        let board=rune::clipboard::memory();rt.use_clipboard(&board);
        rt.key(rune::KeyEvent{key:rune::Key::Command('c'),mods:rune::Mods{cmd:true,..Default::default()}});settle(&mut rt);
        assert_eq!(board.text().as_deref().map(String::as_str),Some(needle),"clipboard must preserve offscreen source bytes");
        rt.update(|s,tx|tx.scroll_center_in_instant(s.history_key(),format!("history-rows/{key}")));settle(&mut rt);
        assert_eq!(rt.selection().map(|s|s.text().to_owned()).as_deref(),Some(needle));
    }

    #[cfg(feature="rune-native-history")]
    #[test]
    fn continuous_history_selection_survives_projection_eviction_and_reentry() {
        fn settle(rt:&mut rune::Runtime<State>){for _ in 0..32{rt.frame(0.016);}}
        fn slide(rt:&mut rune::Runtime<State>,older:bool) {
            let key=rt.state.history_key();let before=rt.state.history.bounds;
            let max=rt.scroll_max_f64(&key).unwrap().1;
            assert!(max>500.);
            rt.update(|_,tx|if older{tx.scroll_to_instant(key.clone(),0.,0.);}else{tx.scroll_to_bottom_instant(key.clone());});settle(rt);
            let y=rt.scroll_offset_f64(&key).unwrap().1;let max=rt.scroll_max_f64(&key).unwrap().1;
            assert!((y-if older{0.}else{max}).abs()<=0.01,"fixture must be physically clamped: {y}/{max}");
            let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key.as_str())).unwrap().rect;
            rt.wheel_event(rune::WheelEvent::new(0.,if older{230.}else{-230.}).at(x+w/2.,y+h/2.).notch(true));settle(rt);
            assert_eq!(rt.state.history_motion.pending_edge_for_test(),Some(if older{crate::store::HistoryEdge::Older}else{crate::store::HistoryEdge::Newer}),"motion={:?}",rt.state.history_motion);
            for _ in 0..4 {
                rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(rt);
                if rt.state.history.bounds!=before{break;}
            }
            let after=rt.state.history.bounds;
            assert!(if older{after.first<before.first}else{after.last>before.last},"no projection slide: {before:?} -> {after:?}; motion={:?}",rt.state.history_motion);
            assert_eq!(rt.state.history_key(),key);
        }
        for invalidation in ["edit","delete","switch"] {
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();let a=store.connect("a","A",None).unwrap();
        store.connect("b","B",None).unwrap();
        let needle="Selection through SQLite eviction";
        let ids=(0..180).map(|i|store.send_agent("a",&a.session_token,&format!("{}\n\n{}",if i==48{needle.to_owned()}else{format!("Message {i}")},("A separate paragraph.\n\n").repeat(6)),&format!("selection-eviction-{i}")).unwrap()).collect::<Vec<_>>();
        let mid=ids[48];let mut s=State::new(store.clone(),"fixture".into());s.focused=true;s.set_history_request(HistoryRequest::Window(mid));s.refresh();
        let mut rt=rune::Runtime::new(s,view,(950.,720.),rune::Env::new(true,1.25));settle(&mut rt);
        let key=format!("entry-{mid}");rt.update(|s,tx|tx.scroll_center_in_instant(s.history_key(),format!("history-rows/{key}")));settle(&mut rt);
        let text=rt.elements().into_iter().find(|e|e.text.as_deref()==Some(needle)).expect("mounted markdown text");
        rt.update(|_,tx|tx.select_text(text.path,0..needle.len()));settle(&mut rt);
        assert_eq!(rt.selection().map(|s|s.text().to_owned()).as_deref(),Some(needle));
        let unread=rt.state.history.unread;
        for _ in 0..3 {
            slide(&mut rt,false);
            if !rt.state.history.rows.iter().any(|m|m.id==mid){break;}
        }
        assert!(!rt.state.history.rows.iter().any(|m|m.id==mid),"selected row must be evicted from SQLite projection, not merely unmounted");
        assert!(rt.find(&key).is_none());assert_eq!(rt.state.history.unread,unread);
        assert_eq!(rt.state.history_selection.as_ref().map(|w|w.mid),Some(mid),"source witness must survive eviction");
        assert_eq!(rt.selection().map(|s|s.text().to_owned()).as_deref(),Some(needle));
        let board=rune::clipboard::memory();rt.use_clipboard(&board);
        rt.key(rune::KeyEvent{key:rune::Key::Command('c'),mods:rune::Mods{cmd:true,..Default::default()}});settle(&mut rt);
        assert_eq!(board.text().as_deref().map(String::as_str),Some(needle),"clipboard must preserve selected bytes after projection eviction");
        for _ in 0..3 {
            slide(&mut rt,true);
            if rt.state.history.rows.iter().any(|m|m.id==mid){break;}
        }
        assert!(rt.state.history.rows.iter().any(|m|m.id==mid),"selected row must re-enter the projection");
        rt.update(|s,tx|tx.scroll_center_in_instant(s.history_key(),format!("history-rows/{key}")));settle(&mut rt);
        assert!(rt.find(&key).is_some());assert_eq!(rt.selection().map(|s|s.text().to_owned()).as_deref(),Some(needle));
        assert_eq!(rt.state.history.unread,unread);
        assert!(rt.state.history_selection.is_none(),"witness is only held during detachment");
        for _ in 0..4 {slide(&mut rt,false);if !rt.state.history.rows.iter().any(|m|m.id==mid){break;}}
        assert!(rt.state.history_selection.is_some());assert_eq!(rt.selection().map(|s|s.text().to_owned()).as_deref(),Some(needle));
        match invalidation {
            "edit"=>store.fixture_mutate_history_message(mid,false),
            "delete"=>store.fixture_mutate_history_message(mid,true),
            "switch"=>rt.update(|s,_|s.select("b".into())),
            _=>unreachable!(),
        }
        rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(&mut rt);
        assert!(rt.state.history_selection.is_none(),"witness must clear on {invalidation}");
        assert!(rt.selection().is_none(),"selection must clear on {invalidation}");
        let empty=rune::clipboard::memory();rt.use_clipboard(&empty);
        rt.key(rune::KeyEvent{key:rune::Key::Command('c'),mods:rune::Mods{cmd:true,..Default::default()}});settle(&mut rt);
        assert!(empty.text().as_deref().is_none_or(|t|t.is_empty()),"no stale copy after {invalidation}");
        }
    }

    #[test]
    fn continuous_history_reversal_resize_and_chat_switch_cancel_pending_slide() {
        fn settle(rt:&mut rune::Runtime<State>){for _ in 0..24{rt.frame(0.016);}}
        fn poll(rt:&mut rune::Runtime<State>){rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(rt);}
        fn wheel(rt:&mut rune::Runtime<State>,dy:f32){
            let k=rt.state.history_key();let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(k.as_str())).unwrap().rect;
            rt.wheel(x+w/2.,y+h/2.,dy);settle(rt);
        }
        fn arm(rt:&mut rune::Runtime<State>){rt.update(|s,tx|tx.scroll_to_instant(s.history_key(),0.,180.));settle(rt);wheel(rt,230.);poll(rt);}
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();let a=store.connect("a","A",None).unwrap();let b=store.connect("b","B",None).unwrap();
        let ids=(0..160).map(|i|store.send_agent("a",&a.session_token,&format!("## Message {i}\n\n{}",("A separate paragraph in the history.\n\n").repeat(2+i%4)),&format!("reversal-{i}")).unwrap()).collect::<Vec<_>>();
        let tail_b=(0..70).map(|i|store.send_agent("b",&b.session_token,&format!("Other {i}"),&format!("other-{i}")).unwrap()).last().unwrap();
        let mut s=State::new(store.clone(),"fixture".into());s.select("a".into());s.set_history_request(HistoryRequest::Window(ids[80]));s.refresh();s.focused=true;
        let mut rt=rune::Runtime::new(s,view,(950.,720.),rune::Env::new(true,1.25));settle(&mut rt);
        let old=rt.state.history.bounds;let key=rt.state.history_key();
        arm(&mut rt);assert_eq!(rt.state.history.bounds,old);assert!(rt.state.history_motion.pending_edge_for_test().is_some());wheel(&mut rt,-180.);
        assert!(rt.scroll_offset_f64(&key).unwrap().1>96.);for _ in 0..3{poll(&mut rt);}assert_eq!(rt.state.history.bounds,old,"reversal must cancel old edge intent");
        rt.set_viewport((680.,560.),1.25);settle(&mut rt);for _ in 0..3{poll(&mut rt);}assert_eq!(rt.state.history.bounds,old,"resize is not edge input");
        arm(&mut rt);for _ in 0..4{poll(&mut rt);if rt.state.history.bounds.first<old.first{break;}}
        assert!(rt.state.history.bounds.first<old.first,"real older input after resize");assert_eq!(rt.state.history_key(),key);
        let moved=rt.state.history.bounds;arm(&mut rt);assert_eq!(rt.state.history.bounds,moved);assert!(rt.state.history_motion.pending_edge_for_test().is_some());
        rt.update(|s,_|{s.select("b".into());s.focused=false;});settle(&mut rt);for _ in 0..4{poll(&mut rt);}
        assert_ne!(rt.state.history_key(),key);assert_eq!(rt.state.history.bounds.last,tail_b);assert!(rt.state.live_history());assert!(!store.message_status("b",&b.session_token,tail_b).unwrap());
        rt.update(|s,_|s.select("a".into()));settle(&mut rt);poll(&mut rt);assert_eq!(rt.state.history.bounds.last,*ids.last().unwrap());assert_ne!(rt.state.history_key(),key);
    }

    #[test]
    fn keyed_history_window_keeps_anchor_on_rebase() {
        fn window_view(s:&State,_:&mut rune::Cx<State>)->El {
            col().key("window-scroll").w_full().h_full().scroll(ScrollSpec{stick_bottom:false})
                .child(col().key("window-rows").w_full().gap(8.).growth(rune::GrowthSpec::default())
                    .virtual_rows(s.tool_timeline.len(),80.,|s:&State,i|std::borrow::Cow::Owned(format!("entry-{}",s.tool_timeline[i].id(&s.history.rows))),|s:&State,i|{
                        match &s.tool_timeline[i] {
                            tool_timeline::Entry::Message(index)=>{
                                let m=&s.history.rows[*index];
                                col().w_full().h(42.+(m.id%7) as f32*13.).child(l(&m.text,14.,400.,INK))
                            },
                            tool_timeline::Entry::Tools(g)=>tool_timeline_ui::flat_header(g,s),
                        }
                    }).virtual_rows_version(s.timeline_epoch))
        }
        for scale in [1.0,1.25,2.0] {
            let store=Store::open(std::path::Path::new(":memory:")).unwrap();let a=store.connect("a","A",None).unwrap();
            let ids=(0..150).map(|i|store.send_agent("a",&a.session_token,&format!("message {i}"),&format!("window-{i}")).unwrap()).collect::<Vec<_>>();
            let mut s=State::new(store.clone(),"fixture".into());
            s.set_history_request(HistoryRequest::Window(ids[60]));s.refresh();
            let mut rt=rune::Runtime::new(s,window_view,(800.,600.),rune::Env::new(true,scale));rt.frame(0.);
            let key=format!("entry-{}",ids[60]);let target=format!("window-rows/{key}");
            rt.update(|_,tx|tx.scroll_center_in_instant("window-scroll",target));
            for _ in 0..24{rt.frame(0.016);}
            let rect=|rt:&rune::Runtime<State>|rt.elements().into_iter().find(|e|e.key.as_deref()==Some(key.as_str())).expect("retained anchor mounted").rect;
            let before=rect(&rt);assert!(before[1]>=0.&&before[1]<600.,"anchor {before:?}");
            for anchor in [ids[68],ids[52],ids[60]] {
                rt.update(|s,_|{s.set_history_request(HistoryRequest::Window(anchor));s.refresh();});
                for _ in 0..24{rt.frame(0.016);}
                let after=rect(&rt);assert!((before[1]-after[1]).abs()<=0.5,"scale {scale}: anchor moved {before:?} -> {after:?}");
                assert_eq!(rt.state.history.rows.iter().filter(|m|m.role!="tool").count(),64);
                assert_eq!(rt.state.history.unread,150);
            }
        }
    }

    #[test]
    fn continuous_history_owns_popover_across_remounts() {
        fn settle(rt:&mut rune::Runtime<State>){for _ in 0..32{rt.frame(0.016);}}
        {for scale in [1.0,1.25,2.0] {
            let store=Store::open(std::path::Path::new(":memory:")).unwrap();let a=store.connect("a","A",None).unwrap();
            let popup=r#"```agent-ui
{"type":"document","state":{"n":1},"children":[{"type":"popover","label":"Options","children":[{"type":"value","label":"Value","value":{"var":"n"}},{"type":"button","label":"Set seven","action":{"kind":"set","var":"n","value":7}}]}]}
```"#;
            let ids=(0..100).map(|i|{
                let body=if i==48{popup.to_owned()}else{format!("## Message {i}\n\n{}",("A separate paragraph in the history.\n\n").repeat(8))};
                store.send_agent("a",&a.session_token,&body,&format!("portal-{i}")).unwrap()
            }).collect::<Vec<_>>();
            let mid=ids[48];let scope=presentation::Scope{message:mid,block:0};let key=format!("v-{mid}-0-root-0-content");
            let mut s=State::new(store.clone(),"fixture".into());s.set_history_request(HistoryRequest::Window(mid));s.refresh();
            let mut rt=rune::Runtime::new(s,view,(950.,720.),rune::Env::new(true,scale));settle(&mut rt);
            let mounted=rt.elements().iter().filter(|e|!e.exiting&&e.key.as_ref().is_some_and(|k|k.starts_with("entry-"))).count();
            assert!(mounted>0&&mounted<64,"{mounted} mounted rows");
            rt.update(|s,tx|tx.scroll_center_in_instant(s.history_key(),format!("history-rows/entry-{mid}")));settle(&mut rt);
            let click_button=|rt:&mut rune::Runtime<State>,caption:&str|{
                let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.role=="button"&&e.label.as_deref()==Some(caption)).expect("visible button").rect;
                rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);
            };
            let click_options=|rt:&mut rune::Runtime<State>|click_button(rt,"Options");
            let defaults=std::collections::BTreeMap::from([("n".to_owned(),crate::dsl::RuntimeValue::Num(1.))]);
            let value=|rt:&rune::Runtime<State>|rt.state.visual.vars(scope,&defaults)["n"].clone();
            let panel_count=|rt:&rune::Runtime<State>|rt.elements().iter().filter(|e|!e.exiting&&e.key.as_deref()==Some(key.as_str())).count();
            click_options(&mut rt);assert_eq!(rt.state.visual.active_popup,Some((scope,"root-0".into())));assert_eq!(panel_count(&rt),1);assert!(rt.portal_warnings().is_empty());
            assert_eq!(value(&rt),crate::dsl::RuntimeValue::Num(1.));
            click_button(&mut rt,"Set seven");assert_eq!(value(&rt),crate::dsl::RuntimeValue::Num(7.));assert_eq!(panel_count(&rt),1);
            let inner_key=rt.elements().into_iter().find_map(|e|e.key.filter(|key|key=="root-0-popup-1"||key==&format!("visual-{mid}-0-root-0-popup-1"))).expect("portaled control key");
            rt.update(|_,tx|tx.focus(inner_key,true));settle(&mut rt);
            assert!(rt.elements().iter().any(|e|e.focused&&e.label.as_deref()==Some("Set seven")),"keyboard focus enters portaled control");
            rt.key(rune::KeyEvent{key:rune::Key::Escape,mods:rune::Mods::default()});settle(&mut rt);assert!(rt.state.visual.active_popup.is_none());assert_eq!(panel_count(&rt),0);
            assert!(rt.elements().iter().any(|e|e.focused&&e.label.as_deref()==Some("Options")),"Escape returns keyboard focus to the mounted trigger");
            click_options(&mut rt);assert_eq!(panel_count(&rt),1);
            // An abrupt jump can remove the owner without on_visible(false).
            rt.update(|s,tx|tx.scroll_to_bottom_instant(s.history_key()));settle(&mut rt);
            assert!(rt.state.visual.active_popup.is_none());assert_eq!(panel_count(&rt),0);assert!(rt.portal_warnings().is_empty());
            rt.update(|s,tx|tx.scroll_center_in_instant(s.history_key(),format!("history-rows/entry-{mid}")));settle(&mut rt);
            assert_eq!(panel_count(&rt),0);click_options(&mut rt);assert_eq!(panel_count(&rt),1);
            assert_eq!(value(&rt),crate::dsl::RuntimeValue::Num(7.));
            rt.pointer_down(4.,4.);rt.pointer_up(4.,4.);settle(&mut rt);assert!(rt.state.visual.active_popup.is_none());assert_eq!(panel_count(&rt),0);
            click_options(&mut rt);assert_eq!(panel_count(&rt),1);
            rt.wheel(4.,4.,-60.);settle(&mut rt);assert!(rt.state.visual.active_popup.is_none());assert_eq!(panel_count(&rt),0);
            assert_eq!(value(&rt),crate::dsl::RuntimeValue::Num(7.));
            assert_eq!(rt.state.history.unread,100);
        }}
    }
    #[test]
    fn history_search_input_pagination_and_reveal_use_native_navigation() {
        fn settle(rt:&mut rune::Runtime<State>){for _ in 0..24{rt.frame(0.016);}}
        fn click(rt:&mut rune::Runtime<State>,key:&str,text:bool){
            let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&if text{e.text.as_deref()==Some(key)}else{e.key.as_deref()==Some(key)}).unwrap_or_else(||panic!("missing {key}")).rect;
            rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);rt.frame(0.016);
        }
        {
            let dir=std::env::temp_dir().join(format!("ac-search-ui-{}",uuid::Uuid::new_v4()));std::fs::create_dir(&dir).unwrap();
            let store=Store::open(&dir.join("chat.sqlite3")).unwrap();let a=store.connect("a","A",None).unwrap();
            let mut calls=Vec::new();let mut latest=0;
            for i in 0..80 {
                latest=store.send_agent("a",&a.session_token,&format!("Unique checkpoint {i:03}"),&format!("search-ui-{i}")).unwrap();
                if i==20 {
                    let mut call:Call=serde_json::from_str(&fixture_call(0).text).unwrap();call.stdout="Exact search fixture needle\nSecond line".into();
                    calls=store.fixture_history_tool_run("a",&serde_json::to_string(&call).unwrap(),520);
                }
            }
            let mid=*calls.last().unwrap();let mut s=State::new(store.clone(),"fixture".into());
            s.focused=false;
            s.history_search=true;s.search_input.replace_text("needle");
            let mut rt=rune::Runtime::new(s,view,(950.,720.),rune::Env::new(true,1.25));settle(&mut rt);
            assert!(!rt.state.history.rows.iter().any(|m|m.id==mid));
            rt.update(|_,tx|tx.focus("history-search-input",true));settle(&mut rt);
            rt.key(rune::KeyEvent{key:rune::Key::Enter,mods:rune::Mods::default()});rt.frame(0.016);wait_search(&mut rt);
            assert_eq!(rt.state.search_results.iter().map(|h|h.id).collect::<Vec<_>>(),calls.iter().rev().take(6).copied().collect::<Vec<_>>());
            assert!(rt.state.search_more);settle(&mut rt);
            for _ in 0..6{click(&mut rt,"history-search-next",false);wait_search(&mut rt);settle(&mut rt);}
            assert_eq!(rt.state.search_results[0].id,calls[calls.len()-7]);settle(&mut rt);
            click(&mut rt,"history-search-prev",false);wait_search(&mut rt);
            assert_eq!(rt.state.search_results[0].id,mid);settle(&mut rt);
            rt.update(|s,tx|{s.search_input.replace_text("Unique checkpoint 079");tx.focus("history-search-input",true);});settle(&mut rt);
            rt.key(rune::KeyEvent{key:rune::Key::Enter,mods:rune::Mods::default()});rt.frame(0.016);wait_search(&mut rt);
            assert_eq!(rt.state.search_results.len(),1);assert_eq!(rt.state.search_results[0].id,latest);settle(&mut rt);
            rt.update(|s,_|s.search_input.replace_text("needle"));settle(&mut rt);
            rt.update(|_,tx|tx.focus("history-search-input",true));settle(&mut rt);
            rt.key(rune::KeyEvent{key:rune::Key::Enter,mods:rune::Mods::default()});rt.frame(0.016);wait_search(&mut rt);settle(&mut rt);
            let unread=rt.state.history.unread;
            rt.update(|s,tx|s.reveal_search_hit(mid,tx));settle(&mut rt);
            assert!(!rt.state.history_search);assert!(!rt.state.live_history());assert_eq!(rt.state.history.unread,unread);
            assert_eq!(rt.state.expanded_tools.get(&mid),Some(&calls[0]));
            let row_key=format!("tool-entry-{mid}");
            let target=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(row_key.as_str())).expect("revealed row mounted");
            assert!(target.rect[1]<720.&&target.rect[1]+target.rect[3]>0.);
            assert!(rt.elements().iter().any(|e|e.text.as_ref().is_some_and(|t|t.contains("Exact search fixture needle"))));
            drop(rt);drop(store);std::fs::remove_dir_all(dir).unwrap();
        }
    }
    #[test]
    fn native_reply_reference_jumps_to_old_message_without_truncating_context() {
        fn settle(rt:&mut rune::Runtime<State>){for _ in 0..32{rt.frame(0.016);}}
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let chat=store.create_pool_chat("Reply jump fixture",true).unwrap();
        let run=uuid::Uuid::new_v4().to_string();
        store.queue_pool_launch(&run,Some(&chat),None,"gpt-6.2-sol","worker",20).unwrap();
        let handoff=store.pool_handoff(&run).unwrap();
        let invitation=handoff["invitation"].as_str().unwrap();
        store.ack_pool_launch(&run,invitation,true).unwrap();
        let worker=store.connect_pool_runtime_fixture(&run,invitation).unwrap();
        let assignment=worker.assignment.as_ref().unwrap().id.as_str();
        let mut ids=Vec::new();
        let mut revision=0;
        for i in 0..96 {
            let mid=store.send_user_composed_to(&chat,Some(assignment),&format!("Synthetic original {i:03}"),&[],None).unwrap();
            let delivered=store.managed_inbox(&run,&worker.runtime_token,assignment).unwrap();
            let entry=delivered.iter().find(|m|m.id==mid).unwrap();
            if i==12{revision=entry.revision.unwrap_or(0);}
            store.ack_managed_message(&run,&worker.runtime_token,assignment,mid).unwrap();
            ids.push(mid);
        }
        let target=ids[12];
        let (reply,done)=store.send_pool_message_referenced(&run,&worker.runtime_token,assignment,
            "Synthetic linked final","native-reply-jump","final",None,ids.last().copied(),Some((target,revision)),&[]).unwrap();
        assert_eq!(done,ids.last().copied(),"finish prefix and visible reference are independent");
        let mut state=State::new(store.clone(),"fixture".into());
        state.select(chat.clone());state.focused=true;
        let mut rt=rune::Runtime::new(state,view,(950.,720.),rune::Env::new(true,1.));
        let rect=|rt:&rune::Runtime<State>,key:&str|rt.elements().into_iter()
            .find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap_or_else(||panic!("missing {key}")).rect;
        settle(&mut rt);
        assert!(rt.find(&format!("entry-{target}")).is_none(),"fixture must start with the target outside the rendered projection; a closed pass may now retain its compact raw rows");
        let geometry=[rect(&rt,&rt.state.history_key()),rect(&rt,"composer-frame")];
        let [x,y,w,h]=rect(&rt,&format!("reply-reference-{reply}"));
        rt.pointer_move(x+w/2.,y+h/2.);
        rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);
        settle(&mut rt);
        let [_,y,_,h]=rect(&rt,&format!("entry-{target}"));
        assert!(y<geometry[0][1]+geometry[0][3]&&y+h>geometry[0][1],"jump must put target in viewport");
        assert_eq!([rect(&rt,&rt.state.history_key()),rect(&rt,"composer-frame")],geometry);
        let bounds=rt.state.history.bounds;
        assert!(bounds.first<ids[11]&&bounds.last>ids[13]&&(bounds.has_newer||bounds.last==reply),
            "reply navigation must not truncate preceding or following history: {bounds:?}");
        assert_eq!(store.history(&chat).unwrap().len(),97,"reply navigation cannot change the underlying history");
    }

    #[test]
    fn history_search_keeps_scrollable_context_on_both_sides_in_default_desktop() {
        let dir=std::env::temp_dir().join(format!("ac-search-continuity-{}",uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let store=Store::open(&dir.join("chat.sqlite3")).unwrap();
        let a=store.connect("a","A",None).unwrap();
        let ids=(0..160).map(|i|{
            let needle=if [45,68,92].contains(&i) {" local needle"}else{""};
            store.send_agent("a",&a.session_token,&format!("Row {i:03}{needle}"),&format!("row-{i}")).unwrap()
        }).collect::<Vec<_>>();
        let mut s=State::new(store.clone(),"fixture".into());
        s.focused=true;
        let mut rt=rune::Runtime::new(s,view,(950.,720.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|for _ in 0..28 {rt.frame(0.016);};
        let rect=|rt:&rune::Runtime<State>,key:&str|rt.elements().into_iter()
            .find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap_or_else(||panic!("missing {key}")).rect;
        settle(&mut rt);
        let geometry=[rect(&rt,&rt.state.history_key()),rect(&rt,"composer-frame")];
        let [x,y,w,h]=rect(&rt,"history-search-toggle");
        rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(&mut rt);
        rt.update(|s,tx|{s.search_input.replace_text("local needle");tx.focus("history-search-input",true);});
        settle(&mut rt);
        for (i,want) in [92,68,45,92].into_iter().enumerate() {
            rt.key(rune::KeyEvent{key:rune::Key::Enter,mods:rune::Mods::default()});
            rt.frame(0.016);
            if i==0{wait_search(&mut rt);}
            settle(&mut rt);
            let hit=ids[want];
            assert_eq!(rt.state.search_results[rt.state.search_cursor.unwrap()].id,hit);
            let [_,y,_,h]=rect(&rt,&format!("entry-{hit}"));
            assert!(y<geometry[0][1]+geometry[0][3]&&y+h>geometry[0][1]);
            assert_eq!([rect(&rt,&rt.state.history_key()),rect(&rt,"composer-frame")],geometry);
            assert!(rt.state.history.bounds.first<ids[want-1]);
            assert!(rt.state.history.bounds.last>ids[want+1]);
        }
        let bounds=rt.state.history.bounds;
        assert!(bounds.has_older&&bounds.has_newer);
        rt.key(rune::KeyEvent{key:rune::Key::Escape,mods:rune::Mods::default()});
        settle(&mut rt);
        let key=rt.state.history_key();
        for older in [false,true] {
            let before=rt.state.history.bounds;
            position_at_history_test_edge(&mut rt,older,175.);
            let [x,y,w,h]=rect(&rt,&key);
            rt.wheel(x+w/2.,y+h/2.,if older{250.}else{-250.});
            settle(&mut rt);
            for _ in 0..4 {
                rt.update(|s,tx|{s.refresh_from_poll(tx);});
                settle(&mut rt);
                if rt.state.history.bounds!=before{break;}
            }
            let after=rt.state.history.bounds;
            assert!(if older{after.first<before.first}else{after.last>before.last},
                "ordinary wheel should cross the archive seam: {before:?} -> {after:?}");
            assert_eq!(rt.state.history_key(),key);
            assert!(rt.state.history.rows.len()<=64);
        }
        assert_eq!(store.history_page("a",HistoryRequest::Latest,&[]).unwrap().1.last,ids[159]);
        drop(rt);drop(store);std::fs::remove_dir_all(dir).unwrap();
    }
    #[cfg(feature="rune-native-history")]
    #[test]
    fn history_search_wheel_crosses_a_zero_range_in_both_directions() {
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();
        let a=store.connect("a","A",None).unwrap();
        let ids=(0..155).map(|i|store.send_agent("a",&a.session_token,
            &format!("Message {i:03}"),&format!("compact-wheel-{i}")).unwrap()).collect::<Vec<_>>();
        let mut s=State::new(store,"fixture".into());
        s.focused=true;
        let mut rt=rune::Runtime::new(s,view,(950.,12000.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|for _ in 0..28 {rt.frame(0.016);};
        settle(&mut rt);
        for older in [false,true] {
            rt.update(|s,tx|s.reveal_history_search_result(ids[75],tx));settle(&mut rt);
            let before=rt.state.history.bounds;assert!(before.has_older&&before.has_newer);
            let key=rt.state.history_key();
            let max=rt.scroll_max_f64(&key).unwrap().1;assert!(max<=0.01,"fixture must start with zero physical range: {max}");
            let [x,y,w,h]=rt.elements().into_iter()
                .find(|e|!e.exiting&&e.key.as_deref()==Some(key.as_str())).unwrap().rect;
            rt.wheel_event(rune::WheelEvent::new(0.,if older{120.}else{-120.})
                .at(x+w/2.,y+h/2.).notch(true));
            settle(&mut rt);
            assert_eq!(rt.state.history_motion.pending_edge_for_test(),
                Some(if older{crate::store::HistoryEdge::Older}else{crate::store::HistoryEdge::Newer}));
            for _ in 0..4 {
                rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(&mut rt);
                if rt.state.history.bounds!=before{break;}
            }
            let after=rt.state.history.bounds;
            assert!(if older{after.first<before.first}else{after.last>before.last},
                "zero-range wheel must advance: {before:?} -> {after:?}");
            assert_eq!(rt.state.history_key(),key);
            assert!(rt.state.history.rows.len()<=64);
        }
    }
    #[test]
    fn history_search_supersession_close_switch_and_reset_reject_old_results() {
        fn ready(rt:&rune::Runtime<State>) {
            let deadline=std::time::Instant::now()+Duration::from_secs(10);
            while !rt.state.search_lane.as_ref().unwrap().reply_ready_for_test(){assert!(std::time::Instant::now()<deadline);std::thread::sleep(Duration::from_millis(1));}
        }
        let dir=std::env::temp_dir().join(format!("ac-search-stale-{}",uuid::Uuid::new_v4()));std::fs::create_dir(&dir).unwrap();
        let store=Store::open(&dir.join("chat.sqlite3")).unwrap();let a=store.connect("a","A",None).unwrap();let b=store.connect("b","B",None).unwrap();
        let old=store.send_agent("a",&a.session_token,"old phrase","old").unwrap();
        let new=store.send_agent("a",&a.session_token,"new phrase","new").unwrap();
        let foreign=store.send_agent("b",&b.session_token,"foreign phrase","foreign").unwrap();
        let mut s=State::new(store.clone(),"fixture".into());s.focused=false;s.select("a".into());s.history_search=true;
        let mut rt=rune::Runtime::new(s,view,(950.,720.),rune::Env::new(true,1.));
        rt.update(|s,_|s.search_page("old phrase".into(),vec![None]));ready(&rt);
        rt.update(|s,_|s.search_page("new phrase".into(),vec![None]));
        assert!(rt.state.search_pending.is_some()&&rt.state.search_results.is_empty());wait_search(&mut rt);
        assert_eq!(rt.state.search_results.iter().map(|h|h.id).collect::<Vec<_>>(),vec![new]);
        rt.update(|s,_|s.search_page("old phrase".into(),vec![None]));ready(&rt);
        rt.update(|s,tx|{s.close_history_search();s.toggle_history_search();assert!(!s.poll_history_search(tx));});
        assert!(rt.state.search_pending.is_none()&&rt.state.search_results.is_empty());
        rt.update(|s,_|s.search_page("old phrase".into(),vec![None]));ready(&rt);
        rt.update(|s,tx|{s.select("b".into());s.toggle_history_search();assert!(!s.poll_history_search(tx));s.search_page("foreign phrase".into(),vec![None]);});wait_search(&mut rt);
        assert_eq!(rt.state.search_results[0].id,foreign);
        rt.update(|s,_|{s.select("a".into());s.toggle_history_search();s.search_page("old phrase".into(),vec![None]);});ready(&rt);
        let incoming=store.send_agent("a",&a.session_token,"unrelated arrival","arrival").unwrap();
        rt.update(|s,tx|{s.refresh_from_poll(tx);assert!(s.search_pending.is_some());});
        assert!(rt.state.history.rows.iter().any(|m|m.id==incoming));wait_search(&mut rt);
        assert_eq!(rt.state.search_results[0].id,old);assert!(!store.message_status("a",&a.session_token,incoming).unwrap());
        rt.update(|s,_|s.search_page("old phrase".into(),vec![None]));ready(&rt);
        store.delete_chat("a").unwrap();let a=store.connect("a","A again",None).unwrap();
        let replacement=store.send_agent("a",&a.session_token,"replacement phrase","replacement").unwrap();
        rt.update(|s,tx|{assert!(s.poll_history_search(tx));assert!(s.search_results.is_empty());assert!(s.search_pending.is_none());s.refresh_from_poll(tx);});
        assert!(!store.message_status("a",&a.session_token,replacement).unwrap());
        rt.update(|s,_|s.search_page("replacement phrase".into(),vec![None]));wait_search(&mut rt);
        assert_eq!(rt.state.search_results[0].id,replacement);
        #[cfg(feature="rune-native-history")]
        {
            store.fixture_mutate_history_message(replacement,true);
            rt.update(|s,tx|{s.refresh_from_poll(tx);assert!(s.search_results.is_empty());s.reveal_search_hit(replacement,tx);assert!(s.live_history());});
        }
        drop(rt);drop(store);std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn continuous_history_reveals_an_unmounted_tool_call() {
        fn settle(rt:&mut rune::Runtime<State>){for _ in 0..32{rt.frame(0.016);}}
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();let mut s=State::new(store,"fixture".into());s.set_history_request(HistoryRequest::Fixed{first:1,last:5064});
        let ordinary=|id|Message{reply_to:None,id,role:"agent".into(),text:("A long message.\n\n").repeat(8),read:false,delivered:false,signature_check:None,kind:"final".into(),sent_at_local:None,image:None,attachments:vec![],question_answer:None,origin:None,document:None};
        s.history.rows=(1..=32).map(ordinary).chain((33..=5032).map(fixture_call)).chain((5033..=5064).map(ordinary)).collect();
        for m in &s.history.rows {if m.role!="tool"{s.parsed.insert(m.id,Presentation::parse(&m.text));}}
        s.tool_timeline=tool_timeline::group(&s.history.rows);s.expanded_tool_groups.insert(33);s.expanded_tools.insert(4832,33);
        let mut rt=rune::Runtime::new(s,view,(950.,720.),rune::Env::new(true,1.));settle(&mut rt);
        assert!(rt.find("history-rows/tool-group-33").is_none());
        rt.update(|s,tx|tx.scroll_center_in_instant(s.history_key(),"history-rows/tool-entry-4832"));settle(&mut rt);
        let target=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some("tool-entry-4832")).expect("flat search row mounted");
        assert!(target.rect[1]<720.&&target.rect[1]+target.rect[3]>0.,"{:?}",target.rect);
        assert!(rt.elements().iter().filter(|e|!e.exiting&&e.key.as_ref().is_some_and(|k|k.starts_with("tool-entry-"))).count()<200);
        assert!(rt.portal_warnings().is_empty());
    }
    #[test]
    fn large_expanded_tool_group_mounts_visible_rows_and_reveals_far_call() {
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();let mut s=State::new(store,"fixture".into());
        s.history.rows=(1..=5000).map(fixture_call).collect();s.tool_timeline=tool_timeline::group(&s.history.rows);s.expanded_tool_groups.insert(1);
        let mut rt=rune::Runtime::new(s,fixture_view,(850.,600.),rune::Env::new(true,1.));rt.frame(0.);
        let row_count=|rt:&rune::Runtime<State>|rt.elements().iter().filter(|e|e.key.as_deref().is_some_and(|k|k.starts_with("tool-entry-"))).count();
        let initial=row_count(&rt);assert!(initial>0&&initial<200,"mounted {initial} of 5000 rows");
        rt.update(|s,tx|{s.expanded_tools.insert(4800,1);tx.scroll_center_in_instant("fixture-scroll","history-rows/tool-entry-4800");});
        for _ in 0..15{rt.frame(0.016);}
        let target=rt.elements().into_iter().find(|e|e.key.as_deref()==Some("tool-entry-4800")).expect("far row must be mounted");
        assert!(target.rect[1]<600.&&target.rect[1]+target.rect[3]>0.,"target rect: {:?}",target.rect);
        assert!(rt.find("tool-line-4800").is_some());
        let after=row_count(&rt);assert!(after<200,"mounted {after} rows after reveal");
        rt.update(|s,tx|{let old=s.history.rows.len();s.history.rows.push(fixture_call(5001));tool_timeline::update_group(&mut s.tool_timeline,&s.history.rows,old,&[]);s.timeline_epoch+=1;tx.scroll_center_in_instant("fixture-scroll","history-rows/tool-entry-5001");});
        for _ in 0..15{rt.frame(0.016);}
        assert!(rt.find("history-rows/tool-entry-5001").is_some());assert!(row_count(&rt)<200);
        println!("virtualized 5000 calls: initial mounted {initial}, after far reveal {after}, after append {}",row_count(&rt));
    }

    #[test]
    fn native_sidebar_busy_loader_reveals_actions_on_hover(){
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let busy=store.create_pool_chat("Busy chat",false).unwrap();
        let idle=store.create_pool_chat("Idle chat",false).unwrap();
        let (_,runtime)=store.connect_fresh_worker("gpt-6.2-sol",Some(1),None,None).unwrap();
        let assignment=store.assign_pool_runtime(&runtime.run_id,&busy).unwrap();
        store.start_managed_work(&runtime.run_id,&runtime.runtime_token,&assignment.id,None).unwrap();
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..28{rt.frame(0.016);}};
        let mut rt=rune::Runtime::new(State::new(store.clone(),"fixture".into()),view,(1080.,760.),rune::Env::new(true,1.));
        rt.update(|s,_|s.select(idle.clone()));
        settle(&mut rt);
        let element=|rt:&rune::Runtime<State>,key:&str|
            rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key));
        assert!(element(&rt,&format!("chat-row-busy-{busy}")).is_some());
        assert!(element(&rt,&format!("chat-row-busy-{idle}")).is_none());
        let spinner=element(&rt,&format!("chat-row-spinner-{busy}")).unwrap();
        assert!(spinner.opacity>0.9,"busy loader must be visible at rest: {}",spinner.opacity);
        let more=element(&rt,&format!("chat-row-more-{busy}")).unwrap();
        assert!(more.opacity<0.1,"overflow actions must rest hidden: {}",more.opacity);
        let more_idle=element(&rt,&format!("chat-row-more-{idle}")).unwrap();
        assert!(more_idle.opacity<0.1,"idle row overflow actions must rest hidden: {}",more_idle.opacity);
        let save=|rt:&mut rune::Runtime<State>,name:&str|{
            if let Some(dir)=std::env::var_os("AGENT_CHAT_SIDEBAR_RENDER_DIR"){
                std::fs::create_dir_all(&dir).unwrap();
                let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
                painter.capture_subtree(rt,"chat-sidebar").unwrap().with_rgba(|w,h,b|
                    image::save_buffer(std::path::Path::new(&dir).join(name),b,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
            }
        };
        save(&mut rt,"sidebar-busy-rest.png");
        let row=element(&rt,&format!("sidebar-chat-{busy}")).unwrap().rect;
        rt.pointer_move(row[0]+row[2]*0.35,row[1]+row[3]*0.5);
        settle(&mut rt);
        let spinner=element(&rt,&format!("chat-row-spinner-{busy}")).unwrap();
        assert!(spinner.opacity<0.1,"hover hides the loader: {}",spinner.opacity);
        let more=element(&rt,&format!("chat-row-more-{busy}")).unwrap();
        assert!(more.opacity>0.9,"hover reveals overflow actions: {}",more.opacity);
        save(&mut rt,"sidebar-busy-hover.png");
        let idle_row=element(&rt,&format!("sidebar-chat-{idle}")).unwrap().rect;
        let busy_row=element(&rt,&format!("sidebar-chat-{busy}")).unwrap().rect;
        rt.pointer_move(idle_row[0]+idle_row[2]*0.35,idle_row[1]+idle_row[3]*0.5);
        settle(&mut rt);
        let more_idle=element(&rt,&format!("chat-row-more-{idle}")).unwrap();
        assert!(more_idle.opacity>0.9,"hover reveals idle row actions: {}",more_idle.opacity);
        assert!(busy_row[3]>0.);
        save(&mut rt,"sidebar-idle-hover.png");
    }

    #[test]
    fn flat_history_projection_is_cached_until_structure_changes_and_reads_keep_quiet_token(){
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let auth=store.connect("projection-fixture","Projection",None).unwrap();
        store.send_agent("projection-fixture",&auth.session_token,"First line","projection-one").unwrap();
        let mut s=State::new(store.clone(),"fixture".into());
        s.select("projection-fixture".into());
        let first=s.flat_history();
        let structure=s.flat_structure_token();
        assert!(std::rc::Rc::ptr_eq(&first,&s.flat_history()),"unchanged structure must reuse one immutable projection");
        let quiet=s.last_data_revision.expect("refresh records the O(1) token");
        assert_eq!(store.ui_revision(),quiet,"read-only refresh must not dirty itself");
        assert_eq!(s.flat_history().len(),1);
        store.send_agent("projection-fixture",&auth.session_token,"Second line","projection-two").unwrap();
        assert_ne!(store.ui_revision(),quiet);
        s.refresh();
        let second=s.flat_history();
        assert!(!std::rc::Rc::ptr_eq(&first,&second));
        assert_eq!(second.len(),2);
        assert_ne!(s.flat_structure_token(),structure);
    }

    #[test]
    fn taskbar_progress_tracks_busy_user_attention_and_error(){
        use crate::taskbar_badge::Progress;
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let chat=store.create_pool_chat("Taskbar progress chat",false).unwrap();
        let mut s=State::new(store.clone(),"fixture".into());
        s.select(chat.clone());
        assert_eq!(s.taskbar_progress(),Progress::None);
        let (_,runtime)=store.connect_fresh_worker("gpt-6.2-sol",Some(1),None,None).unwrap();
        let assignment=store.assign_pool_runtime(&runtime.run_id,&chat).unwrap();
        store.start_managed_work(&runtime.run_id,&runtime.runtime_token,&assignment.id,None).unwrap();
        s.refresh();
        assert_eq!(s.taskbar_progress(),Progress::Busy);
        s.error="Synthetic failure".into();
        assert_eq!(s.taskbar_progress(),Progress::Error);
        s.error.clear();
        s.questions.push(crate::store::QuestionRequest{
            question_id:"q".into(),request_id:"r".into(),question:"Choose".into(),
            options:vec!["A".into(),"B".into()],status:"pending".into(),response_message_id:None,
        });
        assert_eq!(s.taskbar_progress(),Progress::Paused);
        s.questions.clear();
        store.disconnect_managed_runtime(&runtime.run_id,&runtime.runtime_token,Some(&assignment.id),"stop_turn").unwrap();
        s.refresh();
        assert_eq!(s.taskbar_progress(),Progress::None);
    }
}

#[cfg(test)]
mod reactive_view_tests{
    use super::*;
    #[test]
    fn native_composition_mounts_only_visible_branches() {
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();let mut state=State::new(store,"test".into());
        state.parsed.insert(1,Presentation::parse(r#"```agent-ui
{"type":"document","state":{"page":"a","n":1,"expanded":false},"children":[{"type":"carousel","var":"page","slides":[{"label":"A","value":"a","children":[{"type":"popover","label":"Options","children":[{"type":"value","label":"Value","value":{"var":"n"}}]}]},{"label":"B","value":"b","children":[{"type":"disclosure","var":"expanded","title":"Branch","indent":true,"children":[{"type":"value","label":"Value","value":{"var":"n"}}]}]}]}]}
```"#));
        let scope=presentation::Scope{message:1,block:0};
        presentation::reset_render_build_counts();
        let mut rt=rune::Runtime::new(state,|s:&State,_|{let body=s.parsed[&1].render(1,s,&presentation::kit(),"test");rune_kit::root(body,[presentation::message_popup_host()])},(700.,600.),rune::Env::new(true,1.));
        rt.frame(0.);
        let builds=presentation::render_build_counts();let path="root-0-slide-61-0";
        assert!(builds.contains_key(path),"{builds:?}");assert!(!builds.keys().any(|k|k.contains("-popup")||k.contains("slide-62")),"{builds:?}");
        rt.update(|s,_|s.visual.active_popup=Some((scope,path.to_owned())));rt.frame(0.016);
        assert!(presentation::render_build_counts().contains_key("root-0-slide-61-0-popup-0"));
        assert!(rt.elements().iter().any(|e|e.key.as_deref()==Some("v-1-0-root-0-slide-61-0-content")));
        rt.update(|s,_|{s.visual.active_popup=None;s.visual.set(scope,"page".into(),crate::dsl::RuntimeValue::Text("b".into()));});rt.frame(0.016);
        let builds=presentation::render_build_counts();assert!(builds.contains_key("root-0-slide-62-0"));assert!(!builds.contains_key("root-0-slide-62-0-0"));
        rt.update(|s,_|s.visual.set(scope,"expanded".into(),crate::dsl::RuntimeValue::Bool(true)));rt.frame(0.016);
        assert!(presentation::render_build_counts().contains_key("root-0-slide-62-0-0"));
    }
    #[test]
    fn native_memo_rebuilds_only_affected_pure_subtrees(){
        let store=Store::open(std::path::Path::new(":memory:")).unwrap();let mut state=State::new(store,"test".into());
        let view=Presentation::parse(r#"```agent-ui
{"type":"document","state":{"n":1,"m":2,"unrelated":false},"children":[{"type":"card","title":"Stable","children":[{"type":"text","text":"Constant"},{"type":"value","label":"M","value":{"var":"m"}}]},{"type":"value","label":"N","value":{"var":"n"}},{"type":"button","label":"Reset","action":{"kind":"reset"}}]}
```"#);
        state.parsed.insert(1,view);presentation::reset_render_build_counts();
        let mut rt=rune::Runtime::new(state,|s:&State,_|s.parsed[&1].render(1,s,&presentation::kit(),"test"),(700.,600.),rune::Env::new(true,1.));
        rt.frame(0.);let initial=presentation::render_build_counts();assert!(initial.contains_key("root-0-0"),"{initial:?}");
        let scope=presentation::Scope{message:1,block:0};
        rt.update(|s,_|s.visual.set(scope,"unrelated".into(),crate::dsl::RuntimeValue::Bool(true)));rt.frame(0.016);
        let changed=presentation::render_build_counts();assert_eq!(changed["root-0"],initial["root-0"]);assert_eq!(changed["root-1"],initial["root-1"]);
        rt.update(|s,_|s.visual.set(scope,"n".into(),crate::dsl::RuntimeValue::Num(7.)));rt.frame(0.016);
        let changed=presentation::render_build_counts();assert_eq!(changed["root-0"],initial["root-0"]);assert_eq!(changed["root-1"],initial["root-1"]+1);
        rt.update(|s,_|s.visual.set(scope,"m".into(),crate::dsl::RuntimeValue::Num(4.)));rt.frame(0.016);
        let changed=presentation::render_build_counts();assert_eq!(changed["root-0"],initial["root-0"]+1);assert_eq!(changed["root-0-0"],initial["root-0-0"]);assert_eq!(changed["root-0-1"],initial["root-0-1"]+1);
        println!("Actual Render::node builds: initial {initial:?}; after 3 updates {changed:?}");
    }
}
