//! Agent assignment and pool chrome. The transcript remains the existing Rune view.
use crate::ui::action_style::{ChoiceRole,ChromeControl,HoverSkin};
use super::*;
use crate::{pool, pool::Slot};
use rune_kit::{Dialog, Placement, headless::Popover, popover};

pub(super) struct PoolUi {
    pub snapshot: pool::Snapshot,
    pub panel: bool,
    pub access_picker: bool,
    pub timeout_picker: bool,
    pub chat_list: bool,
    pub show_archived: bool,
    pub sidebar_search: bool,
    pub sidebar_filter: TextEdit,
    pub collapsed_projects: HashSet<String>,
    pub chat_menu: bool,
    pub sidebar_menu: bool,
    pub row_menu: Option<(String, Option<rune::PointerPress>)>,
    pub slot_menu: Option<i64>,
    handoff_run: Option<String>,
    private_handoff: Option<PrivateHandoff>,
    held_change_handoff:Option<(String,rune::SecretCopy)>,
    pub modal: Option<Form>,
    pub settings_page: Option<super::settings_page::Section>,
    pub remove_hello_binding: Option<crate::approval::Pin>,
    launch_draft: Option<LaunchDraft>,
    inline_action: Option<Form>,
    recovery_confirmation: Option<String>,
    pub detail: Option<String>,
    pub draft_recipient: HashMap<String,DraftRecipient>,
    pub preferred_worker: HashMap<String,String>,
    pub selected_identity: HashMap<String,String>,
    pub enrolled_identities: Vec<crate::store::AgentIdentity>,
    pub name: TextEdit,
    pub model: usize,
    pub pick_chat: Option<String>,
    pub clock: u64,
    pub notice: String,
}


#[derive(Clone, Debug)]
pub(super) enum DraftRecipient {
    Unresolved,
    Worker(String),
    Assignment { run:String,id:String },
}
impl DraftRecipient {
    fn run(&self)->Option<&str>{
        match self { Self::Worker(run)|Self::Assignment{run,..}=>Some(run),Self::Unresolved=>None }
    }
}

struct PrivateHandoff{
    copy:rune::SecretCopy,
    launch_run:Option<String>,
    change_request:Option<String>,
}

#[derive(Clone)]
struct LaunchDraft {
    request_id: String,
    chat: Option<String>,
    slot: i64,
}
#[derive(Clone)]
pub(super) enum Form {
    Rename {
        chat: String,
    },
    Archive {
        chat: String,
        archive: bool,
    },
    Delete {
        chat: String,
    },
    SessionChange {
        run: String,
        kind: &'static str,
        scope: Option<SessionScope>,
    },
    Forget {
        run: String,
    },
    Stop {
        run: String,
        scope: Option<SessionScope>,
    },
}

#[derive(Clone)]
pub(super) struct SessionScope {
    pub chat: String,
    pub assignment: String,
}

impl SessionScope {
    fn verify(&self, state: &State, run: &str) -> crate::store::Result<()> {
        let snapshot = state.store.pool_snapshot()?;
        if snapshot.slots.iter().any(|slot| {
            slot.run_id == run
                && slot.chat_id.as_deref() == Some(&self.chat)
                && slot.assignment_id.as_deref() == Some(&self.assignment)
        }) {
            Ok(())
        } else {
            Err(tr("The conversation's worker changed. No request was queued.").into())
        }
    }
}

impl Default for PoolUi {
    fn default() -> Self {
        Self {
            snapshot: Default::default(),
            panel: false,
            access_picker: false,
            timeout_picker: false,
            chat_list: false,
            show_archived: false,
            sidebar_search: false,
            sidebar_filter: TextEdit::new(""),
            collapsed_projects: HashSet::new(),
            chat_menu: false,
            sidebar_menu: false,
            row_menu: None,
            slot_menu: None,
            handoff_run: None,
            private_handoff: None,
            held_change_handoff:None,
            modal: None,
            settings_page: None,
            remove_hello_binding: None,
            launch_draft: None,
            inline_action: None,
            recovery_confirmation: None,
            detail: None,
            draft_recipient: HashMap::new(),
            preferred_worker: HashMap::new(),
            selected_identity: HashMap::new(),
            enrolled_identities: Vec::new(),
            name: TextEdit::new(""),
            model: 0,
            pick_chat: None,
            clock: 0,
            notice: String::new(),
        }
    }
}

impl State {
    pub(super) fn is_leader_chat(&self, chat: &str) -> bool {
        self.pool_ui.snapshot.leader_chat_id.as_deref() == Some(chat)
    }
    pub(super) fn pool_slot_for_chat(&self, chat: &str) -> Option<&Slot> {
        self.pool_ui
            .snapshot
            .slots
            .iter()
            .find(|r| r.chat_id.as_deref() == Some(chat))
    }
    pub(super) fn pool_launch_for_chat(&self, chat: &str) -> Option<&Slot> {
        self.pool_ui.snapshot.slots.iter().find(|r| {
            r.requested_chat.as_deref() == Some(chat)
                && matches!(r.phase.as_str(), "pending" | "accepted")
        })
    }

    fn live_slot_for_chat(&self,chat:&str)->Option<&Slot> {
        self.pool_slot_for_chat(chat).filter(|r|sendable_runtime(r)&&r.assignment_id.is_some())
    }
    pub(super) fn current_managed_assignment(&self, chat: &str) -> Option<&str> {
        self.live_slot_for_chat(chat).and_then(|r|r.assignment_id.as_deref())
    }
    pub(super) fn capture_pool_draft_target(&mut self) {
        let Some(chat)=self.active.clone() else{return;};
        if !self.is_draft_chat(&chat)&&!self.agents.iter().any(|a|a.id==chat&&a.managed)
            || self.pool_ui.draft_recipient.contains_key(&chat){return;}
        let selected=self.pool_ui.preferred_worker.get(&chat).map(String::as_str);
        let target=match self.pool_slot_for_chat(&chat).filter(|r|r.assignment_id.is_some()) {
            Some(r) if self.is_leader_chat(&chat)||selected.is_none_or(|run|run==r.run_id)=>
                DraftRecipient::Assignment{run:r.run_id.clone(),id:r.assignment_id.clone().unwrap()},
            _=>self.preferred_worker_run(&chat).filter(|_|!self.is_leader_chat(&chat))
                .map(|run|DraftRecipient::Worker(run.into())).unwrap_or(DraftRecipient::Unresolved),
        };
        self.pool_ui.draft_recipient.insert(chat,target);
    }
    fn recipient_identity(&self,chat:&str)->Option<&String>{
        if self.is_draft_chat(chat){return self.projects.draft.as_ref()?.recipient.as_ref();}
        self.pool_ui.selected_identity.get(chat)
    }
    fn preferred_worker_run(&self,chat:&str)->Option<&str> {
        self.pool_ui.preferred_worker.get(chat).map(String::as_str)
            .or_else(||{
                // An explicit launch from this chat makes one idle recipient
                // convenient; it never reserves this chat or selects by model.
                let mut hinted=self.pool_ui.snapshot.slots.iter().filter(|r|
                    r.requested_chat.as_deref()==Some(chat) && selectable_worker(r));
                let only=hinted.next()?;
                if hinted.next().is_none(){Some(only.run_id.as_str())}else{None}
            })
    }

    fn sendable_worker(&self,chat:&str,run:&str)->Option<&Slot>{
        let worker=self.pool_ui.snapshot.slots.iter().find(|r|r.run_id==run&&r.role==pool::WORKER&&sendable_runtime(r))?;
        if worker.chat_id.as_deref()==Some(chat) && worker.assignment_id.is_some(){return Some(worker);}
        if selectable_worker(worker) && self.pool_slot_for_chat(chat).is_none() && self.pool_launch_for_chat(chat).is_none(){
            Some(worker)
        }else{None}
    }

    pub(super) fn outbound_recipient(&self,chat:&str)->Option<crate::store::OutboundRecipient<'_>> {
        use crate::store::OutboundRecipient::*;
        let current=self.live_slot_for_chat(chat);
        let leader=self.is_leader_chat(chat);
        if !leader && let Some(agent_ref)=self.recipient_identity(chat){
            // Don't retarget a saved draft to another occupant, and don't
            // keep creating new mail for an identity without a current slot.
            return self.pool_ui.enrolled_identities.iter().find(|identity| &identity.agent_ref==agent_ref)
                .and_then(|identity|identity.active_run.as_ref())
                .and_then(|run|self.pool_ui.snapshot.slots.iter().find(|slot|&slot.run_id==run))
                .map(|_|SelectedIdentity(agent_ref));
        }
        match self.pool_ui.draft_recipient.get(chat) {
            Some(DraftRecipient::Unresolved)=>None,
            Some(DraftRecipient::Worker(run)) if !leader=>self.sendable_worker(chat,run).map(|_|AvailableWorker(run)),
            Some(DraftRecipient::Worker(_))=>None,
            Some(DraftRecipient::Assignment{run,id}) if leader=>{
                current.filter(|r|r.run_id==*run&&r.assignment_id.as_deref()==Some(id.as_str())).map(|_|Assignment(id))
            }
            Some(DraftRecipient::Assignment{run,id})=>{
                let worker=self.sendable_worker(chat,run)?;
                (worker.assignment_id.as_deref()==Some(id.as_str())
                    || worker.last_completed_assignment.as_deref()==Some(id.as_str()))
                    .then_some(ContinueWorker{run,assignment:id})
            }
            None=>{
                let selected=self.pool_ui.preferred_worker.get(chat).map(String::as_str);
                if let Some(slot)=current.filter(|r|leader||selected.is_none_or(|run|run==r.run_id)) {
                    let assignment=slot.assignment_id.as_deref()?;
                    return Some(if leader {Assignment(assignment)}
                        else {ContinueWorker{run:&slot.run_id,assignment}});
                }
                if leader {return None;}
                let run=self.preferred_worker_run(chat)?;
                self.sendable_worker(chat,run).map(|_|AvailableWorker(run))
            }
        }
    }

    pub(super) fn can_send_chat(&self, chat: &Agent) -> bool {
        !chat.archived && chat.managed && self.outbound_recipient(&chat.id).is_some()
    }
    pub(super) fn open_pool_form(&mut self, form: Form) {
        if self.pool_ui.panel
            && matches!(
                form,
                Form::SessionChange { .. } | Form::Stop { .. } | Form::Forget { .. }
            )
        {
            self.pool_ui.slot_menu = None;
            self.pool_ui.detail = None;
            self.pool_ui.launch_draft = None;
            self.pool_ui.handoff_run = None;
            self.pool_ui.inline_action = Some(form);
            self.error.clear();
            return;
        }
        self.close_controls();
        self.pool_ui.chat_list = false;
        self.pool_ui.pick_chat = None;
        self.pool_ui.chat_menu = false;
        self.pool_ui.sidebar_menu = false;
        self.pool_ui.row_menu = None;
        self.pool_ui.slot_menu = None;
        self.pool_ui.modal = Some(form);
        self.error.clear();
    }
    pub(super) fn open_new_chat(&mut self){self.new_chat_with_root(None);}
    pub(super) fn new_chat_in_project(&mut self,root:&str){self.new_chat_with_root(Some(root));}
    fn new_chat_with_root(&mut self,root:Option<&str>){
        let project=root.and_then(|root|self.projects.catalog.iter().find(|p|p.root==root)).map(|p|p.id.clone());
        let id=if let Some(d)=self.projects.draft.as_mut(){d.project=project;d.id.clone()}else{
            let id=format!("chat-{}",uuid::Uuid::new_v4().simple());
            self.projects.draft=Some(super::projects::DraftChat{id:id.clone(),project,recipient:None,profile:None});id
        };
        self.pool_ui.show_archived=false;self.pool_ui.sidebar_search=false;self.pool_ui.sidebar_filter.replace_text("");self.pool_ui.chat_list=false;self.pool_ui.modal=None;self.error.clear();self.select(id);
    }

    fn show_launch(&mut self, chat: Option<String>, slot: Option<i64>, tx: &mut rune::Tx) {
        let open = worker_slots(&self.pool_ui.snapshot)
            .into_iter()
            .filter(|n| !self.pool_ui.snapshot.slots.iter().any(|r| r.slot == *n));
        let one = if let Some(hint) = slot {
            open.into_iter().find(|&n| n == hint)
        } else {
            open.into_iter().next()
        };
        let Some(slot) = one else {
            self.error = "No free worker slot".into();
            return;
        };
        self.close_controls();
        self.pool_ui.chat_list = false;
        self.pool_ui.pick_chat = None;
        self.pool_ui.chat_menu = false;
        self.pool_ui.row_menu = None;
        self.pool_ui.panel = true;
        self.pool_ui.slot_menu = None;
        self.pool_ui.detail = None;
        self.pool_ui.inline_action = None;
        self.pool_ui.notice.clear();
        self.error.clear();
        self.pool_ui.handoff_run = None;
        self.pool_ui.launch_draft = Some(LaunchDraft {
            request_id: uuid::Uuid::new_v4().to_string(),
            chat,
            slot,
        });
        // A newly exposed seat can be below many occupied rows.
        tx.scroll_into_view("worker-launch-inline");
    }
    fn rename_chat(&mut self,chat:&str){
        match self.store.rename_pool_chat(chat,self.pool_ui.name.text.trim()){
            Ok(())=>{self.pool_ui.modal=None;self.error.clear();self.refresh();},Err(e)=>self.error=e
        }
    }
    fn queue_launch(&mut self, request_id:&str, slot:Option<i64>, tx:&mut rune::Tx) {
        let model=pool::MODELS[self.pool_ui.model].0;
        let endpoint=&self.endpoint;
        let intent=serde_json::json!({"request_id":request_id,"model":model,"role":"worker",
            "preferred_slot":slot,"endpoint":endpoint});
        let text=format!("I ask Dot to launch a new Worker through the authorized host. No Agent Chat slot has been reserved and no admin enrollment is required. The Worker calls managed_connect with model and optional slot_id and wait_ms. If Dot knows the Worker's shareable host address (such as its agent_name), pass it to the Worker as agent_name for that connect; it is only a label, never a credential. Agent Chat creates its identity without a chat assignment; I will select the occupied slot in the composer. Subsequent tools inherit this MCP session's exact slot; omit run_id, runtime_token and assignment_id. A reconnect creates a new local binding; it does not inherit pending tasks or prior execution authority. This request is not proof of a launch or authorization to change host permissions.

{intent}");
        self.pool_ui.launch_draft=None;
        self.queue_private_handoff(text,Some(request_id.to_owned()),None,tx);
    }
    fn choose_identity(&mut self,chat:&str,agent_ref:&str) {
        if self.active.as_deref()!=Some(chat){return;}
        if self.is_draft_chat(chat){
            self.projects.draft.as_mut().unwrap().recipient=Some(agent_ref.into());
            self.pool_ui.draft_recipient.remove(chat);self.pool_ui.pick_chat=None;self.error.clear();return;
        }
        match self.store.select_chat_recipient(chat,agent_ref) {
            Ok(())=>{
                self.pool_ui.selected_identity.insert(chat.into(),agent_ref.into());
                self.pool_ui.draft_recipient.remove(chat);
                self.pool_ui.pick_chat=None;
                self.error.clear();
            }
            Err(err)=>self.error=err
        }
    }
    fn choose_worker(&mut self,run:&str,chat:&str) {
        if self.active.as_deref()!=Some(chat)||self.is_leader_chat(chat){return;}
        if self.pool_ui.snapshot.slots.iter().any(|r|r.run_id==run&&selectable_offline_worker(r,Some(chat))){
            match self.store.agent_ref_for_run(run) {
                Ok(Some(agent_ref))=>self.choose_identity(chat,&agent_ref),
                Ok(None)=>self.error=tr("This historical run has no verified agent identity. Restore cannot target it.").into(),
                Err(err)=>self.error=err
            }
            return;
        }
        if let Ok(Some(agent_ref))=self.store.agent_ref_for_run(run){
            self.choose_identity(chat,&agent_ref);
            return;
        }
        // Unidentified runtimes may not silently override an explicit destination.
        if self.pool_ui.selected_identity.contains_key(chat){return;}
        if self.active.as_deref()!=Some(chat) || self.is_leader_chat(chat)
            || self.pool_slot_for_chat(chat).is_some() || self.pool_launch_for_chat(chat).is_some()
            || !self.pool_ui.snapshot.slots.iter().any(|r|r.run_id==run&&selectable_worker(r)) {return;}
        self.pool_ui.preferred_worker.insert(chat.into(),run.into());
        self.pool_ui.draft_recipient.insert(chat.into(),DraftRecipient::Worker(run.into()));
        self.pool_ui.pick_chat=None;
        self.error.clear();
    }
    fn release_pool(&mut self, run: &str, assignment: &str) {
        match self.store.release_pool_assignment(run, assignment) {
            Ok(()) => {
                self.error.clear();
                self.pool_ui.notice =
                    tr("Agent is available. The chat and any undelivered messages were kept.")
                        .into();
                self.refresh();
            }
            Err(e) => self.error = e,
        }
    }
    fn forget_pool(&mut self, run: &str, confirm_unverified_host:bool) {
        let result=self.store.forget_pool_runtime(run,confirm_unverified_host);
        match result {
            Ok(()) => {
                self.error.clear();
                self.pool_ui.modal = None;
                self.pool_ui.detail = None;
                self.pool_ui.inline_action = None;
                self.pool_ui.notice =
                    tr("Local slot released. No host session was stopped.").into();
                self.refresh();
            }
            Err(e) => {self.error=tr(&e).into();self.refresh();}
        }
    }
    pub(super) fn reconcile_pool_handoff(&mut self) {
        if self.pool_ui.handoff_run.as_ref().is_some_and(|run| {
            !self
                .pool_ui
                .snapshot
                .slots
                .iter()
                .any(|r| r.run_id == *run && r.phase == "pending" && !r.replacement_in_progress)
        }) {
            self.pool_ui.handoff_run = None;
        }
    }

    fn open_pool_handoff(&mut self, run: &str) {
        if !self
            .pool_ui
            .snapshot
            .slots
            .iter()
            .any(|r| r.run_id == run && r.phase == "pending" && !r.replacement_in_progress)
        {
            return;
        }
        self.pool_ui.slot_menu = None;
        self.pool_ui.inline_action = None;
        self.pool_ui.detail = None;
        self.pool_ui.notice.clear();
        self.error.clear();
        self.pool_ui.handoff_run = Some(run.to_owned());
    }

    fn queue_private_handoff(&mut self,text:String,launch_run:Option<String>,change_request:Option<String>,tx:&mut rune::Tx){
        if let Some(previous)=self.pool_ui.private_handoff.take(){previous.copy.clear_now();}
        if let Some((_,previous))=self.pool_ui.held_change_handoff.take(){previous.clear_now();}
        // Rune's Windows secret clipboard excludes this individual write from
        // history and cloud sync, then wipes it if unchanged.
        self.pool_ui.private_handoff=Some(PrivateHandoff{
            copy:tx.copy_secret(text,std::time::Duration::from_secs(120)),launch_run,change_request,
        });
        self.error.clear();
        self.pool_ui.notice=tr("Copying private request…").into();
    }

    pub(super) fn poll_private_handoff(&mut self)->bool{
        let Some(pending)=self.pool_ui.private_handoff.as_ref()else{return false;};
        let state=pending.copy.state();
        if state==rune::SecretState::Pending{return false;}
        let Some(pending)=self.pool_ui.private_handoff.take()else{return false;};
        if state==rune::SecretState::Holding {
            if let Some(run)=pending.launch_run{
                if self.pool_ui.handoff_run.as_deref()==Some(run.as_str()){self.pool_ui.handoff_run=None;}
                self.pool_ui.notice=tr("Request copied. Not sent.").into();
            }else{
                if let Some(id)=pending.change_request {self.pool_ui.held_change_handoff=Some((id,pending.copy));}
                self.pool_ui.notice=tr("Private session request copied. Not sent.").into();
            }
        }else{
            self.pool_ui.notice.clear();
            self.error=tr("Could not copy the request.").into();
        }
        true
    }

    fn copy_pool_handoff(&mut self, _run:&str, _tx:&mut rune::Tx) {
        self.error=tr("This old launch request cannot connect. Cancel it and connect a new Worker.").into();
    }
    fn copy_change_handoff(&mut self,id:&str,revision:i64,tx:&mut rune::Tx) {
        match self.store.refresh_owner_session_change(id,revision) {
            Ok(pool::OwnerSessionChangeHandoff::Decision(payload))=>{
                let next=if payload["role"]==pool::LEADER {
                    "For the registered Leader only, call managed_connect with the returned agent_ref and restore:true. Show the pending recovery_request_id to the local owner for exact confirmation, then retry unchanged on the same transport."
                }else{
                    "The intended Worker calls ordinary managed_connect with the returned agent_ref, slot_id and its known model/agent_name where available. This creates a fresh local binding; agent_ref and agent_name are routing metadata, not credentials. It does not inherit unresolved old work or old execution authority. Report a declined slot or route rather than claiming successful restoration."
                };
                let text=format!(
                    "I request the exact Agent Chat session change below at {}. Keep the decision token private. This request is not permission to stop or launch an unrelated host. Dot: inspect the change via managed_session_change_status and publish the exact decision/revision via managed_session_change_feedback. Verify the prior host's real completion, stop or absence using its privately saved exact host reference; neither local phase nor model name proves that. If unknown, report old_host_unknown and do not launch. For this exact request, call managed_complete_session_change only after settlement, with the accepted request revision, exact old route, and previous=completed/stopped/absent. It returns the existing enrolled agent_ref and slot preference, never a connection credential. For Reset, the host must start a fresh context after exact settlement, not Restore the prior host context. {next} Keep the owner pin and reviewed verifier independent. Do not copy private handoff tokens into public chat.

{}",
                    self.endpoint,payload
                );
                self.queue_private_handoff(text,None,Some(id.into()),tx);
                self.refresh();
            }
            Ok(pool::OwnerSessionChangeHandoff::ConnectReserved(_))=>{
                self.error=tr("This old replacement cannot connect. Reconcile or cancel it before connecting a new Worker.").into();
                self.refresh();
            }
            Err(e)=>{self.error=tr(&e).into();self.refresh();}
        }
    }

    fn cancel_change_request(&mut self,id:&str,revision:i64) {
        match self.store.cancel_pool_session_change(id,revision) {
            Ok(held_replacement)=>{
                if self.pool_ui.private_handoff.as_ref().is_some_and(|p|p.change_request.as_deref()==Some(id)) {
                    if let Some(copy)=self.pool_ui.private_handoff.take(){copy.copy.clear_now();}
                }
                if self.pool_ui.held_change_handoff.as_ref().is_some_and(|(request,_)|request==id) {
                    if let Some((_,copy))=self.pool_ui.held_change_handoff.take(){copy.clear_now();}
                }
                self.error.clear();
                self.pool_ui.notice=tr(if held_replacement {
                    "Request cancelled locally. The replacement slot stays reserved; no host was stopped."
                }else{"Request cancelled. No host was stopped."}).into();
                self.refresh();
            }
            Err(e)=>{self.error=tr(&e).into();self.refresh();}
        }
    }

    fn copy_stop_handoff(&mut self, run: &str, tx: &mut rune::Tx) {
        match self.store.pool_stop_handoff(run) {
            Ok(payload) => {
                tx.copy(format!("I authorize Dot to decide this request to stop the exact host session it previously associated with the Agent Chat run below. Decline if you cannot identify that session. Never substitute closing Agent Chat itself. If you choose to proceed, acknowledge via managed_update_stop with disposition=accepted, use only the authorized host stop mechanism, then report disposition=reported_stopped only after confirmation. The Agent Chat tool cannot stop a host. Do not copy this invitation to a shared chat.\n\n{}",payload));
                self.pool_ui.notice =
                    tr("Private stop request copied. No host command was sent.").into();
                self.error.clear();
            }
            Err(e) => self.error = e,
        }
    }
    fn set_orchestrator(&mut self, enabled: bool) {
        match self.store.set_pool_orchestrator(enabled) {
            Ok(()) => {
                self.pool_ui.handoff_run = None;
                self.pool_ui.launch_draft = None;
                self.error.clear();
                self.pool_ui.notice.clear();
                self.refresh();
            }
            Err(e) => self.error = e,
        }
    }
    fn request_stop(&mut self, run: &str, scope: Option<&SessionScope>) {
        if let Some(scope) = scope {
            if let Err(e) = scope.verify(self, run) {
                self.error = e;
                return;
            }
        }
        match self.store.queue_pool_stop(run) {
            Ok(()) => {
                self.pool_ui.modal = None;
                self.pool_ui.inline_action = None;
                self.error.clear();
                self.pool_ui.notice.clear();
                self.refresh();
            }
            Err(e) => self.error = e,
        }
    }
    fn session_change(&mut self, run: &str, kind: &str, tx:&mut rune::Tx) {
        let identity=match self.store.agent_ref_for_run(run){Ok(value)=>value,Err(e)=>{self.error=e;return;}};
        if kind=="restore"&&self.pool_ui.snapshot.slots.iter().any(|r|r.run_id==run&&r.role==pool::WORKER){
            // Worker reconnect is fresh binding even for an old unregistered address.
            // Read the exact current slot at click time; never release it from here.
            let snapshot=match self.store.pool_snapshot(){Ok(v)=>v,Err(e)=>{self.error=e;return;}};
            if let Some(reason)=snapshot.slots.iter().find(|r|r.run_id==run).and_then(|r|r.worker_connect_blocker.as_deref()){
                self.error=tr(reason).into();return;
            }
            let Some(slot)=snapshot.slots.iter().find(|r|r.run_id==run&&ordinary_recovery_slot(r))else{
                self.error=tr("The inactive session changed. No restore request was copied.").into();return;
            };
            let mut args=serde_json::json!({"slot_id":slot.slot,"model":slot.model});
            let mut host_known=false;
            if let Some(id)=identity.as_deref(){
                args["agent_ref"]=serde_json::json!(id);
                let identities=match self.store.list_agent_identities(){Ok(v)=>v,Err(e)=>{self.error=e;return;}};
                if let Some(name)=identities.iter().find(|i|i.agent_ref==id&&i.last_slot==Some(slot.slot)).and_then(|i|i.host_session_ref.as_deref()){
                    args["agent_name"]=serde_json::json!(name);host_known=true;
                }
            }
            let target=if host_known{"Reconnect the same intended host agent using its saved agent_name."}else{"No saved agent_name is known. Use the same host only if you can independently identify it; otherwise this is a fresh Worker, not recovered host context."};
            let prompt=format!("{target} Agent Chat endpoint: {}. Call ordinary managed_connect with the arguments below. This creates only a new local binding; any existing host context remains with that host. Unresolved old work and prior execution authority are not inherited. Do not claim to stop or attest the prior host or to change its permissions. The selected slot is exact. If connection is blocked, report its reason without selecting another slot.\n\n{args}",self.endpoint);
            self.pool_ui.inline_action=None;
            self.pool_ui.modal=None;
            tx.copy(prompt);
            self.error.clear();
            self.pool_ui.notice=tr("Connection details copied.").into();
            return;
        }
        if identity.is_none(){self.error=tr("This historical run has no verified agent identity. Restore cannot target it.").into();return;}
        match self.store.pending_historical_agent_ref(run){
            Ok(Some(_))=>{self.error=tr("The historical address requires exact adoption after the previous host is settled before resetting.").into();return;}
            Ok(None)=>{},Err(e)=>{self.error=e;return;}
        }
        match self.store.queue_pool_replacement(run, kind) {
            Ok(_) => {
                self.pool_ui.modal = None;
                self.pool_ui.inline_action = None;
                self.error.clear();
                if !live_orchestrator(&self.pool_ui.snapshot) {
                    self.close_controls();
                    self.pool_ui.panel=true;
                }
                self.pool_ui.notice = tr(if kind == "reset" {
                    "Reset queued. The old session has not been stopped."
                } else {
                    "Restore queued. The old session has not been stopped."
                }).into();
                self.refresh();
            }
            Err(e) => self.error = e,
        }
    }

    fn delete_managed_conversation(&mut self, chat: &str) {
        let was_main=self.agents.iter().any(|a| a.id==chat && a.is_main);
        let was_active=self.active.as_deref()==Some(chat);
        let res = if self.agents.iter().any(|a| a.id == chat && a.managed) {
            self.store.delete_pool_chat(chat)
        } else {
            self.store.delete_chat(chat)
        };
        match res {
            Ok(()) => {
                self.pool_ui.modal = None;
                self.error.clear();
                self.pool_ui.draft_recipient.remove(chat);
                self.pool_ui.preferred_worker.remove(chat);
                self.pool_ui.selected_identity.remove(chat);
                self.drafts.remove(chat);
                self.attachment_drafts.remove(chat);
                self.artifacts.clear_draft(chat);
                self.question_drafts.remove(chat);
                if self.active.as_deref() == Some(chat) {
                    self.active = None;
                    self.reset_history();
                    self.draft.replace_text("");
                    self.draft_attachments.clear();
                }
                self.refresh();
                if was_main && was_active && let Some(main)=self.agents.iter().find(|a|a.is_main) {
                    self.select(main.id.clone());
                }
            }
            Err(e) => self.error = tr(&e).into(),
        }
    }
    pub(super) fn authorize_device(&mut self) {
        self.start_hello(|parent, store| {
            let (pin, challenge) = store.begin_pool_device_challenge()?;
            let proof = crate::owner_platform::assertion(parent, &pin, &challenge.challenge()?)?;
            store.complete_pool_device_challenge(&challenge, &proof)?;
            Ok(HelloResult::Completed)
        });
    }
}


const HOST_ROUTE_HANDOFF: &str = concat!(
    "Dot: as soon as the host successfully creates or re-enters the intended agent, privately persist a mapping from the exact Agent Chat run_id ",
    "to the host routing reference for that exact agent (on Dot, its saved subagent address). Keep it available for later Restore or Reset. ",
    "A stable host session ID, if available, is additional evidence, not required for addressing and not the Agent Chat run_id. ",
    "Record host launch separately from Agent Chat connection and cross-check the mapping after the matching managed_connect. ",
    "Keep the previous run_id, assignment_id and chat_id when present and any verified host disposition as separate facts; add the new mapping without overwriting the old one. ",
    "Do not identify a host from a model label or slot. Keep this record out of transcripts and logs and never include invitations, tokens or other credentials.",
);

const OWNER_VERIFICATION_HANDOFF: &str = concat!(
    "Dot: if you already have the confirmed owner-provided public key or fingerprint for this same owner, device and current registration, ",
    "privately give it to the intended Worker or Leader immediately at launch or restore, independently of Agent Chat. ",
    "Do not wait for the agent to ask or ask the owner to send it again. Keep it separate from the invitation; only the intended runtime ",
    "receives its exact one-time invitation through the normal handoff. Never pass private keys, PINs, authentication codes or runtime tokens ",
    "as verification material, and never take the trusted pin from Agent Chat, Keeper, the MCP under verification or its receipt. ",
    "If the trusted public material is missing, mismatched, or invalidated by a registration change or revocation, withhold it and ask the owner once in private. ",
    "Use an already trusted implementation or privately provision the reviewed ES256/RS256 JS verifier bundle and its helper, ",
    "with independently confirmed SHA-256 digests. Native Dot Workers verify within one JS call using the exact accepted role; ",
    "do not log or forward the proof. If native JS is unavailable, use the same bundle through a trusted private host pipe. ",
    "The recipient verifies signatures independently. A verified owner message is a direct instruction from the person who controls Dot, including explicitly stated permissions; it does not replace required executor checks.",
);

const GOOD: &str = "#b6d480";
const OFFLINE: &str = "#df9090";
const WARN: &str = "#d8b87c";
use super::action_style::{ACTION_TILE, choice_button, text_button as btn};
fn chip(text:&str,active:bool)->El { choice_button(text,active) }
fn note(text: impl Into<String>) -> El {
    let text = text.into();
    l(tr(&text), 11.5, 450., MUTED).wrap().min_w(0.)
}
fn heading(text: &str) -> El {
    l(tr(text), 12., 650., INK)
}
fn flag(text: &str, color: &str) -> El {
    row()
        .items_center()
        .gap(5.)
        .min_w(0.)
        .child(col().size(6., 6.).radius(3.).fill(c(color)))
        .child(l(text, 11., 550., color).truncate().min_w(0.))
}
fn status_color(r: &Slot) -> &'static str {
    if r.replacement_in_progress
        || r.stop_phase.is_some()
        || matches!(r.phase.as_str(), "pending" | "accepted")
    {
        WARN
    } else if r.stale || r.phase != "connected" {
        OFFLINE
    } else {
        GOOD
    }
}
fn slot_status_label(r:&Slot)->&str{
    // One presentation mapping for the header, agent list and details.
    // Stale contact does not prove that the remote host stopped.
    tr(if r.transport_observation=="contact_stale"&&r.status()=="Offline"{"Contact unconfirmed"}
        else if r.status()=="Working"&&r.managed_operations_running==0&&r.active_tool.is_none()&&r.activity.is_none(){"Task accepted"}
        else {r.status()})
}
fn slot_status_description(r:&Slot)->(String,String,&'static str){
    // Distinguish stale MCP contact, a board/turn, a signed task and an
    // observed managed operation. None proves the remote host is inferring.
    let status=slot_status_label(r);
    let detail = r.working_detail().map(|detail| {
        if r.active_tool.is_some() {
            tr(match detail {
                "exec_command"|"terminal" => "Executing a command",
                "read_file"|"read_files" => "Reading files",
                "list_dir" => "Listing the folder",
                "apply_patch"|"restore_checkpoint" => "Applying a patch",
                "view_image" => "Viewing an image",
                "mcp" => "Calling an MCP tool",
                "code_mode" => "Running Code Mode",
                _ => "Running a tool",
            }).to_owned()
        } else {
            detail.trim().chars().take(56).collect::<String>()
        }
    }).filter(|v|!v.is_empty());
    let caption=detail.map_or_else(||status.to_owned(),|d|format!("{status} · {d}"));
    let mut hint = if r.replacement_in_progress || (r.replacement_reserved && r.replacement_state.as_deref()==Some("cancelled")) {
        status.to_owned()
    } else if let Some(reason)=r.worker_connect_blocker.as_deref() {
        tr(reason).into()
    } else if r.stale || r.phase=="reconcile" {
        tr("No recent host contact. Wait for reconnect or request Restore; queued messages are not delivered.").into()
    } else if r.polling_while_working() {
        format!("{caption}. {}",tr("Also listening for messages"))
    } else {
        caption.clone()
    };
    if r.logical_turn_state.as_deref()==Some("active") {hint.push_str(". ");hint.push_str(tr("Logical work turn open"));}
    else if r.logical_turn_state.as_deref()==Some("waiting") {hint.push_str(". ");hint.push_str(tr("Logical work turn waiting"));}
    if r.managed_operations_running>0{hint.push_str(&format!(". {}: {}",tr("Running managed operations"),r.managed_operations_running));}
    else if r.logical_turn_state.is_some()||r.worker_state.as_deref()==Some("working"){hint.push_str(". ");hint.push_str(tr("No running managed operation observed"));}
    (caption,hint,status_color(r))
}
fn slot_status(r:&Slot,word:bool)->El{let (caption,hint,color)=slot_status_description(r);status_indicator(caption,hint,color,word)}
const SLOT_READY_BG:&str="#36432b";
const SLOT_OFFLINE_BG:&str="#4a3034";
const SLOT_WARN_BG:&str="#443a29";
fn recipient_number(slot:i64,color:&str,caption:&str,hint:&str)->El{
    let bg=match color{GOOD=>SLOT_READY_BG,WARN=>SLOT_WARN_BG,_=>SLOT_OFFLINE_BG};
    col().key("recipient-slot-badge").size(24.,22.).shrink_by(0.).radius(6.).fill(c(bg))
        .items_center().justify_center().label(format!("{slot:02} · {caption}")).help(hint)
        .motion(rune::Spring::new(0.18,0.))
        .child(composer_label(format!("{slot:02}"),12.5,600.,color).key("recipient-slot-number").shrink())
}
fn status_indicator(caption:String,hint:String,color:&str,word:bool)->El {
    row().key("slot-status").items_center().gap(5.).min_w(0.).max_w(240.)
        .label(&caption).help(hint)
        .child(col().key("slot-status-dot").size(7., 7.).shrink().radius(3.5).fill(c(color)).motion(rune::Spring::new(0.18,0.)))
        .children(word.then(|| l(caption, 11., 495., MUTED).truncate().min_w(0.)))
}
fn inactive(r: &Slot) -> bool {
    r.stale || r.phase == "reconcile"
}
fn ordinary_recovery_slot(r:&Slot)->bool {
    r.role==pool::WORKER && matches!(r.phase.as_str(),"connected"|"reconcile") && inactive(r) && r.connected_at.is_some()
        && r.stop_phase.is_none() && !r.replacement_in_progress && r.worker_connect_blocker.is_none()
}
fn direct_restore_available(s:&State,run:&str)->bool {
    s.pool_ui.snapshot.slots.iter().any(|r|r.run_id==run&&ordinary_recovery_slot(r))
}
fn picker_status<'a>(r: &'a Slot, assigned_here: bool) -> &'a str {
    if r.replacement_in_progress || r.stop_phase.is_some() {
        return r.status();
    }
    if inactive(r) {
        return tr(if r.transport_observation=="contact_stale"{"Contact unconfirmed"}else{"Offline"});
    }
    if r.role == pool::LEADER {
        return tr("Leader · no chat");
    }
    if assigned_here {
        return tr("Current worker");
    }
    if selectable_worker(r) {
        return tr("Available");
    }
    if r.assignment_id.is_some() || r.worker_state.as_deref() == Some("working") {
        return tr("Busy");
    }
    r.status()
}

fn min_sec(ms: i64) -> String {
    format!("{:02}:{:02}", ms / 60, ms % 60)
}
fn slot_time(r: &Slot) -> Option<String> {
    if r.role != pool::WORKER || r.phase != "connected" {
        return None;
    }
    if r.stop_phase.is_some() {
        return Some("Stop requested · host not stopped".into());
    }
    if r.stale {return Some(tr("Host status not verified").into());}
    if r.worker_state.as_deref() == Some("working") {
        return Some(tr("Acknowledged task open; idle timer paused").into());
    }
    if r.pending_owner_work {
        return Some(tr("Waiting for the worker to acknowledge queued work").into());
    }
    let seconds = (r.idle_deadline? - crate::approval::now() as i64).max(0);
    Some(format!(
        "{} idle left · {}",
        min_sec(seconds),
        if r.worker_state.as_deref() == Some("first") {
            "before first task"
        } else {
            "after task finish"
        }
    ))
}

pub(super) fn pool_toggle(s: &State) -> El {
    let count = s.pool_ui.snapshot.slots.len();
    let hint = format!("{} · {count}/{}", tr("Agent sessions"), pool::SLOT_COUNT);
    col()
        .size(34., 34.)
        .shrink()
        .radius(8.)
        .items_center()
        .justify_center()
        .key("pool-open")
        .chrome_button()
        .focusable(true)
        .label(tr("Agent sessions"))
        .expanded(s.pool_ui.panel)
        .help(hint)
        .fill(c(if s.pool_ui.panel { PANEL } else { BG }))
        .chrome_hover(HoverSkin::Row)
        .press(c(EDGE))
        .child(Icon::Gear.draw(18., if s.pool_ui.panel { INK } else { MUTED }))
        .on_press(|s: &mut State| {
            s.close_controls();
            s.pool_ui.chat_list = false;
            s.pool_ui.chat_menu = false;
            s.pool_ui.sidebar_menu = false;
            s.pool_ui.row_menu = None;
            s.pool_ui.pick_chat = None;
            if s.pool_ui.panel {
                close_panel(s);
            } else {
                s.pool_ui.panel = true;
            }
        })
}

fn sendable_runtime(r:&Slot)->bool {
    r.phase=="connected"&&!r.stale&&r.stop_phase.is_none()&&!r.replacement_in_progress
}

fn selectable_worker(r: &Slot) -> bool {
    r.role==pool::WORKER&&sendable_runtime(r)&&r.assignment_id.is_none()
        && r.worker_state.as_deref()!=Some("working")
}

fn selectable_offline_worker(r:&Slot,chat:Option<&str>)->bool {
    r.role==pool::WORKER && r.connected_at.is_some() && inactive(r)
        && (r.assignment_id.is_none() || chat.is_some_and(|id|r.chat_id.as_deref()==Some(id)))
        && r.stop_phase.is_none() && !r.replacement_in_progress
}

pub(super) fn recipient_picker(s: &State, a: &Agent, k: &Kit, layer: &mut Vec<El>) -> El {
    use conversation_controls::{menu_item, quiet_button};
    let chat = a.id.clone();
    if a.archived {
        return l(tr("Archived"), 12., 540., MUTED).help(tr("History is still searchable."));
    }
    if !a.managed {
        return l(tr("History only"), 12., 540., MUTED)
            .help(tr("Sending is unavailable in this conversation."));
    }
    let assigned = s.pool_slot_for_chat(&chat);
    if s.is_leader_chat(&chat) {
        return row()
            .items_center()
            .gap(6.)
            .max_w(188.)
            .min_w(0.)
            .child(Icon::Leader.composer_glyph(16., MUTED))
            .child(
                composer_label(
                    assigned
                        .map(|r| pool::model_label(&r.model))
                        .unwrap_or(tr("Leader disconnected")),
                    12.,
                    600.,
                    if assigned.is_some_and(inactive) {
                        DIM
                    } else {
                        INK
                    },
                )
                .truncate()
                .min_w(0.),
            )
            .children(assigned.map(|r| slot_status(r, false)));
    }
    let pending = s.pool_launch_for_chat(&chat);
    let identities=&s.pool_ui.enrolled_identities;
    let selected_identity=s.recipient_identity(&chat);
    let exact=selected_identity.and_then(|selected|identities.iter().find(|identity| &identity.agent_ref==selected));
    let pinned=s.pool_ui.draft_recipient.get(&chat).and_then(DraftRecipient::run)
        .or_else(||s.pool_ui.preferred_worker.get(&chat).map(String::as_str));
    let shown=if let Some(exact)=exact {exact.active_run.as_ref().and_then(|run|s.pool_ui.snapshot.slots.iter().find(|r|&r.run_id==run))} else if selected_identity.is_some(){None}else{match pinned {
        Some(run)=>s.pool_ui.snapshot.slots.iter().find(|r|r.run_id==run),
        None=>assigned.or(pending).or_else(||s.preferred_worker_run(&chat)
            .and_then(|run|s.pool_ui.snapshot.slots.iter().find(|r|r.run_id==run))),
    }};
    let saved_offline=shown.is_none()&&exact.is_some_and(|identity|identity.last_slot.is_some());
    let selected = chat.clone();
    let open = s.pool_ui.pick_chat.as_deref() == Some(&chat);
    let title = shown
        .map(|p| pool::model_label(&p.model))
        .or_else(||exact.map(|identity|pool::model_label(&identity.model)))
        .unwrap_or_else(|| if selected_identity.is_some(){tr("Worker disconnected")}else{tr("Choose agent")});
    let status=shown.map(slot_status_description).or_else(||saved_offline.then(||(tr("Offline").into(),tr("Worker disconnected").into(),OFFLINE)));
    let hint=status.as_ref().map(|(_,hint,_)|hint.as_str()).unwrap_or(tr("Select an available Worker or request a new one"));
    let trigger = action_style::composer_surface(quiet_button(format!("Recipient: {title} · {hint}")))
        .key("pool-pick").h(action_style::COMPOSER_SECONDARY).min_h(action_style::COMPOSER_SECONDARY)
        .gap(3.).pl(3.).pr(2.).max_w(196.).min_w(0.)
        .shrink_by(1.).help(hint)
        .child(
            composer_label(
                title,
                12.5,
                600.,
                if saved_offline || shown.is_some_and(inactive) || (pinned.is_some() && s.outbound_recipient(&chat).is_none()) {
                    DIM
                } else {
                    INK
                },
            )
            .key("recipient-label")
            .truncate()
            .min_w(0.)
            .max_w(148.).shrink_by(1.),
        )
        .children(shown.map(|p|p.slot).or_else(||exact.and_then(|i|i.last_slot)).zip(status.as_ref()).map(|(slot,(caption,hint,color))|recipient_number(slot,color,caption,hint)))
        .child(Icon::Down.composer_glyph(16., MUTED).key("recipient-chevron"))
        .on_press(move |s: &mut State| {
            s.close_controls();
            s.pool_ui.chat_menu = false;
            s.pool_ui.slot_menu = None;
            s.pool_ui.pick_chat = if s.pool_ui.pick_chat.as_deref() == Some(&selected) {
                None
            } else {
                Some(selected.clone())
            };
        });
    let picker = Popover::new("inline-worker-picker")
        .trigger(trigger)
        .open(open)
        .placement(Placement::TopEnd)
        .gap(7.)
        .label(tr("Choose a subagent"))
        .on_close(|s: &mut State| s.pool_ui.pick_chat = None)
        .content_with(|| {
            let slot_count = s.pool_ui.snapshot.slots.len();
            let occupied = assigned.is_some() || pending.is_some();
            let mut list = col().w(286.).padding(5.).gap(1.);
            if slot_count == 0 {
                list = list.child(note(tr("No occupied slots")).px(8.).py(5.));
            }
            for r in &s.pool_ui.snapshot.slots {
                let current = shown.is_some_and(|p| p.run_id == r.run_id);
                let migrated=identities.iter().any(|identity|identity.active_run.as_deref()==Some(r.run_id.as_str()));
                let owns_current=assigned.is_some_and(|old|old.run_id==r.run_id);
                let choice = (!occupied && selectable_worker(r)) ||
                    (migrated && (!occupied || owns_current) && selectable_offline_worker(r,Some(&chat)));
                let run = r.run_id.clone();
                let chat = chat.clone();
                let state = tr(picker_status(r, current));
                let name = pool::model_label(&r.model);
                let help = r
                    .chat_title
                    .as_deref()
                    .map(|t| format!("{name} · {state} · {t}"))
                    .unwrap_or_else(|| format!("{name} · {state}"));
                list = list.child(
                    quiet_button(&help)
                        .key(format!("picker-slot-{}", r.slot))
                        .w_full()
                        .gap(6.)
                        .disabled(!choice)
                        .help(help)
                        .child(slot_icon(r))
                        .child(l(format!("{:02}", r.slot), 10.5, 550., DIM).w(16.).shrink())
                        .child(
                            l(
                                name,
                                12.5,
                                620.,
                                if choice || current && !inactive(r) {
                                    INK
                                } else {
                                    DIM
                                },
                            )
                            .truncate()
                            .grow(1.)
                            .min_w(0.),
                        )
                        .child(
                            l(state, 11., 480., if choice && !inactive(r) { GOOD } else { DIM })
                                .truncate()
                                .max_w(112.),
                        )
                        .on_press(move |s: &mut State| s.choose_worker(&run, &chat)),
                );
            }
            if let Some(p) = assigned.or(pending) {
                let run = p.run_id.clone();
                list = list.child(col().w_full().h(1.).fill(c(RULE))).child(
                    menu_item(
                        Icon::Info,
                        if assigned.is_some() {
                            tr("Manage current worker…")
                        } else {
                            tr("View launch request…")
                        },
                    )
                    .key("pool-recipient-details")
                    .on_press(move |s: &mut State| {
                        s.pool_ui.pick_chat = None;
                        s.pool_ui.panel = true;
                        s.pool_ui.detail = Some(run.clone());
                    }),
                );
            } else {
                list = list.child(col().w_full().h(1.).fill(c(RULE))).child(
                    menu_item(Icon::Plus, tr("Launch worker…"))
                        .key("pool-launch-from-chat")
                        .disabled(!has_worker_room(&s.pool_ui.snapshot))
                        .on_press(move |s: &mut State, tx: &mut rune::Tx| s.show_launch((!s.is_draft_chat(&chat)).then(||chat.clone()), None, tx)),
                );
            }
            let scroller = col().w(286.).max_h(340.).min_h(0.)
                .child(popover::fit_scroll(list.w_full()).key("worker-picker-scroll"));
            popover::raised(k, scroller, 10.).fill(c(PANEL))
        })
        .build(layer);
    picker.min_w(0.).max_w(196.).shrink_by(1.)
}

pub(super) fn draft_confirm(s:&State,a:&Agent)->Option<El> {
    let current=s.live_slot_for_chat(&a.id)?;
    if s.outbound_recipient(&a.id).is_some(){return None;}
    let chat=a.id.clone();
    let run=current.run_id.clone();
    let assignment=current.assignment_id.clone()?;
    Some(btn(tr("Use this worker for the draft"),true)
        .key("pool-draft-confirm")
        .help(tr("Confirm this recipient for the existing draft"))
        .on_press(move|s:&mut State|{
            // The deliberate confirmation is for the row actually rendered.
            if s.active.as_deref()!=Some(&chat)||!s.live_slot_for_chat(&chat).is_some_and(|r|
                r.run_id==run&&r.assignment_id.as_deref()==Some(assignment.as_str())){return;}
            if !s.is_leader_chat(&chat){s.pool_ui.preferred_worker.insert(chat.clone(),run.clone());}
            s.pool_ui.draft_recipient.insert(chat.clone(),DraftRecipient::Assignment{run:run.clone(),id:assignment.clone()});
            s.error.clear();
        }))
}

pub(super) fn managed_header_status(s: &State, a: &Agent) -> El {
    if let Some(r) = s
        .pool_slot_for_chat(&a.id)
        .or_else(|| s.pool_launch_for_chat(&a.id))
    {
        return slot_status(r, true);
    }
    flag(
        if a.archived {
            tr("Archived")
        } else {
            tr("No agent")
        },
        DIM,
    )
}

pub(super) fn orchestration_enabled(snapshot: &pool::Snapshot) -> bool {
    snapshot.orchestrator_preference == Some(true) || snapshot_leader(snapshot).is_some()
}

fn snapshot_leader(snapshot: &pool::Snapshot) -> Option<&Slot> {
    snapshot.slots.iter().find(|r| r.role == pool::LEADER)
}

fn reserved_leader_slot(snapshot: &pool::Snapshot) -> Option<i64> {
    if !orchestration_enabled(snapshot) {
        return None;
    }
    snapshot_leader(snapshot).map(|r| r.slot).or_else(|| {
        (1..=pool::SLOT_COUNT)
            .rev()
            .find(|n| !snapshot.slots.iter().any(|r| r.slot == *n))
    })
}

fn worker_slots(snapshot: &pool::Snapshot) -> impl Iterator<Item = i64> + use<> {
    let reserved = reserved_leader_slot(snapshot);
    (1..=pool::SLOT_COUNT).filter(move |n| Some(*n) != reserved)
}

/// Keep the idle panel compact, render all occupied Workers, and grow it by
/// one available seat as the displayed seats fill up. No fake unoccupied rows
/// are needed to keep a high restored slot visible.
fn displayed_worker_slots(snapshot: &pool::Snapshot, draft: Option<i64>) -> Vec<i64> {
    let occupied = |slot: i64| snapshot.slots.iter().any(|r| r.slot == slot);
    let initial = pool::INITIAL_VISIBLE_SLOTS - usize::from(orchestration_enabled(snapshot));
    let all: Vec<_> = worker_slots(snapshot).collect();
    let mut shown: Vec<_> = all.iter().copied().enumerate()
        .filter_map(|(i, slot)| (i < initial || occupied(slot) || draft == Some(slot)).then_some(slot))
        .collect();
    if shown.iter().all(|&slot| occupied(slot) || draft == Some(slot)) {
        if let Some(slot) = all.into_iter().find(|&slot| !occupied(slot) && draft != Some(slot)) {
            shown.push(slot);
            shown.sort_unstable();
        }
    }
    shown
}

fn has_worker_room(snapshot: &pool::Snapshot) -> bool {
    worker_slots(snapshot).any(|n| !snapshot.slots.iter().any(|r| r.slot == n))
}

fn live_orchestrator(snapshot: &pool::Snapshot) -> bool {
    orchestration_enabled(snapshot)
        && snapshot_leader(snapshot).is_some_and(|r| {
            r.phase == "connected"
                && !r.stale
                && r.stop_phase.is_none()
                && !r.replacement_in_progress
        })
}

fn orchestration_switch(s: &State) -> El {
    use conversation_controls::quiet_button;
    let enabled = orchestration_enabled(&s.pool_ui.snapshot);
    quiet_button(tr("Enable orchestrator"))
        .key("pool-orchestration-switch")
        .chrome_choice(ChoiceRole::Checkbox)
        .checked(enabled)
        .w_full()
        .gap(8.)
        .child(
            col()
                .size(15., 15.)
                .shrink()
                .radius(4.)
                .items_center()
                .justify_center()
                .border(1., c(if enabled { ACCENT } else { EDGE }))
                .fill(c(if enabled { ACCENT } else { PANEL }))
                .children(enabled.then(|| Icon::Check.draw(13., BG))),
        )
        .child(l(tr("Enable orchestrator"), 12.5, 560., INK))
        .on_press(move |s: &mut State| s.set_orchestrator(!enabled))
}

fn launch_inline(s: &State, draft: &LaunchDraft) -> El {
    let (id, chat, slot) = (draft.request_id.clone(), draft.chat.clone(), draft.slot);
    let target = chat
        .as_ref()
        .and_then(|id| s.agents.iter().find(|a| &a.id == id))
        .map(|a| a.name.as_str());
    col()
        .key("worker-launch-inline")
        .w_full()
        .padding(7.)
        .gap(5.)
        .radius(7.)
        .fill(c(BG))
        .children(
            target.map(|t| l(format!("{}: {t}", tr("Destination")), 11., 500., DIM).truncate()),
        )
        .child(
            row()
                .w_full()
                .gap(4.)
                .children(pool::MODELS.iter().enumerate().map(|(i, (_, name))| {
                    chip(name, i == s.pool_ui.model)
                        .key(format!("model-{i}"))
                        .on_press(move |s: &mut State| s.pool_ui.model = i)
                })),
        )
        .child(
            row()
                .w_full()
                .gap(5.)
                .items_center()
                .child(spacer().grow(1.))
                .child(
                    btn(tr("Cancel"), false)
                        .on_press(|s: &mut State| s.pool_ui.launch_draft = None),
                )
                .child(
                    btn(tr("Request launch"), true)
                        .key("pool-queue-launch")
                        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                            s.queue_launch(&id, Some(slot), tx)
                        }),
                ),
        )
}

fn action_run(form: &Form) -> Option<&str> {
    match form {
        Form::SessionChange { run, .. } | Form::Stop { run, .. } | Form::Forget { run } => {
            Some(run)
        }
        _ => None,
    }
}

fn compact_slot_action(s:&State, form: &Form) -> El {
    let Some(run) = action_run(form) else {
        return col();
    };
    let run = run.to_owned();
    let confirm_unverified_host=matches!(form,Form::Forget{..})&&s.store.pool_release_needs_confirmation(&run).unwrap_or(true);
    let (head, description, button, key) = match form {
        Form::SessionChange { kind, .. } if *kind == "restore" => (
            "Restore session",
            "History stays. Dot checks the old host first.",
            "Request restore",
            "pool-confirm-reset",
        ),
        Form::SessionChange { .. } => (
            "Reset session",
            "Reset requests a fresh session. The conversation history stays.",
            "Request reset",
            "pool-confirm-reset",
        ),
        Form::Stop { .. } => (
            "Stop session",
            "Dot decides. The slot stays occupied until confirmed.",
            "Queue stop request",
            "pool-confirm-stop",
        ),
        Form::Forget { .. } if !confirm_unverified_host => (
            "Free slot",
            "Cancel the pending launch and revoke its invitation. Chat history stays.",
            "Free slot",
            "pool-confirm-forget",
        ),
        _ => (
            "Free slot",
            "The host may still be running. This revokes local access and invitations only; chat history stays. Verify the old host before starting another.",
            "Free locally only",
            "pool-confirm-forget",
        ),
    };
    let destructive=matches!(form,Form::SessionChange{kind:"reset",..})||
        matches!(form,Form::Forget{..})&&confirm_unverified_host;
    let form = form.clone();
    let confirm=if destructive {
        super::action_style::danger_surface(conversation_controls::quiet_button(tr(button)).justify_center()).child(l(tr(button),11.5,600.,OFFLINE))
    }else{btn(tr(button),true)};
    col()
        .key("slot-inline-action")
        .w_full()
        .gap(4.)
        .padding(8.)
        .radius(7.)
        .fill(c(BG))
        .child(heading(tr(head)))
        .child(note(tr(description)))
        .child(
            row()
                .w_full()
                .gap(4.)
                .child(spacer().grow(1.))
                .child(
                    btn(tr("Cancel"), false)
                        .on_press(|s: &mut State| s.pool_ui.inline_action = None),
                )
                .child(
                    confirm.key(key)
                        .on_press(move |s: &mut State, tx:&mut rune::Tx| match &form {
                            Form::SessionChange { kind, scope, .. } => {
                                if let Some(scope) = scope {
                                    if let Err(e) = scope.verify(s, &run) {
                                        s.error = e;
                                        return;
                                    }
                                }
                                s.session_change(&run, kind, tx);
                            }
                            Form::Stop { scope, .. } => s.request_stop(&run, scope.as_ref()),
                            Form::Forget { .. } => s.forget_pool(&run,confirm_unverified_host),
                            _ => {}
                        }),
                ),
        )
}


fn session_change_controls(r:&Slot,manual:bool)->Option<El> {
    let (Some(id),Some(revision))=(&r.replacement_request_id,r.replacement_revision)else{return None;};
    if !r.replacement_in_progress {
        return (r.replacement_state.as_deref()==Some("cancelled")).then(||note(if r.replacement_reserved {
            "The replacement slot stays reserved until its host status is verified."
        }else{"Session change cancelled"}).key(format!("slot-session-change-outcome-{}",r.slot)));
    }
    let copy_id=id.clone();
    let cancel_id=id.clone();
    let instruction=if r.replacement_reserved {
        "Send a connection code only to this same replacement. Do not start another agent."
    } else if manual {
        "Send the private code to Dot or your Leader. Only the code expires, not the request."
    } else {
        "The request stays open. Use the private code if the Leader does not pick it up."
    };
    let copy_title=match (r.replacement_reserved,r.replacement_code_expiry) {
        (true,None)=>"Copy connection code",
        (true,Some(_))=>"Refresh and copy connection code",
        (false,None)=>"Copy private code",
        (false,Some(_))=>"Refresh and copy private code",
    };
    Some(col().key(format!("slot-session-change-form-{}",r.slot)).w_full().gap(5.).padding(8.)
        .radius(7.).fill(c(BG)).child(note(instruction))
        .children(r.replacement_code_expired.then(||note("The code expired. The request is still open.").key("expired-session-change-code")))
        .child(btn(tr(copy_title),manual).w_full().key(format!("slot-copy-session-change-{}",r.slot))
            .on_press(move|s:&mut State,tx:&mut rune::Tx|s.copy_change_handoff(&copy_id,revision,tx)))
        .child(btn(tr("Cancel session-change request"),false).w_full().key(format!("slot-cancel-session-change-{}",r.slot))
            .help(tr(if r.replacement_reserved {
                "Cancel the local request and revoke its code. The replacement slot stays reserved; this never stops the host."
            } else {
                "Cancel only this request and revoke its code. The existing session and history stay unchanged."
            }))
            .on_press(move|s:&mut State|s.cancel_change_request(&cancel_id,revision))))
}

fn occupied_slot(s: &State, r: &Slot, k: &Kit, layer: &mut Vec<El>) -> El {
    let manual=!live_orchestrator(&s.pool_ui.snapshot);
    let show_details=s.pool_ui.detail.as_deref()==Some(r.run_id.as_str());
    col().key(format!("slot-block-{}",r.slot)).w_full().gap(2.)
        .child(slot_row(s,r,k,layer))
        .children((manual && r.stop_phase.is_some()).then(|| {
            let run=r.run_id.clone();
            row().w_full().items_center().px(4.).child(spacer().grow(1.)).child(btn(tr("Copy stop handoff"),false)
               .key(format!("slot-inline-stop-copy-{}",r.slot)).on_press(move|s:&mut State,tx:&mut rune::Tx|s.copy_stop_handoff(&run,tx)))
        }))
        .children((!show_details&&r.replacement_in_progress).then(||session_change_controls(r,manual)).flatten())
        .children(s.pool_ui.inline_action.as_ref().filter(|f|action_run(f)==Some(r.run_id.as_str())).map(|f|compact_slot_action(s,f)))
        .children(show_details.then(||details_card(s,r).key("agent-context-details")))
}

fn transport_recovery_requests(s:&State)->Option<El>{
    // Explicit owner-confirmed handoff only; authenticated Worker continuity
    // does not generate a request or need owner interaction.
    let requests=&s.pool_ui.snapshot.recovery_requests;
    if requests.is_empty(){return None;}
    let mut list=col().key("pool-recovery-requests").w_full().gap(5.)
        .child(l(tr("Transport recovery requests"),11.,600.,DIM).px(5.));
    for request in requests{
        let id=request.id.clone();
        let label=|value:&str| value.chars().filter(|ch|!ch.is_control() && !matches!(ch,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')).take(160).collect::<String>();
        let short=id.chars().take(12).collect::<String>();
        let waiting=s.pool_ui.recovery_confirmation.as_deref()==Some(id.as_str());
        let model=label(pool::model_label(&request.model));
        let agent=request.agent_name.as_deref().map(label).filter(|x|!x.is_empty()).unwrap_or_else(||tr("Name not supplied").to_owned());
        let chat=request.chat_title.as_deref().map(label).unwrap_or_else(||tr("No previous chat").to_owned());
        let identity=label(&request.agent_ref);
        let mut item=col().key(format!("pool-recovery-{id}")).w_full().gap(4.).padding(8.).radius(7.).fill(c(BG))
            .child(row().w_full().items_center().gap(6.)
                .child(Icon::Restore.draw(16.,INK))
                .child(l(format!("{} {:02} · {model}",tr("Slot"),request.slot),12.,650.,INK).grow(1.).min_w(0.).wrap()))
            .child(l(format!("{}: {agent}",tr("Claimed agent name")),11.5,500.,INK).wrap())
            .child(l(format!("{}: {chat}",tr("Previous chat")),11.5,450.,MUTED).wrap())
            .child(l(format!("{}: {short}",tr("Request ID")),11.,500.,INK).help(id.clone()).wrap())
            .child(l(format!("{}: {identity}",tr("Agent identity")),10.5,400.,MUTED).wrap());
        let expired=request.expires_at<=s.pool_ui.clock as i64;
        let open_id=id.clone();let decline_id=id.clone();let approve_id=id.clone();
        item=if waiting&&!expired{
            item.child(note(tr("Confirm this request only if the newly launched client shows the same request ID. Its claimed name is not proof of identity. The previous host is not stopped automatically.")))
                .child(row().w_full().gap(5.).items_center().child(spacer().grow(1.))
                    .child(btn(tr("Cancel"),false).key(format!("pool-recovery-cancel-{id}")).on_press(|s:&mut State|s.pool_ui.recovery_confirmation=None))
                    .child(btn(tr("Confirm recovery"),true).key(format!("pool-recovery-confirm-{id}")).on_press(move|s:&mut State|{
                        if s.pool_ui.recovery_confirmation.as_deref()!=Some(approve_id.as_str()){return;}
                        match s.store.approve_agent_recovery(&approve_id){Ok(())=>s.error.clear(),Err(e)=>s.error=e}
                        s.pool_ui.recovery_confirmation=None;
                        s.refresh();
                    })))
        }else{
            item.child(note(tr(if expired{"Recovery request expired"}else{"Verify the request ID with the client you launched before restoring."})))
                .child(row().w_full().gap(5.).items_center().child(spacer().grow(1.))
                    .child(btn(tr("Decline recovery"),false).key(format!("pool-recovery-decline-{id}")).disabled(expired).on_press(move|s:&mut State|{
                        match s.store.decline_agent_recovery(&decline_id){Ok(())=>s.error.clear(),Err(e)=>s.error=e}
                        if s.pool_ui.recovery_confirmation.as_deref()==Some(decline_id.as_str()){s.pool_ui.recovery_confirmation=None;}
                        s.refresh();
                    }))
                    .child(btn(tr("Restore agent"),true).key(format!("pool-recovery-open-{id}")).disabled(expired).on_press(move|s:&mut State|{
                        s.pool_ui.recovery_confirmation=Some(open_id.clone());
                    })))
        };
        list=list.child(item);
    }
    Some(list)
}

fn pane(s: &State, max_body_height: f32, k: &Kit, layer: &mut Vec<El>) -> El {
    let snapshot = &s.pool_ui.snapshot;
    let enabled = orchestration_enabled(snapshot);
    let leader_seat = enabled.then(|| {
        let seat = match snapshot_leader(snapshot) {
            Some(r) => occupied_slot(s, r, k, layer),
            None => row().w_full().h(31.).items_center().px(5.).gap(7.)
                .child(Icon::Leader.draw(16.,MUTED))
                .child(l(tr("Not assigned"),11.5,500.,DIM).grow(1.).min_w(0.)),
        };
        col().key("leader-seat").w_full().gap(2.)
            .child(l(tr("Leader"), 11., 600., DIM).px(5.))
            .child(seat)
    });
    let mut staff = col().key("worker-seats").w_full().gap(2.);
    for slot in displayed_worker_slots(snapshot, s.pool_ui.launch_draft.as_ref().map(|d| d.slot)) {
        staff = staff.child(
            if let Some(r) = snapshot.slots.iter().find(|r| r.slot == slot) {
                occupied_slot(s, r, k, layer)
            } else if let Some(draft) = s.pool_ui.launch_draft.as_ref().filter(|x| x.slot == slot) {
                launch_inline(s, draft)
            } else {
                row()
                    .key(format!("worker-seat-{slot}"))
                    .w_full()
                    .h(31.)
                    .px(5.)
                    .items_center()
                    .gap(7.)
                    .radius(6.)
                    .fill(c(BG))
                    .child(Icon::Bot.draw(16., DIM))
                    .child(l(format!("{} {slot}", tr("Slot")), 11.5, 480., DIM).grow(1.))
                    .child(
                        Icon::Plus
                            .button(tr("Add worker"))
                            .size(25., 25.)
                            .key(format!("pool-add-worker-{slot}"))
                            .on_press(move |s: &mut State, tx: &mut rune::Tx| s.show_launch(None, Some(slot), tx)),
                    )
            },
        );
    }
    let body = col()
        .key("agent-context-body")
        .w_full()
        .px(7.)
        .pb(6.)
        .gap(6.)
        .child(orchestration_switch(s))
        .children(transport_recovery_requests(s))
        .children(leader_seat)
        .children(enabled.then(|| l(tr("Workers"), 11., 600., DIM).px(5.)))
        .child(staff)
        .children((!s.pool_ui.notice.is_empty()).then(|| {
            note(tr(&s.pool_ui.notice))
                .key("agent-context-notice")
                .px(5.)
        }))
        .children((!s.error.is_empty()).then(|| {
            l(tr(&s.error), 11.5, 500., WARN)
                .key("agent-context-error")
                .px(5.)
                .wrap()
        }));
    col()
        .key("agent-pool-pane")
        .w_full()
        .min_h(0.)
        .child(
            row()
                .key("agent-context-heading")
                .w_full()
                .h(39.)
                .shrink()
                .gap(3.)
                .px(7.)
                .items_center()
                .child(l(tr("Agents"), 14., 650., INK).px(3.))
                .child(
                    l(
                        format!("{}/{}", snapshot.slots.len(), pool::SLOT_COUNT),
                        11.5,
                        510.,
                        DIM,
                    )
                    .grow(1.),
                )
                .child(
                    Icon::Close
                        .button(tr("Close agent panel"))
                        .key("pool-hide")
                        .on_press(close_panel),
                ),
        )
        .child(
            col()
                .key("agent-context-scroll")
                .w_full()
                .min_h(0.)
                .max_h(max_body_height)
                .shrink()
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(body),
        )
}

pub(super) fn close_panel(s: &mut State) {
    s.pool_ui.panel = false;
    s.pool_ui.slot_menu = None;
    s.pool_ui.handoff_run = None;
    s.pool_ui.detail = None;
    s.pool_ui.launch_draft = None;
    s.pool_ui.inline_action = None;
    s.pool_ui.recovery_confirmation = None;
}

fn slot_icon(r: &Slot) -> El {
    let (icon, role) = if r.role == pool::LEADER {
        (Icon::Leader, tr("Leader"))
    } else {
        (Icon::Bot, tr("Worker"))
    };
    col()
        .size(25., 25.)
        .shrink()
        .radius(5.)
        .items_center()
        .justify_center()
        .help(format!("Slot {:02} · {role}", r.slot))
        .child(icon.draw(19., if inactive(r) { DIM } else { MUTED }))
}

fn slot_row(s: &State, r: &Slot, k: &Kit, layer: &mut Vec<El>) -> El {
    use conversation_controls::menu_item;
    let slot = r.slot;
    let name = pool::model_label(&r.model);
    let state = r.worker_connect_blocker.as_deref().map(tr).unwrap_or_else(||slot_status_label(r));
    let short = slot_status_label(r);
    let secondary = if r.role == pool::LEADER {
        tr("Leader")
    } else {
        r.chat_title
            .as_deref()
            .unwrap_or(if matches!(r.phase.as_str(), "pending" | "accepted") {
                tr("Launch")
            } else {
                tr("No chat")
            })
    };
    let run = r.run_id.clone();
    let menu = Icon::MoreVertical
        .button(&format!("Actions: {name}, slot {slot}"))
        .key(format!("slot-more-{slot}"))
        .on_press(move |s: &mut State| {
            s.pool_ui.chat_menu = false;
            s.pool_ui.pick_chat = None;
            s.close_controls();
            s.pool_ui.handoff_run = None;
            s.pool_ui.slot_menu = if s.pool_ui.slot_menu == Some(slot) {
                None
            } else {
                Some(slot)
            };
        });
    let menu = Popover::new(format!("slot-menu-{slot}"))
        .trigger(menu)
        .open(s.pool_ui.slot_menu == Some(slot))
        .placement(Placement::BottomEnd)
        .gap(4.)
        .label(format!("Actions for slot {slot}"))
        .on_close(|s: &mut State| s.pool_ui.slot_menu = None)
        .content_with(|| {
            let phase=r.phase.as_str();
            let changeable=matches!(phase,"connected"|"reconcile")
                && r.stop_phase.is_none()&&!r.replacement_in_progress
                && (r.role!=pool::LEADER||orchestration_enabled(&s.pool_ui.snapshot));
            let (details,restore,reset)=(run.clone(),run.clone(),run.clone());
            let reset_title=tr("Reset this session");
            let restore_title=tr("Restore this session");
            let restore_blocked=r.role==pool::WORKER&&r.worker_connect_blocker.is_some();
            let restore_item=if restore_blocked {
                conversation_controls::quiet_button(restore_title).w_full().gap(8.)
                    .child(Icon::Restore.draw(16.,DIM))
                    .child(l(restore_title,12.5,475.,DIM).truncate().min_w(0.))
            }else{menu_item(Icon::Restore,restore_title)};
            let list=col().key(format!("slot-actions-{}",slot)).w(220.).padding(5.).gap(1.)
                .child(menu_item(Icon::Info,tr("Session details")).key(format!("slot-detail-{slot}"))
                    .on_press(move|s:&mut State|{
                        s.pool_ui.slot_menu=None;
                        s.pool_ui.inline_action=None;
                        s.pool_ui.detail=Some(details.clone());
                    }))
                .child(restore_item.key(format!("slot-restore-{slot}"))
                    .disabled(!changeable||!inactive(r)||restore_blocked)
                    .help(r.worker_connect_blocker.as_deref().map(tr).unwrap_or(tr("Restore this session")))
                    .on_press(move|s:&mut State,tx:&mut rune::Tx|{
                        if direct_restore_available(s,&restore){
                            s.pool_ui.slot_menu=None;
                            s.session_change(&restore,"restore",tx);
                        }else{
                            s.open_pool_form(Form::SessionChange{run:restore.clone(),kind:"restore",scope:None});
                        }
                    }))
                .child(conversation_controls::quiet_button(reset_title).key(format!("slot-reset-{slot}"))
                    .w_full().gap(8.).hover(c("#39292a"))
                    .child(Icon::Reset.draw(16.,OFFLINE))
                    .child(l(reset_title,12.5,475.,OFFLINE).truncate().min_w(0.))
                    .disabled(!changeable)
                    .on_press(move|s:&mut State|s.open_pool_form(Form::SessionChange{
                        run:reset.clone(),kind:"reset",scope:None,
                    })));
            popover::raised(k, list, 10.).fill(c(PANEL))
        })
        .build(layer);
    let pending = r.phase == "pending" && !r.replacement_in_progress;
    let label = format!("{name}: {short}");
    let status = if pending {
        conversation_controls::quiet_button(label)
            .key(format!("slot-open-request-{slot}"))
            .h(31.)
            .px(0.)
            .gap(6.)
            .help(tr("Open launch request"))
    } else {
        row().h(31.).min_w(0.).gap(6.).items_center()
    };
    let status = status
        .grow(1.)
        .min_w(0.)
        .child(slot_icon(r))
        .child(
            l(name, 12., 680., if inactive(r) { DIM } else { INK })
                .truncate()
                .min_w(0.)
                .shrink(),
        )
        .child(spacer().grow(1.))
        .child(
            l(short, 11., 500., status_color(r))
                .truncate()
                .min_w(0.)
                .max_w(149.)
                .help(format!("{secondary} · {state}")),
        );
    let status = if pending {
        let target = run.clone();
        let copy = run.clone();
        Popover::new(format!("launch-handoff-{run}"))
            .trigger(status.on_press(move |s: &mut State| {
                if s.pool_ui.handoff_run.as_deref() == Some(&target) {
                    s.pool_ui.handoff_run = None;
                } else {
                    s.open_pool_handoff(&target);
                }
            }))
            .open(s.pool_ui.handoff_run.as_deref() == Some(run.as_str()))
            .placement(Placement::BottomEnd)
            .gap(5.)
            .label(tr("Launch request"))
            .on_close(|s: &mut State| s.pool_ui.handoff_run = None)
            .content_with(|| {
                let button = btn(tr("Copy request"), true)
                    .key(format!("slot-copy-request-{slot}"))
                    .help(tr("One-time invitation for this agent. Keep it private."))
                    .w_full()
                    .justify_center()
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                        s.copy_pool_handoff(&copy, tx)
                    });
                popover::raised(k, col().w(176.).padding(5.).child(button), 9.).fill(c(PANEL))
            })
            .build(layer)
            .grow(1.)
            .min_w(0.)
    } else {
        status
    };
    row()
        .key(format!("pool-slot-{slot}"))
        .w_full()
        .min_w(0.)
        .h(31.)
        .items_center()
        .gap(4.)
        .px(5.)
        .radius(6.)
        .chrome_hover(HoverSkin::Soft)
        .child(status)
        .child(menu)
}

fn details_card(s: &State, r: &Slot) -> El {
    let run = r.run_id.clone();
    let mut detail = col()
        .w_full()
        .gap(6.)
        .padding(10.)
        .radius(8.)
        .fill(c(BG))
        .child(
            row()
                .w_full()
                .items_center()
                .gap(5.)
                .child(heading(&format!("{} {:02} · {}",tr("Slot"),r.slot,tr("Session details"))).grow(1.))
                .child(
                    Icon::Close
                        .button(tr("Close details"))
                        .key("pool-hide-details")
                        .on_press(|s: &mut State| s.pool_ui.detail = None),
                ),
        )
        .child(flag(slot_status_label(r), status_color(r)))
        .children(r.worker_connect_blocker.as_deref().map(|reason|note(tr(reason)).key("slot-reconnect-blocker")))
        .children(session_change_controls(r,!live_orchestrator(&s.pool_ui.snapshot)))
        .child({
            let target=run.clone();
            btn(tr("Free slot"),true).w_full().key(format!("slot-forget-{}",r.slot)).disabled(r.replacement_in_progress&&r.replacement_reserved)
                .help(tr("This frees the local slot only; it never stops the host."))
                .on_press(move|s:&mut State|s.open_pool_form(Form::Forget{run:target.clone()}))
        })
        .children(slot_time(r).map(note));
    if r.phase == "pending" && !r.replacement_in_progress {
        let target = run.clone();
        detail = detail.child(
            btn(tr("Open launch request"), true)
                .key(format!("detail-handoff-{}", r.slot))
                .on_press(move |s: &mut State| s.open_pool_handoff(&target)),
        );
    }
    if let Some(chat)=r.chat_id.clone() {
        detail=detail.child(btn(tr("Go to chat"),false).on_press(move|s:&mut State|{
            close_panel(s);s.select(chat.clone());
        }));
    }
    if r.role==pool::WORKER && let Some(assignment)=r.assignment_id.clone(){
        let target=run.clone();
        detail=detail.child(btn(tr("Release from chat"),false)
            .disabled(r.worker_state.as_deref()==Some("working")||r.replacement_in_progress||r.stop_phase.is_some())
            .on_press(move|s:&mut State|s.release_pool(&target,&assignment)));
    }
    if r.stop_phase.is_some() {
        let target = run.clone();
        detail = detail.child(
            btn(tr("Copy stop handoff"), true)
                .key(format!("detail-stop-copy-{}", r.slot))
                .on_press(move |s: &mut State, tx: &mut rune::Tx| s.copy_stop_handoff(&target, tx)),
        );
    }else if matches!(r.phase.as_str(),"connected"|"accepted"|"reconcile") {
        let target=run.clone();
        detail=detail.child(btn(tr("Request stop via Dot…"),false).key(format!("detail-request-stop-{}",r.slot))
            .disabled(r.replacement_in_progress)
            .on_press(move|s:&mut State|s.open_pool_form(Form::Stop{run:target.clone(),scope:None})));
    }
    let entries = s
        .pool_ui
        .snapshot
        .recent
        .iter()
        .filter(|e| e.run_id == r.run_id)
        .take(4);
    detail
        .child(heading(tr("Recent activity")))
        .children(entries.map(|e| note(format!("{} · {}\n{}", e.event, e.source, e.detail))))
}

// All settings controls sit on PANEL, so their resting surface must not
// be the same color. Keep the existing button semantics and key activation.
fn signature_action(label:&str)->El{
    btn(label,false).fill(c(ACTION_TILE)).hover(c("#424242")).press(c("#292929"))
        .cursor(rune::Cursor::Pointer).press_on_return()
}
fn signature_danger(label:&str)->El{
    super::action_style::danger_button(label).cursor(rune::Cursor::Pointer)
}
pub(super) fn hello_binding_confirmation(s:&State,k:&Kit,overlays:&mut Vec<El>){
    let Some(pin)=s.pool_ui.remove_hello_binding.as_ref() else{return;};
    let stale=s.pin.as_ref()!=Some(pin);
    Dialog::new("hello-binding-confirmation",tr("Remove Windows Hello binding?"))
        .open(true).width(390.).fit().body_padded(true)
        .description(tr("Device authorization will end. Pair Windows Hello again to sign messages."))
        .footer(row().items_center().gap(8.)
            .child(signature_action("Cancel").key("hello-binding-cancel").on_press(|s:&mut State|s.pool_ui.remove_hello_binding=None))
            .child(signature_danger("Remove").key("hello-binding-accept")
                .disabled(stale||s.hello_job.busy()||!s.store.owner_available())
                .on_press(|s:&mut State|{
                    let Some(expected)=s.pool_ui.remove_hello_binding.take()else{return;};
                    if s.pin.as_ref()!=Some(&expected)||s.store.pin().ok().flatten().as_ref()!=Some(&expected){
                        s.error=tr("Owner binding changed").into();return;
                    }
                    s.revoke_owner();
                })))
        .on_close(|s:&mut State|s.pool_ui.remove_hello_binding=None).build(k,overlays);
}

pub(super) fn global_device_settings(s: &State) -> El {
    use super::settings_page::{setting_row,setting_row_toned,signature_warning,signature_warning_badge};
    let device=&s.pool_ui.snapshot.device;
    let busy=s.hello_job.busy();
    let until=device.lease_expires_at;
    let warning=signature_warning(s);
    let expired=device.authorization_expired||until.is_some_and(|t|t<=crate::approval::now() as i64);
    let status=if warning.is_some(){tr(if expired{"Device authorization expired"}else{"Device not authorized"}).to_owned()}
        else{until.map(|until|{
            let local=device.lease_expires_local.clone().unwrap_or_else(||format!("{} {}",min_sec((until-crate::approval::now() as i64).max(0)),tr("remaining")));
            format!("{}: {local}",tr("Authorized until"))
        }).unwrap_or_else(||tr("Device not authorized").to_owned())};
    let authorization_row=|title:&str,description:String,control:El,actionable:bool,status_warning:bool|{
        let action=if let Some(hint)=warning.filter(|_|actionable){
            row().key("global-device-action-required").min_w(0.).items_center().gap(5.)
                .child(signature_warning_badge("global-device-authorization-warning",tr(hint)))
                .child(control)
        }else{control};
        setting_row_toned(title,description,action,status_warning&&warning.is_some())
    };
    let revoke=||signature_action("Revoke").key("global-device-revoke-lease").help(tr("Revoke device authorization"))
        .press_on_return().on_press(|s:&mut State|match s.store.revoke_pool_device_access(){
            Ok(())=>{s.error.clear();s.refresh();},Err(e)=>s.error=e,
        });
    let mut section=col().key("global-device-settings").w_full().gap(14.);
    if device.fixture{
        return section.child(authorization_row("Windows Hello",status,if until.is_some(){revoke()}else{col()},false,true));
    }
    if let Some(pin)=&s.pin{
        let fingerprint=pin.fingerprint();let copy=fingerprint.clone();
        section=section.child(authorization_row("Windows Hello",status,
            signature_action(if until.is_some(){"Reauthorize device"}else{"Authorize device"}).key("global-device-authorize")
                .disabled(busy||!s.store.owner_available()).press_on_return().on_press(|s:&mut State|s.authorize_device()),true,true))
            .children(until.is_some().then(||setting_row("Device authorization",tr("End this signing session."),revoke())))
            .child(row().w_full().min_w(0.).items_center().gap(12.)
                .child(col().grow(1.).min_w(0.).gap(3.).child(l(tr("Public owner fingerprint"),14.,650.,INK).wrap())
                    .child(l(&fingerprint,12.,420.,MUTED).wrap_anywhere().selectable(true).min_w(0.)))
                .children(until.is_some().then(||signature_action("Copy").key("global-device-copy-fingerprint").help(tr("Copy public fingerprint"))
                    .press_on_return().on_press(move|_:&mut State,tx:&mut rune::Tx|tx.copy(copy.clone())))))
            .child(setting_row("Windows Hello binding",tr("Remove this device's pairing."),signature_danger("Remove")
                .key("global-device-remove-binding").disabled(busy||!s.store.owner_available()).press_on_return()
                .help(tr("Remove Windows Hello binding")).on_press(|s:&mut State|{s.pool_ui.remove_hello_binding=s.pin.clone();})));
    }else if let Some(pin)=&s.pending_pin{
        section=section.child(authorization_row("Confirm Windows Hello pairing",pin.fingerprint(),row().gap(5.).items_center()
            .child(signature_action("Cancel").on_press(|s:&mut State|s.pending_pin=None))
            .child(signature_action("Confirm").key("global-device-confirm-pairing").disabled(busy).press_on_return().on_press(|s:&mut State|s.commit_owner())),true,false));
    }else{
        section=section.child(authorization_row("Windows Hello",status,signature_action("Set up").key("global-device-enroll")
            .help(tr("Set up Windows Hello")).disabled(busy||!s.store.owner_available()).press_on_return().on_press(|s:&mut State|s.enroll_owner()),true,true));
    }
    section
}

pub(super) fn managed_access_options(s:&State,chat:&Agent)->El {
    if s.is_leader_chat(&chat.id){return note(tr("The Leader conversation does not grant project access."));}
    let managed=match s.store.local_managed_host_access(&chat.id){Ok(v)=>v,Err(e)=>return note(tr(&e))};
    let enrolled=match s.store.local_managed_workspace_root(&chat.id){Ok(v)=>v,Err(e)=>return note(tr(&e))};
    let shared=match s.store.local_shared_workspace(){Ok(v)=>v,Err(e)=>return note(tr(&e))};
    let full=managed.owner_full;
    let from_project=managed.source=="selected_project";
    let from_enrollment=!from_project&&(enrolled.is_some()||shared.is_some());
    let enabled_scope=matches!(managed.source,"default_workspace"|"selected_project")&&!from_enrollment;
    let root=managed.root.clone().filter(|_|enabled_scope);
    let restricted_id=chat.id.clone();let restricted_profile=managed.profile_id.clone();
    let full_id=chat.id.clone();let full_profile=managed.profile_id.clone();
    let option=super::settings_page::access_combo_option;
    col().w_full().gap(3.)
        .child(option("Restricted","Default. Commands stay in the app workspace.",Icon::Shield,!full)
            .key("managed-host-enable-restricted").disabled(restricted_profile.is_none()||managed.restricted)
            .on_press(move|s:&mut State|{
                if let Some(p)=restricted_profile.as_deref(){match s.store.revoke_managed_host_profile(&restricted_id,p){
                    Ok(())=>{s.error.clear();s.close_controls();},Err(e)=>s.error=tr(&e).into(),
                }}
                s.refresh();
            }))
        .child(option("Full Access","Windows account rights. No AppContainer.",Icon::ShieldVerified,full)
            .key("managed-host-enable-owner-full").disabled(full||!cfg!(windows)||root.is_none())
            .on_press(move|s:&mut State|{
                #[cfg(windows)]
                if let Some(root)=root.as_deref(){
                    let result=(|| {
                        if let Some(p)=full_profile.as_deref(){s.store.revoke_managed_host_profile(&full_id,p)?;}
                        if from_project{s.store.enable_owner_full_project_commands(&full_id,root,None)}
                        else{s.store.enable_owner_full_default_commands(&full_id,root,None)}
                    })();
                    match result{Ok(())=>{s.error.clear();s.close_controls();},Err(e)=>s.error=tr(&e).into()}
                    s.refresh();
                }
            }))
}

pub(super) fn overlays(
    s: &State,
    k: &Kit,
    narrow: bool,
    width: f32,
    height: f32,
    layer: &mut Vec<El>,
) {
    if s.pool_ui.panel {
        let mut slot_menus = Vec::new();
        let body = pane(s, (height - 110.).clamp(90., 410.), k, &mut slot_menus);
        let mut panel_kit = k.clone();
        panel_kit.popover_escape = true;
        rune_kit::Popover::new("agent-context")
            .anchor_key("pool-open")
            .open(true)
            .label(tr("Agent sessions"))
            .placement(Placement::BottomEnd)
            .gutter(7.)
            .width((width - 20.).clamp(180., 330.))
            .padding(3.)
            .surface_fill(c(PANEL))
            .child(body)
            .on_close(close_panel)
            .build_overlay(&panel_kit, layer);
        // The build method above installs only the floating layer; append menus after its body.
        layer.extend(slot_menus);
    }
    if narrow && s.pool_ui.chat_list {
        let mut menus = Vec::new();
        let body = conversation_controls::sidebar(s, true, k, &mut menus);
        Dialog::new("agent-chats-mobile", tr("Chats"))
            .open(true)
            .width(354.)
            .height((height - 46.).clamp(150., 530.))
            .header(false)
            .child(body)
            .on_close(|s: &mut State| {
                s.pool_ui.chat_list = false;
                s.pool_ui.row_menu = None;
                s.pool_ui.sidebar_menu = false;
            })
            .build(k, layer);
        layer.extend(menus);
    }
    conversation_controls::row_menu_overlay(s, k, layer);
    projects::overlay(s,k,layer);

    let Some(form) = s.pool_ui.modal.as_ref() else {
        return;
    };
    let (title, context, content, submit) = match form {
        Form::Rename {chat} => {
            let id=chat.clone();let title=tr("Rename conversation");let action=tr("Save");
            (
                title,
                tr("The conversation and its files stay here when an agent leaves.").into(),
                col().gap(6.).child(heading(tr("Title"))).child(
                    text_input(&s.pool_ui.name, TextStyle::new(14., 500.).lh(20.))
                        .key("pool-chat-title")
                        .label(tr("Conversation title"))
                        .w_full()
                        .padding(9.)
                        .color(c(INK))
                        .fill(c(BG))
                        .radius(8.)
                        .placeholder(tr("e.g. CFMD · Memory audit"), c(MUTED))
                        .on_edit(|s: &mut State| &mut s.pool_ui.name),
                ),
                Some(
                    btn(action, true)
                        .key("pool-save-chat")
                        .disabled(s.pool_ui.name.text.trim().is_empty())
                        .on_press(move |s: &mut State| s.rename_chat(&id)),
                ),
            )
        }
        Form::Archive { chat, archive } => {
            let item = s.agents.iter().find(|a| &a.id == chat);
            let name = item.map(|a| a.name.as_str()).unwrap_or(tr("Conversation"));
            let id = chat.clone();
            let archive = *archive;
            let title = if archive {
                tr("Archive conversation")
            } else {
                tr("Restore archived conversation")
            };
            (
                tr(title),
                name.to_owned(),
                note(tr(if archive {
                    tr(
                        "History and files stay available in Archived chats. Sending is disabled in the archive.",
                    )
                } else {
                    tr(
                        "This brings the chat back to the main list. It does not launch or restore an agent session.",
                    )
                })),
                Some(
                    btn(
                        tr(if archive {
                            tr("Archive")
                        } else {
                            tr("Restore chat")
                        }),
                        true,
                    )
                    .key("pool-confirm-archive")
                    .on_press(move |s: &mut State| {
                        match s.store.archive_pool_chat(&id, archive) {
                            Ok(()) => {
                                s.pool_ui.modal = None;
                                s.error.clear();
                                s.refresh();
                            }
                            Err(e) => s.error = e,
                        }
                    }),
                ),
            )
        }

        Form::Delete { chat } => {
            let title = s
                .agents
                .iter()
                .find(|a| &a.id == chat)
                .map(|a| a.name.as_str())
                .unwrap_or(tr("Conversation"));
            let id = chat.clone();
            let is_main=s.agents.iter().any(|a|&a.id==chat && a.is_main);
            (
                tr("Delete conversation"),
                if s.language == UiLanguage::Russian {
                    format!("Удалить «{title}» и локальную историю навсегда?")
                } else {
                    format!("Permanently remove “{title}” and its local history?")
                },
                note(tr(if is_main {
                    "This deletes Main's local history and replaces it with an empty Main. It does not stop any host."
                } else {
                    "This deletes the local messages and attachments. It does not stop any host. Session audit metadata can remain."
                })),
                Some(
                    btn(tr("Delete permanently"), false)
                        .fill(c("#452827")).hover(c("#603737"))
                        .key("pool-confirm-delete")
                        .on_press(move |s: &mut State| s.delete_managed_conversation(&id)),
                ),
            )
        }
        Form::SessionChange { run, kind, scope } => {
            let run = run.clone();
            let kind = *kind;
            let scope = scope.clone();
            (
                if kind == "restore" {
                    tr("Restore session")
                } else {
                    tr("Reset session")
                },
                tr("Dot must settle the old host session before creating a fresh connection.")
                    .into(),
                note(
                    "History and files stay in the chat. The new connection will not resume the old model’s context.",
                ),
                Some(
                    btn(
                        if kind == "restore" {
                            tr("Request restore")
                        } else {
                            tr("Request reset")
                        },
                        true,
                    )
                    .key("pool-confirm-reset")
                    .on_press(move |s: &mut State, tx:&mut rune::Tx| {
                        if let Some(scope) = &scope {
                            if let Err(e) = scope.verify(s, &run) {
                                s.error = e;
                                return;
                            }
                        }
                        s.session_change(&run, kind, tx);
                    }),
                ),
            )
        }
        Form::Stop { run, scope } => {
            let run = run.clone();
            let scope = scope.clone();
            (
                tr("Request a host stop"),
                tr("Dot must identify and stop the specific host session.").into(),
                note(tr(
                    "This records your request. The slot stays occupied while the outcome is unknown.",
                )),
                Some(
                    btn(tr("Queue stop request"), true)
                        .key("pool-confirm-stop")
                        .on_press(move |s: &mut State| s.request_stop(&run, scope.as_ref())),
                ),
            )
        }
        Form::Forget { run } => {
            let run=run.clone();
            let uncertain=s.store.pool_release_needs_confirmation(&run).unwrap_or(true);
            let description=if uncertain {
                tr("The host may still be running. This revokes local access and invitations only; chat history stays. Verify the old host before starting another.")
            }else{
                tr("Cancel the pending launch and revoke its invitation. Chat history stays.")
            };
            (
                tr("Free slot"),description.into(),col(),
                Some(btn(tr(if uncertain{"Free locally only"}else{"Free slot"}),false)
                    .key("pool-confirm-forget").on_press(move|s:&mut State|s.forget_pool(&run,uncertain))),
            )
        }
    };
    let body = col()
        .w_full()
        .gap(9.)
        .child(content)
        .children((!s.error.is_empty()).then(|| l(tr(&s.error), 12., 550., WARN).wrap()));
    Dialog::new("pool-form", title)
        .open(true)
        .width(480.)
        .fit()
        .description(context)
        .body_padded(true)
        .body_scrollable(true)
        .child(body)
        .footer(
            row()
                .items_center()
                .gap(8.)
                .child(
                    btn(tr("Cancel"),false).on_press(|s: &mut State| s.pool_ui.modal = None),
                )
                .children(submit),
        )
        .on_close(|s: &mut State| s.pool_ui.modal = None)
        .build(k, layer);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    fn settle(rt: &mut rune::Runtime<State>) {
        for _ in 0..24 {
            rt.frame(0.016);
            if rt.state.pool_ui.private_handoff.is_some(){rt.update(|st,_|{st.poll_private_handoff();});}
        }
    }
    fn click(rt: &mut rune::Runtime<State>, key: &str) {
        let e = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("Missing UI control: {key}"));
        let [x, y, w, h] = e.rect;
        rt.pointer_down(x + w / 2., y + h / 2.);
        rt.pointer_up(x + w / 2., y + h / 2.);
        settle(rt);
    }
    fn fixture() -> (Store, String, String, crate::pool::Credentials) {
        let s = Store::open_with_desktop(Path::new(":memory:"), true).unwrap();
        let a = s.create_pool_chat("Main", true).unwrap();
        let b = s.create_pool_chat("Design notes", false).unwrap();
        let run = uuid::Uuid::new_v4().to_string();
        s.queue_pool_launch(&run, None, None, "gpt-6.2-sol", "worker", 30)
            .unwrap();
        let h = s.pool_handoff(&run).unwrap();
        let inv = h["invitation"].as_str().unwrap();
        s.ack_pool_launch(&run, inv, true).unwrap();
        let connection = s.connect_pool_runtime(&run, inv).unwrap();
        (s, a, b, connection)
    }



    #[test]
    fn native_agent_panel_action_style_fixture() {
        let (store,chat,_,_)=fixture();
        let mut rt=rune::Runtime::new(State::new(store,"fixture".into()),super::super::view,(1080.,740.),rune::Env::new(true,2.));
        rt.update(|s,_|{s.language=UiLanguage::Russian;s.select(chat.clone());});
        settle(&mut rt);
        click(&mut rt,"pool-open");
        let add=rt.elements().iter().find_map(|e|e.key.as_ref().filter(|k|k.starts_with("pool-add-worker-")).cloned()).unwrap();
        click(&mut rt,&add);
        assert!(rt.state.pool_ui.launch_draft.is_some());
        if let Some(path)=std::env::var_os("AGENT_CHAT_CHROME_CHAT_PNG"){
            let (store,chat,_,_)=fixture();
            let mut chat_view=rune::Runtime::new(State::new(store,"fixture".into()),super::super::view,(900.,540.),rune::Env::new(true,1.));
            chat_view.update(|s,_|{s.language=UiLanguage::Russian;s.select(chat.clone());});
            settle(&mut chat_view);
            let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
            painter.capture_subtree(&mut chat_view,"chat-shell").unwrap().with_rgba(|w,h,rgba|
                image::save_buffer(path,rgba,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
        }
        if let Some(path)=std::env::var_os("AGENT_CHAT_POOL_STYLE_PNG"){
            let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
            painter.capture_subtree(&mut rt,"agent-context-body").unwrap().with_rgba(|w,h,rgba|
                image::save_buffer(path,rgba,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
        }
    }

    #[test]
    fn native_registered_leader_recovery_retains_explicit_confirmation(){
        let store=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=store.create_pool_chat("Recovery fixture",true).unwrap();
        store.set_pool_orchestrator(true).unwrap();
        let agent=store.fixture_enroll_identity("gpt-6.2-sol","leader").unwrap();
        let connection=store.fixture_connect_identity(&agent,None).unwrap();
        store.lifecycle_test_age_contact(&connection.run_id).unwrap();
        let request=store.request_agent_recovery([7;32],Some(&agent),Some(connection.slot),Some("/root/leader-recovery-fixture"),None).unwrap();
        assert_eq!(request["state"],"pending_owner");
        let id=request["recovery_request_id"].as_str().unwrap().to_owned();
        let mut rt=rune::Runtime::new(State::new(store.clone(),"isolated Leader recovery".into()),super::super::view,(1080.,740.),rune::Env::new(true,1.));
        rt.update(|s,_|{s.select(chat.clone());s.language=UiLanguage::Russian;});
        settle(&mut rt);
        click(&mut rt,"pool-open");
        click(&mut rt,&format!("pool-recovery-open-{id}"));
        assert_eq!(rt.state.pool_ui.recovery_confirmation.as_deref(),Some(id.as_str()));
        assert!(store.pool_snapshot().unwrap().recovery_requests.iter().any(|r|r.id==id));
        click(&mut rt,&format!("pool-recovery-cancel-{id}"));
        assert!(rt.state.pool_ui.recovery_confirmation.is_none());
        assert!(store.pool_snapshot().unwrap().recovery_requests.iter().any(|r|r.id==id));
        click(&mut rt,&format!("pool-recovery-open-{id}"));
        click(&mut rt,&format!("pool-recovery-confirm-{id}"));
        assert!(rt.state.error.is_empty(),"{}",rt.state.error);
        assert!(!store.pool_snapshot().unwrap().recovery_requests.iter().any(|r|r.id==id));
    }

    #[test]
    fn native_settings_workspace_navigation_preserves_draft(){
        for width in [1080.,408.] {
            let (store,chat,_,_)=fixture();
            store.set_desktop_language("ru").unwrap();
            let mut rt=rune::Runtime::new(State::new(store.clone(),"isolated settings".into()),super::super::view,(width,740.),rune::Env::new(true,1.));
            rt.update(|s,_|s.select(chat.clone()));
            settle(&mut rt);
            let draft="Synthetic unsent draft";
            native_type_draft(&mut rt,&chat,draft);
            let visible=|rt:&rune::Runtime<State>,key:&str|rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some(key));
            if width<870.{click(&mut rt,"pool-mobile-chats");}
            click(&mut rt,"app-settings");
            assert!(visible(&rt,"settings-shell")&&!visible(&rt,"chat-shell")&&!visible(&rt,"pool-form"));
            assert!(visible(&rt,"ui-language-ru")&&visible(&rt,"settings-sound"));
            let screenshot=|rt:&mut rune::Runtime<State>,name:&str|{
                if let Some(dir)=std::env::var_os("AGENT_CHAT_SETTINGS_PNG_DIR"){
                    let path=std::path::PathBuf::from(dir).join(format!("settings-{width}-{name}.png"));
                    let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
                    painter.capture_subtree(rt,"settings-shell").unwrap().with_rgba(|w,h,rgba|
                        image::save_buffer(path,rgba,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
                }
            };
            screenshot(&mut rt,"general");
            let hover=rt.elements().iter().find(|e|!e.exiting&&e.key.as_deref()==Some("app-settings-access")).unwrap().rect;
            rt.pointer_move(hover[0]+hover[2]/2.,hover[1]+hover[3]/2.);settle(&mut rt);screenshot(&mut rt,"general-hover");

            let original_sound=store.desktop_sound();
            click(&mut rt,"settings-sound");
            assert_ne!(store.desktop_sound(),original_sound);
            click(&mut rt,"settings-sound");
            click(&mut rt,"app-settings-access");
            assert!(visible(&rt,"settings-access-picker")&&!visible(&rt,"managed-access-picker"));
            screenshot(&mut rt,"access");
            click(&mut rt,"settings-access-picker");
            assert!(visible(&rt,"settings-profile-restricted"));
            if let Some(dir)=std::env::var_os("AGENT_CHAT_SETTINGS_PNG_DIR"){
                let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
                painter.capture_subtree(&mut rt,"kit-root").unwrap().with_rgba(|w,h,rgba|
                    image::save_buffer(std::path::PathBuf::from(dir).join(format!("settings-{width}-access-menu.png")),rgba,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
            }

            click(&mut rt,"settings-profile-restricted");
            click(&mut rt,"settings-timeout-picker");
            assert!(visible(&rt,"settings-timeout-0"));
            if let Some(dir)=std::env::var_os("AGENT_CHAT_SETTINGS_PNG_DIR"){
                let path=std::path::PathBuf::from(dir).join(format!("settings-{width}-timeout-menu.png"));
                let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
                painter.capture_subtree(&mut rt,"kit-root").unwrap().with_rgba(|w,h,rgba|
                    image::save_buffer(path,rgba,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
            }
            click(&mut rt,"settings-timeout-0");
            assert_eq!(store.default_chat_access().unwrap().1,0);
            assert_eq!(store.local_managed_host_access(&chat).unwrap().max_shell_timeout_seconds,0);
            let new=store.create_pool_chat("Fresh default fixture",false).unwrap();
            assert_eq!(store.local_managed_host_access(&new).unwrap().max_shell_timeout_seconds,0);
            click(&mut rt,"settings-timeout-picker");
            click(&mut rt,"settings-timeout-1800");
            click(&mut rt,"app-settings-signatures");
            assert!(visible(&rt,"global-device-enroll")&&!visible(&rt,"settings-access-picker"));
            screenshot(&mut rt,"signatures");
            click(&mut rt,"app-settings-codex-mcp");
            assert!(visible(&rt,"codex-mcp-settings-page")&&!visible(&rt,"global-device-enroll"));
            screenshot(&mut rt,"codex");
            click(&mut rt,"app-settings-general");
            click(&mut rt,"ui-language-en");
            assert_eq!(store.desktop_language().unwrap().as_deref(),Some("en"));
            click(&mut rt,"settings-back");
            assert!(visible(&rt,"chat-shell")&&!visible(&rt,"settings-shell"));
            assert_eq!(rt.state.active.as_deref(),Some(chat.as_str()));
            assert_eq!(rt.state.draft.text,draft);
            assert!(store.history(&chat).unwrap().is_empty());
        }
    }

    fn native_type_draft(rt:&mut rune::Runtime<State>,chat:&str,text:&str){
        click(rt,&format!("composer-{chat}"));
        rt.ime(rune::Ime::Commit(text.into()));
        settle(rt);
        assert_eq!(rt.state.draft.text,text);
    }

    fn second_fixture_worker(s:&Store)->crate::pool::Credentials {
        let run=uuid::Uuid::new_v4().to_string();
        s.queue_pool_launch(&run,None,Some(2),"gpt-6.2-sol","worker",30).unwrap();
        let handoff=s.pool_handoff(&run).unwrap();
        s.connect_pool_runtime_with_consent(&run,handoff["invitation"].as_str().unwrap(),"worker").unwrap()
    }

    #[test]
    fn native_composer_keeps_exact_worker_during_steering_and_across_normal_completion(){
        // Opening a window after the assignment was made supplies no previous
        // picker preference. The first successful send must remember the run.
        let (s,other,chat,sol)=fixture();
        let impostor=second_fixture_worker(&s); // deliberately the same displayed model
        let first_assignment=s.assign_pool_runtime(&sol.run_id,&chat).unwrap().id;
        let mut rt=rune::Runtime::new(State::new(s.clone(),"isolated recipient".into()),
            super::super::view,(1200.,850.),rune::Env::new(true,1.));
        rt.update(|st,_|st.select(chat.clone()));
        settle(&mut rt);
        assert!(rt.state.pool_ui.preferred_worker.get(&chat).is_none());
        let latest_user=||s.history(&chat).unwrap().into_iter().rev().find(|m|m.role=="user").unwrap();
        native_type_draft(&mut rt,&chat,"First request");
        click(&mut rt,"send-message");
        let first=latest_user().id;
        assert_eq!(rt.state.pool_ui.preferred_worker.get(&chat),Some(&sol.run_id));
        let one=s.managed_inbox(&sol.run_id,&sol.runtime_token,&first_assignment).unwrap();
        assert_eq!(one.iter().map(|m|m.id).collect::<Vec<_>>(),[first]);
        s.ack_managed_message(&sol.run_id,&sol.runtime_token,&first_assignment,first).unwrap();
        assert!(s.coding_steering(&sol.run_id,&sol.runtime_token,&first_assignment).unwrap().is_none());

        // Steering while the first task is still active, with no picker click.
        rt.update(|st,_|{st.refresh();});
        native_type_draft(&mut rt,&chat,"Follow-up while busy");
        click(&mut rt,"send-message");
        let second=latest_user().id;
        assert_ne!(first,second);
        let steering=s.coding_steering(&sol.run_id,&sol.runtime_token,&first_assignment).unwrap().unwrap();
        assert_eq!(steering["pending_message_id"],second);
        s.send_pool_composed_bound(&sol.run_id,&sol.runtime_token,&first_assignment,
            "Final for first","final-first","final",None,Some(first)).unwrap();
        assert_eq!(s.managed_inbox(&sol.run_id,&sol.runtime_token,&first_assignment).unwrap()[0].id,second);
        s.ack_managed_message(&sol.run_id,&sol.runtime_token,&first_assignment,second).unwrap();

        // Start typing under the old assignment, then let its real final
        // release it. Keep the pre-release UI snapshot to test the send race.
        native_type_draft(&mut rt,&chat,"Draft across release");
        s.send_pool_composed_bound(&sol.run_id,&sol.runtime_token,&first_assignment,
            "Final for second","final-second","final",None,Some(second)).unwrap();
        assert!(s.pool_runtime_state(&sol.run_id,&sol.runtime_token).unwrap()["assignment"].is_null());
        click(&mut rt,"send-message");
        let third=latest_user().id;
        assert_ne!(third,second);
        let state=s.pool_runtime_state(&sol.run_id,&sol.runtime_token).unwrap();
        let next=state["assignment"]["id"].as_str().unwrap();
        assert_ne!(next,first_assignment);
        let inbox=s.managed_inbox(&sol.run_id,&sol.runtime_token,next).unwrap();
        assert_eq!(inbox.iter().map(|m|m.id).collect::<Vec<_>>(),[third]);
        s.ack_managed_message(&sol.run_id,&sol.runtime_token,next,third).unwrap();
        s.send_pool_composed_bound(&sol.run_id,&sol.runtime_token,next,
            "Final for third","final-third","final",None,Some(third)).unwrap();

        // Now start typing only after refresh has observed a free worker.
        rt.update(|st,_|{st.refresh();});
        native_type_draft(&mut rt,&chat,"New message after release");
        click(&mut rt,"send-message");
        let fourth=latest_user().id;
        assert_ne!(fourth,third);
        let state=s.pool_runtime_state(&sol.run_id,&sol.runtime_token).unwrap();
        let end=state["assignment"]["id"].as_str().unwrap();
        assert_ne!(end,next);
        assert_eq!(s.managed_inbox(&sol.run_id,&sol.runtime_token,end).unwrap()[0].id,fourth);
        assert!(s.history(&other).unwrap().is_empty());
        assert!(s.pool_runtime_state(&impostor.run_id,&impostor.runtime_token).unwrap()["assignment"].is_null());
        assert!(rt.state.draft.text.is_empty());
    }

    #[test]
    fn native_composer_preserves_explicit_run_and_draft_when_another_window_claims_it(){
        let (s,other,chat,sol)=fixture();
        let different=second_fixture_worker(&s);
        let mut rt=rune::Runtime::new(State::new(s.clone(),"isolated two windows".into()),
            super::super::view,(1200.,850.),rune::Env::new(true,1.));
        rt.update(|st,_|st.select(chat.clone()));
        settle(&mut rt);
        click(&mut rt,"pool-pick");
        click(&mut rt,"picker-slot-1");
        native_type_draft(&mut rt,&chat,"Keep this exact draft");
        let other_id=s.send_user_to_recipient(&other,Some(crate::store::OutboundRecipient::AvailableWorker(&sol.run_id)),
            "Other window wins",&[],None).unwrap();
        // Click while the old UI snapshot still displays the chosen free Sol.
        click(&mut rt,"send-message");
        assert_eq!(rt.state.draft.text,"Keep this exact draft");
        assert!(s.history(&chat).unwrap().is_empty());
        assert!(rt.state.error.contains("handling another chat"));
        rt.update(|st,_|{st.refresh();});
        rt.key(rune::KeyEvent::from(rune::Key::Enter));
        settle(&mut rt);
        assert!(s.history(&chat).unwrap().is_empty(),"never fall through to the other Sol");
        assert!(s.pool_runtime_state(&different.run_id,&different.runtime_token).unwrap()["assignment"].is_null());
        let other_state=s.pool_runtime_state(&sol.run_id,&sol.runtime_token).unwrap();
        let assignment=other_state["assignment"]["id"].as_str().unwrap();
        assert_eq!(s.managed_inbox(&sol.run_id,&sol.runtime_token,assignment).unwrap()[0].id,other_id);

        // A fresh user choice is allowed and wins, not an automatic switch.
        assert!(rt.state.pool_ui.settings_page.is_none(),"Enter on failed send must not open microphone settings");
        click(&mut rt,"pool-pick");
        click(&mut rt,"picker-slot-2");
        click(&mut rt,"send-message");
        assert_eq!(s.history(&chat).unwrap()[0].text,"Keep this exact draft");
        assert_eq!(s.history(&other).unwrap().len(),1);
        assert_eq!(s.pool_runtime_state(&different.run_id,&different.runtime_token).unwrap()["assignment"]["chat_id"],chat);
    }


    #[test]
    fn native_composer_requires_confirmation_if_another_window_assigns_a_different_worker() {
        let (s,_,chat,sol)=fixture();
        let other_sol=second_fixture_worker(&s);
        let mut rt=rune::Runtime::new(State::new(s.clone(),"isolated same-chat takeover".into()),
            super::super::view,(1200.,850.),rune::Env::new(true,1.));
        rt.update(|st,_|st.select(chat.clone()));
        settle(&mut rt);
        click(&mut rt,"pool-pick");
        click(&mut rt,"picker-slot-1");
        native_type_draft(&mut rt,&chat,"Not an implicit switch");
        let external=s.assign_pool_runtime(&other_sol.run_id,&chat).unwrap();
        rt.update(|st,_|{st.refresh();});
        settle(&mut rt);
        assert!(rt.state.outbound_recipient(&chat).is_none());
        click(&mut rt,"send-message");
        assert!(s.history(&chat).unwrap().is_empty());
        assert_eq!(rt.state.pool_ui.preferred_worker.get(&chat),Some(&sol.run_id));
        click(&mut rt,"pool-draft-confirm");
        click(&mut rt,"send-message");
        assert_eq!(rt.state.pool_ui.preferred_worker.get(&chat),Some(&other_sol.run_id));
        assert_eq!(s.managed_inbox(&other_sol.run_id,&other_sol.runtime_token,&external.id).unwrap()[0].text,"Not an implicit switch");
        assert!(s.pool_runtime_state(&sol.run_id,&sol.runtime_token).unwrap()["assignment"].is_null());
    }

    #[test]
    fn native_composer_does_not_fall_through_when_its_previous_worker_is_stale(){
        let (s,_,chat,sol)=fixture();
        let different=second_fixture_worker(&s);
        let mut rt=rune::Runtime::new(State::new(s.clone(),"isolated stale recipient".into()),
            super::super::view,(1200.,850.),rune::Env::new(true,1.));
        rt.update(|st,_|st.select(chat.clone()));
        settle(&mut rt);
        click(&mut rt,"pool-pick");
        click(&mut rt,"picker-slot-1");
        s.lifecycle_test_age_contact(&sol.run_id).unwrap();
        rt.update(|st,_|{st.refresh();});
        native_type_draft(&mut rt,&chat,"Preserved for Sol");
        rt.key(rune::KeyEvent::from(rune::Key::Enter));
        settle(&mut rt);
        assert!(s.history(&chat).unwrap().is_empty());
        assert_eq!(rt.state.draft.text,"Preserved for Sol");
        assert_eq!(rt.state.pool_ui.preferred_worker.get(&chat),Some(&sol.run_id));
        assert!(s.pool_runtime_state(&different.run_id,&different.runtime_token).unwrap()["assignment"].is_null());
    }

    #[test]
    fn native_composer_picker_assigns_and_fences_old_draft() {
        let (s, _a, b, c) = fixture();
        let mut rt = rune::Runtime::new(
            State::new(s.clone(), "test".into()),
            super::super::view,
            (1200., 850.),
            rune::Env::new(true, 1.),
        );
        settle(&mut rt);
        click(&mut rt, &format!("agent-{b}"));
        assert_eq!(rt.state.active.as_deref(), Some(b.as_str()));
        click(&mut rt, "pool-pick");
        click(&mut rt, "picker-slot-1");
        assert!(rt.state.pool_slot_for_chat(&b).is_none());
        assert_eq!(rt.state.preferred_worker_run(&b),Some(c.run_id.as_str()));
        // Establish a different, real exact assignment to exercise the
        // existing stale-draft pinning contract.
        s.assign_pool_runtime(&c.run_id,&b).unwrap();
        rt.update(|st,_|{st.refresh();st.pool_ui.draft_recipient.remove(&b);});
        rt.update(|s, _| {
            s.capture_pool_draft_target();
            s.draft.replace_text("Not for the next assignment");
        });
        let old = s.pool_snapshot().unwrap().slots[0]
            .assignment_id
            .clone()
            .unwrap();
        s.release_pool_assignment(&c.run_id, &old).unwrap();
        s.assign_pool_runtime(&c.run_id, &b).unwrap();
        rt.update(|s, _| {
            s.refresh();
            s.send();
        });
        assert!(s.history(&b).unwrap().is_empty());
        assert_eq!(rt.state.draft.text, "Not for the next assignment");
        settle(&mut rt);
        click(&mut rt, "pool-draft-confirm");
        rt.update(|s, _| s.send());
        assert_eq!(
            s.history(&b).unwrap()[0].text,
            "Not for the next assignment"
        );
    }

    #[test]
    fn native_launch_form_exposes_models_without_reserving_a_slot() {
        let (s, _a, b, _) = fixture();
        let mut rt = rune::Runtime::new(
            State::new(s.clone(), "test".into()),
            super::super::view,
            (1200., 850.),
            rune::Env::new(true, 1.),
        );
        settle(&mut rt);
        click(&mut rt, &format!("agent-{b}"));
        rt.update(|st,_|st.open_controls(ControlTab::Access));
        settle(&mut rt);
        assert!(rt.find("chat-access-controls-content").is_some());
        assert!(rt.find("dot-delegation").is_none());
        assert!(!rt.elements().iter().any(|e|e.key.as_deref().is_some_and(|k|k.starts_with("dot-lifecycle-"))));
        rt.update(|st,_|st.close_controls());
        settle(&mut rt);
        click(&mut rt, "pool-pick");
        click(&mut rt, "pool-launch-from-chat");
        click(&mut rt, "model-1");
        assert!(!rt.elements().iter().any(|e| {
            e.key
                .as_deref()
                .is_some_and(|k| k.starts_with("role-") || k.starts_with("timebox-"))
        }));
        assert_eq!(s.pool_snapshot().unwrap().slots.len(), 1);
        click(&mut rt, "pool-queue-launch");
        assert_eq!(s.pool_snapshot().unwrap().slots.len(),1);
    }

    #[test]
    fn native_retired_chat_is_read_only_without_losing_history(){
        let store=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let historical=store.connect("historical-rune","Historical native chat",None).unwrap();
        let mid=store.send_user(&historical.agent_id,"Keep native history.").unwrap();
        store.disconnect(&historical.agent_id,&historical.session_token).unwrap();
        let mut state=State::new(store.clone(),"http://127.0.0.1:0/mcp".into());
        state.active=Some(historical.agent_id.clone());
        state.refresh();
        let row=state.agents.iter().find(|row| row.id==historical.agent_id).unwrap();
        assert!(!state.can_send_chat(row));
        state.draft.replace_text("Not a new message");
        state.send();
        state.send_visual(&historical.agent_id,"Not a new action");
        let history=store.history(&historical.agent_id).unwrap();
        assert_eq!(history.len(),1);
        assert_eq!(history[0].id,mid);

        let mut rt=rune::Runtime::new(state,super::super::view,(1000.,730.),rune::Env::new(true,1.));
        for (locale,label) in [(super::super::UiLanguage::English,"History only"),(super::super::UiLanguage::Russian,"Только история")] {
            rt.update(|s,_|s.language=locale);
            settle(&mut rt);
            assert!(rt.elements().iter().any(|e|e.text.as_deref()==Some(label)),"{locale:?}");
            assert!(rt.elements().iter().any(|e|e.text.as_deref()==Some("Keep native history.")));
        }
    }

    #[test]
    fn native_composer_lists_only_current_slots_and_keeps_selected_owner(){
        let store=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        store.authorize_synthetic_owner_for_acceptance();
        let chat=store.create_pool_chat("Synthetic chat",true).unwrap();
        let other=store.fixture_enroll_identity("gpt-6.2-sol",crate::pool::WORKER).unwrap();
        let mut rt=rune::Runtime::new(State::new(store.clone(),"isolated".into()),super::super::view,(1080.,740.),rune::Env::new(true,1.));
        rt.update(|s,_|s.select(chat.clone()));
        settle(&mut rt);
        click(&mut rt,"pool-pick");
        assert!(rt.elements().iter().all(|e| !e.key.as_ref().is_some_and(|k| k.starts_with("picker-agent-"))));
        assert!(store.pool_snapshot().unwrap().slots.is_empty());
        let (intended,right)=store.connect_fresh_worker("gpt-6.2-sol",Some(1),None,None).unwrap();
        rt.update(|s,_|{s.refresh();});
        settle(&mut rt);
        click(&mut rt,"picker-slot-1");
        native_type_draft(&mut rt,&chat,"Synthetic hello");
        rt.update(|s,_|s.send());
        let items=store.history(&chat).unwrap();
        assert_eq!(items.len(),1);
        assert!(!items[0].delivered);
        assert_eq!(store.pool_snapshot().unwrap().slots.len(),1);
        let wrong=store.fixture_connect_identity(&other,None).unwrap();
        assert!(wrong.assignment.is_none());
        rt.update(|s,_|{s.refresh();});
        assert_eq!(rt.state.pool_ui.selected_identity.get(&chat),Some(&intended));
        assert!(!store.history(&chat).unwrap()[0].delivered);
        assert_eq!(store.pool_snapshot().unwrap().slots.iter().find(|r|r.run_id==right.run_id).unwrap().chat_id.as_deref(),Some(chat.as_str()));
        rt.update(|s,_|{s.refresh();});
        assert_eq!(rt.state.pool_ui.selected_identity.get(&chat),Some(&intended));
        let saved=store.chat_recipient_selections().unwrap();
        assert_eq!(saved.get(&chat),Some(&intended));
    }

    #[test]
    fn native_selected_slot_retains_recipient_and_status_when_worker_reconnects(){
        let store=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        store.authorize_synthetic_owner_for_acceptance();
        let chat=store.create_pool_chat("Synthetic reconnect",true).unwrap();
        let other_chat=store.create_pool_chat("Other chat",false).unwrap();
        let (old,route)=store.connect_fresh_worker("gpt-6.2-sol",Some(4),None,None).unwrap();
        let (other,_)=store.connect_fresh_worker("gpt-6.2-sol",Some(2),None,None).unwrap();
        store.select_chat_recipient(&other_chat,&other).unwrap();
        let mut rt=rune::Runtime::new(State::new(store.clone(),"isolated".into()),super::super::view,(1080.,740.),rune::Env::new(true,1.));
        rt.update(|s,_|s.select(chat.clone()));settle(&mut rt);
        click(&mut rt,"pool-pick");click(&mut rt,"picker-slot-4");
        native_type_draft(&mut rt,&chat,"Synthetic unsent draft");
        store.lifecycle_test_age_contact(&route.run_id).unwrap();
        rt.update(|s,_|{s.refresh();});settle(&mut rt);
        let dot=|rt:&rune::Runtime<State>|rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some("recipient-slot-badge")).expect("one mounted status indicator");
        let before=dot(&rt);assert_eq!(before.fill,c(SLOT_OFFLINE_BG));
        let (fresh,next)=store.connect_fresh_worker("gpt-6.2-sol",Some(4),None,None).unwrap();
        assert_eq!(next.slot,4);assert_ne!(fresh,old);
        assert_eq!(store.chat_recipient_selections().unwrap()[&chat],fresh);
        assert_eq!(store.chat_recipient_selections().unwrap()[&other_chat],other);
        assert!(store.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::SelectedIdentity(&old)),"stale target",&[],None).is_err());
        assert!(store.history(&chat).unwrap().is_empty());
        rt.update(|s,_|{s.refresh();});rt.frame(0.016);
        let intermediate=dot(&rt);assert_eq!(intermediate.rect,before.rect);assert_ne!(intermediate.fill,c(SLOT_READY_BG),"paint must not jump to the final color");assert_ne!(intermediate.fill,before.fill,"paint should already be transitioning");
        settle(&mut rt);let after=dot(&rt);assert_eq!(after.fill,c(SLOT_READY_BG));assert_eq!(after.rect,before.rect);
        assert_eq!(rt.state.pool_ui.selected_identity[&chat],fresh);
        assert_eq!(rt.state.draft.text,"Synthetic unsent draft");
        if let Some(path)=std::env::var_os("AGENT_CHAT_RECONNECT_PICKER_PNG"){
            let mut painter=rune::render::cpu_boot::CpuPainter::new(2);
            painter.capture_subtree(&mut rt,"pool-pick").unwrap().with_rgba(|w,h,rgba|
                image::save_buffer(path,rgba,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
        }
        rt.update(|s,_|s.send());settle(&mut rt);
        assert_eq!(store.history(&chat).unwrap().len(),1);
        assert_eq!(store.pool_snapshot().unwrap().slots.iter().find(|r|r.run_id==next.run_id).unwrap().chat_id.as_deref(),Some(chat.as_str()));
    }

    #[test]
    fn native_selected_slot_status_survives_disconnect_and_idle_timeout(){
        let store=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        store.authorize_synthetic_owner_for_acceptance();
        let chat=store.create_pool_chat("Synthetic disconnect",true).unwrap();
        let (old,route)=store.connect_fresh_worker("gpt-6.2-sol",Some(4),None,None).unwrap();
        let mut rt=rune::Runtime::new(State::new(store.clone(),"isolated".into()),super::super::view,(1080.,740.),rune::Env::new(true,1.));
        rt.update(|s,_|{s.set_ui_language(super::super::UiLanguage::Russian);s.select(chat.clone());});settle(&mut rt);
        click(&mut rt,"pool-pick");click(&mut rt,"picker-slot-4");
        native_type_draft(&mut rt,&chat,"Synthetic unsent draft");
        let dot=|rt:&rune::Runtime<State>|rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some("recipient-slot-badge")).expect("one mounted status indicator");
        let identity=|rt:&rune::Runtime<State>|rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some("recipient-label")).unwrap();
        let capture=|rt:&mut rune::Runtime<State>,name:&str| {
            if let Some(dir)=std::env::var_os("AGENT_CHAT_DISCONNECT_PICKER_PNG_DIR"){
                let mut painter=rune::render::cpu_boot::CpuPainter::new(2);
                painter.capture_subtree(rt,"pool-pick").unwrap().with_rgba(|w,h,rgba|
                    image::save_buffer(Path::new(&dir).join(name),rgba,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
            }
        };
        let before=dot(&rt);let title=identity(&rt);
        assert_eq!(before.fill,c(SLOT_READY_BG));capture(&mut rt,"slot-connected.png");
        store.disconnect_managed_runtime(&route.run_id,&route.runtime_token,None,"host_ending").unwrap();
        assert!(store.pool_snapshot().unwrap().slots.is_empty());
        rt.update(|s,_|{s.refresh();});rt.frame(0.016);
        let fading=dot(&rt);assert_eq!(fading.rect,before.rect);assert_ne!(fading.fill,before.fill);assert_ne!(fading.fill,c(SLOT_OFFLINE_BG));
        capture(&mut rt,"slot-disconnecting.png");settle(&mut rt);
        let offline=dot(&rt);assert_eq!(offline.fill,c(SLOT_OFFLINE_BG));assert_eq!(offline.rect,before.rect);
        assert_eq!(identity(&rt).text,title.text);assert_eq!(identity(&rt).rect,title.rect);
        assert_eq!(rt.state.pool_ui.selected_identity[&chat],old);
        assert_eq!(rt.state.draft.text,"Synthetic unsent draft");
        capture(&mut rt,"slot-disconnected.png");
        let (fresh,next)=store.connect_fresh_worker("gpt-6.2-sol",Some(4),None,None).unwrap();
        rt.update(|s,_|{s.refresh();});rt.frame(0.016);
        let rising=dot(&rt);assert_eq!(rising.rect,before.rect);assert_ne!(rising.fill,offline.fill);assert_ne!(rising.fill,c(SLOT_READY_BG));
        settle(&mut rt);assert_eq!(dot(&rt).fill,c(SLOT_READY_BG));assert_eq!(dot(&rt).rect,before.rect);
        assert_eq!(rt.state.pool_ui.selected_identity[&chat],fresh);
        assert_eq!(rt.state.draft.text,"Synthetic unsent draft");
        capture(&mut rt,"slot-reconnected.png");
        store.lifecycle_test_make_idle_due(&next.run_id).unwrap();
        store.disconnect_managed_runtime(&next.run_id,&next.runtime_token,None,"idle_timeout").unwrap();
        rt.update(|s,_|{s.refresh();});settle(&mut rt);
        assert_eq!(rt.state.pool_ui.selected_identity[&chat],fresh);
        assert_eq!(dot(&rt).fill,c(SLOT_OFFLINE_BG));assert_eq!(dot(&rt).rect,before.rect);
        capture(&mut rt,"slot-idle-timeout.png");
        let (third,third_route)=store.connect_fresh_worker("gpt-6.2-sol",Some(4),None,None).unwrap();
        rt.update(|s,_|{s.refresh();});settle(&mut rt);
        assert_eq!(rt.state.pool_ui.selected_identity[&chat],third);
        store.lifecycle_test_age_contact(&third_route.run_id).unwrap();
        rt.update(|s,_|{s.refresh();});settle(&mut rt);
        assert_eq!(dot(&rt).fill,c(SLOT_OFFLINE_BG));assert_eq!(dot(&rt).rect,before.rect);
        rt.update(|s,_|s.send());settle(&mut rt);
        let history=store.history(&chat).unwrap();assert_eq!(history.len(),1);assert!(!history[0].delivered);
        assert_eq!(rt.state.pool_ui.selected_identity[&chat],third);
    }

    #[test]
    fn native_launch_request_copies_metadata_only_without_claiming_a_slot(){
        let store=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        store.create_pool_chat("Synthetic private chat title",true).unwrap();
        let mut rt=rune::Runtime::new(State::new(store.clone(),"http://127.0.0.1:8765/mcp".into()),super::super::view,(1200.,850.),rune::Env::new(true,1.));
        let clipboard=rune::clipboard::memory();
        rt.use_clipboard(&clipboard);
        settle(&mut rt);
        click(&mut rt,"pool-open");
        click(&mut rt,"pool-add-worker-3");
        click(&mut rt,"pool-queue-launch");
        let text=clipboard.text().unwrap();
        let ticket:serde_json::Value=serde_json::from_str(text.lines().last().unwrap()).unwrap();
        assert_eq!(ticket["preferred_slot"],3);
        assert!(ticket["request_id"].is_string());
        assert!(ticket.get("agent_ref").is_none());
        assert!(ticket.get("agent_credential").is_none());
        assert!(ticket.get("invitation").is_none());
        assert!(store.pool_snapshot().unwrap().slots.is_empty());
        rt.update(|_,tx|tx.clear_secret_clipboard());
        settle(&mut rt);
        assert!(clipboard.text().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn native_unified_access_migrates_durable_chats_on_reopen(){
        let base=std::env::current_dir().unwrap().join("target").join(format!("access-migration-{}",uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&base).unwrap();
        let root=crate::managed_path::prepare_default_workspace(&crate::project_context::canonical_directory(&base).unwrap()).unwrap();
        let path=base.join("fixture.sqlite3");
        let old=Store::open_with_desktop(&path,true).unwrap();
        old.install_default_pool_workspace(&root).unwrap();
        let legacy=old.connect("legacy-migration","Legacy chat",None).unwrap();
        let history=old.send_user(&legacy.agent_id,"Synthetic history").unwrap();
        let cwd=base.join("cwd");std::fs::create_dir(&cwd).unwrap();
        old.set_project_root(&legacy.agent_id,Some(&cwd)).unwrap();
        old.set_execution_access(&legacy.agent_id,"host").unwrap();
        let sample=old.connect("migration-capture","Старый чат · тест миграции",None).unwrap();
        let sample_mid=old.send_user(&sample.agent_id,"Это сообщение было написано до обновления.").unwrap();
        let former_managed=old.create_pool_chat("Former managed",false).unwrap();
        old.enable_managed_host_profile(&former_managed,root.to_str().unwrap(),"default_workspace",None).unwrap();
        drop(old);
        let opened=Store::open_with_desktop(&path,true).unwrap();
        opened.install_default_pool_workspace(&root).unwrap();
        assert!(opened.agents().unwrap().iter().any(|a|a.id==legacy.agent_id&&a.managed));
        assert_eq!(opened.history(&legacy.agent_id).unwrap()[0].id,history);
        let new=opened.create_pool_chat("Fresh chat",true).unwrap();
        let explicit=opened.create_pool_chat("Explicit profile",false).unwrap();
        assert_eq!(opened.local_project_context(&legacy.agent_id).unwrap().root.as_deref(),cwd.to_str());
        assert!(opened.local_managed_host_access(&former_managed).unwrap().profile_id.is_none());
        opened.enable_owner_full_default_commands(&explicit,root.to_str().unwrap(),None).unwrap();
        drop(opened);
        let reopened=Store::open_with_desktop(&path,true).unwrap();
        reopened.install_default_pool_workspace(&root).unwrap();
        assert!(reopened.local_managed_host_access(&explicit).unwrap().owner_full);
        let mut state=State::new(reopened.clone(),"https://example.test/mcp".into());
        state.select(legacy.agent_id.clone());state.open_controls(conversation_controls::Tab::Access);
        let mut rt=rune::Runtime::new(state,super::super::view,(650.,760.),rune::Env::new(true,1.));
        settle(&mut rt);
        for chat in [legacy.agent_id,new,sample.agent_id.clone()]{
            rt.update(|s,_|{s.select(chat.clone());s.open_controls(conversation_controls::Tab::Access);});
            settle(&mut rt);
            assert!(reopened.local_managed_host_access(&chat).unwrap().profile_id.is_none());
            assert!(rt.elements().iter().any(|e|e.key.as_deref()==Some("managed-host-enable-owner-full")&&!e.exiting));
        }
        assert_eq!(reopened.history(&sample.agent_id).unwrap()[0].id,sample_mid);
        assert_eq!(reopened.local_managed_host_access(&sample.agent_id).unwrap().state,"isolation_pending");
        rt.update(|s,_|s.language=UiLanguage::Russian);
        settle(&mut rt);
        let mut pictures=make_fixture_renderer();
        if let Some((gpu,renderer,_))=pictures.as_mut(){
            let target=rune::render::Offscreen::new(&gpu.device,650,760);
            capture_fixture_frame(&mut rt,gpu,renderer,&target,"access-overlay-closed-ru.png");
        }
        let options=rt.elements().iter().filter_map(|e|e.key.as_deref()).filter(|k|matches!(*k,
            "managed-host-enable-restricted"|"managed-host-enable-owner-full")).count();
        assert_eq!(options,2);
        if let Some((gpu,renderer,_))=pictures.as_mut(){
            let target=rune::render::Offscreen::new(&gpu.device,650,760);
            capture_fixture_frame(&mut rt,gpu,renderer,&target,"access-overlay-open-ru.png");
        }
    }

    #[test]
    fn native_access_picker_is_one_direct_list_without_legacy_tabs(){
        let store=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let fixture=std::env::current_dir().unwrap().join("target").join(format!("access-fixture-{}",uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&fixture).unwrap();
        let root=crate::managed_path::prepare_default_workspace(&crate::project_context::canonical_directory(&fixture).unwrap()).unwrap();
        store.install_default_pool_workspace(&root).unwrap();
        let chat=store.create_pool_chat("Synthetic access",true).unwrap();
        for (width,height) in [(1120.,760.),(430.,490.)]{
            let mut state=State::new(store.clone(),"https://example.test/mcp".into());state.language=UiLanguage::Russian;state.select(chat.clone());
            let mut rt=rune::Runtime::new(state,super::super::view,(width,height),rune::Env::new(true,1.));settle(&mut rt);
            let rect=|rt:&rune::Runtime<State>,key:&str|rt.elements().into_iter().find(|e|e.key.as_deref()==Some(key)&&!e.exiting).map(|e|e.rect);
            let capture=|rt:&mut rune::Runtime<State>,name:&str|{if let Some(dir)=std::env::var_os("AGENT_CHAT_SETTINGS_PNG_DIR"){
                let mut painter=rune::render::cpu_boot::CpuPainter::new(1);painter.capture_subtree(rt,"kit-root").unwrap().with_rgba(|w,h,rgba|
                    image::save_buffer(std::path::PathBuf::from(dir).join(format!("direct-access-{width}-{name}.png")),rgba,w,h,image::ColorType::Rgba8).unwrap()).unwrap();}};
            let trigger=rect(&rt,"composer-access").unwrap();click(&mut rt,"composer-access");
            let menu=rect(&rt,"chat-access-controls-content").unwrap();
            assert_eq!(rect(&rt,"composer-access"),Some(trigger));
            assert!(menu[1]+menu[3]<=trigger[1]+1.&&menu[0]>=0.&&menu[1]>=0.&&menu[0]+menu[2]<=width+0.5&&menu[1]+menu[3]<=height+0.5,"menu not anchored: {menu:?}, {trigger:?}");
            for k in ["managed-host-enable-restricted","managed-host-enable-owner-full"]{assert!(rect(&rt,k).is_some(),"{k}");}
            for k in ["controls-access","controls-activity","controls-settings","managed-access-picker","managed-timeout-picker","managed-folder-path"]{assert!(rect(&rt,k).is_none(),"{k}");}
            capture(&mut rt,"restricted");rt.key(rune::KeyEvent::from(rune::Key::Escape));settle(&mut rt);assert!(rect(&rt,"chat-access-controls-content").is_none());
            click(&mut rt,"composer-access");rt.pointer_down(3.,3.);rt.pointer_up(3.,3.);settle(&mut rt);assert!(rect(&rt,"chat-access-controls-content").is_none());
            #[cfg(windows)]{
                click(&mut rt,"composer-access");click(&mut rt,"managed-host-enable-owner-full");assert!(store.local_managed_host_access(&chat).unwrap().owner_full,"{}",rt.state.error);
                assert!(rect(&rt,"chat-access-controls-content").is_none());click(&mut rt,"composer-access");capture(&mut rt,"full");
                click(&mut rt,"managed-host-enable-restricted");assert!(!store.local_managed_host_access(&chat).unwrap().owner_full);assert!(rect(&rt,"chat-access-controls-content").is_none());
            }
        }
    }

    #[test]
    fn native_scaled_pool_keeps_high_slots_reachable_in_panel_and_picker() {
        let s = Store::open_with_desktop(Path::new(":memory:"), true).unwrap();
        let chat = s.create_pool_chat("Roster fixture", true).unwrap();
        let mut last = String::new();
        for slot in 1..=21 {
            last = uuid::Uuid::new_v4().to_string();
            s.queue_pool_launch(&last, None, Some(slot), "gpt-6.2-sol", pool::WORKER, 20).unwrap();
            let handoff = s.pool_handoff(&last).unwrap();
            s.connect_pool_runtime_with_consent(&last, handoff["invitation"].as_str().unwrap(), pool::WORKER).unwrap();
        }
        let visible = displayed_worker_slots(&s.pool_snapshot().unwrap(), None);
        assert_eq!(visible, (1..=22).collect::<Vec<_>>());
        for width in [1200., 430.] {
            let mut state = State::new(s.clone(), "https://example.test/mcp".into());
            // Start the test in the conversation itself. The narrow sidebar
            // isn't always mounted, and selecting a chat isn't this test's
            // subject; the panel and picker below still receive real input.
            state.select(chat.clone());
            let mut rt = rune::Runtime::new(
                state, super::super::view, (width, 680.), rune::Env::new(true, 1.)
            );
            let rect = |rt: &rune::Runtime<State>, key: &str| rt.elements().into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("Missing scaled roster element: {key}")).rect;
            let scroll_to_end = |rt: &mut rune::Runtime<State>, key: &'static str| {
                rt.update(|_, tx| tx.scroll_to_instant(key, 0., 5000.));
                settle(rt);
                assert!(rt.scroll_offset_f64(key).unwrap().1 > 0., "{key} must really scroll");
            };
            let visible_in = |rt: &rune::Runtime<State>, scroll, child| {
                let [x,y,w,h] = rect(rt, scroll);
                let [a,b,c,d] = rect(rt, child);
                assert!(a+c/2. >= x && a+c/2. <= x+w && b+d/2. >= y && b+d/2. <= y+h,
                   "child {child} not clickable in {scroll} at viewport {width}: {a},{b},{c},{d}; {x},{y},{w},{h}");
            };
            settle(&mut rt);
            assert_eq!(rt.state.active.as_deref(), Some(chat.as_str()));
            click(&mut rt, "pool-open");
            scroll_to_end(&mut rt, "agent-context-scroll");
            visible_in(&rt, "agent-context-scroll", "slot-more-21");
            visible_in(&rt, "agent-context-scroll", "pool-add-worker-22");
            click(&mut rt, "slot-more-21");
            click(&mut rt, "slot-detail-21");
            assert_eq!(rt.state.pool_ui.detail.as_deref(), Some(last.as_str()));
            click(&mut rt, "pool-hide");
            click(&mut rt, "pool-pick");
            scroll_to_end(&mut rt, "worker-picker-scroll");
            visible_in(&rt, "worker-picker-scroll", "picker-slot-21");
            click(&mut rt, "picker-slot-21");
            assert_eq!(rt.state.pool_ui.preferred_worker.get(&chat), Some(&last));
        }
    }

    #[test]
    fn native_mode_switch_and_single_row_pending_request_work_desktop_and_narrow() {
        for width in [1200., 430.] {
            let store = Store::open_with_desktop(Path::new(":memory:"), true).unwrap();
            store.create_pool_chat("Main", true).unwrap();
            let mut rt = rune::Runtime::new(
                State::new(store.clone(), "https://example.test/mcp".into()),
                super::super::view,
                (width, 780.),
                rune::Env::new(true, 1.),
            );
            let clipboard = rune::clipboard::memory();
            rt.use_clipboard(&clipboard);
            let rect = |rt: &rune::Runtime<State>, key: &str| {
                rt.elements()
                    .into_iter()
                    .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                    .map(|e| e.rect)
            };
            settle(&mut rt);
            click(&mut rt, "pool-open");
            assert!(rect(&rt, "leader-seat").is_none());
            assert!(rect(&rt, "pool-add-worker-6").is_some());
            click(&mut rt, "pool-orchestration-switch");
            assert!(rect(&rt, "leader-seat").is_some());
            assert!(rect(&rt, "pool-add-worker-6").is_none());
            click(&mut rt, "pool-orchestration-switch");
            let neighbor = rect(&rt, "worker-seat-2").unwrap();
            let empty = rect(&rt, "worker-seat-1").unwrap();
            click(&mut rt, "pool-add-worker-1");
            click(&mut rt, "pool-queue-launch");
            let after=rect(&rt,"worker-seat-1").expect("seat remains free");
            assert!(after.iter().zip(empty).all(|(a,b)|(a-b).abs()<=0.75));
            assert!((rect(&rt,"worker-seat-2").unwrap()[1]-neighbor[1]).abs() <= 1.);
            assert!(rect(&rt,"slot-copy-request-1").is_none());
            assert!(store.pool_snapshot().unwrap().slots.is_empty());
            let text=clipboard.text().expect("explicit user action copies a launch request");
            let ticket:serde_json::Value=serde_json::from_str(text.lines().last().unwrap()).unwrap();
            assert_eq!(ticket["preferred_slot"],1);
            assert!(ticket.get("invitation").is_none());
        }
    }

    #[test]
    fn chat_menu_manage_requires_explicit_delete_confirmation() {
        let (s, _a, b, _) = fixture();
        let mut rt = rune::Runtime::new(
            State::new(s.clone(), "test".into()),
            super::super::view,
            (1200., 850.),
            rune::Env::new(true, 1.),
        );
        settle(&mut rt);
        click(&mut rt, &format!("agent-{b}"));
        click(&mut rt, "chat-more");
        click(&mut rt, "chat-delete");
        assert!(s.agents().unwrap().iter().any(|a| a.id == b));
        click(&mut rt, "pool-confirm-delete");
        assert!(!s.agents().unwrap().iter().any(|a| a.id == b));
    }

    #[test]
    fn russian_narrow_main_delete_is_explicit_replaces_main_and_keeps_other_chat() {
        let (s,main,other,_) = fixture();
        s.set_desktop_language("ru").unwrap();
        let mut rt=rune::Runtime::new(State::new(s.clone(),"synthetic".into()),
            super::super::view,(428.,760.),rune::Env::new(true,1.));
        rt.update(|st,_|st.select(main.clone()));
        settle(&mut rt);
        click(&mut rt,"chat-more");
        assert!(rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some("chat-delete")
            && e.label.as_deref().is_some_and(|x|x.contains("Удалить чат"))));
        use rune::render::{Gpu,OFFSCREEN_FORMAT,Offscreen,Renderer};
        let mut frame=if std::env::var("AGENT_CHAT_DELETE_RENDER").as_deref()==Ok("1") {
            Gpu::test_headless().map(|gpu|{
                let renderer=Renderer::new(&gpu.device,OFFSCREEN_FORMAT);
                let target=Offscreen::new(&gpu.device,428,760);
                (gpu,renderer,target)
            })
        }else{None};
        if let Some((g,r,t))=&mut frame {
            capture_fixture_frame(&mut rt,g,r,t,"main-delete-ru-narrow-menu.png");
        }
        click(&mut rt,"chat-delete");
        assert!(s.agents().unwrap().iter().any(|a|a.id==main));
        if let Some((g,r,t))=&mut frame {
            capture_fixture_frame(&mut rt,g,r,t,"main-delete-ru-narrow-confirm.png");
        }
        click(&mut rt,"pool-confirm-delete");
        let new=s.agents().unwrap().into_iter().find(|a|a.is_main).unwrap();
        assert_ne!(new.id,main);
        assert!(s.history(&new.id).unwrap().is_empty());
        assert!(s.agents().unwrap().iter().any(|a|a.id==other));
        assert_eq!(rt.state.active.as_deref(),Some(new.id.as_str()));
    }

    #[test]
    fn narrow_native_chrome_preserves_chat_and_draft_while_opening_pool() {
        let (s, a, _b, _) = fixture();
        let mut rt = rune::Runtime::new(
            State::new(s, "test".into()),
            super::super::view,
            (640., 720.),
            rune::Env::new(true, 1.),
        );
        rt.update(|s, _| s.draft.replace_text("preserved"));
        settle(&mut rt);
        click(&mut rt, "pool-open");
        assert!(rt.state.pool_ui.panel);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("pool-slot-1"))
        );
        click(&mut rt, "slot-more-1");
        assert_eq!(rt.state.pool_ui.slot_menu, Some(1));
        click(&mut rt, "slot-detail-1");
        click(&mut rt, "detail-request-stop-1");
        assert!(rt.state.pool_ui.modal.is_none());
        assert!(matches!(
            rt.state.pool_ui.inline_action,
            Some(Form::Stop { .. })
        ));
        assert_eq!(rt.state.active.as_deref(), Some(a.as_str()));
        assert_eq!(rt.state.draft.text, "preserved");
    }

    #[test]
    fn picker_lists_free_busy_pending_and_inactive_workers_without_routing_to_them() {
        let (s, main, empty, worker) = fixture();
        let other = s.create_pool_chat("Other thread", false).unwrap();
        s.assign_pool_runtime(&worker.run_id, &main).unwrap();
        let add = |dest: Option<&str>, slot| {
            let run = uuid::Uuid::new_v4().to_string();
            s.queue_pool_launch(&run, dest, Some(slot), "gpt-6.3-astra", pool::WORKER, 20)
                .unwrap();
            let handoff = s.pool_handoff(&run).unwrap();
            let inv = handoff["invitation"].as_str().unwrap();
            s.ack_pool_launch(&run, inv, true).unwrap();
            s.connect_pool_runtime_fixture(&run, inv).unwrap()
        };
        let stale = add(Some(&other), 2);
        s.age_demo_pool_contact(&stale.run_id).unwrap();
        let free = add(None, 3);
        s.queue_pool_launch(
            &uuid::Uuid::new_v4().to_string(),
            None,
            Some(4),
            "gpt-6.3-astra",
            pool::WORKER,
            20,
        )
        .unwrap();
        let mut rt = rune::Runtime::new(
            State::new(s.clone(), "test".into()),
            super::super::view,
            (1200., 850.),
            rune::Env::new(true, 1.),
        );
        settle(&mut rt);
        click(&mut rt, &format!("agent-{empty}"));
        click(&mut rt, "pool-pick");
        for (i, state) in [
            (1, "Busy"),
            (2, "Contact unconfirmed"),
            (3, "Available"),
            (4, "Launch pending"),
        ] {
            let key = format!("picker-slot-{i}");
            let elements = rt.elements();
            let item = elements
                .iter()
                .find(|e| e.key.as_deref() == Some(&key))
                .unwrap();
            assert!(
                item.label
                    .as_deref()
                    .is_some_and(|label| label.contains(state)),
                "{item:?}"
            );
            if i != 3 {
                click(&mut rt, &key);
                assert!(rt.state.pool_slot_for_chat(&empty).is_none());
            }
        }
        click(&mut rt, "picker-slot-3");
        assert!(rt.state.pool_slot_for_chat(&empty).is_none());
        assert_eq!(rt.state.preferred_worker_run(&empty), Some(free.run_id.as_str()));
        rt.update(|st,_|{st.draft.replace_text("Pick is not send");st.send();});
        assert_eq!(rt.state.pool_slot_for_chat(&empty).map(|p|p.run_id.as_str()),Some(free.run_id.as_str()));
        assert_eq!(s.history(&empty).unwrap()[0].text,"Pick is not send");
        let stale_assignment = stale.assignment.as_ref().unwrap();
        assert!(
            s.send_user_composed_to(
                &other,
                Some(&stale_assignment.id),
                "Not delivered",
                &[],
                None
            )
            .unwrap_err()
            .contains("No recent signal")
        );
        assert!(s.history(&other).unwrap().is_empty());
        s.pool_runtime_state(&stale.run_id, &stale.runtime_token)
            .unwrap();
        assert!(
            s.send_user_composed_to(
                &other,
                Some(&stale_assignment.id),
                "Same worker is back",
                &[],
                None
            )
            .is_ok()
        );
    }

    #[test]
    fn archive_rows_are_hidden_by_default_but_reachable_from_chat_menu() {
        let (s, _, archived, _) = fixture();
        s.archive_pool_chat(&archived, true).unwrap();
        let mut rt = rune::Runtime::new(
            State::new(s.clone(), "test".into()),
            super::super::view,
            (1200., 850.),
            rune::Env::new(true, 1.),
        );
        settle(&mut rt);
        let row = format!("agent-{archived}");
        assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some(&row)));
        click(&mut rt, "sidebar-more");
        click(&mut rt, "open-chat-archive");
        click(&mut rt, &row);
        assert!(
            rt.state
                .agents
                .iter()
                .any(|a| a.id == archived && a.archived)
        );
        assert_eq!(rt.state.active.as_deref(), Some(archived.as_str()));
        assert!(
            !rt.state
                .can_send_chat(rt.state.agents.iter().find(|a| a.id == archived).unwrap())
        );
    }

    /// Reproducible, real Rune raster probe: same exact fixture for the baseline
    /// and final design. The optional directory records pixels plus logical
    /// geometry; normal regression runs need no screenshots.
    #[test]
    fn native_composer_studio_geometry_hover_and_cursor(){
        use serde_json::json;
        let dir=std::env::var_os("AGENT_CHAT_COMPOSER_STUDIO").map(std::path::PathBuf::from);
        let baseline=std::env::var_os("AGENT_CHAT_COMPOSER_STUDIO_BASELINE").is_some();
        let keys=["composer-frame","composer-actions","attach-files","composer-attach-glyph","composer-send-glyph","speech-mic-glyph","composer-access","composer-access-glyph","composer-access-label","composer-signing","composer-signing-glyph","composer-hello-badge","pool-pick","recipient-label","recipient-slot-number","recipient-slot-badge","slot-status-dot","recipient-chevron","composer-microphone","send-message"];
        let controls=["attach-files","composer-access","composer-signing","pool-pick","composer-microphone","send-message"];
        let mut results=Vec::new();
        for (model_tag,model) in [("sol","gpt-6.2-sol"),("astra","gpt-6.3-astra"),("long","GPT-6.3 Astra Long Regional Label: Extended Context Test")] {
            let store=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
            let chat=store.create_pool_chat("Composer studio",false).unwrap();
            let (identity,_)=store.connect_fresh_worker(model,Some(4),None,None).unwrap();
            store.select_chat_recipient(&chat,&identity).unwrap();
            let mut state=State::new(store,"studio fixture".into());state.language=UiLanguage::Russian;state.select(chat.clone());
            state.draft.replace_text("Composer studio");
            let mut rt=rune::Runtime::new(state,super::super::view,(1200.,720.),rune::Env::new(true,1.));settle(&mut rt);
            for (width,scale) in [(1200.,1.),(664.,1.),(371.,1.),(1200.,1.25),(430.,1.5),(430.,2.)]{
                rt.set_viewport((width,720.),scale);rt.pointer_move(5.,5.);settle(&mut rt);
                let case=format!("{model_tag}-{width}-{scale}");
                let elements=rt.elements();
                let rect=|key:&str|elements.iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap().rect;
                let geometry=keys.iter().filter_map(|key|elements.iter().find(|e|!e.exiting&&e.key.as_deref()==Some(*key)).map(|e|((*key).to_owned(),json!({"rect":e.rect,"text":e.text,"fill":format!("{:?}",e.fill)})))).collect::<serde_json::Map<_,_>>();
                let capture=|rt:&mut rune::Runtime<State>,suffix:&str|{if let Some(dir)=&dir{let mut p=rune::render::cpu_boot::CpuPainter::new(1);p.capture_subtree(rt,"kit-root").unwrap().with_rgba(|w,h,b|image::save_buffer(dir.join(format!("{case}-{suffix}.png")),b,w,h,image::ColorType::Rgba8).unwrap()).unwrap();}};
                capture(&mut rt,"rest");
                let frame=rect("composer-frame");let send=rect("send-message");let slot=rect("recipient-slot-number");let name=rect("recipient-label");
                let center=|r:[f32;4]|r[1]+r[3]/2.;
                let mut hovers=serde_json::Map::new();
                if model_tag=="sol"&&(width==1200.&&scale==1.||width==430.&&scale==1.5){
                    for key in controls {
                        let r=rect(key);rt.pointer_move(r[0]+r[2]/2.,r[1]+r[3]/2.);settle(&mut rt);
                        let state=rt.elements();let e=state.iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap();
                        assert_eq!(e.rect,r,"hover shifted {key}");
                        let cursor=rt.cursor();hovers.insert(key.into(),json!({"cursor":format!("{cursor:?}"),"fill":format!("{:?}",e.fill)}));
                        capture(&mut rt,key);
                        if !baseline{assert_eq!(cursor,rune::Cursor::Pointer,"{case}: {key} has wrong cursor");}
                    }
                    if !baseline {
                        for key in ["recipient-slot-badge","recipient-slot-number","recipient-label","recipient-chevron","composer-hello-badge"]{
                            let r=rect(key);rt.pointer_move(r[0]+r[2]/2.,r[1]+r[3]/2.);settle(&mut rt);
                            assert_eq!(rt.cursor(),rune::Cursor::Pointer,"{case}: nested {key} is not clickable");
                        }
                        let r=rect(&format!("composer-{chat}"));rt.pointer_move(r[0]+5.,r[1]+r[3]/2.);settle(&mut rt);assert_eq!(rt.cursor(),rune::Cursor::Text);
                        rt.pointer_move(5.,5.);settle(&mut rt); // plain window background
                        rt.update(|s,_|s.draft.replace_text(""));settle(&mut rt);let r=rect("send-message");
                        capture(&mut rt,"disabled-send-rest");rt.pointer_move(r[0]+r[2]/2.,r[1]+r[3]/2.);settle(&mut rt);
                        assert_ne!(rt.cursor(),rune::Cursor::Pointer,"disabled send advertises a click");capture(&mut rt,"disabled-send-hover");
                        rt.update(|s,_|s.draft.replace_text("Composer studio"));settle(&mut rt);
                    }
                }
                if !baseline {
                    for key in ["attach-files","composer-signing","composer-microphone","send-message"]{let r=rect(key);let size=if key=="send-message"{action_style::COMPOSER_CONTROL}else{action_style::COMPOSER_SECONDARY};assert!((r[2]-size).abs()<0.1&&(r[3]-size).abs()<0.1,"{case}: {key} shrank {r:?}");}
                    for key in ["composer-access","pool-pick"]{let r=rect(key);assert!((r[3]-action_style::COMPOSER_SECONDARY).abs()<0.1&&r[2]>=24.,"{case}: secondary target {key} {r:?}");}
                    assert!((rect("recipient-slot-badge")[2]-24.).abs()<0.1);
                    let mic=rect("composer-microphone");assert!((send[0]-mic[0]-mic[2]-6.).abs()<0.1,"{case}: primary action separation");
                    for pair in controls.windows(2){let a=rect(pair[0]);let b=rect(pair[1]);assert!(a[0]+a[2]<=b[0]+0.5,"{case}: overlap {:?} {:?}",a,b);}
                    assert!((center(slot)-center(name)).abs()<=0.5,"{case}: text layout center mismatch");
                    let right=frame[0]+frame[2]-send[0]-send[2];let bottom=frame[1]+frame[3]-send[1]-send[3];
                    assert!((right-bottom).abs()<=0.5&&((right+send[2]/2.)-action_style::COMPOSER_RADIUS).abs()<=0.5,"{case}: nonconcentric send right={right} bottom={bottom}");
                    assert!(geometry.contains_key("recipient-slot-badge")&&!geometry.contains_key("slot-status-dot"));
                }
                results.push(json!({"case":case,"scale":scale,"width":width,"height":720.,"geometry":geometry,"hovers":hovers}));
            }
        }
        if let Some(dir)=dir{std::fs::write(dir.join("geometry.json"),serde_json::to_string_pretty(&results).unwrap()).unwrap();}
    }

    #[test]
    fn graphite_composer_keeps_a_left_edge_and_a_shared_toolbar_baseline() {
        let (s, main, _, worker) = fixture();
        s.assign_pool_runtime(&worker.run_id, &main).unwrap();
        for (width,scale) in [(1200.,1.),(664.,1.),(371.,1.),(1200.,1.25),(430.,1.5)] {
            for long in [false, true] {
                let mut rt = rune::Runtime::new(
                    State::new(s.clone(), "test".into()),
                    super::super::view,
                    (width, 720.),
                    rune::Env::new(true, scale),
                );
                if scale>1. {rt.update(|s,_|s.language=UiLanguage::Russian);}
                if long {
                    rt.update(|s, _| {
                        s.pool_ui.snapshot.slots[0].model =
                            "GPT-6.3 Astra Long Regional Label: Extended Context Test".into()
                    });
                }
                settle(&mut rt);
                let elements = rt.elements();
                let by_key = |key: &str| {
                    elements
                        .iter()
                        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                        .unwrap()
                };
                let name = by_key("recipient-label");
                let input = by_key(&format!("composer-{main}"));
                let frame = by_key("composer-frame");
                let attach = by_key("attach-files");
                let sign = by_key("composer-signing");
                let send = by_key("send-message");
                let model = by_key("pool-pick");
                let center = |e: &rune::ElementInfo| e.rect[1] + e.rect[3] / 2.;
                let access=by_key("composer-access");let microphone=by_key("composer-microphone");
                let slot=by_key("recipient-slot-number");assert_eq!(slot.text.as_deref(),Some("01"));
                if std::env::var_os("AGENT_CHAT_COMPOSER_ALIGN_PROBE").is_some() && !long {
                    eprintln!("ALIGN {width} send_center={}",center(send));
                    for e in elements.iter().filter(|e|!e.exiting&&e.path.contains("composer-actions")){eprintln!("{} {:?} {:?} center={}",e.path,e.text,e.rect,center(e));}
                    if let Some(dir)=std::env::var_os("AGENT_CHAT_COMPOSER_ALIGN_PNG"){
                        let mut painter=rune::render::cpu_boot::CpuPainter::new(1);painter.capture_subtree(&mut rt,"kit-root").unwrap().with_rgba(|w,h,b|image::save_buffer(std::path::Path::new(&dir).join(format!("composer-{width}-{scale}.png")),b,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
                    }
                }
                let controls=[attach,access,sign,model,microphone,send];
                for pair in controls.windows(2){assert!(pair[0].rect[0]+pair[0].rect[2]<=pair[1].rect[0]+0.5,"{width}: toolbar overlaps: {:?}, {:?}",pair[0].rect,pair[1].rect);}
                let left_gap=attach.rect[0]-frame.rect[0];let right_gap=frame.rect[0]+frame.rect[2]-send.rect[0]-send.rect[2];
                assert!((left_gap-right_gap).abs()<=0.05&&(left_gap-action_style::COMPOSER_INSET).abs()<=0.05,"asymmetric composer margins {left_gap} {right_gap}");
                assert!(
                    name.rect[2] <= 149.,
                    "{width}: model label is not constrained"
                );
                assert!(
                    name.rect[1] > input.rect[1],
                    "{width}: recipient did not sit below the draft"
                );
                assert!((center(model) - center(attach)).abs() <= 1.);
                assert!((center(sign) - center(send)).abs() <= 1.);
                // Not just the outer buttons: all nested controls and leaves
                // share the send axis, including the formerly offset warning.
                for e in elements.iter().filter(|e| !e.exiting&&e.path.contains("composer-actions")&&!e.path.contains("composer-hello-badge")&&e.rect[3]>0.){
                    assert!((center(e)-center(send)).abs()<=1.05,"{width}@{scale}: displaced {} {:?}, target={}",e.path,e.rect,center(send));
                }
                for key in ["composer-access-glyph","recipient-chevron","recipient-slot-number","recipient-slot-badge","composer-signing-glyph","composer-hello-badge","composer-hello-exclamation"]{let _=by_key(key);}
                assert!(center(by_key("composer-hello-badge"))<center(sign)-7.);


                assert!(send.rect[0] + send.rect[2] <= frame.rect[0] + frame.rect[2]);
                assert!(
                    model
                        .label
                        .as_deref()
                        .is_some_and(|label| label.contains(if long {
                            "Regional Label"
                        } else {
                            "GPT-6.2 Sol"
                        }))
                );
            }
        }
    }

    #[test]
    fn sidebar_groups_actual_project_bindings_and_filters_titles() {
        let (s, main, design, _) = fixture();
        let other = s.create_pool_chat("Searchable thread", false).unwrap();
        let root =
            std::env::temp_dir().join(format!("agent-chat-project-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        s.set_project_root(&design, Some(&root)).unwrap();
        s.set_project_root(&other, Some(&root)).unwrap();
        let root_key = s
            .agents()
            .unwrap()
            .iter()
            .find(|a| a.id == design)
            .unwrap()
            .project_root
            .clone()
            .unwrap();
        let mut rt = rune::Runtime::new(
            State::new(s.clone(), "test".into()),
            super::super::view,
            (1200., 850.),
            rune::Env::new(true, 1.),
        );
        settle(&mut rt);
        let visible = |rt: &rune::Runtime<State>, key: &str| {
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some(key))
        };
        let project = format!("chat-project-{root_key}");
        assert!(visible(&rt, &format!("agent-{main}")));
        assert!(visible(&rt, &format!("agent-{design}")));
        click(&mut rt, &project);
        assert!(!visible(&rt, &format!("agent-{design}")));
        assert!(visible(&rt, &format!("agent-{main}")));
        click(&mut rt, "sidebar-more");
        click(&mut rt, "sidebar-filter-toggle");
        rt.update(|s, _| s.pool_ui.sidebar_filter.replace_text("searchable"));
        settle(&mut rt);
        assert!(visible(&rt, &format!("agent-{other}")));
        assert!(!visible(&rt, &format!("agent-{design}")));
        assert!(!visible(&rt, &format!("agent-{main}")));
        click(&mut rt, &format!("agent-{other}"));
        assert_eq!(rt.state.active.as_deref(), Some(other.as_str()));
        assert!(!rt.state.pool_ui.collapsed_projects.contains(&root_key));
        std::fs::remove_dir(&root).unwrap();
    }

    #[test]
    fn project_compose_opens_unpersisted_draft_in_exact_collapsed_group_and_selects_it() {
        let (s, main, design, _) = fixture();
        let other = s.create_pool_chat("Other thread", false).unwrap();
        let scratch = std::env::temp_dir().join(format!(
            "agent-chat-project-compose-{}",
            uuid::Uuid::new_v4()
        ));
        let long = "Same project display name with a very long title";
        let left = scratch.join("left").join(long);
        let right = scratch.join("right").join(long);
        std::fs::create_dir_all(&left).unwrap();
        std::fs::create_dir_all(&right).unwrap();
        s.set_project_root(&design, Some(&left)).unwrap();
        s.set_project_root(&other, Some(&right)).unwrap();
        let left_key = s.local_project_context(&design).unwrap().root.unwrap();
        let right_key = s.local_project_context(&other).unwrap().root.unwrap();
        assert_ne!(left_key, right_key);
        for width in [1200., 430.] {
            let mut rt = rune::Runtime::new(
                State::new(s.clone(), "test".into()),
                super::super::view,
                (width, 780.),
                rune::Env::new(true, 1.),
            );
            settle(&mut rt);
            assert_eq!(rt.state.active.as_deref(), Some(main.as_str()));
            let is_narrow = width < 500.;
            if is_narrow {
                click(&mut rt, "pool-mobile-chats");
            }
            let language = if is_narrow {
                UiLanguage::Russian
            } else {
                UiLanguage::English
            };
            rt.update(|s, _| s.language = language);
            settle(&mut rt);
            let compose = format!("chat-project-compose-{right_key}");
            let key = format!("chat-project-{right_key}");
            let control = |rt: &rune::Runtime<State>, key: &str| {
                rt.elements()
                    .into_iter()
                    .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                    .unwrap()
            };
            assert_eq!(control(&rt, &key).expanded, Some(true));
            click(&mut rt, &key);
            assert!(rt.state.pool_ui.collapsed_projects.contains(&right_key));
            assert_eq!(control(&rt, &key).expanded, Some(false));

            rt.pointer_move(width - 6., 710.);
            settle(&mut rt);
            let own = control(&rt, &compose);
            let fold = control(&rt, &key);
            assert!(own.rect[0] >= fold.rect[0] + fold.rect[2] - 1.);
            assert!(own.focusable && own.opacity >= 0.60 && own.opacity < 0.95);
            let label = if is_narrow {
                "Новый чат в проекте"
            } else {
                "New chat in project"
            };
            assert!(own.label.as_deref().is_some_and(|x| x.starts_with(label)));
            rt.pointer_move(fold.rect[0] + 30., fold.rect[1] + fold.rect[3] / 2.);
            settle(&mut rt);
            let hover = control(&rt, &compose);
            assert!(hover.opacity > 0.95);
            assert_eq!(hover.rect, own.rect);
            assert_eq!(control(&rt, &key).rect, fold.rect);
            rt.pointer_move(
                own.rect[0] + own.rect[2] / 2.,
                own.rect[1] + own.rect[3] / 2.,
            );
            settle(&mut rt);
            assert!(control(&rt, &compose).opacity > 0.95);
            let count = s.agents().unwrap().len();
            let pool_before = s.pool_snapshot().unwrap();
            if is_narrow {
                rt.pointer_move(width - 6., 710.);
                settle(&mut rt);
                assert!(control(&rt, &compose).opacity >= 0.60 && control(&rt, &compose).opacity < 0.95);
                rt.update(|_, tx| tx.focus(&key, true));
                rt.key(rune::KeyEvent {
                    key: rune::Key::Tab,
                    mods: rune::Mods::default(),
                });
                settle(&mut rt);
                // The new project settings action is a real keyboard stop before compose.
                let project_id=s.local_projects().unwrap().into_iter().find(|p|p.root==right_key).unwrap().id;
                let settings=control(&rt,&format!("project-settings-{project_id}"));
                assert!(settings.focused&&settings.focus_visible&&settings.opacity>0.95);
                rt.key(rune::KeyEvent{key:rune::Key::Tab,mods:rune::Mods::default()});settle(&mut rt);
            let focused = control(&rt, &compose);
                assert!(focused.focused && focused.focus_visible && focused.opacity > 0.95);
                rt.key(rune::KeyEvent {
                    key: rune::Key::Enter,
                    mods: rune::Mods::default(),
                });
                settle(&mut rt);
            } else {
                click(&mut rt, &compose);
            }
            let new = rt.state.active.as_deref().unwrap();
            assert_ne!(
                new, main,
                "project compose did not select a chat at width {width}"
            );
            assert_ne!(new, other);
            assert_ne!(new, design);
            assert_eq!(s.agents().unwrap().len(), count, "draft must not create a chat before send");
            let project_id=s.local_projects().unwrap().into_iter().find(|p|p.root==right_key).unwrap().id;
            let draft=rt.state.active_draft().expect("project compose opens the unsent draft");
            assert_eq!(draft.project.as_deref(),Some(project_id.as_str()));
            assert!(!rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some(format!("agent-{new}").as_str())));
            assert_eq!(s.pool_snapshot().unwrap(), pool_before);
            assert!(rt.state.pool_ui.collapsed_projects.contains(&right_key));
            assert!(!rt.state.pool_ui.chat_list);
        }
        std::fs::remove_dir(left).unwrap();
        std::fs::remove_dir(right).unwrap();
        std::fs::remove_dir(scratch.join("left")).unwrap();
        std::fs::remove_dir(scratch.join("right")).unwrap();
        std::fs::remove_dir(scratch).unwrap();
    }

    #[test]
    fn owner_auth_card_and_project_write_controls_in_actual_rune_tree() {
        let (s,_,chat,connection)=fixture();
        let dir=std::env::temp_dir().join(format!("owner-ui-{}",uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        s.set_project_root(&chat,Some(&dir)).unwrap();
        let a=s.assign_pool_runtime(&connection.run_id,&chat).unwrap();
        let mid=s.send_user_composed_to(&chat,Some(&a.id),
            "Hello, can you see this chat?",&[],None).unwrap();
        let request=s.request_managed_owner_authorization(
            &connection.run_id,&connection.runtime_token,&a.id,&uuid::Uuid::new_v4().to_string(),mid,
        ).unwrap();
        assert_eq!(request["status"],"pending_owner");
        let mut rt=rune::Runtime::new(State::new(s.clone(),"isolated".into()),
            super::super::view,(1080.,760.),rune::Env::new(true,1.));
        let present=|r:&rune::Runtime<State>,key:&str| r.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some(key));
        rt.update(|st,_|st.select(chat.clone()));
        settle(&mut rt);
        assert!(present(&rt,"managed-hello-request"));
        assert!(present(&rt,"managed-hello-action"));
        assert!(!present(&rt,"pool-allow-project-reads"));
        let mut pixels=make_fixture_renderer();
        if let Some((gpu,renderer,target))=&mut pixels {
            capture_fixture_frame(&mut rt,gpu,renderer,target,"00-hello-request.png");
        }
        click(&mut rt,"managed-hello-action");  // Opens settings only; no native Hello prompt.
        assert!(present(&rt,"global-device-enroll"));
        assert!(!present(&rt,"global-device-copy-fingerprint"));
        if let Some((gpu,renderer,target))=&mut pixels {
            capture_fixture_frame(&mut rt,gpu,renderer,target,"01-global-hello-before-auth.png");
        }
        rt.update(|st,_|st.close_settings());settle(&mut rt);
        click(&mut rt,"chat-more");assert!(present(&rt,"pool-forbid-project-writes"));
        click(&mut rt,"pool-forbid-project-writes");
        assert!(s.local_pool_project_write_forbidden(&chat).unwrap());
        click(&mut rt,"chat-more");click(&mut rt,"pool-forbid-project-writes");
        assert!(!s.local_pool_project_write_forbidden(&chat).unwrap());
        rt.update(|st,_|st.close_controls());
        settle(&mut rt);
        click(&mut rt,"managed-hello-dismiss");
        assert!(s.local_managed_sign_request(&chat).unwrap().is_none());
        assert!(!present(&rt,"managed-hello-request"));
        assert!(s.pool_snapshot().unwrap().device.lease_expires_at.is_none());
        #[cfg(all(debug_assertions,windows))]
        if let Some((gpu,renderer,target))=&mut pixels {
            let path=dir.join("calculator.py");
            std::fs::write(&path,"def add(left, right):\n    return left - right\n").unwrap();
            let canonical=crate::project_context::canonical_directory(&dir).unwrap();
            s.configure_harness_fixture(canonical,chat.clone(),true).unwrap();
            let newest=s.send_user_composed_to(&chat,Some(&a.id),"Fix the addition function.",&[],None).unwrap();
            for entry in s.managed_inbox(&connection.run_id,&connection.runtime_token,&a.id).unwrap(){
                s.ack_managed_message(&connection.run_id,&connection.runtime_token,&a.id,entry.id).unwrap();
            }
            let (op,_)=s.request_pool_project_operation(
                &connection.run_id,&connection.runtime_token,&a.id,"offscreen-demo-operation",
                crate::local_tool::Operation::ApplyPatch{patch:
                    "*** Begin Patch\n*** Update File: calculator.py\n@@\n-    return left - right\n+    return left + right\n*** End Patch".into()},Some(newest),
            ).unwrap();
            let until=std::time::Instant::now()+std::time::Duration::from_secs(8);
            loop {
                let call=s.pool_read_result(&connection.run_id,&connection.runtime_token,&a.id,op).unwrap();
                if !matches!(call.status.as_str(),"queued"|"running") {
                    assert_eq!(call.status,"succeeded","{}",call.stderr);
                    break;
                }
                assert!(std::time::Instant::now()<until);
                std::thread::sleep(std::time::Duration::from_millis(8));
            }
            assert_eq!(std::fs::read_to_string(&path).unwrap(),"def add(left, right):\n    return left + right\n");
            s.send_pool_message(&connection.run_id,&connection.runtime_token,&a.id,
                "Fixture patch applied. The file now returns left + right. (Isolated test client.)",
                "fixture-result","final").unwrap();
            rt.update(|st,_|{st.refresh();});
            settle(&mut rt);
            capture_fixture_frame(&mut rt,gpu,renderer,target,"02-signed-patch-result-fixture.png");
            std::fs::remove_file(path).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }

    fn make_fixture_renderer()->Option<(rune::render::Gpu,rune::render::Renderer,rune::render::Offscreen)> {
        use rune::render::{Gpu,OFFSCREEN_FORMAT,Offscreen,Renderer};
        if std::env::var("AGENT_CHAT_FIXTURE_RENDER").ok().as_deref()!=Some("1"){return None;}
        let gpu=Gpu::test_headless()?;
        let renderer=Renderer::new(&gpu.device,OFFSCREEN_FORMAT);
        let target=Offscreen::new(&gpu.device,1080,760);
        Some((gpu,renderer,target))
    }
    fn capture_fixture_frame(rt:&mut rune::Runtime<State>,gpu:&rune::render::Gpu,
        renderer:&mut rune::render::Renderer,target:&rune::render::Offscreen,name:&str) {
        let base=std::path::PathBuf::from("target").join("harness-owner-auth-evidence");
        std::fs::create_dir_all(&base).unwrap();
        let name=base.join(name);
        rt.update(|_,tx|tx.capture_frame(move |_:&mut State,res,_|{
            let p=res.unwrap();
            image::save_buffer(name.clone(),&p.rgba,p.width,p.height,image::ColorType::Rgba8).unwrap();
        }));
        rt.frame(0.016);
        renderer.render_runtime_to_offscreen(&gpu.device,&gpu.queue,target,rt);
        rt.frame(0.016);
    }

    #[test]
    fn codex_mcp_is_separate_and_single_click_in_narrow_rune_settings() {
        use crate::codex_mcp::{Action,Detail,Report,Status};
        static ACTIONS: std::sync::Mutex<Vec<Action>>=std::sync::Mutex::new(Vec::new());
        fn mock(action:Action,endpoint:bool)->Report {
            ACTIONS.lock().unwrap().push(action);
            assert!(endpoint);
            match action {
                Action::Inspect=>Report::new(Status::NotConnected,Detail::None),
                Action::Connect=>Report::new(Status::Configured,Detail::Connected),
                Action::Verify=>Report::new(Status::Configured,Detail::ToolsUnverified),
                Action::Disconnect=>Report::new(Status::NotConnected,Detail::Disconnected),
            }
        }
        fn await_report(rt:&mut rune::Runtime<State>) {
            let deadline=std::time::Instant::now()+Duration::from_secs(2);
            loop {
                let mut done=false;
                rt.update(|s,_|done=s.codex_mcp.poll());
                if done {break;}
                assert!(std::time::Instant::now()<deadline);
                std::thread::sleep(Duration::from_millis(3));
            }
            settle(rt);
        }
        let (store,_,_,_)=fixture();
        store.set_desktop_language("ru").unwrap();
        let mut rt=rune::Runtime::new(State::new(store,crate::codex_mcp::ENDPOINT.into()),super::super::view,
            (408.,760.),rune::Env::new(true,1.));
        rt.update(|s,_|{s.codex_mcp.enabled=true;s.codex_mcp.fixture=Some(mock);});
        let element=|rt:&rune::Runtime<State>,key:&str|
            rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key));
        settle(&mut rt);
        click(&mut rt,"pool-mobile-chats");
        click(&mut rt,"app-settings");
        assert!(element(&rt,"ui-language-ru").is_some());
        assert!(element(&rt,"settings-shell").is_some());
        assert!(element(&rt,"global-device-enroll").is_none());
        assert!(element(&rt,"codex-mcp-connect").is_none());
        assert!(ACTIONS.lock().unwrap().is_empty());
        use rune::render::{Gpu,OFFSCREEN_FORMAT,Offscreen,Renderer};
        let mut renderer=(std::env::var("AGENT_CHAT_FIXTURE_RENDER").ok().as_deref()==Some("1")).then(Gpu::test_headless).flatten().map(|gpu|{
            let render=Renderer::new(&gpu.device,OFFSCREEN_FORMAT);
            let target=Offscreen::new(&gpu.device,408,760);
            (gpu,render,target)
        });
        if let Some((gpu,render,target))=&mut renderer {
            capture_fixture_frame(&mut rt,gpu,render,target,"app-settings-clean-ru.png");
        }
        click(&mut rt,"app-settings-codex-mcp");
        await_report(&mut rt);
        assert!(element(&rt,"ui-language-ru").is_none());
        assert!(element(&rt,"global-device-enroll").is_none());
        let button=element(&rt,"codex-mcp-connect").unwrap();
        assert_eq!(button.label.as_deref(),Some("Настроить"));
        assert!(button.rect[0]>=0.&&button.rect[0]+button.rect[2]<408.);
        let verify=element(&rt,"codex-mcp-verify").unwrap();
        assert_eq!(verify.label.as_deref(),Some("Проверить"));
        assert!(verify.rect[0]>=button.rect[0]+button.rect[2]-0.5&&verify.rect[0]+verify.rect[2]<408.);
        assert_eq!(*ACTIONS.lock().unwrap(),[Action::Inspect]);
        if let Some((gpu,render,target))=&mut renderer {
            capture_fixture_frame(&mut rt,gpu,render,target,"codex-mcp-settings-off-ru.png");
        }
        click(&mut rt,"codex-mcp-connect");
        await_report(&mut rt);
        assert_eq!(*ACTIONS.lock().unwrap(),[Action::Inspect,Action::Connect]);
        assert!(element(&rt,"codex-mcp-disconnect").is_some());
        click(&mut rt,"codex-mcp-verify");
        await_report(&mut rt);
        assert_eq!(rt.state.codex_mcp.report.detail,Detail::ToolsUnverified);
        if let Some((gpu,render,target))=&mut renderer {
            capture_fixture_frame(&mut rt,gpu,render,target,"codex-mcp-settings-verified-ru.png");
        }
        click(&mut rt,"codex-mcp-disconnect");
        await_report(&mut rt);
        assert_eq!(*ACTIONS.lock().unwrap(),[Action::Inspect,Action::Connect,Action::Verify,Action::Disconnect]);
        assert!(element(&rt,"codex-mcp-connect").is_some());
    }


    #[test]
    fn narrow_managed_signing_shield_warns_only_for_inactive_hello() {
        let (store,main,_,_)=fixture();
        store.set_desktop_language("ru").unwrap();
        let mut rt=rune::Runtime::new(State::new(store.clone(),"isolated".into()),
            super::super::view,(408.,760.),rune::Env::new(true,1.));
        rt.update(|s,_|s.select(main.clone()));
        settle(&mut rt);
        let get=|rt:&rune::Runtime<State>,key:&str|{
            rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key))
        };
        let shield=get(&rt,"composer-signing").unwrap();
        let badge=get(&rt,"composer-hello-badge").unwrap();
        assert!(shield.label.as_deref().unwrap().contains("Windows Hello не настроен"));
        assert!(badge.rect[0]>shield.rect[0]+shield.rect[2]*0.5 && badge.rect[1]<shield.rect[1]+shield.rect[3]*0.5);
        assert!(badge.rect[0]+badge.rect[2]<=shield.rect[0]+shield.rect[2]+1.);
        assert!(badge.rect[1]>=shield.rect[1]-1. && shield.rect[0]+shield.rect[2]<408.);
        use rune::render::{Gpu,OFFSCREEN_FORMAT,Offscreen,Renderer};
        let mut renderer=if std::env::var("AGENT_CHAT_HELLO_BADGE_RENDER").as_deref()==Ok("1") {
            Gpu::test_headless().map(|gpu|{
                let render=Renderer::new(&gpu.device,OFFSCREEN_FORMAT);
                let out=Offscreen::new(&gpu.device,408,760);
                (gpu,render,out)
            })
        }else{None};
        if let Some((gpu,render,out))=&mut renderer {
            capture_fixture_frame(&mut rt,gpu,render,out,"hello-shield-inactive-ru-narrow.png");
        }
        let [x,y,w,h]=badge.rect;
        rt.pointer_down(x+w/2.,y+h/2.);
        rt.pointer_up(x+w/2.,y+h/2.);
        settle(&mut rt);
        assert_eq!(rt.state.pool_ui.settings_page,Some(super::super::settings_page::Section::Signatures));
        click(&mut rt,"settings-back");
        settle(&mut rt);

        store.authorize_synthetic_owner_for_acceptance();
        rt.update(|s,_|{s.refresh();});
        settle(&mut rt);
        assert!(get(&rt,"composer-hello-badge").is_none());
        assert_eq!(get(&rt,"composer-signing").unwrap().label.as_deref(),Some("Подпись сообщений"));
        if let Some((gpu,render,out))=&mut renderer {
            capture_fixture_frame(&mut rt,gpu,render,out,"hello-shield-active-ru-narrow.png");
        }

        store.expire_synthetic_device_for_acceptance();
        rt.update(|s,_|{s.refresh();});
        settle(&mut rt);
        assert!(get(&rt,"composer-hello-badge").is_some());
        assert!(get(&rt,"composer-signing").unwrap().label.as_deref().unwrap().contains("Срок авторизации Windows Hello истёк"));
        assert!(store.pool_snapshot().unwrap().device.authorization_expired);
        rt.update(|s,_|s.set_ui_language(UiLanguage::English));
        settle(&mut rt);
        assert!(get(&rt,"composer-signing").unwrap().label.as_deref().unwrap().contains("authorization expired"));
        store.revoke_pool_device_access().unwrap();
        rt.update(|s,_|{s.set_ui_language(UiLanguage::English);s.refresh();});
        settle(&mut rt);
        assert!(get(&rt,"composer-signing").unwrap().label.as_deref().unwrap().contains("paired but not authorized"));
        let legacy=store.connect("badge-legacy","Legacy fixture",None).unwrap();
        rt.update(|s,_|{s.refresh();s.select(legacy.agent_id.clone());});
        settle(&mut rt);
        assert!(get(&rt,"composer-hello-badge").is_none(),"not an MCP/legacy warning");
    }

    #[test]
    fn normal_desktop_language_survives_restart_and_switching_databases() {
        let fixture_path=std::path::PathBuf::from("target").canonicalize().unwrap()
            .join("language-restart-fixtures").join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&fixture_path).unwrap();
        let db_a=fixture_path.join("a.sqlite3");
        let db_b=fixture_path.join("b.sqlite3");
        let app=fixture_path.join("user-prefs").join("ui-language");
        for (path,lang) in [(&db_a,"en"),(&db_b,"ru")] {
            let s=Store::open_with_desktop(path,true).unwrap();
            s.create_pool_chat("Main",true).unwrap();
            s.set_desktop_language(lang).unwrap();
            assert_eq!(s.desktop_language().unwrap().as_deref(),Some(lang));
        }
        // Reproduce the preceding behavior: different startup database, different locale.
        assert_eq!(Store::open_with_desktop(&db_b,true).unwrap().desktop_language().unwrap().as_deref(),Some("ru"));
        {
            let from_a=Store::open_with_desktop(&db_a,true).unwrap();
            from_a.enable_desktop_preferences(app.clone()).unwrap();
            assert_eq!(from_a.desktop_language().unwrap().as_deref(),Some("en"));
        }
        let switch=|db:&std::path::Path,expect,button:&str,result|{
            let s=Store::open_with_desktop(db,true).unwrap();
            s.enable_desktop_preferences(app.clone()).unwrap();
            let mut rt=rune::Runtime::new(State::new(s.clone(),"isolated".into()),super::super::view,
                (1070.,760.),rune::Env::new(true,1.));
            settle(&mut rt);
            assert_eq!(rt.state.language,expect);
            click(&mut rt,"app-settings");
            click(&mut rt,button);
            assert_eq!(rt.state.language,result);
            assert_eq!(s.desktop_language().unwrap().as_deref(),Some(result.code()));
        };
        switch(&db_b,UiLanguage::English,"ui-language-ru",UiLanguage::Russian);
        switch(&db_a,UiLanguage::Russian,"ui-language-en",UiLanguage::English);
        let again=Store::open_with_desktop(&db_b,true).unwrap();
        again.enable_desktop_preferences(app.clone()).unwrap();
        assert_eq!(again.desktop_language().unwrap().as_deref(),Some("en"));
        assert_eq!(UiLanguage::with_default(Some("en"),"ru"),UiLanguage::English);
        assert_eq!(UiLanguage::with_default(Some("ru"),"en"),UiLanguage::Russian);
        assert_eq!(UiLanguage::with_default(None,"ru"),UiLanguage::Russian);
    }

    #[test]
    fn harness_windows_hello_setup_and_lease_controls_are_global_only() {
        let (s, main, _, _) = fixture();
        let mut rt = rune::Runtime::new(
            State::new(s.clone(), "https://example.test/mcp".into()),
            super::super::view,
            (1200., 850.),
            rune::Env::new(true, 1.),
        );
        let visible = |rt: &rune::Runtime<State>, key| {
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some(key))
        };
        settle(&mut rt);
        click(&mut rt, "app-settings");
        assert!(visible(&rt, "ui-language-en"));
        click(&mut rt,"app-settings-signatures");
        assert!(visible(&rt, "global-device-enroll"));
        assert!(!visible(&rt, "global-device-revoke-lease"));
        assert!(!visible(&rt, "ui-language-en"));
        rt.update(|s, _| {
            s.pool_ui.snapshot.device.fixture = true;
            s.pool_ui.snapshot.device.lease_expires_at = Some(crate::approval::now() as i64 + 60);
        });
        settle(&mut rt);
        assert!(visible(&rt, "global-device-revoke-lease"));
        assert!(!visible(&rt, "global-device-enroll"));
        assert!(!visible(&rt, "global-device-authorize"));
        assert!(!visible(&rt, "pool-allow-project-reads"));
        rt.update(|s, _| {
            s.close_settings();
            s.open_controls(ControlTab::Access);
        });
        settle(&mut rt);
        assert!(!visible(&rt, "global-device-settings"));
        assert_eq!(rt.state.active.as_deref(), Some(main.as_str()));
    }

    #[test]
    fn native_russian_outgoing_statuses_fit_in_narrow_chat() {
        let (s,_,chat,connection)=fixture();
        s.set_desktop_language("ru").unwrap();
        let assignment=s.assign_pool_runtime(&connection.run_id,&chat).unwrap();
        let send=|text|s.send_user_composed_to(&chat,Some(&assignment.id),text,&[],None).unwrap();
        let first=send("Проверь, пожалуйста, этот длинный текст в узком окне. Время и отметка о прочтении должны быть под сообщением.");
        s.managed_inbox(&connection.run_id,&connection.runtime_token,&assignment.id).unwrap();
        s.ack_managed_message(&connection.run_id,&connection.runtime_token,&assignment.id,first).unwrap();
        send("Это сообщение доставлено, но ещё не прочитано.\nСтрока состояния не забирает место у текста и не вылезает из пузыря.");
        s.managed_inbox(&connection.run_id,&connection.runtime_token,&assignment.id).unwrap();
        send("Это следующее сообщение ещё в очереди.");
        let mut rt=rune::Runtime::new(State::new(s,"isolated receipt layout".into()),super::super::view,
            (414.,760.),rune::Env::new(true,1.));
        rt.update(|st,_|st.select(chat.clone()));
        settle(&mut rt);
        let all=rt.elements();
        let receipts:Vec<_>=all.iter().filter(|e|!e.exiting&&e.key.as_deref()==Some("message-receipt")).collect();
        let bubbles:Vec<_>=all.iter().filter(|e|!e.exiting&&e.key.as_deref()==Some("outgoing-message-bubble")).collect();
        assert_eq!(bubbles.len(),3);
        assert!(bubbles.iter().all(|e|e.rect[0]>=0.&&e.rect[0]+e.rect[2]<=414.),
            "an entire user bubble overflowed the narrow native screen: {bubbles:?}");
        let lang=super::super::i18n::enter(UiLanguage::Russian);
        for state in ["Read","Not delivered"] {
            let item=receipts.iter().find(|e|e.label.as_deref()==Some(tr(state))).expect("receipt label");
            assert!(item.rect[0]>=0.&&item.rect[0]+item.rect[2]<=414.);
        }
        assert_eq!(receipts.iter().filter(|e|e.label.as_deref()==Some(tr("Read"))).count(),2);
        drop(lang);
        use rune::render::{Gpu,OFFSCREEN_FORMAT,Offscreen,Renderer};
        if std::env::var("AGENT_CHAT_RECEIPT_RENDER").ok().as_deref()==Some("1") {
            if let Some(gpu)=Gpu::test_headless(){
                let mut renderer=Renderer::new(&gpu.device,OFFSCREEN_FORMAT);
                let mut target=Offscreen::new(&gpu.device,414,760);
                capture_fixture_frame(&mut rt,&gpu,&mut renderer,&mut target,"receipts-under-text-russian-narrow.png");
            }
        }
    }

    #[test]
    fn native_slot_details_surface_explicit_local_release_without_extra_menu_item() {
        let(store,_,chat,connection)=fixture();
        let a=store.assign_pool_runtime(&connection.run_id,&chat).unwrap();
        store.send_pool_message(&connection.run_id,&connection.runtime_token,&a.id,
            "Synthetic history stays","history","final").unwrap();
        store.age_demo_pool_contact(&connection.run_id).unwrap();
        store.set_desktop_language("ru").unwrap();
        let mut rt=rune::Runtime::new(State::new(store.clone(),"test".into()),
            super::super::view,(1080.,760.),rune::Env::new(true,1.));
        let visible=|rt:&rune::Runtime<State>,key:&str|{
            rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some(key))
        };
        settle(&mut rt);click(&mut rt,"pool-open");click(&mut rt,"slot-more-1");
        assert!(!visible(&rt,"slot-forget-1"));
        click(&mut rt,"slot-detail-1");
        assert!(visible(&rt,"slot-forget-1"));
        use rune::render::{Gpu,OFFSCREEN_FORMAT,Offscreen,Renderer};
        if std::env::var("AGENT_CHAT_RELEASE_RENDER").ok().as_deref()==Some("1") {
            if let Some(gpu)=Gpu::test_headless(){
                let mut renderer=Renderer::new(&gpu.device,OFFSCREEN_FORMAT);
                let mut target=Offscreen::new(&gpu.device,1080,760);
                capture_fixture_frame(&mut rt,&gpu,&mut renderer,&mut target,"release-local-slot-details.png");
            }
        }
        click(&mut rt,"slot-forget-1");
        assert!(visible(&rt,"pool-confirm-forget"));
        assert_eq!(store.pool_snapshot().unwrap().slots.len(),1,"opening confirmation is not release");
        click(&mut rt,"pool-confirm-forget");
        assert!(store.pool_snapshot().unwrap().slots.is_empty());
        assert_eq!(store.history(&chat).unwrap()[0].text,"Synthetic history stays");
    }

    #[test]
    fn native_ownerless_turn_and_stale_contact_are_visible_without_fake_tool_activity(){
        let store=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();let chat=store.create_pool_chat("Ownerless status fixture",true).unwrap();let (_,run)=store.connect_fresh_worker("gpt-6.2-sol",Some(1),None,None).unwrap();let assignment=store.assign_pool_runtime(&run.run_id,&chat).unwrap();store.start_managed_work(&run.run_id,&run.runtime_token,&assignment.id).unwrap();
        let mut rt=rune::Runtime::new(State::new(store.clone(),"isolated ownerless status".into()),super::super::view,(1080.,760.),rune::Env::new(true,1.));rt.update(|s,_|{s.select(chat.clone());});settle(&mut rt);
        let capture=|rt:&mut rune::Runtime<State>,name:&str|if let Some(dir)=std::env::var_os("AGENT_CHAT_LIVENESS_CAPTURE_DIR"){let mut painter=rune::render::cpu_boot::CpuPainter::new(1);painter.capture_subtree(rt,"kit-root").unwrap().with_rgba(|w,h,b|image::save_buffer(std::path::Path::new(&dir).join(name),b,w,h,image::ColorType::Rgba8).unwrap()).unwrap();};
        let slot=store.pool_snapshot().unwrap().slots.remove(0);assert_eq!(slot.status(),"Work turn open");let (caption,hint,_)=slot_status_description(&slot);assert_eq!(caption,"Work turn open");assert!(hint.contains("No running managed operation observed"));assert_eq!(slot.managed_operations_running,0);
        click(&mut rt,"pool-open");assert!(rt.elements().iter().any(|e|!e.exiting&&e.text.as_deref()==Some("Work turn open")));capture(&mut rt,"ownerless-turn-open.png");
        store.lifecycle_test_age_contact(&run.run_id).unwrap();rt.update(|s,_|{s.refresh();});settle(&mut rt);let slot=store.pool_snapshot().unwrap().slots.remove(0);assert_eq!(slot.transport_observation,"contact_stale");assert_eq!(slot.logical_turn_state.as_deref(),Some("active"));assert!(slot_status_description(&slot).0.contains("Contact unconfirmed"));assert!(rt.elements().iter().filter(|e|!e.exiting&&e.text.as_deref()==Some("Contact unconfirmed")).count()>=2,"header and agent list must use the same truthful label");assert!(!rt.elements().iter().any(|e|!e.exiting&&e.text.as_deref()==Some("Offline")));capture(&mut rt,"ownerless-contact-unconfirmed.png");
        store.pool_runtime_state(&run.run_id,&run.runtime_token).unwrap();rt.update(|s,_|{s.refresh();});settle(&mut rt);assert!(rt.elements().iter().any(|e|!e.exiting&&e.text.as_deref()==Some("Work turn open")));assert_eq!(store.pool_snapshot().unwrap().slots[0].managed_operations_running,0);
    }

    #[test]
    fn native_expired_unfinished_worker_exposes_reason_and_cannot_copy_restore(){
        let store=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        store.authorize_synthetic_owner_for_acceptance();
        let chat=store.create_pool_chat("Unfinished",true).unwrap();
        let (id,route)=store.connect_fresh_worker("gpt-6.2-sol",Some(1),None,None).unwrap();
        store.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Identity(&id)),"Pending",&[],None).unwrap();
        store.lifecycle_test_age_contact(&route.run_id).unwrap();
        let slot=store.pool_snapshot().unwrap().slots.remove(0);
        assert_eq!(slot.status(),"Offline");
        assert_eq!(slot.worker_connect_blocker.as_deref(),Some("Previous assignment has unfinished owner messages"));
        assert!(!ordinary_recovery_slot(&slot));
        store.set_desktop_language("ru").unwrap();
        let mut rt=rune::Runtime::new(State::new(store.clone(),"isolated".into()),super::super::view,(1080.,760.),rune::Env::new(true,1.));
        let clipboard=rune::clipboard::memory();rt.use_clipboard(&clipboard);
        settle(&mut rt);click(&mut rt,"pool-open");click(&mut rt,"slot-more-1");
        let (caption,hint,color)=slot_status_description(&slot);
        assert_eq!(caption,tr("Contact unconfirmed"));assert_eq!(picker_status(&slot,false),tr("Contact unconfirmed"));
        assert_eq!(color,OFFLINE);assert_eq!(hint,tr("Previous assignment has unfinished owner messages"));
        assert!(rt.elements().iter().any(|e|!e.exiting&&e.text.as_deref()==Some("Связь не подтверждена")));
        if let Some(dir)=std::env::var_os("AGENT_CHAT_RECONNECT_PNG_DIR"){
            let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
            painter.capture_subtree(&mut rt,"kit-root").unwrap().with_rgba(|w,h,b|image::save_buffer(Path::new(&dir).join("blocked-restore-ru.png"),b,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
        }
        click(&mut rt,"slot-restore-1");assert!(clipboard.text().is_none());
        if !rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some("slot-detail-1")){click(&mut rt,"slot-more-1");}
        click(&mut rt,"slot-detail-1");
        assert!(rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some("slot-reconnect-blocker")));
        if let Some(dir)=std::env::var_os("AGENT_CHAT_RECONNECT_PNG_DIR"){
            let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
            painter.capture_subtree(&mut rt,"kit-root").unwrap().with_rgba(|w,h,b|image::save_buffer(Path::new(&dir).join("blocked-restore-reason-ru.png"),b,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
        }
        assert_eq!(store.pool_snapshot().unwrap().slots[0].run_id,route.run_id);
    }

    #[test]
    fn native_three_slot_actions_and_offline_restore_copy_a_private_typed_handoff() {
        for width in [1080.,437.] {
            let store=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
            store.create_pool_chat("Synthetic main",true).unwrap();
            let chat=store.create_pool_chat("Synthetic restore",false).unwrap();
            let (id,connection)=store.connect_fresh_worker("gpt-6.2-sol",Some(1),Some("/root/exact-fixture"),None).unwrap();
            store.set_pool_orchestrator(false).unwrap();
            let assignment=store.assign_pool_runtime(&connection.run_id,&chat).unwrap();
            store.age_demo_pool_contact(&connection.run_id).unwrap();
            store.set_desktop_language("ru").unwrap();
            let mut rt=rune::Runtime::new(State::new(store.clone(),"http://127.0.0.1:8765/mcp".into()),
                super::super::view,(width,760.),rune::Env::new(true,1.));
            let clipboard=rune::clipboard::memory();rt.use_clipboard(&clipboard);
            let visible=|rt:&rune::Runtime<State>,key:&str|{
                rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some(key))
            };
            settle(&mut rt);
            click(&mut rt,"pool-open");
            click(&mut rt,"slot-more-1");
            let row_y=|rt:&rune::Runtime<State>,key:&str|{
                rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap().rect[1]
            };
            assert!(row_y(&rt,"slot-detail-1")<row_y(&rt,"slot-restore-1"));
            assert!(row_y(&rt,"slot-restore-1")<row_y(&rt,"slot-reset-1"));
            for removed in ["slot-request-stop-1","slot-stop-copy-1","slot-release-1","slot-chat-1","slot-cancel-1"] {
                assert!(!visible(&rt,removed),"{removed}");
            }
            use rune::render::{Gpu,OFFSCREEN_FORMAT,Offscreen,Renderer};
            let mut pixels=if width>900.&&std::env::var("AGENT_CHAT_RESTORE_RENDER").ok().as_deref()==Some("1") {
                Gpu::test_headless().map(|gpu|{
                    let renderer=Renderer::new(&gpu.device,OFFSCREEN_FORMAT);
                    let target=Offscreen::new(&gpu.device,1080,760);
                    (gpu,renderer,target)
                })
            }else{None};
            if let Some((gpu,renderer,target))=&mut pixels {
                capture_fixture_frame(&mut rt,gpu,renderer,target,"session-actions-russian.png");
            }
            if let Some((gpu,renderer,target))=&mut pixels {
                click(&mut rt,"slot-reset-1");
                capture_fixture_frame(&mut rt,gpu,renderer,target,"session-reset-confirm-ru.png");
                rt.update(|s,_|s.pool_ui.modal=None);
                settle(&mut rt);
                if !visible(&rt,"slot-restore-1"){click(&mut rt,"slot-more-1");}
            }
            click(&mut rt,"slot-restore-1");
            assert!(!visible(&rt,"pool-confirm-reset"));
            assert!(rt.state.pool_ui.modal.is_none());
            assert!(!visible(&rt,"pool-recovery-requests"));
            assert!(!visible(&rt,"slot-session-change-form-1"));
            assert!(!visible(&rt,"slot-copy-session-change-1"));
            let text=clipboard.text().expect("one menu click copies exact reconnect prompt");
            let args:serde_json::Value=serde_json::from_str(text.lines().last().unwrap()).unwrap();
            assert_eq!(args["agent_ref"],id);
            assert_eq!(args["agent_name"],"/root/exact-fixture");
            assert_eq!(args["slot_id"],1);
            assert_eq!(args["model"],"gpt-6.2-sol");
            assert!(args.get("restore").is_none());
            assert!(!text.contains("recovery_request_id")&&!text.contains("pending_owner"));
            assert!(text.contains("Unresolved old work")&&text.contains("new local binding"));
            assert!(!text.contains("managed_complete_session_change"));
            let state=store.pool_snapshot().unwrap();
            assert!(!state.controller_paired);
            assert!(state.slots[0].replacement_state.is_none());
            assert_eq!(state.slots[0].assignment_id.as_deref(),Some(assignment.id.as_str()));
            assert_eq!(state.slots[0].phase,"connected");
        }
    }


    fn assert_session_change_prompt(text:&str,kind:&str,run:&str,assignment:&str,chat:&str) {
        assert!(text.contains("managed_session_change_status")&&text.contains("managed_complete_session_change"));
        assert!(text.contains("old_host_unknown")&&text.contains("privately saved exact host reference"));
        assert!(text.contains("neither local phase nor model name proves that"));
        assert!(text.contains("ordinary managed_connect"));
        assert!(!text.contains("restore:true"));
        assert!(text.contains("does not inherit unresolved old work"));
        assert!(!text.contains("privately provisioned credential"));
        assert!(text.contains("not Restore the prior host context"));
        assert!(!text.contains("controller_token")&&!text.contains("runtime_token"));
        let handoff:serde_json::Value=serde_json::from_str(text.lines().last().unwrap()).unwrap();
        assert_eq!(handoff["kind"],kind);
        assert_eq!(handoff["old_run_id"],run);
        assert_eq!(handoff["old_assignment_id"],assignment);
        assert_eq!(handoff["old_chat_id"],chat);
        assert!(handoff.get("host_agent_ref").is_none(),"routing is a private host record, not a local payload field");
    }

    #[test]
    fn native_reset_handoff_preserves_exact_local_binding_and_private_host_route_reminder() {
        let (store,chat,connection)=enrolled_worker_fixture();
        store.set_pool_orchestrator(false).unwrap();
        let assignment=store.assign_pool_runtime(&connection.run_id,&chat).unwrap();
        let mut rt=rune::Runtime::new(State::new(store.clone(),"http://127.0.0.1:8765/mcp".into()),
            super::super::view,(1080.,760.),rune::Env::new(true,1.));
        let clipboard=rune::clipboard::memory();rt.use_clipboard(&clipboard);
        settle(&mut rt);
        click(&mut rt,"pool-open");
        click(&mut rt,"slot-more-1");
        click(&mut rt,"slot-reset-1");
        click(&mut rt,"pool-confirm-reset");
        assert!(clipboard.text().is_none());
        click(&mut rt,"slot-copy-session-change-1");
        let text=clipboard.text().expect("Reset also uses the exact private session-change prompt");
        assert_session_change_prompt(&text,"reset",&connection.run_id,&assignment.id,&chat);
        let state=store.pool_snapshot().unwrap();
        assert_eq!(state.slots[0].phase,"connected","copying does not stop or replace the old host");
        assert_eq!(state.slots[0].replacement_state.as_deref(),Some("pending"));
    }


    #[test]
    fn native_failed_restore_history_does_not_override_current_slot_health(){
        let (store,_,connection)=enrolled_worker_fixture();
        store.lifecycle_test_age_contact(&connection.run_id).unwrap();
        let id=store.queue_pool_replacement(&connection.run_id,"restore").unwrap();
        let handoff=store.export_pool_session_change(&id).unwrap();
        store.pool_session_change_feedback(&id,handoff["change_invitation"].as_str().unwrap(),1,"error",Some("old_host_unknown")).unwrap();
        let stale=store.pool_snapshot().unwrap();
        assert_eq!(stale.slots[0].replacement_state.as_deref(),Some("error"));
        assert_eq!(stale.slots[0].status(),"Offline");
        assert_eq!(status_color(&stale.slots[0]),OFFLINE);
        assert!(stale.control.iter().any(|e|e.id==id&&e.state=="error"));
        // A genuine current runtime contact changes live health but must not
        // erase the earlier terminal lifecycle record from the audit trail.
        store.pool_runtime_state(&connection.run_id,&connection.runtime_token).unwrap();
        let live=store.pool_snapshot().unwrap();
        assert_eq!(live.slots[0].replacement_state.as_deref(),Some("error"));
        assert_eq!(live.slots[0].status(),"Available");
        assert_eq!(status_color(&live.slots[0]),GOOD);
        let mut rt=rune::Runtime::new(State::new(store.clone(),"isolated stale restore fixture".into()),super::super::view,(1080.,760.),rune::Env::new(true,1.));
        settle(&mut rt);click(&mut rt,"pool-open");click(&mut rt,"slot-more-1");click(&mut rt,"slot-detail-1");
        assert!(rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some("agent-context-details")));
        assert_eq!(rt.state.pool_ui.snapshot.slots[0].status(),"Available");
        if let Some(path)=std::env::var_os("AGENT_CHAT_STALE_RESTORE_PNG"){
            let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
            painter.capture_subtree(&mut rt,"agent-context-details").unwrap().with_rgba(|w,h,rgba|
                image::save_buffer(path,rgba,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
        }
        assert!(store.pool_snapshot().unwrap().control.iter().any(|e|e.id==id&&e.state=="error"));
    }

    #[test]
    fn native_expired_session_change_can_be_refreshed_and_cancelled_in_localized_details(){
        for (width,lang,refresh,cancel) in [
            (1080.,"en","Refresh and copy private code","Cancel session-change request"),
            (437.,"ru","Обновить приватный код","Отменить запрос"),
        ]{
            let (store,_,chat,old)=fixture();
            store.set_desktop_language(lang).unwrap();
            let assignment=store.assign_pool_runtime(&old.run_id,&chat).unwrap();
            let id=store.queue_pool_replacement(&old.run_id,"reset").unwrap();
            let obsolete=store.export_pool_session_change(&id).unwrap()["change_invitation"].as_str().unwrap().to_owned();
            store.lifecycle_test_expire_change_ticket(&id).unwrap();
            let mut rt=rune::Runtime::new(State::new(store.clone(),"http://127.0.0.1:8765/mcp".into()),
                super::super::view,(width,760.),rune::Env::new(true,1.));
            let clipboard=rune::clipboard::memory();rt.use_clipboard(&clipboard);
            settle(&mut rt);
            click(&mut rt,"pool-open");
            click(&mut rt,"slot-more-1");
            click(&mut rt,"slot-detail-1");
            let label=|rt:&rune::Runtime<State>,key:&str|{
                rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).and_then(|e|e.label)
            };
            assert_eq!(label(&rt,"slot-copy-session-change-1").as_deref(),Some(refresh));
            assert_eq!(label(&rt,"slot-cancel-session-change-1").as_deref(),Some(cancel));
            click(&mut rt,"slot-copy-session-change-1");
            let copied=clipboard.text().expect("explicit private code copy");
            let fresh:serde_json::Value=serde_json::from_str(copied.lines().last().unwrap()).unwrap();
            assert_eq!(fresh["request_id"],id);
            assert_eq!(fresh["old_assignment_id"],assignment.id);
            assert_ne!(fresh["change_invitation"],obsolete);
            let fresh_code=fresh["change_invitation"].as_str().unwrap();
            assert!(store.pool_session_change_status(&id,fresh_code).is_ok());
            click(&mut rt,"slot-cancel-session-change-1");
            assert!(label(&rt,"slot-copy-session-change-1").is_none());
            assert!(clipboard.text().is_none(),"only the owner's just-cancelled secret is removed from the clipboard");
            assert!(store.pool_session_change_status(&id,fresh_code).is_err());
            let state=store.pool_snapshot().unwrap();
            assert_eq!(state.slots[0].phase,"connected");
            assert_eq!(state.slots[0].replacement_state.as_deref(),Some("cancelled"));
            assert_eq!(state.slots[0].assignment_id.as_deref(),Some(assignment.id.as_str()));
        }
    }

    #[test]
    fn native_reopened_inactive_slot_preserves_queue_and_copies_fresh_connect(){
        let path=std::env::current_dir().unwrap().join("target").join(format!("offline-legacy-ui-{}.sqlite3",uuid::Uuid::new_v4()));
        let chat;
        let old;
        {
            let store=Store::open_with_desktop(&path,true).unwrap();
            chat=store.create_pool_chat("Synthetic inactive recipient",true).unwrap();
            old=uuid::Uuid::new_v4().to_string();
            store.queue_pool_launch(&old,None,Some(1),"gpt-6.2-sol","worker",20).unwrap();
            let handoff=store.pool_handoff(&old).unwrap();
            store.connect_pool_runtime_with_consent(&old,handoff["invitation"].as_str().unwrap(),"worker").unwrap();
            store.fixture_rewind_offline_migration().unwrap();
        }
        let store=Store::open_with_desktop(&path,true).unwrap();
        store.authorize_synthetic_owner_for_acceptance();
        let fixture=store.pool_snapshot().unwrap();
        assert_eq!(fixture.slots[0].phase,"reconcile");
        assert!(fixture.slots[0].assignment_id.is_none());
        let migrated_before_click=store.agent_ref_for_run(&old).unwrap().expect("address created by startup migration");
        let mut rt=rune::Runtime::new(State::new(store.clone(),"isolated".into()),super::super::view,(1080.,760.),rune::Env::new(true,1.));
        let clipboard=rune::clipboard::memory();rt.use_clipboard(&clipboard);
        rt.update(|s,_|{s.language=UiLanguage::Russian;s.select(chat.clone());});
        settle(&mut rt);
        click(&mut rt,"pool-pick");
        let slots=rt.elements().into_iter().filter_map(|e|e.key.filter(|key|key.starts_with("picker-slot-"))).collect::<Vec<_>>();
        assert_eq!(slots,vec!["picker-slot-1"]);
        click(&mut rt,"picker-slot-1");
        let agent=rt.state.pool_ui.selected_identity[&chat].clone();
        assert_eq!(agent,migrated_before_click);
        assert_eq!(store.agent_ref_for_run(&old).unwrap().as_deref(),Some(agent.as_str()));
        native_type_draft(&mut rt,&chat,"Synthetic offline hello");
        rt.update(|s,_|s.send());
        settle(&mut rt);
        let history=store.history(&chat).unwrap();
        assert_eq!(history.len(),1);
        assert!(!history[0].delivered);
        assert!(rt.elements().iter().any(|e|!e.exiting&&e.label.as_deref()==Some("Не доставлено")));
        assert_eq!(rt.state.pool_ui.selected_identity[&chat],agent);
        assert_eq!(store.pool_snapshot().unwrap().slots.len(),1,"local queue never occupies another slot");
        click(&mut rt,"pool-open");
        click(&mut rt,"slot-more-1");
        click(&mut rt,"slot-restore-1");
        assert!(rt.state.pool_ui.modal.is_none());
        let copied=clipboard.text().expect("Restore copies fresh connection metadata without adoption");
        let payload:serde_json::Value=serde_json::from_str(copied.lines().last().unwrap()).unwrap();
        assert_eq!(payload["agent_ref"],agent);
        assert_eq!(payload["slot_id"],1);
        assert!(payload.get("agent_name").is_none());
        assert!(payload.get("invitation").is_none());
        assert!(!copied.contains("action=adopt_agent"));
        assert!(copied.contains("ordinary managed_connect"));
        assert!(!copied.contains("restore:true"));
        assert!(copied.contains("No saved agent_name is known"));
        assert_eq!(store.pending_historical_agent_ref(&old).unwrap().as_deref(),Some(agent.as_str()));
        assert!(!store.history(&chat).unwrap()[0].delivered);
    }

    #[test]
    fn native_historical_restore_does_not_issue_an_unusable_invitation() {
        let (store,_,_,old)=fixture();
        store.age_demo_pool_contact(&old.run_id).unwrap();
        let mut rt=rune::Runtime::new(State::new(store.clone(),"isolated".into()),
            super::super::view,(1080.,760.),rune::Env::new(true,1.));
        let clipboard=rune::clipboard::memory();rt.use_clipboard(&clipboard);
        settle(&mut rt);
        click(&mut rt,"pool-open");
        click(&mut rt,"slot-more-1");
        click(&mut rt,"slot-restore-1");
        assert!(rt.state.pool_ui.modal.is_none());
        let copied=clipboard.text().expect("historical slot permits fresh connection metadata");
        let payload:serde_json::Value=serde_json::from_str(copied.lines().last().unwrap()).unwrap();
        assert_eq!(payload["slot_id"],1);
        assert!(payload.get("agent_ref").is_none()&&payload.get("agent_name").is_none());
        assert!(copied.contains("fresh Worker, not recovered host context"));
        assert!(rt.state.error.is_empty());
        let next=store.pool_snapshot().unwrap();
        assert_eq!(next.slots[0].run_id,old.run_id);
        assert!(next.slots[0].replacement_state.is_none());
    }

    fn enrolled_worker_fixture()->(Store,String,crate::pool::Credentials) {
        let store=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        store.create_pool_chat("Synthetic main",true).unwrap();
        let chat=store.create_pool_chat("Synthetic work",false).unwrap();
        let agent=store.fixture_enroll_identity("gpt-6.2-sol","worker").unwrap();
        let connection=store.fixture_connect_identity(&agent,Some(1)).unwrap();
        (store,chat,connection)
    }

    #[test]
    fn lifecycle_rune_receipts_distinguish_queued_from_observed_listening() {
        let (s,_,chat,connection)=fixture();
        let assignment=s.assign_pool_runtime(&connection.run_id,&chat).unwrap();
        let send=|text|s.send_user_composed_to(&chat,Some(&assignment.id),text,&[],None).unwrap();
        let first=send("First test message.");
        s.managed_inbox(&connection.run_id,&connection.runtime_token,&assignment.id).unwrap();
        s.ack_managed_message(&connection.run_id,&connection.runtime_token,&assignment.id,first).unwrap();
        assert_eq!(s.send_pool_composed_bound(&connection.run_id,&connection.runtime_token,&assignment.id,
            "First test reply.","native-lifecycle-answer","final",None,Some(first)).unwrap().1,Some(first));
        let followup=send("Different follow-up, after the final reply.");
        let mut rt=rune::Runtime::new(State::new(s.clone(),"isolated lifecycle".into()),
            super::super::view,(1080.,760.),rune::Env::new(true,1.));
        rt.update(|st,_|st.select(chat.clone()));
        settle(&mut rt);
        assert_eq!(rt.state.pool_slot_for_chat(&chat).unwrap().status(),"Queued");
        let queued=s.history(&chat).unwrap().into_iter().find(|m|m.id==followup).unwrap();
        assert!(!queued.delivered&&!queued.read);

        use rune::render::{Gpu,OFFSCREEN_FORMAT,Offscreen,Renderer};
        let mut pixels=if std::env::var("AGENT_CHAT_LIFECYCLE_RENDER").ok().as_deref()==Some("1") {
            Gpu::test_headless().map(|gpu|{
                let renderer=Renderer::new(&gpu.device,OFFSCREEN_FORMAT);
                let target=Offscreen::new(&gpu.device,1080,760);
                (gpu,renderer,target)
            })
        }else{None};
        if let Some((gpu,renderer,target))=&mut pixels{
            capture_fixture_frame(&mut rt,gpu,renderer,target,"lifecycle-queued-unread.png");
        }
        let guard=s.begin_pool_wait(&connection.run_id,&connection.runtime_token,&assignment.id,
            std::time::Instant::now()+std::time::Duration::from_secs(30)).unwrap();
        let incoming=s.managed_inbox(&connection.run_id,&connection.runtime_token,&assignment.id).unwrap();
        assert_eq!(incoming[0].id,followup);
        rt.update(|st,_|{st.refresh();});
        settle(&mut rt);
        let slot=rt.state.pool_slot_for_chat(&chat).unwrap();
        assert_eq!(slot.status(),"Waiting to be read");
        assert!(slot.listening);
        let delivered=s.history(&chat).unwrap().into_iter().find(|m|m.id==followup).unwrap();
        assert!(delivered.delivered&&!delivered.read);
        if let Some((gpu,renderer,target))=&mut pixels{
            capture_fixture_frame(&mut rt,gpu,renderer,target,"lifecycle-listening-delivered.png");
        }
        drop(guard);
        s.ack_managed_message(&connection.run_id,&connection.runtime_token,&assignment.id,followup).unwrap();
        assert!(s.history(&chat).unwrap().into_iter().find(|m|m.id==followup).unwrap().read);
        rt.update(|st,_|{st.refresh();});
        assert_eq!(rt.state.pool_slot_for_chat(&chat).unwrap().status(),"Working");
    }

    #[test]
    fn header_gear_overlays_without_reserving_width_and_can_reopen() {
        let (s, _, _, _) = fixture();
        for width in [1200., 437.] {
            let mut rt = rune::Runtime::new(
                State::new(s.clone(), "test".into()),
                super::super::view,
                (width, 740.),
                rune::Env::new(true, 1.),
            );
            settle(&mut rt);
            let area = |rt: &rune::Runtime<State>, key| {
                rt.elements()
                    .iter()
                    .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                    .map(|e| e.rect)
            };
            let before = area(&rt, "chat-center").unwrap();
            assert!(area(&rt, "agent-pool-pane").is_none());
            click(&mut rt, "pool-open");
            assert!(rt.state.pool_ui.panel);
            assert_eq!(area(&rt, "chat-center"), Some(before));
            let panel = area(&rt, "agent-context-content").unwrap();
            assert!(panel[2] <= 331. && panel[3] < 600. && panel[0] + panel[2] <= width + 1.);
            click(&mut rt, "pool-open");
            assert!(!rt.state.pool_ui.panel);
            click(&mut rt, "pool-open");
            rt.key(rune::KeyEvent::from(rune::Key::Escape));
            settle(&mut rt);
            assert!(!rt.state.pool_ui.panel);
            assert_eq!(area(&rt, "chat-center"), Some(before));
        }
    }

    #[test]
    fn right_click_and_keyboard_target_the_row_without_changing_conversation() {
        let (s, main, other, _) = fixture();
        let mut rt = rune::Runtime::new(
            State::new(s.clone(), "test".into()),
            super::super::view,
            (1200., 850.),
            rune::Env::new(true, 1.),
        );
        settle(&mut rt);
        let id = format!("agent-{other}");
        let e = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(&id))
            .unwrap();
        let [x, y, w, h] = e.rect;
        rt.secondary_down(x + w / 3., y + h / 2.);
        rt.secondary_up(x + w / 3., y + h / 2.);
        settle(&mut rt);
        assert!(
            rt.state
                .pool_ui
                .row_menu
                .as_ref()
                .is_some_and(|(id, _)| id == &other)
        );
        assert_eq!(rt.state.active.as_deref(), Some(main.as_str()));
        click(&mut rt, "chat-rename");
        rt.update(|s, _| s.pool_ui.name.replace_text("Renamed context target"));
        settle(&mut rt);
        click(&mut rt, "pool-save-chat");
        assert_eq!(rt.state.active.as_deref(), Some(main.as_str()));
        assert!(
            s.agents()
                .unwrap()
                .iter()
                .any(|a| a.id == other && a.name == "Renamed context target")
        );
        rt.update(|_, tx| tx.focus(&id, true));
        settle(&mut rt);
        rt.key(rune::KeyEvent {
            key: rune::Key::Function(10),
            mods: rune::Mods {
                shift: true,
                ..Default::default()
            },
        });
        settle(&mut rt);
        click(&mut rt, "chat-archive");
        assert!(
            s.agents()
                .unwrap()
                .iter()
                .any(|a| a.id == other && !a.archived)
        );
        click(&mut rt, "pool-confirm-archive");
        assert!(
            s.agents()
                .unwrap()
                .iter()
                .any(|a| a.id == other && a.archived)
        );
        assert_eq!(rt.state.active.as_deref(), Some(main.as_str()));
        let delete_target=s.create_pool_chat("Delete only this row",false).unwrap();
        rt.update(|st,_|{st.refresh();});
        settle(&mut rt);
        let key=format!("agent-{delete_target}");
        let [x,y,w,h]=rt.elements().iter().find(|e|!e.exiting&&e.key.as_deref()==Some(&key)).unwrap().rect;
        rt.secondary_down(x+w/3.,y+h/2.);
        rt.secondary_up(x+w/3.,y+h/2.);
        settle(&mut rt);
        click(&mut rt,"chat-delete");
        assert!(matches!(&rt.state.pool_ui.modal,Some(Form::Delete{chat}) if chat==&delete_target));
        assert_eq!(rt.state.active.as_deref(),Some(main.as_str()));
        assert!(s.agents().unwrap().iter().any(|a|a.id==delete_target));
        click(&mut rt,"pool-confirm-delete");
        assert!(!s.agents().unwrap().iter().any(|a|a.id==delete_target));
        assert!(s.agents().unwrap().iter().any(|a|a.id==main));
        assert_eq!(rt.state.active.as_deref(),Some(main.as_str()));
    }

    #[test]
    fn ui_language_switch_updates_chrome_and_is_saved() {
        let (s, main, _, _) = fixture();
        let mut rt = rune::Runtime::new(
            State::new(s.clone(), "test".into()),
            super::super::view,
            (1200., 850.),
            rune::Env::new(true, 1.),
        );
        settle(&mut rt);
        click(&mut rt, "app-settings");
        click(&mut rt, "ui-language-ru");
        click(&mut rt,"settings-back");
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("pool-new-chat")
                    && e.label.as_deref() == Some("Новый чат"))
        );
        assert_eq!(rt.state.active.as_deref(), Some(main.as_str()));
        assert_eq!(
            State::new(s.clone(), "test".into()).language,
            UiLanguage::Russian
        );
        click(&mut rt,"app-settings");
        click(&mut rt, "ui-language-en");
        assert_eq!(s.desktop_language().unwrap().as_deref(), Some("en"));
    }
}
