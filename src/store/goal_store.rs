//! Durable goal coordination metadata. Never dispatches a host or authorizes an effect.
use super::*;
use serde::{Deserialize,Serialize};
use serde_json::{json as j,Value};
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct GoalTask {
    pub id:String,pub stage:String,pub title:String,pub criterion:String,pub worker_chat:String,
    #[serde(default)] pub depends:Vec<String>,#[serde(default)] pub fallback_for:Option<String>,
    #[serde(default)] pub parent:Option<String>,
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub(crate) struct TaskProgress {
    pub state:String,pub assignment:Option<String>,pub run:Option<String>,pub owner_message:Option<i64>,pub final_message:Option<i64>,#[serde(default,skip_serializing_if="Option::is_none")] pub operation_receipt:Option<i64>,pub evidence:Option<String>,pub started:Option<u64>,pub ended:Option<u64>, #[serde(default)] pub claim_after:i64,
}
impl Default for TaskProgress {fn default()->Self{Self{state:"waiting".into(),assignment:None,run:None,owner_message:None,final_message:None,operation_receipt:None,evidence:None,started:None,ended:None,claim_after:0}}}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub(crate) struct GoalBoard {pub id:String,pub objective:String,pub revision:i64,pub state:String,pub tasks:Vec<GoalTask>,pub progress:std::collections::BTreeMap<String,TaskProgress>,pub updated:u64,pub approved_revision:Option<i64>,#[serde(default)] pub created_by:Option<String>,#[serde(default)] pub resume_request:Option<GoalResume>}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub(crate) struct GoalResume{pub id:String,pub requested_at:u64,pub state:String,pub logical_turn_id:Option<i64>}
fn valid_text(v:&str,max:usize)->bool{!v.trim().is_empty()&&v.len()<=max&&!v.contains('\0')}
impl GoalBoard {
    fn task(&self,id:&str)->Option<&GoalTask>{self.tasks.iter().find(|t|t.id==id)}
    fn state_of(&self,id:&str)->&str{self.progress.get(id).map(|p|p.state.as_str()).unwrap_or("waiting")}
    pub(crate) fn satisfied(&self,id:&str)->bool{self.state_of(id)=="verified"||self.tasks.iter().any(|t|t.fallback_for.as_deref()==Some(id)&&self.state_of(&t.id)=="verified")}
    pub(crate) fn ready(&self,t:&GoalTask)->bool{
        self.state=="active"&&self.state_of(&t.id)=="waiting"&&t.depends.iter().all(|d|self.satisfied(d))&&self.tasks.iter().filter(|x|x.parent.as_deref()==Some(&t.id)).all(|x|self.satisfied(&x.id))&&t.fallback_for.as_ref().is_none_or(|x|matches!(self.state_of(x),"blocked"|"failed")&&!self.satisfied(x)
            &&!self.tasks.iter().any(|other|other.fallback_for.as_ref()==Some(x)&&self.state_of(&other.id)=="active")
            &&!self.tasks.iter().take_while(|other|other.id!=t.id).any(|other|other.fallback_for.as_ref()==Some(x)&&self.state_of(&other.id)=="waiting"&&other.depends.iter().all(|d|self.satisfied(d))))&&t.parent.as_ref().is_none_or(|p|self.state_of(p)=="waiting"&&self.task(p).is_some_and(|parent|parent.depends.iter().all(|d|self.satisfied(d))))
    }
    pub(crate) fn done(&self)->bool{!self.tasks.is_empty()&&self.tasks.iter().filter(|t|t.fallback_for.is_none()).all(|t|self.satisfied(&t.id))}
    fn validate(&self)->Result<()> {
        if self.tasks.is_empty()||self.tasks.len()>256{return Err("Goal requires 1..256 bounded tasks".into());}
        let mut ids=std::collections::BTreeSet::new();
        for t in &self.tasks {if !valid_text(&t.id,64)||!ids.insert(&t.id)||!valid_text(&t.stage,200)||!valid_text(&t.title,500)||!valid_text(&t.criterion,4000)||!valid_text(&t.worker_chat,128){return Err("Invalid or duplicate goal task metadata".into());}}
        for t in &self.tasks {for d in t.depends.iter().chain(t.fallback_for.iter()).chain(t.parent.iter()){if d==&t.id||self.task(d).is_none(){return Err("Invalid goal dependency".into());}}
            if let Some(parent)=&t.parent{let parent=self.task(parent).unwrap();if parent.stage!=t.stage||parent.worker_chat!=t.worker_chat{return Err("Subtask must retain parent stage and worker chat".into());}}
            if let Some(f)=&t.fallback_for{if self.task(f).unwrap().fallback_for.is_some(){return Err("Nested fallback is not supported".into());}}
        }
        // Effective DAG: parent waits for children; fallbacks wait for failed primary.
        let mut sorted=std::collections::BTreeSet::new();
        loop{let n=sorted.len();for t in &self.tasks {if t.depends.iter().chain(t.fallback_for.iter()).all(|d|sorted.contains(d))&&self.tasks.iter().filter(|x|x.parent.as_deref()==Some(&t.id)).all(|x|sorted.contains(&x.id)){sorted.insert(t.id.clone());}}if sorted.len()==n{break;}}
        if sorted.len()!=self.tasks.len(){return Err("Goal dependency cycle".into());}Ok(())
    }
    fn output(&self)->Value{let mut b=serde_json::to_value(self).expect("goal metadata serializable");b["ready"]=j!(self.tasks.iter().filter(|t|self.ready(t)).map(|t|&t.id).collect::<Vec<_>>()); b["acceptance_met"]=j!(self.done());b["stalled"]=j!(self.state=="active"&&!self.done()&&!self.tasks.iter().any(|t|self.ready(t))&&!self.progress.values().any(|p|p.state=="active"));b["execution_authority"]=j!(false);b}
}
impl Store {
    pub(super) fn init_goals(db:&Connection)->Result<()> {db.execute_batch("CREATE TABLE IF NOT EXISTS work_goals(chat TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,payload TEXT NOT NULL); CREATE TABLE IF NOT EXISTS work_goal_archive(goal TEXT PRIMARY KEY,chat TEXT NOT NULL,payload TEXT NOT NULL); CREATE TABLE IF NOT EXISTS work_goal_receipts(goal TEXT NOT NULL,request TEXT NOT NULL,input TEXT NOT NULL,result TEXT NOT NULL,PRIMARY KEY(goal,request));").map_err(err)}
    fn goal_at(db:&Connection,chat:&str)->Result<Option<GoalBoard>>{let p=db.query_row("SELECT payload FROM work_goals WHERE chat=?1",[chat],|r|r.get::<_,String>(0)).optional().map_err(err)?;p.as_deref().map(from_json).transpose()}
    fn save_goal(db:&Connection,chat:&str,g:&GoalBoard)->Result<()> {db.execute("INSERT INTO work_goals(chat,payload) VALUES(?1,?2) ON CONFLICT(chat) DO UPDATE SET payload=excluded.payload",params![chat,json(g)?]).map_err(err)?;Ok(())}
    fn notify_goal(&self){self.3.plan_generation.fetch_add(1,std::sync::atomic::Ordering::AcqRel);self.2.notify_waiters();}
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn local_goal(&self,chat:&str)->Result<Option<GoalBoard>>{Self::goal_at(&self.0.lock().unwrap(),chat)}
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn visible_local_goal(&self,chat:&str)->Result<Option<(String,GoalBoard)>>{
        let db=self.0.lock().unwrap();
        let mut q=db.prepare("SELECT chat,payload FROM work_goals WHERE json_extract(payload,'$.state') IN ('draft','active','paused','stopped') ORDER BY json_extract(payload,'$.updated') DESC LIMIT 2").map_err(err)?;
        let rows=q.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        if rows.len()==1{let (scope,p)=&rows[0];return Ok(Some((scope.clone(),from_json(p)?)));}Ok(Self::goal_at(&db,chat)?.map(|g|(chat.into(),g)))
    }
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn create_local_goal(&self,chat:&str,objective:&str)->Result<()> {
        self.require_pool_owner()?;self.require_app_running()?;if !valid_text(objective,16000){return Err("Goal objective is empty or too large".into());}
        let mut db=self.0.lock().unwrap();let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;if !Self::is_pool_chat(&tx,chat)?{return Err("Choose an existing managed coordinator chat".into());}
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM work_goals WHERE json_extract(payload,'$.state') IN ('draft','active','paused','stopped'))",[],|r|r.get::<_,bool>(0)).map_err(err)?{return Err("Complete or cancel the current organizational goal before creating another".into());}
        if let Some(old)=Self::goal_at(&tx,chat)?{tx.execute("INSERT INTO work_goal_archive(goal,chat,payload) VALUES(?1,?2,?3)",params![old.id,chat,json(&old)?]).map_err(err)?;}
        let g=GoalBoard{id:Uuid::new_v4().to_string(),objective:objective.into(),revision:0,state:"draft".into(),tasks:vec![],progress:Default::default(),updated:crate::approval::now(),approved_revision:None,created_by:Some("owner".into()),resume_request:None};Self::save_goal(&tx,chat,&g)?;tx.commit().map_err(err)?;drop(db);self.notify_goal();Ok(())
    }
    pub(crate) fn managed_goal_create(&self,run:&str,token:&str,assignment:&str,p:&Value)->Result<Value>{
        self.require_app_running()?;let request=p["request_id"].as_str().filter(|x|valid_text(x,128)).ok_or("request_id required")?;let objective=p["objective"].as_str().filter(|x|valid_text(x,16000)).ok_or("Goal objective is empty or too large")?;
        let mut db=self.0.lock().unwrap();let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;let r=super::pool_store::check_runtime(&tx,run,token)?;let a=super::pool_store::check_assignment(&tx,&r,assignment)?;let key=format!("create:{}:{request}",a.chat_id);let input=json(p)?;
        if let Some((old,result))=tx.query_row("SELECT input,result FROM work_goal_receipts WHERE request=?1 ORDER BY rowid DESC LIMIT 1",[&key],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional().map_err(err)?{if old!=input{return Err("Goal creation request_id collision".into());}return from_json(&result);}
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM work_goals WHERE json_extract(payload,'$.state') IN ('draft','active','paused','stopped'))",[],|r|r.get::<_,bool>(0)).map_err(err)?{return Err("An organizational goal already exists; read status or finish/cancel it first".into());}
        if let Some(old)=Self::goal_at(&tx,&a.chat_id)?{tx.execute("INSERT INTO work_goal_archive(goal,chat,payload) VALUES(?1,?2,?3)",params![old.id,a.chat_id,json(&old)?]).map_err(err)?;}
        let mut g=GoalBoard{id:Uuid::new_v4().to_string(),objective:objective.into(),revision:0,state:"draft".into(),tasks:vec![],progress:Default::default(),updated:crate::approval::now(),approved_revision:None,created_by:Some("agent".into()),resume_request:None};
        if let Some(tasks)=p.get("tasks"){g.tasks=serde_json::from_value(tasks.clone()).map_err(|e|e.to_string())?;g.validate()?;if g.tasks.iter().all(|t|t.worker_chat==a.chat_id){g.state="active".into();}}
        let turn=Self::start_agent_pass_in(&tx,&a,run)?;Self::save_goal(&tx,&a.chat_id,&g)?;let mut result=g.output();result["logical_turn_id"]=j!(turn);result["owner_approval_required_for_other_chats"]=j!(g.state=="draft"&&g.tasks.iter().any(|t|t.worker_chat!=a.chat_id));tx.execute("INSERT INTO work_goal_receipts VALUES(?1,?2,?3,?4)",params![g.id,key,input,json(&result)?]).map_err(err)?;tx.commit().map_err(err)?;drop(db);self.bump_agent_pass_generation();self.notify_goal();Ok(result)
    }
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn local_goal_action(&self,chat:&str,goal_id:&str,revision:i64,action:&str)->Result<()> {
        self.require_pool_owner()?;self.require_app_running()?;let db=self.0.lock().unwrap();let mut g=Self::goal_at(&db,chat)?.ok_or("No goal")?;if goal_id!=g.id||revision!=g.revision{return Err("Goal identity or revision changed".into());}
        match (action,g.state.as_str()){("approve","draft")=>{g.validate()?;for t in &g.tasks{if !Self::is_pool_chat(&db,&t.worker_chat)?{return Err("Goal task references an unavailable worker chat".into());}}g.state="active".into();g.approved_revision=Some(revision);},("pause","active")=>g.state="paused".into(),("stop","active"|"paused")=>g.state="stopped".into(),("resume","paused"|"stopped")=>{g.state="active".into();g.resume_request=Some(GoalResume{id:Uuid::new_v4().to_string(),requested_at:crate::approval::now(),state:"requested".into(),logical_turn_id:None});},("request_next","active")=>g.resume_request=Some(GoalResume{id:Uuid::new_v4().to_string(),requested_at:crate::approval::now(),state:"requested".into(),logical_turn_id:None}), ("cancel","active"|"paused"|"stopped"|"draft")=>g.state="cancelled".into(),("finish","active"|"paused"|"stopped") if g.done()=>g.state="done".into(),_=>return Err("Goal action is not available in this state".into())};
        g.revision+=1;g.updated=crate::approval::now();if g.state=="active"&&g.done(){g.state="done".into();}Self::save_goal(&db,chat,&g)?;drop(db);self.notify_goal();Ok(())
    }
    /// Only actual completed receipts bound by admission to an exact owner
    /// instruction and the task's claimed route. A receipt is evidence for
    /// coordinator review, not a proof of the whole criterion or a new grant.
    fn goal_operation_receipts(db:&Connection,aid:&str,run:&str,chat:&str,after:i64)->Result<Vec<(i64,i64)>>{
        let mut q=db.prepare("SELECT pc.message_id,t.owner_message_id FROM proxy_calls pc
            JOIN pool_message_origin o ON o.message_id=pc.message_id
            JOIN messages m ON m.id=pc.message_id
            JOIN pool_proxy_owner_tasks t ON t.operation_id=pc.message_id
            JOIN pool_historical_owner_routes h ON h.message_id=t.owner_message_id AND h.assignment_id=o.assignment_id AND h.run_id=o.run_id
            JOIN agent_receipts a ON a.message_id=t.owner_message_id
            WHERE o.assignment_id=?1 AND o.run_id=?2 AND m.agent=?3 AND m.role='tool' AND pc.status='succeeded'
              AND pc.message_id>?4 AND pc.message_id>t.owner_message_id AND h.source='desktop' AND a.acknowledged=1
            ORDER BY pc.message_id LIMIT 32").map_err(err)?;
        q.query_map(params![aid,run,chat,after],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)
    }
    fn goal_operation_receipt_exact(db:&Connection,aid:&str,run:&str,chat:&str,after:i64,op:i64,owner:i64)->Result<bool>{
        db.query_row("SELECT EXISTS(SELECT 1 FROM proxy_calls pc JOIN pool_message_origin o ON o.message_id=pc.message_id
            JOIN messages m ON m.id=pc.message_id JOIN pool_proxy_owner_tasks t ON t.operation_id=pc.message_id
            JOIN pool_historical_owner_routes h ON h.message_id=t.owner_message_id AND h.assignment_id=o.assignment_id AND h.run_id=o.run_id
            JOIN agent_receipts a ON a.message_id=t.owner_message_id
            WHERE o.assignment_id=?1 AND o.run_id=?2 AND m.agent=?3 AND m.role='tool' AND pc.status='succeeded'
              AND pc.message_id>?4 AND pc.message_id=?5 AND t.owner_message_id=?6 AND pc.message_id>t.owner_message_id AND h.source='desktop' AND a.acknowledged=1)",params![aid,run,chat,after,op,owner],|r|r.get(0)).map_err(err)
    }
    fn goal_observed(db:&Connection,g:&GoalBoard)->Result<Value>{
        let mut out=g.output();let mut observations=Vec::new();
        for (id,x) in &g.progress{if x.state!="active"{continue;}let Some(aid)=x.assignment.as_deref()else{continue;};let Some(run)=x.run.as_deref()else{continue;};
            let route=db.query_row("SELECT r.phase,r.last_seen,r.lease_expires_at FROM pool_runs r JOIN pool_assignments a ON a.run_id=r.id AND a.id=?2 AND a.ended_at IS NULL WHERE r.id=?1",params![run,aid],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<i64>>(1)?,r.get::<_,Option<i64>>(2)?))).optional().map_err(err)?;
            let phase=route.as_ref().map(|r|r.0.as_str());let contact=route.as_ref().map_or("disconnected",|(phase,seen,lease)|crate::pool::transport_observation(phase,*seen,*lease,crate::approval::now() as i64));
            let unsettled=db.query_row("SELECT count(*) FROM proxy_calls pc JOIN pool_message_origin o ON o.message_id=pc.message_id WHERE o.assignment_id=?1 AND pc.status IN ('pending','queued','running','unknown')",[aid],|r|r.get::<_,i64>(0)).map_err(err)?;
            let final_receipt=db.query_row("SELECT fr.message_id,fr.finished_through FROM pool_final_references fr JOIN pool_message_origin o ON o.message_id=fr.message_id WHERE o.assignment_id=?1 AND o.run_id=?2 AND fr.message_id>?3 AND (fr.finished_through IS NOT NULL OR EXISTS(SELECT 1 FROM agent_passes p WHERE p.final_message_id=fr.message_id AND p.assignment=o.assignment_id AND p.run=o.run_id AND p.first_owner_message_id IS NULL AND p.through_owner_message_id=p.owner_floor AND p.outcome='completed')) ORDER BY fr.message_id LIMIT 1",params![aid,run,x.claim_after],|r|Ok(j!({"final_message_id":r.get::<_,i64>(0)?,"owner_message_id":r.get::<_,Option<i64>>(1)?}))).optional().map_err(err)?;
            let chat=&g.task(id).ok_or("Missing claimed task")?.worker_chat;
            let operations=Self::goal_operation_receipts(db,aid,run,chat,x.claim_after)?.into_iter().filter(|(op,_)|!g.progress.values().any(|v|v.operation_receipt==Some(*op))).map(|(op,owner)|j!({"operation_id":op,"owner_message_id":owner})).collect::<Vec<_>>();
            let action=if unsettled>0{"reconcile_receipts"}else if final_receipt.is_some(){"review_terminal_receipt"}else if !operations.is_empty(){"review_operation_receipt"}else if contact=="contact_stale"{"worker_contact_unconfirmed"}else if contact!="recent_contact"{"worker_unavailable"}else{"await_result"};
            observations.push(j!({"task_id":id,"assignment":aid,"phase":phase,"transport_observation":contact,"unsettled":unsettled,"final_receipt":final_receipt,"operation_receipts":operations,"next_action":action}));
        }
        out["observations"]=j!(observations);out["cursor"]=j!(super::pool_control::hash(&json(&out)?));Ok(out)
    }
    pub(crate) async fn wait_managed_goal(&self,run:&str,token:&str,assignment:&str,p:&Value)->Result<Value>{
        let cursor=p["cursor"].as_str().filter(|v|valid_text(v,128)).ok_or("Goal wait requires cursor from status")?;
        let wait=p["wait_ms"].as_u64().unwrap_or(60000);if wait>60000{return Err("Goal wait exceeds 60 seconds".into());}
        let deadline=tokio::time::Instant::now()+std::time::Duration::from_millis(wait);
        loop{let notified=self.2.notified();tokio::pin!(notified);notified.as_mut().enable();let mut snapshot=self.managed_goal(run,token,assignment,"status",&Value::Null)?;
            if snapshot["cursor"]!=cursor{snapshot["changed"]=j!(true);return Ok(snapshot);}if matches!(snapshot["state"].as_str(),Some("done"|"cancelled")){snapshot["changed"]=j!(false);return Ok(snapshot);}
            if tokio::time::timeout_at(deadline,notified).await.is_err(){snapshot["changed"]=j!(false);return Ok(snapshot);}
        }
    }
    pub(crate) fn managed_goal(&self,run:&str,token:&str,assignment:&str,action:&str,p:&Value)->Result<Value>{
        self.require_app_running()?;let mut db=self.0.lock().unwrap();let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let r=super::pool_store::check_runtime(&tx,run,token)?;let a=super::pool_store::check_assignment(&tx,&r,assignment)?;let mut goal_chat=a.chat_id.clone();let existing=Self::goal_at(&tx,&a.chat_id)?;
        let (mut g,coordinator)=if let Some(g)=existing.as_ref().filter(|g|!matches!(g.state.as_str(),"done"|"cancelled")){(g.clone(),true)}else{
            let mut q=tx.prepare("SELECT chat,payload FROM work_goals WHERE json_extract(payload,'$.state') IN ('active','paused','stopped') AND EXISTS(SELECT 1 FROM json_each(json_extract(payload,'$.tasks')) t WHERE json_extract(t.value,'$.worker_chat')=?1) LIMIT 2").map_err(err)?;
            let rows=q.query_map([&a.chat_id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;if rows.len()==1{goal_chat=rows[0].0.clone();(from_json(&rows[0].1)?,false)}else if rows.is_empty(){(existing.ok_or("No unique approved goal in this assigned worker chat")?,true)}else{return Err("Multiple approved goals in this worker chat".into());}
        };
        if action=="current_task"{let target=p["chat_id"].as_str().unwrap_or(&a.chat_id);if target!=a.chat_id&&(!coordinator||g.state=="draft"||!g.tasks.iter().any(|t|t.worker_chat==target)){return Err("Current task lookup is outside this goal's approved participant scope".into());}
            let tasks=g.tasks.iter().filter(|t|t.worker_chat==target&&g.state_of(&t.id)=="active").map(|t|j!({"task":t,"progress":g.progress.get(&t.id)})).collect::<Vec<_>>();let route=tx.query_row("SELECT a.id,a.run_id,r.phase FROM pool_assignments a JOIN pool_runs r ON r.id=a.run_id WHERE a.chat_id=?1 AND a.ended_at IS NULL",[target],|r|Ok(j!({"assignment_id":r.get::<_,String>(0)?,"run_id":r.get::<_,String>(1)?,"phase":r.get::<_,String>(2)?}))).optional().map_err(err)?;return Ok(j!({"goal_id":g.id,"objective":g.objective,"goal_state":g.state,"revision":g.revision,"chat_id":target,"current_tasks":tasks,"route":route,"execution_authority":false}));}
        if !coordinator{
            if action=="status"{let mut visible=g.clone();visible.tasks.retain(|t|t.worker_chat==a.chat_id);visible.progress.retain(|id,x|visible.tasks.iter().any(|t|&t.id==id)&&x.assignment.as_deref()==Some(&a.id));let mut out=visible.output();out["ready"]=j!([]);out["acceptance_met"]=j!(g.done());out["cursor"]=j!(super::pool_control::hash(&json(&out)?));return Ok(out);}
            if action!="progress"&&action!="start_next"&&!(action=="report"&&matches!(p["status"].as_str(),Some("blocked"|"failed"))){return Err("Worker may report progress/blocker/failure only for its own claimed goal task; coordinator owns acceptance and scheduling".into());}
        }
        if action=="status"{return Self::goal_observed(&tx,&g);}
        if p["goal_id"].as_str()!=Some(g.id.as_str()){return Err("Goal identity changed; read status".into());}
        let request=p["request_id"].as_str().filter(|s|valid_text(s,128)).ok_or("request_id required")?;
        let request=format!("{}:{request}",a.chat_id);let input=json(&(action,p))?;if input.len()>1024*1024{return Err("Goal mutation exceeds 1 MiB metadata budget".into());}
        if let Some((old,result))=tx.query_row("SELECT input,result FROM work_goal_receipts WHERE goal=?1 AND request=?2",params![g.id,request],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional().map_err(err)?{if old!=input{return Err("Goal request_id collision".into());}return from_json(&result);}
        if g.revision>=4096{return Err("Goal revision budget exhausted; retain history and create a new goal in another chat".into());}
        if p["expected_revision"].as_i64()!=Some(g.revision){return Err("Goal revision changed; read status".into());}
        let mut started_turn=None;
        match action {
            "activate" if coordinator&&g.state=="draft"&&g.created_by.as_deref()==Some("agent")=>{g.validate()?;if g.tasks.iter().any(|t|t.worker_chat!=a.chat_id){return Err("Additional participant chats require the owner's goal approval; this is not an execution grant".into());}g.state="active".into();started_turn=Some(Self::start_agent_pass_in(&tx,&a,run)?);},
            "pause" if coordinator&&g.state=="active"=>g.state="paused".into(),
            "stop" if coordinator&&matches!(g.state.as_str(),"active"|"paused")=>g.state="stopped".into(),
            "resume" if coordinator&&matches!(g.state.as_str(),"paused"|"stopped")=>{g.state="active".into();started_turn=Some(Self::start_agent_pass_in(&tx,&a,run)?);},
            "cancel" if coordinator&&matches!(g.state.as_str(),"active"|"paused"|"stopped"|"draft")=>g.state="cancelled".into(),
            "finish" if coordinator&&g.done()=>g.state="done".into(),
            "start_next" if g.state=="active"=>{if !coordinator&&!g.progress.values().any(|x|x.state=="active"&&x.assignment.as_deref()==Some(&a.id)){return Err("Start next requires an active exact goal claim".into());}started_turn=Some(Self::start_agent_pass_in(&tx,&a,run)?);if coordinator{if let Some(req)=g.resume_request.as_mut(){req.state="local_turn_started".into();req.logical_turn_id=started_turn;}}},
            "progress" if matches!(g.state.as_str(),"active"|"paused"|"stopped")=>{let id=p["task_id"].as_str().ok_or("task_id required")?;let text=p["evidence"].as_str().filter(|s|valid_text(s,8000)).ok_or("Progress evidence required")?;let x=g.progress.get_mut(id).ok_or("Task has not been claimed")?;if x.state!="active"||!coordinator&&x.assignment.as_deref()!=Some(&a.id){return Err("Progress requires exact active claim".into());}x.evidence=Some(text.into());},
            "propose" if g.state=="draft"=>{g.tasks=serde_json::from_value(p["tasks"].clone()).map_err(|e|e.to_string())?;g.validate()?;g.progress.clear();},
            "refine" if g.state=="active"=>{let additions:Vec<GoalTask>=serde_json::from_value(p["tasks"].clone()).map_err(|e|e.to_string())?;for t in &additions{let parent=t.parent.as_ref().and_then(|id|g.task(id)).ok_or("Refinement must belong to an existing approved task")?;if g.state_of(&parent.id)!="waiting"||t.worker_chat!=parent.worker_chat||t.stage!=parent.stage||t.fallback_for.is_some(){return Err("Refinement cannot change the approved task scope or an active task".into());}}g.tasks.extend(additions);g.validate()?;},
            "prioritize" if g.state=="active"=>{let ids:Vec<String>=serde_json::from_value(p["order"].clone()).map_err(|e|e.to_string())?;if ids.len()!=g.tasks.len()||ids.iter().collect::<std::collections::BTreeSet<_>>().len()!=ids.len(){return Err("Supply every task exactly once".into());}g.tasks=ids.iter().map(|id|g.task(id).cloned().ok_or("Unknown task".to_owned())).collect::<Result<Vec<_>>>()?;},
            "claim" if g.state=="active"=>{let id=p["task_id"].as_str().ok_or("task_id required")?;let t=g.task(id).ok_or("Unknown task")?.clone();if !g.ready(&t){return Err("Task not ready".into());}
                let worker=p["worker_assignment"].as_str().ok_or("worker_assignment required")?;
                let route=tx.query_row("SELECT a.run_id FROM pool_assignments a JOIN pool_runs r ON r.id=a.run_id WHERE a.id=?1 AND a.chat_id=?2 AND a.ended_at IS NULL AND r.phase='connected' AND r.role='worker'",params![worker,t.worker_chat],|r|r.get::<_,String>(0)).optional().map_err(err)?.ok_or("Approved worker chat currently has no matching connected assignment")?;
                if g.progress.values().any(|x|x.state=="active"&&x.assignment.as_deref()==Some(worker)){return Err("Worker already has an active goal task".into());}if tx.query_row("SELECT EXISTS(SELECT 1 FROM proxy_calls pc JOIN pool_message_origin o ON o.message_id=pc.message_id WHERE o.assignment_id=?1 AND pc.status IN ('pending','queued','running','unknown'))",[worker],|r|r.get::<_,bool>(0)).map_err(err)?{return Err("Worker has unsettled operation receipts; reconcile before claiming another task".into());}
                let floor=tx.query_row("SELECT coalesce(max(id),0) FROM messages WHERE agent=?1",[&t.worker_chat],|r|r.get::<_,i64>(0)).map_err(err)?;g.progress.insert(id.into(),TaskProgress{state:"active".into(),assignment:Some(worker.into()),run:Some(route),started:Some(crate::approval::now()),claim_after:floor,..Default::default()});},
            "report" if matches!(g.state.as_str(),"active"|"paused"|"stopped")=>{let id=p["task_id"].as_str().ok_or("task_id required")?;let t=g.task(id).ok_or("Unknown task")?.clone();let state=p["status"].as_str().ok_or("status required")?;let note=p["evidence"].as_str().filter(|s|valid_text(s,8000)).ok_or("Specific evidence or blocker required")?;let ready=g.ready(&t);let used_final=p["final_message_id"].as_i64().is_some_and(|mid|g.progress.values().any(|v|v.final_message==Some(mid)));let used_operation=p["operation_id"].as_i64().is_some_and(|op|g.progress.values().any(|v|v.operation_receipt==Some(op)));let x=g.progress.entry(id.into()).or_default();if !coordinator&&(x.state!="active"||x.assignment.as_deref()!=Some(&a.id)){return Err("Worker report requires exact active claim".into());}
                if !matches!(state,"verified"|"blocked"|"failed")||!matches!(x.state.as_str(),"active"|"waiting")||x.state=="waiting"&&(state!="blocked"||!ready){return Err("Invalid task transition".into());}
                if let Some(aid)=x.assignment.as_deref(){if tx.query_row("SELECT EXISTS(SELECT 1 FROM proxy_calls pc JOIN pool_message_origin o ON o.message_id=pc.message_id WHERE o.assignment_id=?1 AND pc.status IN ('pending','queued','running','unknown'))",[aid],|r|r.get::<_,bool>(0)).map_err(err)?{return Err("Claimed task has unsettled effects; reconcile before marking terminal or activating its reserve".into());}}
                if state=="verified"{let aid=x.assignment.as_deref().ok_or("Task was not claimed")?;let rid=x.run.as_deref().ok_or("Missing route")?;let mid=p["owner_message_id"].as_i64().filter(|x|*x>0);
                    if let Some(op)=p["operation_id"].as_i64().filter(|x|*x>0){
                        if !p["final_message_id"].is_null(){return Err("Supply one evidence route, final message or operation receipt".into());}
                        let owner=mid.ok_or("A matched admitted owner instruction is required for operation evidence")?;
                        if used_operation||!Self::goal_operation_receipt_exact(&tx,aid,rid,&t.worker_chat,x.claim_after,op,owner)?{return Err("Operation evidence must be an unused succeeded receipt bound to this task's exact claimed Worker and owner instruction after claim".into());}
                        x.owner_message=Some(owner);x.operation_receipt=Some(op);
                    }else{let final_id=p["final_message_id"].as_i64().filter(|x|*x>0).ok_or("An actual final or admitted succeeded operation receipt is required")?;
                    if used_final||final_id<=x.claim_after||mid.is_some_and(|m|final_id<=m){return Err("Final evidence must be a new exact receipt after claim, never reused from another task".into());}let valid:bool=if let Some(mid)=mid{tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_historical_owner_routes o JOIN messages m ON m.id=o.message_id JOIN agent_receipts ar ON ar.message_id=m.id JOIN pool_message_origin f ON f.assignment_id=o.assignment_id AND f.run_id=o.run_id JOIN messages fm ON fm.id=f.message_id JOIN pool_final_references fr ON fr.message_id=fm.id WHERE o.assignment_id=?1 AND o.run_id=?2 AND o.message_id=?3 AND m.agent=?4 AND m.role='user' AND ar.acknowledged=1 AND fm.id=?5 AND fm.agent=?4 AND fm.role='agent' AND fr.finished_through>=?3) AND NOT EXISTS(SELECT 1 FROM proxy_calls pc JOIN pool_message_origin o ON o.message_id=pc.message_id WHERE o.assignment_id=?1 AND pc.status IN ('pending','queued','running','unknown'))",params![aid,rid,mid,t.worker_chat,final_id],|r|r.get(0)).map_err(err)?}else{tx.query_row("SELECT EXISTS(SELECT 1 FROM agent_passes p JOIN messages m ON m.id=p.final_message_id JOIN pool_final_references fr ON fr.message_id=m.id WHERE p.assignment=?1 AND p.run=?2 AND p.chat=?3 AND p.final_message_id=?4 AND p.first_owner_message_id IS NULL AND p.through_owner_message_id=p.owner_floor AND p.outcome='completed' AND m.role='agent' AND fr.finished_through IS NULL)",params![aid,rid,t.worker_chat,final_id],|r|r.get(0)).map_err(err)?};
                    if !valid{return Err("Exact worker final/owner task receipt missing or effects unsettled".into());}x.owner_message=mid;x.final_message=Some(final_id);}
                }x.state=state.into();x.evidence=Some(note.into());x.ended=Some(crate::approval::now());},
            _=>return Err("Goal action unavailable; use local owner controls for approval/pause/cancel/finish".into())
        }
        g.revision+=1;g.updated=crate::approval::now();if g.state=="active"&&g.done(){g.state="done".into();}Self::save_goal(&tx,&goal_chat,&g)?;let mut result=if coordinator{g.output()}else{j!({"goal_id":g.id,"revision":g.revision,"recorded":true,"execution_authority":false})};if let Some(turn)=started_turn{result["logical_turn_id"]=j!(turn);}tx.execute("INSERT INTO work_goal_receipts VALUES(?1,?2,?3,?4)",params![g.id,request,input,json(&result)?]).map_err(err)?;tx.commit().map_err(err)?;drop(db);if started_turn.is_some(){self.bump_agent_pass_generation();}self.notify_goal();Ok(result)
    }
}
