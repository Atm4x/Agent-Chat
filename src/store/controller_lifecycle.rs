//! Owner-opted exact Worker lifecycle. All host receipts are authenticated controller reports, never native effects.
use super::{pool_control as control,pool_store::{self,pool_assignment},*};
use crate::pool;
use serde_json::{json,Value};

const SHORT_HANDOFF:i64=300;
fn now()->i64{approval::now() as i64}
#[derive(Debug)]
struct Route{
    grant:String,current:String,phase:String,expires:i64,slot:i64,model:String,
    host:Option<String>,local:String,
}
impl Store{
    pub(super) fn init_controller_lifecycle(db:&Connection)->Result<()> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS pool_dot_lifecycle(
          grant_id TEXT PRIMARY KEY REFERENCES pool_dot_grants(id) ON DELETE CASCADE,
          current_run TEXT NOT NULL REFERENCES pool_runs(id),slot INTEGER NOT NULL,model TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS pool_dot_lifecycle_runs(
          run TEXT PRIMARY KEY REFERENCES pool_runs(id),grant_id TEXT NOT NULL REFERENCES pool_dot_lifecycle(grant_id) ON DELETE CASCADE,
          issue_id TEXT,host_ref TEXT,host_state TEXT NOT NULL DEFAULT 'not_reported',restore_requested INTEGER NOT NULL DEFAULT 0);
        CREATE INDEX IF NOT EXISTS pool_dot_lifecycle_host_ref ON pool_dot_lifecycle_runs(host_ref) WHERE host_ref IS NOT NULL;
        CREATE TABLE IF NOT EXISTS pool_dot_lifecycle_actions(
          grant_id TEXT NOT NULL REFERENCES pool_dot_lifecycle(grant_id) ON DELETE CASCADE,
          request_id TEXT NOT NULL,fingerprint TEXT NOT NULL,result TEXT NOT NULL,at INTEGER NOT NULL,
          PRIMARY KEY(grant_id,request_id));").map_err(err)
    }
    pub(crate) fn desktop_controller_lifecycle(&self,chat:&str)->Result<Option<(String,i64)>>{
        self.require_pool_owner()?;
        self.0.lock().unwrap().query_row("SELECT g.run,g.expires_at FROM pool_dot_grants_live g
            JOIN pool_dot_lifecycle l ON l.grant_id=g.id WHERE g.chat=?1",[chat],|r|Ok((r.get(0)?,r.get(1)?)))
            .optional().map_err(err)
    }
    pub(crate) fn desktop_grant_controller_lifecycle(&self,chat:&str,run:&str)->Result<()>{
        self.require_app_running()?;self.require_pool_owner()?;
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let grant=Self::grant_dot_in(&tx,chat,run,true)?;
        Self::enable_controller_lifecycle_in(&tx,&grant,run)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }
    pub(crate) fn desktop_reserve_controller_lifecycle(&self,chat:&str,model:&str)->Result<String>{
        self.require_app_running()?;self.require_pool_owner()?;
        if !pool::MODELS.iter().any(|m|m.0==model){return Err("Select an approved Worker model".into());}
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let run=Uuid::new_v4().to_string();
        Self::queue_pool_launch_in(&tx,&run,Some(chat),None,model,pool::WORKER,20)?;
        let grant=Self::grant_dot_in(&tx,chat,&run,true)?;
        Self::enable_controller_lifecycle_in(&tx,&grant,&run)?;
        tx.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(run)
    }
    fn enable_controller_lifecycle_in(db:&Connection,grant:&str,run:&str)->Result<()>{
        if db.query_row("SELECT EXISTS(SELECT 1 FROM pool_dot_lifecycle WHERE grant_id=?1)",[grant],|r|r.get::<_,bool>(0)).map_err(err)?{
            return Ok(());
        }
        let (slot,model):(i64,String)=db.query_row("SELECT slot,model FROM pool_runs WHERE id=?1 AND role='worker'
          AND (phase IN ('connected','reconcile') OR (phase='pending' AND invitation_hash IS NULL))",[run],
            |r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)?
            .ok_or("An invitation or host launch may already exist for this slot; resolve it first")?;
        if db.query_row("SELECT EXISTS(SELECT 1 FROM pool_dot_lifecycle_runs WHERE run=?1)",[run],|r|r.get::<_,bool>(0)).map_err(err)?{
            return Err("This Worker generation has a prior lifecycle grant. Reconcile it before reserving a different generation".into());
        }
        db.execute("INSERT INTO pool_dot_lifecycle(grant_id,current_run,slot,model) VALUES(?1,?2,?3,?4)",
            params![grant,run,slot,model]).map_err(err)?;
        db.execute("INSERT INTO pool_dot_lifecycle_runs(run,grant_id) VALUES(?1,?2)",params![run,grant]).map_err(err)?;
        Ok(())
    }
    pub(super) fn prevent_duplicate_lifecycle_launch(db:&Connection,run:&str)->Result<()> {
        if db.query_row("SELECT EXISTS(SELECT 1 FROM pool_dot_lifecycle_runs WHERE run=?1)",[run],|r|r.get::<_,bool>(0)).map_err(err)?{
            return Err("This Worker is reserved for its exact delegated lifecycle; do not export a second invitation".into());
        }
        Ok(())
    }
    pub(super) fn require_controller_lifecycle_invitation(db:&Connection,run:&str)->Result<()> {
        let eligible:Option<bool>=db.query_row("SELECT l.current_run=r.run AND r.issue_id IS NOT NULL AND g.id IS NOT NULL
          FROM pool_dot_lifecycle_runs r JOIN pool_dot_lifecycle l ON l.grant_id=r.grant_id
          LEFT JOIN pool_dot_grants_live g ON g.id=r.grant_id WHERE r.run=?1",[run],|r|r.get(0)).optional().map_err(err)?;
        if eligible==Some(false){return Err("This launch invitation is no longer authorized by its exact owner lifecycle grant".into());}
        Ok(())
    }
    pub(super) fn reclaim_unissued_controller_lifecycle(db:&Connection)->Result<usize>{
        let runs=db.prepare("SELECT r.run FROM pool_dot_lifecycle_runs r
          JOIN pool_runs p ON p.id=r.run AND p.phase='pending' AND p.invitation_hash IS NULL
          WHERE r.issue_id IS NULL AND r.host_ref IS NULL
          AND NOT EXISTS(SELECT 1 FROM pool_dot_grants_live g WHERE g.id=r.grant_id)").map_err(err)?
          .query_map([],|row|row.get::<_,String>(0)).map_err(err)?
          .collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        for run in &runs {
            db.execute("UPDATE pool_runs SET phase='disconnected' WHERE id=?1",[run]).map_err(err)?;
            control::transition(db,&format!("launch:{run}"),"refused","delegated_dot_lifecycle",
                "Unused local reservation released after owner grant ended; no host command was issued")?;
        }
        Ok(runs.len())
    }
    pub(super) fn controller_lifecycle_effective(db:&Connection,grant:&str)->Result<Option<String>>{
        db.query_row("SELECT current_run FROM pool_dot_lifecycle WHERE grant_id=?1",[grant],|r|r.get(0))
            .optional().map_err(err)
    }
    pub(crate) fn list_controller_lifecycles(&self,token:&str)->Result<Value>{
        self.require_app_running()?;
        if token.len()>128{return Err("Invalid controller credential".into());}
        let hash=control::hash(token);
        let db=self.0.lock().unwrap();
        let paired=db.query_row("SELECT EXISTS(SELECT 1 FROM pool_dot_controller_credentials WHERE token_hash=?1)",
            [&hash],|r|r.get::<_,bool>(0)).map_err(err)?;
        if !paired{return Err("No active controlling Dot pairing".into());}
        let mut routes=db.prepare("SELECT g.chat,g.run,l.current_run,l.slot,l.model,g.expires_at,p.phase
            FROM pool_dot_grants_live g JOIN pool_dot_lifecycle l ON l.grant_id=g.id JOIN pool_runs p ON p.id=l.current_run
            WHERE g.pair_hash=?1 ORDER BY l.slot,g.id LIMIT 65").map_err(err)?
            .query_map([&hash],|r|Ok(json!({"chat_id":r.get::<_,String>(0)?,"run_id":r.get::<_,String>(1)?,
                "current_run_id":r.get::<_,String>(2)?,"slot":r.get::<_,i64>(3)?,"model":r.get::<_,String>(4)?,
                "grant_expires_at":r.get::<_,i64>(5)?,"local_phase":r.get::<_,String>(6)?}))).map_err(err)?
            .collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        let more=routes.len()>64;
        routes.truncate(64);
        Ok(json!({"routes":routes,"truncated":more,"host_report_independently_verified":false}))
    }
    fn controller_route(db:&Connection,token:&str,chat:&str,anchor:&str)->Result<Route>{
        if token.len()>128{return Err("Invalid controller credential".into());}
        db.query_row("SELECT g.id,l.current_run,r.host_state,g.expires_at,l.slot,l.model,r.host_ref,p.phase
          FROM pool_dot_grants_live g JOIN pool_dot_lifecycle l ON l.grant_id=g.id
          JOIN pool_dot_lifecycle_runs r ON r.run=l.current_run AND r.grant_id=g.id
          JOIN pool_runs p ON p.id=l.current_run AND p.slot=l.slot AND p.model=l.model AND p.role='worker'
          WHERE g.chat=?1 AND g.run=?2 AND g.pair_hash=?3",
          params![chat,anchor,control::hash(token)],
          |r|Ok(Route{grant:r.get(0)?,current:r.get(1)?,phase:r.get(2)?,expires:r.get(3)?,slot:r.get(4)?,model:r.get(5)?,host:r.get(6)?,local:r.get(7)?}))
          .optional().map_err(err)?.ok_or("No active exact Worker lifecycle grant for this controlling Dot".into())
    }
    pub(crate) fn controller_lifecycle(&self,token:&str,chat:&str,anchor:&str,action:&str,request_id:Option<&str>,host_ref:Option<&str>,host_state:Option<&str>,expected_run:Option<&str>)->Result<Value>{
        self.require_app_running()?;
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let r=Self::controller_route(&tx,token,chat,anchor)?;
        let current=pool_assignment(&tx,&r.current)?;
        let latest:String=tx.query_row("SELECT coalesce((SELECT a.chat_id FROM pool_assignments a WHERE a.run_id=r.id ORDER BY a.started_at DESC,a.rowid DESC LIMIT 1),r.requested_chat,'')
                 FROM pool_runs r WHERE r.id=?1",[&r.current],|row|row.get(0)).map_err(err)?;
        let elsewhere=current.as_ref().is_some_and(|a|a.chat_id!=chat)||(!latest.is_empty()&&latest!=chat);
        let fresh:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_runs WHERE id=?1 AND phase='connected' AND
            lease_expires_at>unixepoch() AND last_seen>=unixepoch()-?2)",
            params![r.current,pool::HEARTBEAT_SECONDS],|row|row.get(0)).map_err(err)?;
        if action=="status"{
            if request_id.is_some()||host_ref.is_some()||host_state.is_some()||expected_run.is_some(){return Err("Status needs only the exact grant route".into());}
            return Ok(json!({"chat_id":chat,"run_id":anchor,"current_run_id":r.current,"slot":r.slot,"model":r.model,
                "grant_expires_at":r.expires,"local_phase":r.local,"local_mcp_connected":r.local=="connected",
                "local_mcp_recent":fresh,"busy_elsewhere":elsewhere,"host_ref_recorded":r.host.is_some(),
                "host_state":r.phase,"host_report_independently_verified":false}));
        }
        let request=request_id.filter(|key|!key.is_empty()&&key.len()<=128&&!key.chars().any(char::is_control))
            .ok_or("Lifecycle actions require a unique request_id")?;
        if host_ref.is_some_and(|x|x.is_empty()||x.len()>192||!x.bytes().all(|b|b.is_ascii_alphanumeric()||b"._-:/".contains(&b))){
            return Err("Use the opaque exact host routing reference, not a path, secret, or label".into());
        }
        let expected=expected_run.ok_or("Provide the exact current run ID from lifecycle status")?;
        let ledger_key=if action=="record_host_launch"{format!("host:{request}")}else{format!("operation:{request}")};
        let fingerprint=control::hash(&json(&(action,expected,host_ref,host_state))?);
        if let Some((prior,stored))=tx.query_row("SELECT fingerprint,result FROM pool_dot_lifecycle_actions WHERE grant_id=?1 AND request_id=?2",
            params![r.grant,ledger_key],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?))).optional().map_err(err)? {
            if prior!=fingerprint{return Err("Lifecycle request ID already has a different action or exact target".into());}
            return from_json(&stored);
        }
        if expected!=r.current||elsewhere{return Err("The exact Worker generation or chat changed; check lifecycle status".into());}
        let exact_host=||->Result<()>{
            if r.host.as_deref().is_none()||r.host.as_deref()!=host_ref{return Err("No matching verified host routing reference for the exact run".into());}
            Ok(())
        };
        let mut replay=None;
        let result=match action{
            "launch_handoff"=>{
                if host_ref.is_some()||host_state.is_some(){return Err("A launch handoff takes no host assertions".into());}
                let launch=Self::issue_controller_lifecycle_launch(&tx,&r,&r.current,request)?;
                let response=json!({"launch":launch,"host_started":false,"host_report_independently_verified":false});
                replay=Some(json!({"run_id":r.current,"handoff_already_issued":true,"may_launch_again":false,"host_started":false}));
                response
            }
            "record_host_launch"=>{
                let reported=host_ref.ok_or("Provide the trusted platform's exact opaque host reference")?;
                if host_state.is_some(){return Err("Launch report cannot assert provider state".into());}
                let issue:Option<String>=tx.query_row("SELECT issue_id FROM pool_dot_lifecycle_runs WHERE run=?1",
                    [&r.current],|row|row.get(0)).map_err(err)?;
                if issue.as_deref().is_some_and(|issued|issued!=request)|| (issue.is_none()&&!fresh){
                    return Err("Launch receipt must match the one-time handoff or an already connected exact Worker".into());
                }
                if r.phase!="not_reported" && (r.phase!="launch_reported"||r.host.as_deref()!=Some(reported)){
                    return Err("This exact run has a different or terminal host observation".into());
                }
                let reused_illegally=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_dot_lifecycle_runs
                    WHERE host_ref=?1 AND run<>?2 AND (grant_id<>?3 OR host_state NOT IN ('completed','stopped','absent')))",
                    params![reported,r.current,r.grant],|row|row.get::<_,bool>(0)).map_err(err)?;
                if reused_illegally{return Err("That exact host reference already belongs to another or unsettled Worker generation".into());}
                tx.execute("UPDATE pool_dot_lifecycle_runs SET host_ref=?2,host_state='launch_reported' WHERE run=?1",
                    params![r.current,reported]).map_err(err)?;
                json!({"run_id":r.current,"host_state":"launch_reported","host_report_independently_verified":false,
                        "local_mcp_connected":r.local=="connected"})
            }
            "request_stop"=>{
                exact_host()?;
                if host_state.is_some()||!matches!(r.phase.as_str(),"launch_reported"|"stop_requested"){
                    return Err("Request a stop only for the exact known host, without a terminal assertion".into());
                }
                if matches!(r.local.as_str(),"connected"|"accepted"|"reconcile"){
                    control::queue_stop(&tx,&r.current,"delegated_dot_lifecycle","Ask the exact Worker to disconnect when ready; app has not stopped the host")?;
                }
                tx.execute("UPDATE pool_dot_lifecycle_runs SET host_state='stop_requested' WHERE run=?1",[&r.current]).map_err(err)?;
                json!({"run_id":r.current,"host_state":"stop_requested","host_stopped":false,
                      "local_mcp_connected":r.local=="connected","next_action":"Use only the host's supported graceful stop route for that exact reference"})
            }
            "confirm_host_stop"=>{
                exact_host()?;
                let state=host_state.filter(|s|matches!(*s,"completed"|"stopped"|"absent"))
                    .ok_or("Unknown host state is not a terminal observation")?;
                if r.phase!="stop_requested"{return Err("Request an exact stop observation first".into());}
                if fresh{return Err("This exact Worker still contacts Agent Chat. Wait for its graceful local disconnect or loss of contact before settling".into());}
                if let Some(a)=current.as_ref(){Self::release_pool_db(&tx,&r.current,&a.id,"Dot reported exact host settled; local route revoked","delegated_dot_lifecycle")?;}
                if let Some(stop)=control::stop_id(&tx,&r.current)? {
                    control::transition(&tx,&stop,"confirmed","delegated_dot_lifecycle","Terminal host state reported by authorized controller; not independently verified")?;
                }
                tx.execute("UPDATE pool_stop_requests SET phase='reported_stopped',invitation_hash=NULL WHERE run_id=?1",[&r.current]).map_err(err)?;
                tx.execute("UPDATE pool_runs SET phase='disconnected',runtime_hash=NULL,invitation_hash=NULL WHERE id=?1",[&r.current]).map_err(err)?;
                tx.execute("UPDATE pool_dot_lifecycle_runs SET host_state=?2 WHERE run=?1",params![r.current,state]).map_err(err)?;
                json!({"run_id":r.current,"local_phase":"disconnected","local_mcp_connected":false,"host_state":state,"host_report_independently_verified":false})
            }
            "request_restore"=>{
                exact_host()?;
                if host_state.is_some()||!matches!(r.phase.as_str(),"completed"|"stopped"|"absent")||r.local!="disconnected"{
                    return Err("Restore requires verified completion, stop, or absence of that host and a closed local session.".into());
                }
                tx.execute("UPDATE pool_dot_lifecycle_runs SET restore_requested=1 WHERE run=?1",[&r.current]).map_err(err)?;
                json!({"run_id":r.current,"restore_requested":true,"host_started":false})
            }
            "restore_handoff"=>{
                exact_host()?;
                let requested:bool=tx.query_row("SELECT restore_requested FROM pool_dot_lifecycle_runs WHERE run=?1",
                    [&r.current],|row|row.get(0)).map_err(err)?;
                if !requested||host_state.is_some()||!matches!(r.phase.as_str(),"completed"|"stopped"|"absent")||r.local!="disconnected"{
                    return Err("Record the exact terminal host and request Restore before issuing its new handoff".into());
                }
                let next=Uuid::new_v4().to_string();
                let minutes=tx.query_row("SELECT minutes FROM pool_runs WHERE id=?1",[&r.current],|row|row.get(0)).map_err(err)?;
                Self::queue_pool_launch_in(&tx,&next,Some(chat),Some(r.slot),&r.model,pool::WORKER,minutes)?;
                tx.execute("INSERT INTO pool_dot_lifecycle_runs(run,grant_id) VALUES(?1,?2)",params![next,r.grant]).map_err(err)?;
                tx.execute("UPDATE pool_dot_lifecycle SET current_run=?2 WHERE grant_id=?1",params![r.grant,next]).map_err(err)?;
                let launch=Self::issue_controller_lifecycle_launch(&tx,&r,&next,request)?;
                replay=Some(json!({"run_id":next,"handoff_already_issued":true,"may_launch_again":false,"host_started":false}));
                json!({"launch":launch,"old_run_id":r.current,"replacement_run_id":next,"host_started":false,
                       "host_report_independently_verified":false,"provider_context_preserved":false})
            }
            _=>return Err("Unknown Dot lifecycle action".into()),
        };
        tx.execute("INSERT INTO pool_dot_lifecycle_actions(grant_id,request_id,fingerprint,result,at) VALUES(?1,?2,?3,?4,unixepoch())",
            params![r.grant,ledger_key,fingerprint,json(replay.as_ref().unwrap_or(&result))?]).map_err(err)?;
        tx.commit().map_err(err)?;
        self.bump_agent_pass_generation();
        self.2.notify_waiters();
        Ok(result)
    }
    pub(crate) fn controller_graceful_stop_requested(&self,run:&str,token:&str,assignment:Option<&str>)->Result<bool>{
        let db=self.0.lock().unwrap();
        let _runtime=pool_store::check_runtime(&db,run,token)?;
        let current=pool_assignment(&db,run)?;
        if current.as_ref().map(|a|a.id.as_str())!=assignment{return Ok(false);}
        let grant=db.query_row("SELECT g.chat FROM pool_dot_lifecycle_runs r
          JOIN pool_dot_lifecycle l ON l.grant_id=r.grant_id AND l.current_run=r.run
          JOIN pool_dot_grants_live g ON g.id=r.grant_id WHERE r.run=?1 AND r.host_state='stop_requested'",
          [run],|row|row.get::<_,String>(0)).optional().map_err(err)?;
        let native_chat=db.query_row("SELECT r.requested_chat FROM pool_native_dot_runs n JOIN pool_dot_access_grants_live g ON g.id=n.grant_id
            JOIN pool_runs r ON r.id=n.run WHERE n.run=?1 AND n.host_state='stop_requested'",[run],|r|r.get::<_,String>(0)).optional().map_err(err)?;
        Ok(grant.or(native_chat).is_some_and(|chat|current.as_ref().is_none_or(|a|a.chat_id==chat)))
    }
    fn issue_controller_lifecycle_launch(db:&Connection,r:&Route,run:&str,request:&str)->Result<Value>{
        let secret=approval::nonce()?;
        let expires=r.expires.min(now()+SHORT_HANDOFF);
        let marked=db.execute("UPDATE pool_dot_lifecycle_runs SET issue_id=?2
             WHERE run=?1 AND issue_id IS NULL AND host_ref IS NULL AND host_state='not_reported'",
             params![run,request]).map_err(err)?;
        if marked!=1{return Err("A launch handoff was already issued. Do not start a second host".into());}
        let changed=db.execute("UPDATE pool_runs SET invitation_hash=?2,invitation_expires_at=?3
          WHERE id=?1 AND phase='pending' AND invitation_hash IS NULL AND slot=?4 AND model=?5 AND role='worker'",
          params![run,control::hash(&secret),expires,r.slot,r.model]).map_err(err)?;
        if changed!=1{return Err("No untouched pending reservation for the exact approved Worker".into());}
        pool_store::event(db,run,"invitation.issued","delegated_dot_lifecycle",None,"Exact owner-authorized single-use invitation issued; no host command sent")?;
        Ok(json!({"run_id":run,"invitation_id":request,"invitation":secret,"expires_at":expires,
            "model":r.model,"slot":r.slot,"role":pool::WORKER,
            "bootstrap":"Use the ordinary managed_connect Worker contract, then get all instructions only from managed_read_inbox. This invitation is private and one-time."}))
    }
}


#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn dot_lifecycle_revocation_fences_invite_and_never_ends_host(){
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let a=s.create_pool_chat("Synthetic approved route",false).unwrap();
        let setup=s.dot_controller_invitation().unwrap();
        let pair=s.pair_pool_controller(setup["setup_invitation"].as_str().unwrap()).unwrap();
        let token=pair["controller_token"].as_str().unwrap();
        let never=s.desktop_reserve_controller_lifecycle(&a,"gpt-6.2-sol").unwrap();
        s.desktop_revoke_dot(&a).unwrap();
        assert!(!s.pool_snapshot().unwrap().slots.iter().any(|slot|slot.run_id==never));
        let held=s.desktop_reserve_controller_lifecycle(&a,"gpt-6.2-sol").unwrap();
        assert!(s.pool_handoff(&held).is_err(),"no parallel handoff from the ordinary desktop route");
        let taken=s.controller_lifecycle(token,&a,&held,"launch_handoff",Some("fixture-issue"),None,None,Some(&held)).unwrap();
        assert_eq!(taken["host_started"],false);
        let invite=taken["launch"]["invitation"].as_str().unwrap();
        s.desktop_revoke_dot(&a).unwrap();
        assert!(s.connect_pool_runtime_with_consent(&held,invite,pool::WORKER).is_err());
        assert!(s.controller_lifecycle(token,&a,&held,"status",None,None,None,None).is_err());
        assert!(s.pool_snapshot().unwrap().slots.iter().any(|slot|slot.run_id==held),
            "an issued handoff may have started a native host and is not silently released");
    }

    #[test]
    fn dot_lifecycle_expired_grant_blocks_worker_acceptance(){
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let a=s.create_pool_chat("Synthetic grant expiry",false).unwrap();
        let setup=s.dot_controller_invitation().unwrap();
        let pair=s.pair_pool_controller(setup["setup_invitation"].as_str().unwrap()).unwrap();
        let token=pair["controller_token"].as_str().unwrap();
        let run=s.desktop_reserve_controller_lifecycle(&a,"gpt-6.2-sol").unwrap();
        let handoff=s.controller_lifecycle(token,&a,&run,"launch_handoff",Some("fixture-issue"),None,None,Some(&run)).unwrap();
        let invite=handoff["launch"]["invitation"].as_str().unwrap();
        s.0.lock().unwrap().execute("UPDATE pool_dot_grants SET expires_at=unixepoch()-1",[]).unwrap();
        assert!(s.connect_pool_runtime_with_consent(&run,invite,pool::WORKER).is_err());
        let n=s.tick_pool_idle().unwrap();
        assert_eq!(n,0,"unknown external host still holds the exact reservation");
    }
}
