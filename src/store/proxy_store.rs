use super::*;
use super::proxy_admission::{self,Effect,EffectAdmissions};
use crate::local_tool::{Call,Operation};
use std::sync::atomic::Ordering;
#[cfg(test)]
#[derive(Default)]
struct FixtureGateState {
    entered:usize,
    passes:usize,
    open:bool,
}
#[cfg(test)]
struct FixtureGate {
    target:usize,
    state:std::sync::Mutex<FixtureGateState>,
    changed:std::sync::Condvar,
}
#[cfg(test)]
fn fixture_gates()->&'static std::sync::Mutex<std::collections::HashMap<String,Arc<FixtureGate>>> {
    use std::sync::{Mutex,OnceLock};
    static GATES:OnceLock<Mutex<std::collections::HashMap<String,Arc<FixtureGate>>>>=OnceLock::new();
    GATES.get_or_init(Mutex::default)
}
#[cfg(test)]
fn fixture_gate_checkpoint(instance:&str){
    let mut gates=fixture_gates().lock().unwrap();
    if let Some(gate)=gates.get(instance).cloned() {
        let mut state=gate.state.lock().unwrap();
        state.entered+=1;
        if state.entered==gate.target{gates.remove(instance);}
        drop(gates);
        let (mut state,_)=gate.changed.wait_timeout_while(state,std::time::Duration::from_secs(12),
            |s|!s.open&&s.passes==0).unwrap();
        if !state.open&&state.passes>0{state.passes-=1;}
    }
}
#[cfg(test)]
pub(crate) struct ProxyFixtureGate {
    instance:String,
    gate:Arc<FixtureGate>,
}
#[cfg(test)]
impl ProxyFixtureGate {
    pub(crate) fn entered(&self)->bool { self.gate.state.lock().unwrap().entered>0 }
    pub(crate) fn entered_count(&self)->usize { self.gate.state.lock().unwrap().entered }
    pub(crate) fn release(&self) {
        self.gate.state.lock().unwrap().open=true;
        self.gate.changed.notify_all();
    }
    fn release_one(&self){
        self.gate.state.lock().unwrap().passes+=1;
        self.gate.changed.notify_one();
    }
}
#[cfg(test)]
impl Drop for ProxyFixtureGate{
    fn drop(&mut self){
        self.release();
        fixture_gates().lock().unwrap().remove(&self.instance);
    }
}
impl Store {
    #[cfg(test)]
    pub(crate) fn fixture_age_queued_receipts(&self,mid:i64,expired:i64)->Result<i64>{
        let db=self.0.lock().unwrap();let deadline:i64=db.query_row("SELECT expires FROM proxy_calls WHERE message_id=?1 AND status='queued'",[mid],|r|r.get(0)).map_err(err)?;
        if db.execute("UPDATE proxy_process_observation SET queued_ms=queued_ms-601000 WHERE message_id=?1",[mid]).map_err(err)?!=1{return Err("Fixture queue observation missing".into());}
        if db.execute("UPDATE proxy_calls SET expires=0 WHERE message_id=?1 AND status='queued'",[expired]).map_err(err)?!=1{return Err("Fixture queued receipt missing".into());}Ok(deadline)
    }
    #[cfg(test)]
    pub(crate) fn fixture_gate_next_proxy(&self)->ProxyFixtureGate{
        self.fixture_hold_proxy_workers(1)
    }
    #[cfg(test)]
    pub(crate) fn fixture_hold_proxy_workers(&self,target:usize)->ProxyFixtureGate{
        assert_eq!(self.0.lock().unwrap().path(),Some(""));
        let instance=self.instance_id().to_owned();
        let gate=Arc::new(FixtureGate{target,state:Default::default(),changed:Default::default()});
        assert!(fixture_gates().lock().unwrap().insert(instance.clone(),gate.clone()).is_none());
        ProxyFixtureGate{instance,gate}
    }

    pub fn terminal_environment(&self,id:&str,t:&str)->Result<serde_json::Value>{
        let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;
        let binding=Self::project_binding(&db,id)?;
        let project=crate::project_context::context(binding.as_deref());
        let execution=crate::project_context::execution_context(binding.as_deref());
        let effective=if execution.available {execution.root.as_deref().map(|r|Self::effective_access_db(&db,id,r)).transpose()?}else{None};
        let mode=effective.as_ref().map(|a|a.mode.as_str()).unwrap_or("disabled");
        let shell=crate::terminal::Backend::configured(effective.as_ref().is_some_and(|a|a.native_shell));
        let host=matches!(mode,"host"|"host_parallel");
        let read=self.3.desktop&&mode!="disabled";
        let write=read&&mode!="read";
        let enabled=self.3.desktop&&host&&shell.is_ok();
        let reason=if !self.3.desktop{Some("Desktop owner interface required".to_owned())}else if !execution.available{execution.detail.clone()}else if !host{Some("Owner has not enabled host execution; project selection is optional".into())}else{shell.as_ref().err().cloned()};
        Ok(serde_json::json!({"enabled":enabled,"configured":execution.available&&shell.is_ok(),"backend":shell.as_ref().ok(),"root":execution.root,"root_source":execution.source,"project":project,"project_required":false,"tool_route":"agent_chat","typed_read_enabled":read,"typed_write_enabled":write,"reason":reason,"approval":"owner_scope_opt_in","execution_access":effective,"sandbox":false,"max_timeout_seconds":600,"live_output":true,"running_cancellation":shell.as_ref().ok().map(|b|b.running_cancellation()).unwrap_or("unsupported"),"wait_result_max_ms":120000}))
    }
    pub fn request_local_tool(&self,id:&str,t:&str,key:&str,operation:Operation)->Result<(i64,Call)>{
        self.request_local_tool_inner(id,t,key,operation,None,false,None)
    }
    #[cfg(test)]
    fn request_local_tool_at(&self,id:&str,t:&str,key:&str,operation:Operation,root:String)->Result<(i64,Call)>{self.request_local_tool_inner(id,t,key,operation,Some(root),true,None)}
    #[cfg(test)]
    pub(super) fn fixture_local_tool(&self,id:&str,t:&str,key:&str,operation:Operation)->Result<(i64,Call)>{self.request_local_tool_inner(id,t,key,operation,None,true,None)}
    pub(super) fn request_managed_proxy(&self,id:&str,t:&str,key:&str,operation:Operation,scope:&pool_store::ManagedProxyScope<'_>)->Result<(i64,Call)>{
        self.request_local_tool_inner(id,t,key,operation,None,false,Some(scope))
    }
    fn request_local_tool_inner(&self,id:&str,t:&str,key:&str,mut operation:Operation,root:Option<String>,fixture:bool,scope:Option<&pool_store::ManagedProxyScope<'_>>)->Result<(i64,Call)>{
        let mut conn=self.0.lock().unwrap();let db=conn.transaction().map_err(err)?;Self::auth(&db,id,t)?;
        self.require_app_running()?;
        Self::expire_proxy_rows(&db)?;
        let managed_origin=if let Some(scope)=scope {
            Some(Self::check_managed_proxy_request(&db,scope,id,&operation)?)
        } else {
            if Self::is_pool_chat(&db,id)? { return Err("Managed chats require the active managed assignment and file-bridge route".into()); }
            None
        };
        if managed_origin.is_none() && matches!(operation,Operation::Coding{..}){return Err("Coding requires managed worker".into())}
        if let (Some((_,_,work)),Operation::Coding{tool:crate::coding::Tool::Lsp{project,..}|crate::coding::Tool::Dap{project,..}})=(&managed_origin,&mut operation){
            let target=Self::resolve_lsp_project(work,project.as_deref())?;
            Self::lsp_target_epoch(&db,&target)?;
            *project=Some(target.to_str().ok_or("LSP project is not UTF-8")?.to_owned());
        }
        let link=scope.and_then(|scope|scope.patch_link);
        if let (Some(scope),Some(link))=(scope,link){Self::verify_patch_link_db(&db,scope.run,scope.token,scope.assignment,link)?;}
        let managed_patch=managed_origin.is_some() && matches!(operation,Operation::ApplyPatch{..});
        // Read admission is independent of signing (older clients may still
        // supply an owner_message_id for a read). Every write must bind one.
        let managed_host_write=managed_origin.is_some()&&matches!(&operation,Operation::Coding{tool} if tool.requires_signed_owner_task());
        let owner_message=scope.and_then(|s|s.owner_message).filter(|_|managed_patch||managed_host_write);
        // A request ID identifies an already recorded attempt, not a fresh
        // grant. Replay of its outcome is read-only, even across a resumed
        // logical chat or a changed project. Never requeue the old command.
        let previous:Option<(i64,String)>=db.query_row("SELECT m.id,m.text FROM messages m JOIN proxy_calls p ON p.message_id=m.id WHERE m.agent=?1 AND m.role='tool' AND m.request_id=?2",params![id,key],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)?;
        if let Some((mid,raw))=previous{
            let call:Call=from_json(&raw)?;
            let previous_task:Option<i64>=db.query_row("SELECT owner_message_id FROM pool_proxy_owner_tasks WHERE operation_id=?1",[mid],|r|r.get(0)).optional().map_err(err)?;
            let requested_root=managed_origin.as_ref().map(|(_,_,w)|&w.root).or(root.as_ref());
            if call.trace!=crate::code_mode::invocation_trace()||call.operation!=operation||requested_root.is_some_and(|r|r!=&call.root)
                || previous_task!=owner_message || Self::stored_patch_link(&db,mid)?.as_ref()!=link {
                return Err("Local tool request_id collision".into());
            }
            db.commit().map_err(err)?;
            return Ok((mid,call));
        }
        if !self.3.desktop{return Err("Local tool execution requires the desktop owner interface".into());}
        if root.is_none(){operation.validate()?;}
        let root=if let Some((_,_,work))=&managed_origin{work.root.clone()}else{
            match root {Some(r)=>r,None=>Self::effective_execution_root(&db,id)?.to_str().ok_or("Invalid project path")?.to_owned()}
        };
        #[cfg(all(debug_assertions,feature="desktop"))]
        if managed_origin.is_some() && self.3.harness.get().is_some_and(|(workspace,writer,_)|matches!(operation,Operation::Coding{tool:crate::coding::Tool::ExecCommand{..}|crate::coding::Tool::Mcp{..}|crate::coding::Tool::ApplyPatch{..}|crate::coding::Tool::Lsp{..}|crate::coding::Tool::Dap{..}})||Path::new(&root)!=workspace||managed_patch&&writer!=id) {
            return Err("Debug harness access is limited to its fixture and writer assignment".into());
        }
        if managed_patch {
            let task=owner_message.ok_or("A current signed owner task is required for a managed write")?;
            let (_,assigned,_)=managed_origin.as_ref().expect("checked managed route");
            let Operation::ApplyPatch{patch}=&operation else {unreachable!()};
            self.check_signed_managed_task(&db,id,scope.expect("checked managed route").run,&assigned.id,task,&root,patch)?;
        }
        if managed_host_write{
            let task=owner_message.ok_or("A current signed owner task is required for this host operation")?;
            let (_,assigned,_)=managed_origin.as_ref().expect("checked managed route");
            self.check_signed_host_task(&db,id,scope.expect("checked managed route").run,&assigned.id,task,&root)?;
        }
        #[cfg(all(windows,feature="desktop"))]
        let configured_isolation=if let (Some((_,_,work)),Operation::Coding{tool:crate::coding::Tool::ExecCommand{terminal_size,..}})=(&managed_origin,&operation){
            if Self::managed_host_profile_status(&db,id,Some(work))?=="isolation_pending" {
                if terminal_size.is_some(){return Err("Restricted Windows commands use pipes; omit tty or use pipe_input for stdin.".into());}
                Self::bind_default_windows_isolation(&db,id,work)?
            }else{None}
        }else{None};
        #[cfg(not(all(windows,feature="desktop")))]
        if let (Some((_,_,work)),Operation::Coding{tool:crate::coding::Tool::ExecCommand{..}})=(&managed_origin,&operation) {
            if Self::managed_host_profile_status(&db,id,Some(work))?=="isolation_pending" {
                return Err("Restricted command execution requires Agent Chat Desktop on Windows with AppContainer support.".into());
            }
        }
        let epoch=if !fixture {Some(Self::proxy_operation_epoch(&db,id,&root,&operation)?)}else{None};
        if let Operation::RestoreCheckpoint{checkpoint_id}=operation {Self::validate_restore(&db,id,checkpoint_id,Path::new(&root))?;}
        let session=approval::session_id(t);
        let revision=if operation.read_only(){Self::inbox_state(&db,id)?.inbox_revision}
            else if let Some((_,a,_))=&managed_origin{Self::pool_mutation_revision(&db,id,&a.id)?}
            else{Self::require_steering_clear(&db,id)?};
        let signed_plan=if managed_patch {
            let Operation::ApplyPatch{patch}= &operation else {unreachable!()};
            Some(crate::patch::managed_plan_hash(&crate::patch::patch_plan(Path::new(&root),patch)?)?)
        }else{None};
        // A Worker run is the durable slot execution context. It survives an
        // assignment change or authenticated/replacement transport recovery;
        // never reset its budget on a chat switch. Legacy routes use their chat.
        let context=scope.map(|s|s.run);
        let queued:i64=db.query_row("SELECT count(*) FROM proxy_calls p JOIN messages m ON m.id=p.message_id LEFT JOIN pool_message_origin o ON o.message_id=m.id AND o.source='managed_proxy' WHERE p.status IN ('pending','queued') AND p.expires>?1 AND ( (?2 IS NOT NULL AND o.run_id=?2) OR (?2 IS NULL AND o.run_id IS NULL AND m.agent=?3))",params![approval::now() as i64,context,id],|r|r.get(0)).map_err(err)?;
        if queued>=proxy_admission::MAX_QUEUED_CONTEXT{return Err("LOCAL_QUEUE_FULL: this Worker context's backlog full; wait for an existing operation".into());}
        let now=approval::now();let expires_at=if let Some(scope)=scope{
            let limit=Self::managed_shell_timeout_seconds(&db)?;
            let lease:i64=db.query_row("SELECT lease_expires_at FROM pool_runs WHERE id=?1",[scope.run],|r|r.get(0)).map_err(err)?;
            let lease=u64::try_from(lease).map_err(|_|"Invalid managed lease expiry")?;
            if limit==0{lease}else{now.saturating_add(limit).min(lease)}
        }else{now+600};
        let call=Call{operation,root,status:if fixture{"pending"}else{"queued"}.into(),expires_at,stdout:String::new(),stderr:String::new(),exit_code:None,elapsed_ms:None,output:None,cancel_requested:false,trace:crate::code_mode::invocation_trace(),diagnostics:vec![]};
        let mid=Self::append(&db,id,"tool",&json(&call)?,key)?;db.execute("INSERT INTO proxy_calls(message_id,session_id,status,expires) VALUES(?1,?2,?3,?4)",params![mid,session,call.status,call.expires_at as i64]).map_err(err)?;
        if let Some(link)=link{Self::record_patch_link(&db,mid,link)?;}
        if matches!(call.operation,Operation::Coding{..}|Operation::ApplyPatch{..}){Self::record_process_request(&db,mid)?;}
        db.execute("INSERT INTO proxy_steering(message_id,revision) VALUES(?1,?2)",params![mid,revision]).map_err(err)?;if let Some(epoch)=epoch{db.execute("INSERT INTO proxy_access_epoch(message_id,epoch) VALUES(?1,?2)",params![mid,epoch]).map_err(err)?;}Self::audit(&db,id,"tool.queued",Some(mid),Some(revision),"")?;if let Some((r,a,_))=managed_origin{Self::record_managed_proxy(&db,mid,&r,&a,&call.operation)?;}if let Some(task)=owner_message{
            db.execute("INSERT INTO pool_proxy_owner_tasks(operation_id,owner_message_id) VALUES(?1,?2)",params![mid,task]).map_err(err)?;
            Self::audit(&db,id,"tool.signed_task",Some(mid),Some(revision),&format!("owner message #{task}"))?;
        }if let Some(plan)=signed_plan{db.execute("INSERT INTO pool_signed_patch_plans(operation_id,plan_hash) VALUES(?1,?2)",params![mid,plan]).map_err(err)?;}db.commit().map_err(err)?;
        #[cfg(all(windows,feature="desktop"))]
        if let Some(identity)=configured_isolation {identity.retain();}
if matches!(call.operation,Operation::Coding{tool:crate::coding::Tool::ExecCommand{..}}) {
            let _=crate::mcp::EXEC_REQUEST_TRACE.try_with(|trace|{
                trace.link_operation(mid);
                trace.process_event(mid,"queue_committed");
                let mut traces=self.3.process_traces.lock().unwrap();
                // Best-effort diagnostics only: never grow without bound if queued calls expire.
                if traces.len()>=256 {
                    if let Some(oldest)=traces.keys().min().copied(){traces.remove(&oldest);}
                }
                traces.insert(mid,trace.clone());
            });
        }
drop(conn);self.2.notify_waiters();if !fixture{self.schedule_proxy()?;return Ok((mid,self.local_tool_result(id,t,mid)?));}Ok((mid,call))
    }
    fn proxy_current_root(db:&Connection,chat:&str)->Result<std::path::PathBuf>{
        if Self::is_pool_chat(db,chat)? {
            return Ok(std::path::PathBuf::from(Self::coding_cwd(db,chat)?.root));
        }
        Self::effective_execution_root(db,chat)
    }
    fn proxy_operation_epoch(db:&Connection,chat:&str,root:&str,op:&Operation)->Result<i64>{
        if Self::is_pool_chat(db,chat)? {
            // An epoch prevents reusing admitted work after a project switch;
            // it is not itself a capability or a read opt-in.
            let base=Self::execution_access_db(db,chat)?.epoch;
            if let Operation::Coding{tool:crate::coding::Tool::Lsp{project,..}|crate::coding::Tool::Dap{project,..}}=op{
                let target=project.as_deref().ok_or("Missing admitted LSP project")?;
                let target=Path::new(target);
                if !target.is_absolute(){return Err("Missing canonical LSP project".into());}
                // Both epochs are monotone within their exact scopes. Any
                // policy change, including unblock, invalidates a queued lease.
                return base.checked_add(Self::lsp_target_epoch(db,target)?)
                    .ok_or("LSP operation epoch overflow".into());
            }
            return Ok(base);
        }
        Self::check_execution_access(db,chat,root,op)
    }

    pub(super) fn pool_mutation_revision(db:&Connection,chat:&str,assignment:&str)->Result<i64>{
        if !db.query_row("SELECT EXISTS(SELECT 1 FROM pool_assignments WHERE id=?1 AND chat_id=?2 AND ended_at IS NULL)",params![assignment,chat],|r|r.get::<_,bool>(0)).map_err(err)?{return Err("ASSIGNMENT_MISMATCH: current execution generation changed".into());}
        let current=Self::inbox_state(db,chat)?;
        let pending:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM messages m
              LEFT JOIN agent_receipts r ON r.message_id=m.id
              WHERE m.agent=?1 AND m.role='user' AND EXISTS(SELECT 1 FROM pool_assignment_inbox_members b WHERE b.message_id=m.id AND b.chat_id=?1 AND b.assignment_id=?2) AND (coalesce(r.acknowledged,0)=0 AND NOT EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=m.id AND d.superseded_by IS NOT NULL)))",
              params![chat,assignment],|r|r.get(0)).map_err(err)?;
        if pending||current.paused {return Err("STEERING_REQUIRED: read and acknowledge this assignment's inbox first".into())}
        Ok(current.inbox_revision)
    }

    pub fn local_tool_result(&self,id:&str,t:&str,mid:i64)->Result<Call>{
        let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;let raw:String=db.query_row("SELECT m.text FROM messages m JOIN proxy_calls p ON p.message_id=m.id WHERE m.id=?1 AND m.agent=?2",params![mid,id],|r|r.get(0)).optional().map_err(err)?.ok_or("Unknown local tool request")?;let mut call:Call=from_json(&raw)?;if matches!(call.status.as_str(),"pending"|"queued")&&call.expires_at<=approval::now(){call.status="expired".into();}Ok(call)
    }
    pub(super) fn set_proxy(db:&Connection,mid:i64,call:&Call)->Result<()>{db.execute("UPDATE messages SET text=?2 WHERE id=?1 AND role='tool'",params![mid,json(call)?]).map_err(err)?;db.execute("UPDATE proxy_calls SET status=?2 WHERE message_id=?1",params![mid,call.status]).map_err(err)?;Ok(())}
    #[cfg(test)]
    pub fn decide_local_tool(&self,mid:i64,allow:bool)->Result<()>{
        if !self.3.desktop{return Err("Desktop required".into());}let mut conn=self.0.lock().unwrap();let db=conn.transaction().map_err(err)?;
        let (raw,owner,token,agent):(String,String,Option<String>,String)=db.query_row("SELECT m.text,p.session_id,a.session,m.agent FROM messages m JOIN proxy_calls p ON p.message_id=m.id JOIN agents a ON a.id=m.agent WHERE m.id=?1 AND p.status='pending'",[mid],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional().map_err(err)?.ok_or("Request is not pending")?;
        let mut call:Call=from_json(&raw)?;if call.expires_at<=approval::now()||token.as_ref().is_none_or(|t|approval::session_id(t)!=owner){call.status="expired".into();Self::set_proxy(&db,mid,&call)?;db.commit().map_err(err)?;self.2.notify_waiters();return Err("Request expired or session changed".into());}
        if allow && Self::effective_execution_root(&db,&agent).ok().as_deref()!=Some(Path::new(&call.root)) {call.status="expired".into();Self::set_proxy(&db,mid,&call)?;db.commit().map_err(err)?;self.2.notify_waiters();return Err("Project directory changed; request the command again".into());}
        if allow && !call.operation.read_only() && !Self::proxy_revision_valid(&db,mid,&agent)? {call.status="expired".into();call.stderr="STEERING_REQUIRED: request is stale; process inbox and issue a new request".into();Self::set_proxy(&db,mid,&call)?;db.commit().map_err(err)?;self.2.notify_waiters();return Err(call.stderr);}
        if allow {let running:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM proxy_calls WHERE status='running')",[],|r|r.get(0)).map_err(err)?;if running{return Err("Another local tool is running".into());}}
        call.status=if allow{"running"}else{"denied"}.into();Self::set_proxy(&db,mid,&call)?;if allow{Self::audit(&db,&agent,"tool.approved",Some(mid),Some(Self::inbox_state(&db,&agent)?.inbox_revision),"")?;}db.commit().map_err(err)?;drop(conn);self.2.notify_waiters();
        if allow{self.spawn_proxy(mid,call);}Ok(())
    }
    fn spawn_proxy(&self,mid:i64,call:Call){
        let store=self.clone();
        // Serialize registration with cancellation, including the interval after
        // reservation and before spawning the worker. The durable call record
        // is authoritative; the runtime handle is only the live cancellation and capture mechanism.
        let token={let db=self.0.lock().unwrap();let requested=db.query_row("SELECT m.text FROM messages m JOIN proxy_calls p ON p.message_id=m.id WHERE m.id=?1 AND p.status='running'",[mid],|r|r.get::<_,String>(0)).ok().and_then(|raw|from_json::<Call>(&raw).ok()).map_or(true,|c|c.cancel_requested);
            let mut runtime=crate::local_tool::ProcessRuntime::new(requested);
            #[cfg(test)] runtime.fixture_timeout_scale(self.3.fixture_process_timeout_ms_per_second.load(std::sync::atomic::Ordering::Acquire));
            if let Some(trace)=self.3.process_traces.lock().unwrap().remove(&mid){
                runtime.set_trace(mid,trace);
                runtime.trace_event("worker_registered");
            }
            let token=Arc::new(runtime);
            // A selected constrained binding must never become a host-shell
            // fallback if the policy row, scope or profile no longer matches.
            #[cfg(windows)]
            if matches!(call.operation,Operation::Coding{tool:crate::coding::Tool::ExecCommand{..}}) {
                let scope=db.query_row("SELECT a.sid,a.root,coalesce(a.profile_id=h.profile_id,0) FROM messages m
                    JOIN pool_host_appcontainer a ON a.chat=m.agent
                    LEFT JOIN pool_host_profiles h ON h.chat=a.chat WHERE m.id=?1",
                    [mid],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,bool>(2)?))).optional();
                let required=match scope {
                    Ok(None)=>None,
                    Ok(Some((sid,root,true))) if root==call.root=>Some(sid),
                    _=>Some(String::new()),
                };
                *token.appcontainer_sid.lock().unwrap()=required;
            }
            self.3.active_processes.lock().unwrap().insert(mid,token.clone());token};
        self.2.notify_waiters();
        std::thread::spawn(move||{
            #[cfg(test)]
            fixture_gate_checkpoint(store.instance_id());
            let scoped=store.0.lock().unwrap().query_row("SELECT EXISTS(SELECT 1 FROM pool_message_origin WHERE message_id=?1 AND source='managed_proxy')",
                [mid],|r|r.get::<_,bool>(0)).unwrap_or(true);
            let audit_scope=match &call.operation {
                Operation::Coding{tool:crate::coding::Tool::ExecCommand{workdir,..}} if scoped =>
                    Some((call.root.clone(),workdir.as_deref().unwrap_or(".").to_owned())),
                _=>None,
            };
            if !call.operation.read_only()&&!matches!(call.operation,Operation::Coding{tool:crate::coding::Tool::Lsp{..}|crate::coding::Tool::Dap{..}}|Operation::ApplyPatch{..}|Operation::RestoreCheckpoint{..}){
                store.3.lsp.evict_idle();
            }
            let mut observed_before=None;
            let generic=matches!(call.operation,Operation::Coding{..}|Operation::ApplyPatch{..})&&!matches!(call.operation,Operation::Coding{tool:crate::coding::Tool::ExecCommand{..}});
            let mut generic_started=false;
            let (mut result,output)=crate::local_tool::execute(call,|progress|{if let Err(e)=store.publish_local_tool(mid,progress){eprintln!("Tool progress persistence failed: {e}");}},||{
                store.admit_proxy_worker(mid)?;
                if generic&&!generic_started {store.record_generic_worker_start(mid)?;generic_started=true;}
                if observed_before.is_none() {
                    if let Some((root,workdir))=&audit_scope {
                        observed_before=Some(crate::change_capture::Snapshot::initial(Path::new(root),workdir));
                        // Capturing the preimage must not widen the authority window.
                        store.admit_proxy_worker(mid)?;
                    }
                }
                Ok(())
            },|root,op|match op {
                Operation::Coding{tool:crate::coding::Tool::Lsp{server,project,queries,timeout_seconds}}=>{
                    let key=store.lsp_lease_key(mid)?;
                    let target=Path::new(project.as_deref().ok_or("Missing admitted LSP project")?);
                    let (result,lease)=store.3.lsp.run(&key,mid,target,*server,queries,*timeout_seconds,&token.cancel,&mut ||{
                        store.admit_proxy_worker(mid)?;
                        if store.lsp_lease_key(mid)?!=key{return Err("STEERING_REQUIRED: analyzer runtime or signed task changed".into());}
                        Ok(())
                    },|prior,expected|store.lsp_lease_key(prior).is_ok_and(|current|current==expected))?;
                    if let Some((lease,key,mid))=lease{
                        let watch=store.clone();
                        std::thread::spawn(move||{
                            loop{
                                std::thread::sleep(std::time::Duration::from_millis(250));
                                if !watch.3.lsp.lease_alive(&lease)||!watch.lsp_lease_key(mid).is_ok_and(|current|current==key){
                                    watch.3.lsp.expire(&lease);break;
                                }
                            }
                        });
                    }
                    Ok(result)
                }
                Operation::Coding{tool:crate::coding::Tool::Dap{project,action,timeout_seconds,wait_ms,max_session_seconds}}=>{
                    let key=store.dap_lease_key(mid)?;
                    let target=Path::new(project.as_deref().ok_or("Missing admitted DAP project")?);
                    let (result,lease)=store.3.dap.run(&key,mid,target,action,*timeout_seconds,*wait_ms,*max_session_seconds,&token.cancel,&mut ||{
                        store.admit_proxy_worker(mid)?;
                        if store.dap_lease_key(mid)?!=key{return Err("STEERING_REQUIRED: DAP runtime or signed task changed".into());}
                        Ok(())
                    },|prior,expected|store.dap_lease_key(prior).is_ok_and(|current|current==expected))?;
                    if let Some((lease,key,mid))=lease{
                        let watch=store.clone();
                        std::thread::spawn(move||loop{
                            std::thread::sleep(std::time::Duration::from_millis(100));
                            if !watch.3.dap.lease_alive(&lease)||!watch.dap_lease_key(mid).is_ok_and(|current|current==key){
                                watch.3.dap.expire(&lease);break;
                            }
                        });
                    }
                    Ok(result)
                }
                Operation::Coding{tool:crate::coding::Tool::Mcp{request}}=>{
                    let assignment:String=store.0.lock().unwrap().query_row(
                        "SELECT assignment_id FROM pool_message_origin WHERE message_id=?1 AND source='managed_proxy'",
                        [mid],|row|row.get(0)).map_err(err)?;
                    let owner_timeout=Self::managed_shell_timeout_seconds(&store.0.lock().unwrap())?;
                    store.3.bridge.execute(&assignment,root,request,owner_timeout,||store.admit_proxy_worker(mid))
                }
                _=>store.execute_managed(mid,root,op)
            },&token,scoped);
            let changes=observed_before.filter(|_|token.observe().spawned.is_some()).map(|snapshot|{
                let mut changes=snapshot.finish();
                changes.incomplete|=result.status=="unknown";
                changes
            });
            if let Err(e)=store.finish_local_tool_with_audit(mid,&mut result,output.as_ref(),changes.as_ref()){eprintln!("Tool settlement persistence failed: {e}");if let Some(out)=output.as_ref(){let mut stdout=out.stdout.summary(false);let mut stderr=out.stderr.summary(false);stdout.limitation=Some("storage_error".into());stderr.limitation=Some("storage_error".into());result.output=Some(crate::local_tool::OutputSummary{stdout,stderr});}if let Err(e)=store.finish_local_tool(mid,&mut result,None){eprintln!("Tool outcome persistence failed: {e}");}}
            token.trace_event(match result.status.as_str(){
                "succeeded"=>"operation_succeeded","failed"=>"operation_failed",
                "cancelled"=>"operation_cancelled","unknown"=>"operation_unknown",
                _=>"operation_worker_finished",
            });
            store.3.active_processes.lock().unwrap().remove(&mid);
            if let Err(e)=store.schedule_proxy(){eprintln!("Tool scheduling failed: {e}");}
        });
    }
    /// Existing SQLite ledger is the capacity reservation authority. No separate job queue.
    pub(super) fn schedule_proxy(&self)->Result<()> {
        let mut conn=self.0.lock().unwrap();let db=conn.transaction().map_err(err)?;
        Self::expire_proxy_rows(&db)?;
        let rows=|status:&str|->Result<Vec<(i64,String,String,String,Option<String>,String)>>{
            let mut q=db.prepare("SELECT m.id,m.agent,m.text,p.session_id,a.session,CASE WHEN o.run_id IS NOT NULL THEN 'run:'||o.run_id ELSE 'chat:'||m.agent END FROM proxy_calls p JOIN messages m ON m.id=p.message_id JOIN agents a ON a.id=m.agent LEFT JOIN pool_message_origin o ON o.message_id=m.id AND o.source='managed_proxy' WHERE p.status=?1 ORDER BY m.id").map_err(err)?;
            q.query_map([status],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)
        };
        let effect=|call:&Call,chat:&str,prior:Option<i64>|->Result<Effect>{
            match call.operation {
                Operation::Coding{tool:crate::coding::Tool::ExecCommand{..}}|Operation::Terminal{..}=>{
                    let managed=Self::is_pool_chat(&db,chat)?;
                    let parallel=if managed {
                        Self::coding_cwd(&db,chat).ok().filter(|w|w.root==call.root)
                            .map(|w|Self::managed_host_schedule_mode(&db,chat,&w))
                            .transpose()?.flatten()==Some("host_parallel")
                    }else{Self::execution_access_db(&db,chat)?.mode=="host_parallel"};
                    let was_parallel=prior.map(|mid|Self::reserved_as_parallel(&db,mid)).transpose()?.unwrap_or(true);
                    Ok(if managed && Path::new(&call.root).is_absolute(){Effect::Shell{root:call.root.clone(),parallel:parallel&&was_parallel}}else if parallel&&was_parallel{Effect::ParallelShell}else{Effect::Exclusive})
                }
                Operation::ApplyPatch{..}|Operation::RestoreCheckpoint{..} if Path::new(&call.root).is_absolute() =>
                    Ok(Effect::Workspace(call.root.clone())),
                _=>Ok(Effect::Exclusive),
            }
        };
        let mut effects=Vec::new();let mut per_context=HashMap::<String,usize>::new();
        for (mid,agent,raw,_,_,context) in rows("running")?{let call:Call=from_json(&raw)?;if matches!(call.operation,Operation::CodeMode{..}){continue;}if call.operation.read_only(){*per_context.entry(context).or_default()+=1;}else{let e=effect(&call,&agent,Some(mid))?;effects.push((context,e));}}
        let mut effects=EffectAdmissions::new(effects);
        let mut read_queue=Vec::new();let mut starts=Vec::new();
        let mut start=|mid:i64,agent:&str,mut call:Call|->Result<()>{
            call.status="running".into();
            Self::set_proxy(&db,mid,&call)?;
            Self::audit(&db,agent,"tool.reserved",Some(mid),Some(Self::inbox_state(&db,agent)?.inbox_revision),"")?;
            starts.push((mid,call));Ok(())
        };
        for (mid,agent,raw,session,token,context) in rows("queued")? {
            let mut call:Call=from_json(&raw)?;
            let invalid=if token.as_ref().is_none_or(|t|approval::session_id(t)!=session){Some("Session changed".into())}else if Self::proxy_current_root(&db,&agent).ok().as_deref()!=Some(Path::new(&call.root)){Some("Authorized working directory changed".into())}else if let Err(e)=Self::proxy_operation_epoch(&db,&agent,&call.root,&call.operation).and_then(|epoch|Self::check_proxy_epoch(&db,mid,epoch)).and_then(|_|self.check_managed_proxy_worker(&db,mid,&agent,&call.root,&call.operation,false)){Some(e)}else if (!call.operation.read_only()||call.trace.is_some())&&!Self::proxy_revision_valid(&db,mid,&agent)?{Some("STEERING_REQUIRED: queued operation is stale".into())}else{None};
            if let Some(reason)=invalid {call.status="expired".into();call.stderr=reason;Self::set_proxy(&db,mid,&call)?;Self::finish_managed_proxy(&db,mid,&call.status)?;continue;}
            if call.operation.read_only(){read_queue.push((mid,agent,call,context));}
            else{
                let effect=effect(&call,&agent,None)?;
                let parallel=matches!(effect,Effect::ParallelShell|Effect::Shell{parallel:true,..});
                match effects.reserve(&context,effect){
                    Ok(())=>{
                        if parallel{Self::record_parallel_reservation(&db,mid)?;}
                        start(mid,&agent,call)?;
                    },
                    Err(reason)=>Self::record_process_queue_reason(&db,mid,reason)?,
                }
            }
        }
        let capacity=proxy_admission::read_capacity();
        loop {
            let Some(i)=proxy_admission::fair_read_index(
                read_queue.iter().enumerate().filter(|(_,(_,_,_,context))|per_context.get(context).copied().unwrap_or(0)<capacity).map(|(i,(mid,_,_,context))|(i,context.as_str(),*mid)),&per_context
            ) else {break};
            let (mid,agent,call,context)=read_queue.swap_remove(i);
            *per_context.entry(context).or_default()+=1;
            start(mid,&agent,call)?;
        }
        for (mid,_,_,_) in read_queue{Self::record_process_queue_reason(&db,mid,"local_read_capacity")?;}
        db.commit().map_err(err)?;drop(conn);self.2.notify_waiters();for (mid,call) in starts {self.spawn_proxy(mid,call);}Ok(())
    }
    /// Stop an existing operation, never an arbitrary PID. A running managed
    /// file effect is not cancellable here. Owner control works after disconnect;
    /// remote control is bound to the operation's original live session.
    fn cancel_proxy(&self,mid:i64,scope:Option<(&str,&str)>,managed:Option<(&str,&str,&str)>)->Result<Call>{
        let mut conn=self.0.lock().unwrap();let db=conn.transaction().map_err(err)?;
        if let Some((id,t))=scope{Self::auth(&db,id,t)?;}
        let (agent,session,raw):(String,String,String)=db.query_row("SELECT m.agent,p.session_id,m.text FROM messages m JOIN proxy_calls p ON p.message_id=m.id WHERE m.id=?1",[mid],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(err)?.ok_or("Unknown local tool request")?;
        if let Some((id,t))=scope{if agent!=id||session!=approval::session_id(t){return Err("Unknown local tool request in this session".into());}}
        if let Some((run,token,assignment))=managed{
            let runtime=pool_store::check_runtime(&db,run,token)?;
            let exact=pool_store::check_assignment(&db,&runtime,assignment)?;
            let owned=agent==exact.chat_id && db.query_row(
                "SELECT EXISTS(SELECT 1 FROM pool_message_origin WHERE message_id=?1 AND run_id=?2 AND assignment_id=?3 AND source='managed_proxy')",
                params![mid,run,exact.id],|r|r.get::<_,bool>(0)).map_err(err)?;
            if !owned{return Err("No such operation within this assignment".into());}
        }
        let mut call:Call=from_json(&raw)?;
        match call.status.as_str(){
            "queued"=>{call.status="cancelled".into();call.cancel_requested=true;call.stderr="Cancelled before worker reservation".into();},
            "running" if call.operation.supports_running_cancel()=>{if call.cancel_requested{return Ok(call);}call.cancel_requested=true;},
            "running"=>return Err("Running cancellation is not supported for this operation/backend; existing effects cannot be rolled back".into()),
            _=>return Ok(call),
        }
        Self::audit(&db,&agent,"tool.cancel_requested",Some(mid),Some(Self::inbox_state(&db,&agent)?.inbox_revision),if scope.is_some()||managed.is_some(){"agent"}else{"owner"})?;
        Self::set_proxy(&db,mid,&call)?;
        if call.status=="cancelled" {Self::finish_managed_proxy(&db,mid,&call.status)?;}
        db.commit().map_err(err)?;
        if call.status=="cancelled" {
            if let Some(trace)=self.3.process_traces.lock().unwrap().remove(&mid){
                trace.process_event(mid,"queue_cancelled_before_worker");
            }
        }
        if let Some(token)=self.3.active_processes.lock().unwrap().get(&mid){token.cancel.store(true,Ordering::Release);}
        drop(conn);
        // Keep the database -> Code Mode registry lock order acyclic. The
        // signal targets only the immutable local receipt we just authorized.
        // LSP cancellation is receipt-bound to the admitted project/server;
        // revoking/changing that scope must never prevent stopping its job.
        if let Operation::CodeMode{cell_id,..}=&call.operation{self.code_cells().cancel(cell_id,mid);}
        self.2.notify_waiters();self.schedule_proxy()?;Ok(call)
    }
    pub(crate) fn cancel_managed_operation(&self,run:&str,token:&str,assignment:&str,mid:i64)->Result<Call>{
        self.cancel_proxy(mid,None,Some((run,token,assignment)))
    }
    pub fn cancel_local_tool(&self,id:&str,t:&str,mid:i64)->Result<Call>{self.cancel_proxy(mid,Some((id,t)),None)}
    #[cfg(any(feature="desktop",test))]
    pub fn cancel_local_tool_owner(&self,mid:i64)->Result<Call>{if !self.3.desktop{return Err("Local owner interface required".into());}self.cancel_proxy(mid,None,None)}
    fn proxy_revision_valid(db:&Connection,mid:i64,agent:&str)->Result<bool>{
        let revision:Option<i64>=db.query_row("SELECT revision FROM proxy_steering WHERE message_id=?1",[mid],|r|r.get(0)).optional().map_err(err)?;
        if Self::is_pool_chat(db,agent)? {
            let assignment:Option<String>=db.query_row("SELECT a.id FROM pool_message_origin o
                JOIN pool_assignments a ON a.id=o.assignment_id WHERE o.message_id=?1 AND a.ended_at IS NULL",
                [mid],|r|r.get(0)).optional().map_err(err)?;
            return Ok(assignment.as_deref().and_then(|a|Self::pool_mutation_revision(db,agent,a).ok())==revision && revision.is_some());
        }
        let current=Self::inbox_state(db,agent)?;Ok(!current.gate_blocked()&&revision==Some(current.inbox_revision))
    }
    pub(super) fn admit_proxy_worker(&self,mid:i64)->Result<()> {self.admit_proxy_worker_db(&self.0.lock().unwrap(),mid)}
    pub(super) fn admit_proxy_worker_db(&self,db:&Connection,mid:i64)->Result<()> {
        self.check_proxy_worker_fence(db,mid,false,true).map(|_|())
    }
    /// A resident analyzer retains only the *same* exact previously admitted
    /// route. A completed LSP receipt is eligible for idle checking,
    /// not for dispatching another effect. The active call still requires an
    /// independently admitted running receipt and the same lease digest.
    fn check_proxy_worker_fence(&self,db:&Connection,mid:i64,analyzer_idle:bool,audit:bool)->Result<(String,String,Call)> {
        self.require_app_running()?;
        let (agent,session,token,raw,status):(String,String,Option<String>,String,String)=db.query_row("SELECT m.agent,p.session_id,a.session,m.text,p.status FROM proxy_calls p JOIN messages m ON m.id=p.message_id JOIN agents a ON a.id=m.agent WHERE p.message_id=?1",[mid],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional().map_err(err)?.ok_or("Local tool no longer running")?;
        let call:Call=from_json(&raw)?;
        if analyzer_idle {
            if !matches!(status.as_str(),"running"|"succeeded")||!matches!(call.operation,Operation::Coding{tool:crate::coding::Tool::Lsp{..}|crate::coding::Tool::Dap{..}}){return Err("Resident host tool lease receipt no longer eligible".into());}
        }else if status!="running"{return Err("Local tool no longer running".into());}
        if call.cancel_requested{return Err("CANCELLED_BEFORE_START".into());}
        if token.as_ref().is_none_or(|t|approval::session_id(t)!=session)||((!call.operation.read_only()||call.trace.is_some())&&!Self::proxy_revision_valid(&db,mid,&agent)?) {
            if audit{Self::audit(&db,&agent,"tool.blocked",Some(mid),Some(Self::inbox_state(&db,&agent)?.inbox_revision),"worker_revision_or_session")?;}
            return Err("STEERING_REQUIRED: worker admission rejected".into());
        }
        self.check_managed_proxy_worker(db,mid,&agent,&call.root,&call.operation,analyzer_idle)?;
        let direct:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM proxy_access_epoch WHERE message_id=?1)",[mid],|r|r.get(0)).map_err(err)?;
        if !direct && (!cfg!(test)||analyzer_idle){return Err("ACCESS_DENIED: missing operation admission".into());}
        if direct {let epoch=Self::proxy_operation_epoch(db,&agent,&call.root,&call.operation)?;Self::check_proxy_epoch(db,mid,epoch)?;if Self::proxy_current_root(db,&agent).ok().as_deref()!=Some(Path::new(&call.root)){return Err("ACCESS_DENIED: authorized working directory changed".into());}}
        if audit{Self::audit(&db,&agent,"tool.admitted",Some(mid),Some(Self::inbox_state(&db,&agent)?.inbox_revision),if call.operation.read_only(){"read_only"}else{"mutation"})?;}
        Ok((agent,session,call))
    }
    /// Check all durable authorization facts and return a non-secret identity
    /// for the *current* lease. Callers must compare it to their cached digest
    /// even while idle, including after runtime-token rotation/reentry.
    pub(super) fn lsp_lease_key(&self,mid:i64)->Result<String>{
        let db=self.0.lock().unwrap();
        let (chat,session,call)=self.check_proxy_worker_fence(&db,mid,true,false)?;
        let (run,assignment,task,runtime,revision,epoch,profile):(String,String,i64,String,i64,i64,String)=db.query_row(
            "SELECT o.run_id,o.assignment_id,t.owner_message_id,r.runtime_hash,s.revision,e.epoch,h.profile_id
             FROM pool_message_origin o JOIN pool_proxy_owner_tasks t ON t.operation_id=o.message_id
             JOIN pool_runs r ON r.id=o.run_id JOIN proxy_steering s ON s.message_id=o.message_id
             JOIN proxy_access_epoch e ON e.message_id=o.message_id JOIN pool_host_profiles h ON h.chat=?2
             WHERE o.message_id=?1 AND o.source='managed_proxy' AND r.phase='connected' AND r.runtime_hash IS NOT NULL",
            params![mid,chat],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))).optional().map_err(err)?.ok_or("Analyzer lease provenance unavailable")?;
        let Operation::Coding{tool:crate::coding::Tool::Lsp{server,project:Some(project),..}}=&call.operation else {
            return Err("LSP lease lacks its exact admitted project and server".into());
        };
        let material=json(&("agent-chat/lsp-lease/v2",chat,session,call.root,project,server,run,assignment,task,runtime,revision,epoch,profile))?;
        Ok(approval::b64(&approval::hash(material.as_bytes())))
    }
    pub(super) fn dap_lease_key(&self,mid:i64)->Result<String>{
        let db=self.0.lock().unwrap();
        let (chat,session,call)=self.check_proxy_worker_fence(&db,mid,true,false)?;
        let (run,assignment,task,runtime,revision,epoch,profile):(String,String,i64,String,i64,i64,String)=db.query_row(
            "SELECT o.run_id,o.assignment_id,t.owner_message_id,r.runtime_hash,s.revision,e.epoch,h.profile_id
             FROM pool_message_origin o JOIN pool_proxy_owner_tasks t ON t.operation_id=o.message_id
             JOIN pool_runs r ON r.id=o.run_id JOIN proxy_steering s ON s.message_id=o.message_id
             JOIN proxy_access_epoch e ON e.message_id=o.message_id JOIN pool_host_profiles h ON h.chat=?2
             WHERE o.message_id=?1 AND o.source='managed_proxy' AND r.phase='connected' AND r.runtime_hash IS NOT NULL",
            params![mid,chat],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))).optional().map_err(err)?.ok_or("DAP lease provenance unavailable")?;
        let Operation::Coding{tool:crate::coding::Tool::Dap{project:Some(project),..}}=&call.operation else {
            return Err("DAP lease lacks its exact admitted project".into());
        };
        // An explicitly assigned worker may remain connected/assigned after
        // final settlement. A paused debugger belongs to the task, not that
        // lingering seat. Do not retain or spawn it for an already finished
        // owner instruction, even when assignment_released=false.
        let finished:Option<i64>=db.query_row("SELECT finished_through FROM pool_worker_idle WHERE run_id=?1",[&run],|r|r.get(0)).optional().map_err(err)?.flatten();
        if finished.is_some_and(|through|through>=task){return Err("STEERING_REQUIRED: DAP owner task is already finished".into());}
        let material=json(&("agent-chat/dap-lease/v1",chat,session,call.root,project,run,assignment,task,runtime,revision,epoch,profile))?;
        Ok(approval::b64(&approval::hash(material.as_bytes())))
    }
    #[cfg(all(test,windows))]
    pub(crate) fn fixture_dap_active_count(&self)->usize{self.3.dap.active_count()}
    #[cfg(all(test,windows))]
    pub(crate) fn fixture_dap_confirmed_stops(&self)->usize{self.3.dap.confirmed_stops()}
    fn publish_local_tool(&self,mid:i64,progress:crate::local_tool::Progress)->Result<()> {
        let mut conn=self.0.lock().unwrap();let db=conn.transaction().map_err(err)?;
        let raw:Option<String>=db.query_row("SELECT m.text FROM messages m JOIN proxy_calls p ON p.message_id=m.id WHERE m.id=?1 AND p.status='running'",[mid],|r|r.get(0)).optional().map_err(err)?;
        let Some(raw)=raw else{return Ok(())};let mut call:Call=from_json(&raw)?;
        call.stdout=progress.stdout;call.stderr=progress.stderr;call.elapsed_ms=Some(progress.elapsed_ms);if call.operation.captures_process_output(){call.diagnostics=crate::compiler_diagnostics::parse(call.stdout.as_bytes());}
        Self::set_proxy(&db,mid,&call)?;db.commit().map_err(err)?;drop(conn);self.2.notify_waiters();Ok(())
    }
    fn finish_local_tool(&self,mid:i64,call:&mut Call,output:Option<&crate::local_tool::CapturedOutput>)->Result<()> {
        self.finish_local_tool_with_audit(mid,call,output,None)
    }
    fn finish_local_tool_with_audit(&self,mid:i64,call:&mut Call,output:Option<&crate::local_tool::CapturedOutput>,changes:Option<&crate::change_capture::ObservedChanges>)->Result<()>{let mut conn=self.0.lock().unwrap();let db=conn.transaction().map_err(err)?;let current:Option<String>=db.query_row("SELECT m.text FROM messages m JOIN proxy_calls p ON p.message_id=m.id WHERE m.id=?1 AND p.status='running'",[mid],|r|r.get(0)).optional().map_err(err)?;if let Some(raw)=current{call.cancel_requested=from_json::<Call>(&raw)?.cancel_requested;if let Some(output)=output {
        call.diagnostics=crate::compiler_diagnostics::parse(&output.stdout.bytes);
        call.output=Some(Self::persist_output(&db,mid,output)?);
    }if matches!(call.operation,Operation::Coding{tool:crate::coding::Tool::ExecCommand{..}}){
        if let Some(runtime)=self.3.active_processes.lock().unwrap().get(&mid).cloned(){
            Self::record_process_settlement(&db,mid,runtime.observe())?;
            if output.is_some(){
                let chat:String=db.query_row("SELECT agent FROM messages WHERE id=?1",[mid],|r|r.get(0)).map_err(err)?;
                Self::persist_process_tail(&db,mid,&chat,&runtime)?;
            }
        }
    }Self::set_proxy(&db,mid,call)?;if let Some(changes)=changes{Self::try_save_command_changes(&db,mid,changes);}Self::finish_managed_proxy(&db,mid,&call.status)?;Self::checkpoint_notice(&db,mid)?;}db.commit().map_err(err)?;self.2.notify_waiters();Ok(())}
    pub(super) fn invalidate_steered_mutations(db:&Connection,agent:&str)->Result<()> {
        let rows={let mut q=db.prepare("SELECT m.id,m.text FROM messages m JOIN proxy_calls p ON m.id=p.message_id WHERE p.status IN ('pending','queued') AND m.agent=?1").map_err(err)?;q.query_map([agent],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?};
        for (mid,raw) in rows {let mut call:Call=from_json(&raw)?;if !call.operation.read_only(){call.status="expired".into();call.stderr="STEERING_REQUIRED: inbox changed; process the new instructions and issue a fresh request".into();Self::set_proxy(db,mid,&call)?;}}
        Ok(())
    }
    #[cfg(any(feature="desktop",test))]
    pub(super) fn expire_queued_managed_host_operations(db:&Connection,chat:&str,reason:&str)->Result<()> {
        let rows={
            let mut q=db.prepare("SELECT p.message_id,m.text FROM proxy_calls p JOIN messages m ON m.id=p.message_id
              JOIN pool_message_origin o ON o.message_id=m.id AND o.source='managed_proxy'
              WHERE m.agent=?1 AND m.role='tool' AND p.status IN ('pending','queued')").map_err(err)?;
            q.query_map([chat],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?)))
                .map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?
        };
        for (mid,raw) in rows {
            // Do not run json_extract over mixed conversation rows: SQLite
            // may reorder predicates before the tool-ledger join. An invalid
            // legacy record must not stop the owner revoking server authority.
            let Ok(mut call)=from_json::<Call>(&raw) else {continue};
            if !matches!(call.operation,Operation::Coding{tool:crate::coding::Tool::ExecCommand{..}|crate::coding::Tool::Mcp{..}|crate::coding::Tool::Lsp{..}|crate::coding::Tool::Dap{..}}) {continue}
            call.status="expired".into();
            call.stderr=reason.into();
            Self::set_proxy(db,mid,&call)?;
            Self::finish_managed_proxy(db,mid,&call.status)?;
        }
        Ok(())
    }
    pub(super) fn revoke_proxy(db:&Connection,agent:&str)->Result<()>{let rows={let mut q=db.prepare("SELECT m.id,m.text FROM messages m JOIN proxy_calls p ON m.id=p.message_id WHERE p.status IN ('pending','queued') AND m.agent=?1").map_err(err)?;q.query_map([agent],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?};for (id,raw) in rows{let mut call:Call=from_json(&raw)?;call.status="expired".into();Self::set_proxy(db,id,&call)?;}Ok(())}
    fn expire_proxy_rows(db:&Connection)->Result<()> {let rows={let mut q=db.prepare("SELECT m.id,m.text FROM messages m JOIN proxy_calls p ON p.message_id=m.id WHERE p.status IN ('pending','queued') AND p.expires<=?1").map_err(err)?;q.query_map([approval::now() as i64],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?};for (id,raw) in rows{let mut call:Call=from_json(&raw)?;let queued=call.status=="queued";call.status="expired".into();if queued{call.stderr="Queued operation deadline or managed lease expired before reservation; no process was started. Submit a fresh authorized request if still needed.".into();Self::record_process_queue_reason(db,id,"queue_deadline_expired")?;}Self::set_proxy(db,id,&call)?;Self::finish_managed_proxy(db,id,&call.status)?;}Ok(())}
    pub(super) fn expire_proxy(db:&Connection)->Result<()> {let expired:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM proxy_calls WHERE status IN ('pending','queued') AND expires<=?1)",[approval::now() as i64],|r|r.get(0)).map_err(err)?;if expired{let tx=db.unchecked_transaction().map_err(err)?;Self::expire_proxy_rows(&tx)?;tx.commit().map_err(err)?;}Ok(())}
    pub(super) fn reset_proxy(db:&Connection)->Result<()>{db.execute_batch("CREATE TABLE IF NOT EXISTS proxy_calls(message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,session_id TEXT NOT NULL,status TEXT NOT NULL,expires INTEGER NOT NULL);").map_err(err)?;let tx=db.unchecked_transaction().map_err(err)?;let rows={let mut q=tx.prepare("SELECT m.id,m.text FROM messages m JOIN proxy_calls p ON m.id=p.message_id WHERE p.status IN ('pending','queued','running')").map_err(err)?;q.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?};for (id,raw) in rows{let mut call:Call=from_json(&raw)?;call.status=if call.status=="running"{"unknown"}else{"expired"}.into();Self::set_proxy(&tx,id,&call)?;}tx.commit().map_err(err)?;Ok(())}
}

#[cfg(test)]
#[test]
fn production_read_admission_uses_independent_contexts_on_same_root(){
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("agent-chat-fair-read-{}",Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("x"),b"fixture").unwrap();
    let hot=s.connect("hot-fixture","Hot",None).unwrap();
    let cold=s.connect("cold-fixture","Cold",None).unwrap();
    for chat in [&hot,&cold]{
        s.set_project_root(&chat.agent_id,Some(&root)).unwrap();
        s.set_execution_access(&chat.agent_id,"read").unwrap();
    }
    let n=proxy_admission::read_capacity();
    let gate=s.fixture_hold_proxy_workers(n);
    let read=||Operation::ReadFile{path:"x".into()};
    let hot_calls=(0..n+1).map(|i|s.request_local_tool(&hot.agent_id,&hot.session_token,
        &format!("fair-hot-{i}"),read()).unwrap()).collect::<Vec<_>>();
    assert!(n>4);
    assert!(hot_calls[..n].iter().all(|(_,c)|c.status=="running"));
    let overflow=hot_calls[n].0;
    assert_eq!(hot_calls[n].1.status,"queued");
    let deadline=Instant::now()+std::time::Duration::from_secs(6);
    while gate.entered_count()<n {assert!(Instant::now()<deadline);std::thread::sleep(std::time::Duration::from_millis(5));}
    let (fresh,call)=s.request_local_tool(&cold.agent_id,&cold.session_token,"fair-cold",read()).unwrap();
    // The other execution context owns its own full read allowance, even on
    // exactly the same project; it does not borrow from the hot route.
    assert_eq!(call.status,"running");
    let until=Instant::now()+std::time::Duration::from_secs(6);
    loop{
        let state=s.local_tool_result(&cold.agent_id,&cold.session_token,fresh).unwrap();
        if !state.in_flight(){assert_eq!(state.stdout,"fixture","{state:?}");break;}
        assert!(Instant::now()<until,"Independent context was blocked by saturated hot read permits");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(s.local_tool_result(&hot.agent_id,&hot.session_token,overflow).unwrap().status,"queued");
    gate.release();
    let until=Instant::now()+std::time::Duration::from_secs(6);
    while hot_calls.iter().any(|(mid,_)|s.local_tool_result(&hot.agent_id,&hot.session_token,*mid).unwrap().in_flight()){
        assert!(Instant::now()<until);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    std::fs::remove_file(root.join("x")).unwrap();
    std::fs::remove_dir(&root).unwrap();
}

#[cfg(test)]mod tests{use super::*;
#[test]fn worker_rechecks_revision_after_approval(){let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();let a=s.connect("a","A",None).unwrap();let t=&a.session_token;let (mid,mut call)=s.request_local_tool_at("a",t,"before",Operation::GitStatus,"/unused".into()).unwrap();{let db=s.0.lock().unwrap();call.status="running".into();Store::set_proxy(&db,mid,&call).unwrap();}assert!(s.admit_proxy_worker(mid).is_ok());s.send_user("a","steer before start").unwrap();assert!(s.admit_proxy_worker(mid).unwrap_err().starts_with("STEERING_REQUIRED"));s.inbox_page("a",t,None,32,None,true).unwrap();s.ack_inbox("a",t,1).unwrap();assert!(s.admit_proxy_worker(mid).is_err());}

#[test]fn request_is_authenticated_idempotent_and_locally_decided(){let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();let a=s.connect("a","A",None).unwrap();let b=s.connect("b","B",None).unwrap();let root="/test-project".to_owned();let (mid,c)=s.request_local_tool_at("a",&a.session_token,"req",Operation::GitStatus,root.clone()).unwrap();assert_eq!(c.status,"pending");assert_eq!(s.request_local_tool_at("a",&a.session_token,"req",Operation::GitStatus,root.clone()).unwrap().0,mid);assert!(s.request_local_tool_at("a",&a.session_token,"req",Operation::GitFetchOrigin,root.clone()).is_err());assert!(s.local_tool_result("b",&b.session_token,mid).is_err());assert!(s.local_tool_result("a",&b.session_token,mid).is_err());assert_eq!(s.history("a").unwrap()[0].role,"tool");assert!(s.pull("a",&a.session_token,0).unwrap().is_none());s.decide_local_tool(mid,false).unwrap();assert_eq!(s.local_tool_result("a",&a.session_token,mid).unwrap().status,"denied");assert!(s.decide_local_tool(mid,true).is_err());let (mid,_)=s.request_local_tool_at("a",&a.session_token,"next",Operation::GitStatus,root).unwrap();s.disconnect("a",&a.session_token).unwrap();assert!(s.decide_local_tool(mid,true).is_err());assert_eq!(serde_json::from_str::<Call>(&s.history("a").unwrap()[1].text).unwrap().status,"expired");}
#[test]fn expired_and_interrupted_calls_are_not_replayed(){let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();let a=s.connect("a","A",None).unwrap();let (mid,_)=s.request_local_tool_at("a",&a.session_token,"req",Operation::GitStatus,"/test-project".into()).unwrap();{let db=s.0.lock().unwrap();db.execute("UPDATE proxy_calls SET expires=0 WHERE message_id=?1",[mid]).unwrap();}assert_eq!(serde_json::from_str::<Call>(&s.history("a").unwrap()[0].text).unwrap().status,"expired");assert!(s.decide_local_tool(mid,true).is_err());let (mid,mut call)=s.request_local_tool_at("a",&a.session_token,"next",Operation::GitStatus,"/test-project".into()).unwrap();{let db=s.0.lock().unwrap();call.status="running".into();Store::set_proxy(&db,mid,&call).unwrap();Store::reset_proxy(&db).unwrap();}assert_eq!(s.local_tool_result("a",&a.session_token,mid).unwrap().status,"unknown");assert!(s.decide_local_tool(mid,true).is_err());}
}

#[cfg(test)]
#[test]
fn progress_updates_existing_record_and_never_resurrects_finished_call(){
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
    let a=s.connect("a","A",None).unwrap();let b=s.connect("b","B",None).unwrap();
    let (mid,mut call)=s.request_local_tool_at("a",&a.session_token,"req",Operation::GitStatus,"/test-project".into()).unwrap();
    call.status="running".into();Store::set_proxy(&s.0.lock().unwrap(),mid,&call).unwrap();
    let update=crate::local_tool::Progress{stdout:"partial".into(),stderr:"diagnostic".into(),elapsed_ms:250};
    s.publish_local_tool(mid,update.clone()).unwrap();
    let live=s.local_tool_result("a",&a.session_token,mid).unwrap();assert_eq!(live.status,"running");assert_eq!(live.stdout,"partial");assert_eq!(live.elapsed_ms,Some(250));
    assert!(s.local_tool_result("b",&b.session_token,mid).is_err());assert_eq!(s.history("a").unwrap().len(),1);
    call.status="succeeded".into();call.stdout="final".into();call.elapsed_ms=Some(500);s.finish_local_tool(mid,&mut call,None).unwrap();
    s.publish_local_tool(mid,update).unwrap();assert_eq!(s.local_tool_result("a",&a.session_token,mid).unwrap(),call);
}

#[cfg(test)]
#[test]
fn desktop_history_keeps_large_batches_and_only_materializes_open_output() {
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
    let a=s.connect("a","A",None).unwrap();
    let b=s.connect("b","B",None).unwrap();
    let before=s.send_agent("a",&a.session_token,"before","before").unwrap();
    let mut mids=Vec::new();
    for i in 0..250 {
        let (mid,mut call)=s.request_local_tool_at("a",&a.session_token,&format!("tool-{i}"),Operation::GitStatus,"/test-project".into()).unwrap();
        call.status="succeeded".into();call.stdout=format!("output {i}");call.stderr="diagnostic".into();call.exit_code=Some(0);
        {let db=s.0.lock().unwrap();Store::set_proxy(&db,mid,&call).unwrap();}
        mids.push(mid);
    }
    let after=s.send_agent("a",&a.session_token,"after","after").unwrap();
    let (history,truncated)=s.timeline_history("a",&[mids[10]]).unwrap();
    assert!(!truncated);assert_eq!(history.len(),252);assert_eq!(history.first().unwrap().id,before);assert_eq!(history.last().unwrap().id,after);
    for (i,record) in history.iter().filter(|m|m.role=="tool").enumerate() {
        let call:Call=serde_json::from_str(&record.text).unwrap();
        if i==10 {assert_eq!(call.stdout,"output 10");assert_eq!(call.stderr,"diagnostic");}
        else {assert!(call.stdout.is_empty()&&call.stderr.is_empty());}
    }
    assert_eq!(s.local_tool_result("a",&a.session_token,mids[0]).unwrap().stdout,"output 0");
    assert!(s.timeline_history("b",&mids).unwrap().0.is_empty());
    assert!(s.local_tool_result("b",&b.session_token,mids[10]).is_err());
}

#[cfg(test)]
#[test]
fn recorded_outcome_is_idempotent_through_steering_and_reconnect() {
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
    let a=s.connect("a","A",None).unwrap();let b=s.connect("b","B",None).unwrap();
    let op=Operation::GitStatus;let root="/fixture".to_owned();
    let (mid,mut call)=s.request_local_tool_at("a",&a.session_token,"stable",op.clone(),root.clone()).unwrap();
    call.status="running".into();Store::set_proxy(&s.0.lock().unwrap(),mid,&call).unwrap();
    call.status="succeeded".into();call.exit_code=Some(0);call.stdout="recorded".into();
    s.finish_local_tool(mid,&mut call,None).unwrap();
    s.send_user("a","new instruction").unwrap();
    assert_eq!(s.request_local_tool_at("a",&a.session_token,"stable",op.clone(),root.clone()).unwrap(),(mid,call.clone()));
    assert!(s.request_local_tool_at("a",&a.session_token,"fresh",op.clone(),root.clone()).is_err());
    let resumed=s.connect("a","A",Some(&a.resume_token)).unwrap();
    assert!(s.local_tool_result("a",&a.session_token,mid).is_err());
    assert_eq!(s.local_tool_result("a",&resumed.session_token,mid).unwrap(),call);
    assert_eq!(s.request_local_tool_at("a",&resumed.session_token,"stable",op,root).unwrap().0,mid);
    assert!(s.local_tool_result("b",&b.session_token,mid).is_err());
    assert_eq!(s.0.lock().unwrap().query_row("SELECT count(*) FROM proxy_calls",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    assert!(s.decide_local_tool(mid,true).is_err());
}

#[cfg(test)]
#[test]
fn raw_output_paging_exact_import_isolation_and_restart() {
    use crate::local_tool::{CapturedOutput,CapturedStream};
    use base64::Engine;
    let path=std::env::temp_dir().join(format!("ac-output-{}.sqlite3",Uuid::new_v4()));
    let s=Store::open_with_desktop(&path,true).unwrap();let a=s.connect("a","A",None).unwrap();let b=s.connect("b","B",None).unwrap();
    let (mid,mut call)=s.request_local_tool_at("a",&a.session_token,"raw",Operation::Terminal{backend:crate::terminal::Backend::Sh,command:"fixture".into(),timeout_seconds:5},"/fixture".into()).unwrap();
    call.status="running".into();Store::set_proxy(&s.0.lock().unwrap(),mid,&call).unwrap();
    let raw=format!("diff --git a/a b/a\nnew file mode 100644\n--- /dev/null\n+++ b/a\n@@ -0,0 +1,10000 @@\n{}","+abcdefghij αβ\n".repeat(10000));
    let binary=vec![0,255,1,128,65];
    let capture=CapturedOutput{stdout:CapturedStream{bytes:raw.as_bytes().to_vec(),observed:raw.len() as u64,limitation:None},stderr:CapturedStream{bytes:binary.clone(),observed:binary.len() as u64,limitation:None}};
    call.status="succeeded".into();call.exit_code=Some(0);call.stdout="preview\n[output truncated]".into();
    s.finish_local_tool(mid,&mut call,Some(&capture)).unwrap();
    assert!(call.output.as_ref().unwrap().stdout.complete);
    assert_eq!(s.terminal_review_source("a",&a.session_token,mid).unwrap().0,raw);
    let mut recovered=Vec::new();let mut offset=0;
    loop {let page=s.read_local_tool_output("a",&a.session_token,mid,"stdout",offset,4097).unwrap();let data=page["data"].as_str().unwrap();match page["encoding"].as_str().unwrap(){"utf8"=>recovered.extend_from_slice(data.as_bytes()),"base64"=>recovered.extend(base64::engine::general_purpose::STANDARD.decode(data).unwrap()),_=>panic!()};let next=page["next_offset"].as_u64().unwrap() as usize;if page["has_more"]==false{break;}assert!(next>offset);offset=next;}
    assert_eq!(recovered,raw.as_bytes());
    let page=s.read_local_tool_output("a",&a.session_token,mid,"stderr",0,5).unwrap();assert_eq!(page["encoding"],"base64");assert_eq!(base64::engine::general_purpose::STANDARD.decode(page["data"].as_str().unwrap()).unwrap(),binary);
    assert!(s.read_local_tool_output("a",&a.session_token,mid,"stdout",raw.len()+1,1).is_err());
    let eof=s.read_local_tool_output("a",&a.session_token,mid,"stdout",raw.len(),1).unwrap();assert_eq!(eof["data"],"");assert_eq!(eof["has_more"],false);
    assert!(s.read_local_tool_output("b",&b.session_token,mid,"stdout",0,1).is_err());assert!(s.read_local_tool_output("a",&b.session_token,mid,"stdout",0,1).is_err());
    drop(s);let s=Store::open(&path).unwrap();let resumed=s.connect("a","A",Some(&a.resume_token)).unwrap();
    assert_eq!(s.read_local_tool_output("a",&resumed.session_token,mid,"stdout",0,32).unwrap()["data"],&raw[..32]);
    assert!(s.terminal_review_source("a",&resumed.session_token,mid).is_err()); // import provenance remains original session
    assert_eq!(s.local_tool_result("a",&resumed.session_token,mid).unwrap(),call);
    s.delete_chat("a").unwrap();assert_eq!(s.0.lock().unwrap().query_row("SELECT count(*) FROM proxy_output",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    drop(s);let _=std::fs::remove_file(path);
}

#[cfg(all(test,feature="desktop"))]
impl Store{
    pub(crate) fn fixture_mixed_process_output(&self,agent:&str,token:&str)->(i64,String,Vec<u8>){
        use crate::local_tool::{CapturedOutput,CapturedStream};
        let (raw,expected)=crate::output_text::test_mixed_capture();
        let (mid,mut call)=self.request_local_tool_at(agent,token,"mixed-output",Operation::Terminal{backend:crate::terminal::Backend::PowerShell,command:"mixed capture fixture".into(),timeout_seconds:5},"/fixture".into()).unwrap();
        call.status="running".into();Self::set_proxy(&self.0.lock().unwrap(),mid,&call).unwrap();
        call.status="failed".into();call.exit_code=Some(101);call.stdout="fixture output".into();call.stderr="historical preview".into();
        let out=CapturedOutput{stdout:CapturedStream{bytes:b"fixture output".to_vec(),observed:14,limitation:None},stderr:CapturedStream{bytes:raw.clone(),observed:raw.len() as u64,limitation:None}};
        self.finish_local_tool(mid,&mut call,Some(&out)).unwrap();(mid,expected,raw)
    }
}

#[cfg(test)]
#[test]
fn output_quota_does_not_replace_actual_outcome_and_incomplete_diff_is_rejected() {
    use crate::local_tool::{CapturedOutput,CapturedStream};
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();let a=s.connect("a","A",None).unwrap();
    let cap=CapturedOutput{stdout:CapturedStream{bytes:vec![b'a';crate::local_tool::MAX_STREAM_BYTES],observed:crate::local_tool::MAX_STREAM_BYTES as u64+1,limitation:Some("capture_limit")},stderr:CapturedStream{bytes:vec![b'b';crate::local_tool::MAX_STREAM_BYTES],observed:crate::local_tool::MAX_STREAM_BYTES as u64,limitation:None}};
    for i in 0..17 {
        let (mid,mut call)=s.request_local_tool_at("a",&a.session_token,&format!("quota-{i}"),Operation::Terminal{backend:crate::terminal::Backend::Sh,command:"fixture".into(),timeout_seconds:5},"/fixture".into()).unwrap();
        call.status="running".into();Store::set_proxy(&s.0.lock().unwrap(),mid,&call).unwrap();call.status="succeeded".into();call.exit_code=Some(0);
        s.finish_local_tool(mid,&mut call,Some(&cap)).unwrap();assert_eq!(call.status,"succeeded");assert_eq!(call.exit_code,Some(0));
        let summary=call.output.as_ref().unwrap();assert!(!summary.stdout.complete);assert!(s.terminal_review_source("a",&a.session_token,mid).is_err());
        if i==16{assert_eq!(summary.stdout.limitation.as_deref(),Some("chat_storage_quota"));assert!(s.read_local_tool_output("a",&a.session_token,mid,"stdout",0,1).is_err());}
        else{assert_eq!(summary.stdout.limitation.as_deref(),Some("capture_limit"));assert!(s.read_local_tool_output("a",&a.session_token,mid,"stdout",0,1).is_ok());}
    }
}

#[cfg(all(test,unix))]
#[test]
fn cancellation_is_session_scoped_and_reservation_survives_until_settlement(){
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
    let a=s.connect("a","A",None).unwrap();let b=s.connect("b","B",None).unwrap();
    let (mid,mut call)=s.request_local_tool_at("a",&a.session_token,"stop",Operation::GitStatus,"/unused".into()).unwrap();
    call.status="running".into();Store::set_proxy(&s.0.lock().unwrap(),mid,&call).unwrap();
    let token=Arc::new(crate::local_tool::ProcessRuntime::new(false));s.3.active_processes.lock().unwrap().insert(mid,token.clone());
    assert!(s.cancel_local_tool("b",&b.session_token,mid).is_err());assert!(!token.cancel.load(Ordering::Acquire));
    s.send_user("a","Stop this operation").unwrap();
    let requested=s.cancel_local_tool("a",&a.session_token,mid).unwrap();assert_eq!(requested.status,"running");assert!(requested.cancel_requested);assert!(token.cancel.load(Ordering::Acquire));
    assert_eq!(s.cancel_local_tool("a",&a.session_token,mid).unwrap(),requested);
    assert_eq!(s.admit_proxy_worker(mid).unwrap_err(),"CANCELLED_BEFORE_START");
    assert_eq!(s.observation("a",&a.session_token).unwrap().active_local_operations,1);
    s.publish_local_tool(mid,crate::local_tool::Progress{stdout:"partial".into(),stderr:"".into(),elapsed_ms:3}).unwrap();
    assert!(s.local_tool_result("a",&a.session_token,mid).unwrap().cancel_requested);
    let resumed=s.connect("a","A",Some(&a.resume_token)).unwrap();
    assert!(s.cancel_local_tool("a",&resumed.session_token,mid).is_err());
    assert!(s.cancel_local_tool_owner(mid).unwrap().cancel_requested);
    // Settlement preserves a real normal exit even when cancellation raced it.
    call.status="succeeded".into();call.exit_code=Some(0);s.finish_local_tool(mid,&mut call,None).unwrap();
    let done=s.local_tool_result("a",&resumed.session_token,mid).unwrap();assert_eq!(done.status,"succeeded");assert_eq!(done.exit_code,Some(0));assert!(done.cancel_requested);
    assert_eq!(s.observation("a",&resumed.session_token).unwrap().active_local_operations,0);
}

#[cfg(test)]
#[test]
fn live_output_scope_and_transition_to_immutable_capture(){
    use crate::local_tool::{CapturedOutput,CapturedStream,ProcessRuntime};
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
    let a=s.connect("a","A",None).unwrap();let b=s.connect("b","B",None).unwrap();
    let (mid,mut call)=s.request_local_tool_at("a",&a.session_token,"raw-live",Operation::GitStatus,"/fixture".into()).unwrap();
    let pending=s.read_local_tool_output("a",&a.session_token,mid,"stdout",0,1024).unwrap();
    assert_eq!(pending["capture"]["limitation"],"capture_not_started");assert_eq!(pending["finished"],false);assert_eq!(pending["next_offset"],0);
    assert!(s.read_local_tool_output("b",&b.session_token,mid,"stdout",0,1).is_err());
    assert!(s.read_local_tool_output("a",&b.session_token,mid,"stdout",0,1).is_err());
    assert!(s.read_local_tool_output("a",&a.session_token,mid,"stdout",1,1).is_err());
    call.status="running".into();Store::set_proxy(&s.0.lock().unwrap(),mid,&call).unwrap();
    let runtime=Arc::new(ProcessRuntime::default());s.3.active_processes.lock().unwrap().insert(mid,runtime);
    let running=s.read_local_tool_output("a",&a.session_token,mid,"stdout",0,1).unwrap();
    assert_eq!(running["live"],true);assert_eq!(running["capture"]["sha256"],serde_json::Value::Null);assert_eq!(running["capture"]["complete"],false);
    assert!(s.terminal_review_source("a",&a.session_token,mid).is_err());
    let resumed=s.connect("a","A",Some(&a.resume_token)).unwrap();
    assert!(s.read_local_tool_output("a",&a.session_token,mid,"stdout",0,1).is_err());
    assert_eq!(s.read_local_tool_output("a",&resumed.session_token,mid,"stdout",0,1).unwrap()["live"],true);
    let output=CapturedOutput{stdout:CapturedStream{bytes:b"done".to_vec(),observed:4,limitation:None},stderr:CapturedStream{bytes:vec![],observed:0,limitation:None}};
    call.status="succeeded".into();call.exit_code=Some(0);s.finish_local_tool(mid,&mut call,Some(&output)).unwrap();
    // Ledger is authoritative even in the interval before live handle cleanup.
    let done=s.read_local_tool_output("a",&resumed.session_token,mid,"stdout",0,1024).unwrap();
    assert_eq!(done["live"],false);assert_eq!(done["finished"],true);assert_eq!(done["data"],"done");assert_eq!(done["capture"]["complete"],true);assert!(done["capture"]["sha256"].is_string());
}



#[cfg(windows)]
impl Store {
    /// Internal owner-only transition after local provisioning of a registered
    /// AppContainer for the managed default workspace. No public MCP setter.
    pub(crate) fn bind_provisioned_appcontainer(&self,chat:&str,expected_profile:&str,sid:&str,root:&Path)->Result<()> {
        self.require_pool_owner()?;
        self.require_app_running()?;
        if !sid.starts_with("S-1-15-2-") || sid.len()>192 || !sid.bytes().all(|b|b.is_ascii_digit()||b==b'-'||b==b'S'){
            return Err("Invalid provisioned AppContainer identity".into());
        }
        crate::managed_path::validate_default_workspace(root)?;
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction().map_err(err)?;
        let profile=tx.query_row("SELECT root FROM pool_host_profiles WHERE chat=?1 AND profile_id=?2 AND source='default_workspace'",
            params![chat,expected_profile],|r|r.get::<_,String>(0)).optional().map_err(err)?.ok_or("Local command profile changed")?;
        let default=tx.query_row("SELECT root FROM temp.pool_default_workspace WHERE singleton=1",[],|r|r.get::<_,String>(0)).map_err(err)?;
        if profile!=default || Some(default.as_str())!=root.to_str(){
            return Err("Restricted profile requires the exact installed default workspace".into());
        }
        tx.execute("INSERT INTO pool_host_appcontainer(chat,profile_id,root,sid) VALUES(?1,?2,?3,?4)
            ON CONFLICT(chat) DO UPDATE SET profile_id=excluded.profile_id,root=excluded.root,sid=excluded.sid",
            params![chat,expected_profile,default,sid]).map_err(err)?;
        Self::advance_managed_execution_epoch(&tx,chat)?;
        Self::expire_queued_managed_host_operations(&tx,chat,"Owner selected a restricted Windows profile")?;
        Self::audit(&tx,chat,"managed_host.restricted_profile_bound",None,None,"default_workspace")?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }
}
