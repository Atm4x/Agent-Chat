//! Local, unsigned Agent Chat administration actions.
use super::*;
use super::pool_control as control;
use super::pool_store;
use crate::pool;
use serde_json::{Value,json as json_macro};

fn string<'a>(input:&'a Value,key:&str)->Result<&'a str>{
    input.get(key).and_then(Value::as_str).ok_or_else(||format!("Provide {key}"))
}
fn limit_keys(input:&Value,keys:&[&str])->Result<()>{
    if input.as_object().is_none_or(|o|o.keys().any(|k|!keys.contains(&k.as_str()))){
        return Err("Unexpected parameters for this administration action".into());
    }
    Ok(())
}
fn require_active_chat(db:&Connection,chat:&str)->Result<()>{
    if db.query_row("SELECT EXISTS(SELECT 1 FROM pool_chats c WHERE c.id=?1 AND c.archived=0
        AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats d WHERE d.id=c.id))",[chat],|r|r.get::<_,bool>(0)).map_err(err)?{
        Ok(())
    }else{
        Err("The requested chat is not active".into())
    }
}
fn require_live_chat(db:&Connection,chat:&str)->Result<()>{
    if db.query_row("SELECT EXISTS(SELECT 1 FROM pool_chats c WHERE c.id=?1
        AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats d WHERE d.id=c.id))",[chat],|r|r.get::<_,bool>(0)).map_err(err)?{
        Ok(())
    }else{
        Err("This chat no longer exists.".into())
    }
}
const HOST_TERMINAL:&[&str]=&["completed","stopped","absent"];

impl Store{
    pub(super) fn init_controller_actions(db:&Connection)->Result<()>{
        db.execute_batch("CREATE TABLE IF NOT EXISTS pool_controller_action_requests(
            request_id TEXT PRIMARY KEY,digest TEXT NOT NULL,receipt TEXT NOT NULL,created_at INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS pool_run_host_reports(
            run TEXT PRIMARY KEY REFERENCES pool_runs(id),
            host_hash TEXT NOT NULL,
            host_state TEXT NOT NULL DEFAULT 'launch_reported'
              CHECK(host_state IN ('launch_reported','stop_requested','completed','stopped','absent')));").map_err(err)
    }

    pub(crate) fn apply_controller_action(&self,action:&str,v:&Value)->Result<Value>{
        self.require_app_running()?;
        if v.as_object().is_none(){return Err("Provide a parameters object".into());}
        if matches!(action,"snapshot"|"history"|"list_chats"|"open_chat"|"get_settings"|"get_app_settings"|"find_repository"){
            return self.apply_admin_read(action,v);
        }
        self.apply_admin_write(action,v)
    }

    fn apply_admin_read(&self,action:&str,v:&Value)->Result<Value>{
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction().map_err(err)?;
        let result=match action{
            "snapshot"=>{
                limit_keys(v,&[])?;
                let mut view=Self::public_snapshot_in(&tx)?;
                view["orchestrator_enabled"]=json_macro!(control::orchestrator_preference(&tx)?.unwrap_or(false));
                view["leader_chat_id"]=json_macro!(Self::pool_leader_chat_id(&tx)?);
                let mut changes=tx.prepare("SELECT id,run_id,kind,state,revision FROM pool_controls
                    WHERE kind IN ('restore','reset') AND state IN ('pending','accepted') ORDER BY rowid DESC LIMIT ?1").map_err(err)?;
                view["pending_session_changes"]=json_macro!(changes.query_map([pool::SLOT_COUNT],|r|Ok(json_macro!({
                    "change_id":r.get::<_,String>(0)?,"run_id":r.get::<_,String>(1)?,"kind":r.get::<_,String>(2)?,
                    "state":r.get::<_,String>(3)?,"revision":r.get::<_,i64>(4)?
                }))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?);
                let mut reports=tx.prepare("SELECT h.run,r.slot,r.model,r.phase,h.host_state,h.host_hash IS NOT NULL,r.role
                    FROM pool_run_host_reports h JOIN pool_runs r ON r.id=h.run ORDER BY r.slot,h.rowid LIMIT ?1").map_err(err)?;
                view["controlled_runs"]=json_macro!(reports.query_map([pool::SLOT_COUNT],|r|Ok(json_macro!({
                    "run_id":r.get::<_,String>(0)?,"slot":r.get::<_,i64>(1)?,"model":r.get::<_,String>(2)?,
                    "phase":r.get::<_,String>(3)?,"host_state":r.get::<_,String>(4)?,
                    "host_ref_recorded":r.get::<_,bool>(5)?,"role":r.get::<_,String>(6)?
                }))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?);
                view["agent_identities"]=json_macro!(Self::list_agent_identities_in(&tx)?);
                let free=pool_store::free_slots(&tx)?;
                let mut physical=tx.prepare("SELECT r.slot,r.id,i.agent_ref,r.role,r.phase,h.host_session_ref
                    FROM pool_runs r LEFT JOIN pool_agent_runs i ON i.run_id=r.id
                    LEFT JOIN pool_host_session_refs h ON h.agent_ref=i.agent_ref
                    WHERE r.phase IN ('pending','accepted','connected','reconcile')").map_err(err)?;
                let routes=physical.query_map([],|r|Ok((r.get::<_,i64>(0)?,json_macro!({
                    "run_id":r.get::<_,String>(1)?,"agent_ref":r.get::<_,Option<String>>(2)?,
                    "role":r.get::<_,String>(3)?,"phase":r.get::<_,String>(4)?,
                    "agent_name":r.get::<_,Option<String>>(5)?
                })))).map_err(err)?.collect::<rusqlite::Result<std::collections::BTreeMap<_,_>>>().map_err(err)?;
                let mut previous=tx.prepare("SELECT l.slot,r.id,i.agent_ref,h.host_session_ref
                    FROM pool_slot_last_identity l JOIN pool_runs r ON r.id=l.run_id
                    JOIN pool_agent_runs i ON i.run_id=l.run_id
                    LEFT JOIN pool_host_session_refs h ON h.agent_ref=i.agent_ref").map_err(err)?;
                let previous=previous.query_map([],|r|Ok((r.get::<_,i64>(0)?,json_macro!({
                    "run_id":r.get::<_,String>(1)?,"agent_ref":r.get::<_,String>(2)?,
                    "agent_name":r.get::<_,Option<String>>(3)?
                })))).map_err(err)?.collect::<rusqlite::Result<std::collections::BTreeMap<_,_>>>().map_err(err)?;
                view["slot_directory"]=json_macro!(free.iter().enumerate().map(|(index,free)|
                    json_macro!({"slot_id":index+1,"available":free,"runtime":routes.get(&((index+1) as i64)),
                        "last_binding":previous.get(&((index+1) as i64))})
                ).collect::<Vec<_>>());
                let mut local=tx.prepare("SELECT r.slot,r.id,a.id,a.chat_id FROM pool_runs r
                    LEFT JOIN pool_assignments a ON a.run_id=r.id AND a.ended_at IS NULL
                    WHERE r.phase IN ('pending','accepted','connected','reconcile') ORDER BY r.slot LIMIT ?1").map_err(err)?;
                view["local_routes"]=json_macro!(local.query_map([pool::SLOT_COUNT],|r|Ok(json_macro!({
                    "slot":r.get::<_,i64>(0)?,"run_id":r.get::<_,String>(1)?,
                    "assignment_id":r.get::<_,Option<String>>(2)?,"chat_id":r.get::<_,Option<String>>(3)?
                }))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?);
                view
            }
            "history"=>{
                limit_keys(v,&["chat_id","before_id","limit"])?;
                let chat=string(v,"chat_id")?;
                require_active_chat(&tx,chat)?;
                let before=v.get("before_id").map(|i|i.as_i64().ok_or("Invalid before_id")).transpose()?;
                let limit=v.get("limit").map(|i|i.as_i64().ok_or("Invalid limit")).transpose()?;
                Self::public_history_in(&tx,chat,before,limit)?
            }
            "list_chats"=>{
                limit_keys(v,&["before_chat_id","limit","include_archived"])?;
                let before=v.get("before_chat_id").map(|i|i.as_str().filter(|s|s.len()<=64).ok_or("Invalid chat cursor")).transpose()?.unwrap_or("~");
                let limit=v.get("limit").map(|i|i.as_i64().filter(|n|(1..=16).contains(n)).ok_or("Use a page size from 1 to 16")).transpose()?.unwrap_or(8);
                let archived=v.get("include_archived").map(|i|i.as_bool().ok_or("include_archived must be a boolean")).transpose()?.unwrap_or(false);
                let mut query=tx.prepare("SELECT c.id,a.name,c.archived FROM pool_chats c JOIN agents a ON a.id=c.id
                    WHERE (?1 OR c.archived=0) AND c.id<?2
                    AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats x WHERE x.id=c.id)
                    ORDER BY c.id DESC LIMIT ?3").map_err(err)?;
                let mut chats=query.query_map(params![archived,before,limit+1],
                    |r|Ok(json_macro!({"chat_id":r.get::<_,String>(0)?,"title":r.get::<_,String>(1)?,"archived":r.get::<_,bool>(2)?}))).map_err(err)?
                    .collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
                let more=chats.len()>limit as usize;chats.truncate(limit as usize);
                let cursor=if more{chats.last().map(|x|x["chat_id"].clone())}else{None};
                json_macro!({"chats":chats,"next_before_chat_id":cursor,"has_more":more})
            }
            "open_chat"=>{
                limit_keys(v,&["chat_id"])?;
                let chat=string(v,"chat_id")?;
                require_active_chat(&tx,chat)?;
                let mut value=tx.query_row("SELECT c.id,a.name,c.archived FROM pool_chats c JOIN agents a ON a.id=c.id
                    WHERE c.id=?1 AND c.archived=0 AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats x WHERE x.id=c.id)",
                    [chat],|r|Ok(json_macro!({"chat_id":r.get::<_,String>(0)?,"title":r.get::<_,String>(1)?,"archived":r.get::<_,bool>(2)?}))).optional().map_err(err)?
                    .ok_or("This chat is no longer available")?;
                let revision:i64=tx.query_row("SELECT coalesce(max(revision),0)+1 FROM inbox_entries WHERE agent=?1",
                    [chat],|r|r.get(0)).map_err(err)?;
                value["next_revision"]=revision.into();
                value
            }
            "get_settings"=>{
                limit_keys(v,&["chat_id"])?;
                let chat=string(v,"chat_id")?;
                require_active_chat(&tx,chat)?;
                let mut result=Self::controller_chat_settings(&tx,chat)?;
                let mut stmt=tx.prepare("SELECT DISTINCT p.root FROM chat_projects p JOIN pool_chats c ON c.id=p.agent
                    WHERE c.archived=0 AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats x WHERE x.id=c.id) ORDER BY p.root LIMIT 100").map_err(err)?;
                let options=stmt.query_map([],|r|r.get::<_,String>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
                result["approved_project_options"]=json_macro!(options);
                result["available_updates"]=json_macro!(["title","detach_project","project_root","command_profile","forbid_project_writes","project_shortcut_add","project_shortcut_remove"]);
                result
            }
            "get_app_settings"=>{
                #[cfg(feature="desktop")]
                {
                    limit_keys(v,&[])?;
                    json_macro!({"language":self.desktop_language_in(&tx)?.as_deref().unwrap_or(self.desktop_locale_default()),
                        "notification_sound":self.desktop_sound(),"sound_persistence":"current_process"})
                }
                #[cfg(not(feature="desktop"))]
                {return Err("Desktop settings are unavailable".into());}
            }
            "find_repository"=>{
                limit_keys(v,&["chat_id","name"])?;
                let chat=string(v,"chat_id")?;
                require_active_chat(&tx,chat)?;
                let name=string(v,"name")?;
                let enrolled=Self::enrolled_workspace_db(&tx,chat)?.or(Self::shared_workspace_db(&tx)?);
                let project=Self::project_binding(&tx,chat)?;
                let Some(root)=project.as_deref().or(enrolled.as_deref()) else{
                    return Ok(json_macro!({"status":"no_approved_workspace","matches":[]}));
                };
                if project.is_none(){Self::validate_enrolled_workspace(std::path::Path::new(root))?;}
                let mut found=crate::project_context::discover_repositories(std::path::Path::new(root),name)?;
                found["status"]=json_macro!("searched");
                found
            }
            _=>unreachable!(),
        };
        tx.commit().map_err(err)?;
        Ok(result)
    }

    fn apply_admin_write(&self,action:&str,v:&Value)->Result<Value>{
        let keys:&[&str]=match action{
            "adopt_agent"=>&["request_id","agent_ref","previous_run_id","previous"],
            "enroll_agent"=>&["request_id","agent_ref","role","model"],
            "request_local_stop"=>&["request_id","run_id"],
            "free_slot"=>&["request_id","run_id","confirm_local_only"],
            "release_assignment"=>&["request_id","run_id","assignment_id"],
            "cancel_session_change"=>&["request_id","change_id","revision"],
            "request_session_change"=>&["request_id","run_id","kind"],
            "create_chat"=>&["request_id","title"],
            "archive_chat"=>&["chat_id","request_id","archived"],
            "set_orchestrator"=>&["request_id","enabled"],
            #[cfg(feature="desktop")]
            "update_app_settings"=>&["request_id","language","notification_sound"],
            "update_settings"=>&["chat_id","request_id","expected_revision","title","detach_project","project_root","revoke_local_commands","command_profile","forbid_project_writes","project_shortcut_add","project_shortcut_remove"],
            "delete_chat"=>&["chat_id","request_id","confirm_delete"],
            "select_recipient"=>&["chat_id","request_id","run_id"],
            "record_host"|"stop"|"restore"=>&["chat_id","request_id","run_id","host_ref"],
            "settle"=>&["chat_id","request_id","run_id","host_ref","host_state"],
            _=>return Err("Unknown administration action".into()),
        };
        limit_keys(v,keys)?;
        let request=string(v,"request_id")?;
        if Uuid::parse_str(request).is_err(){return Err("Provide a unique request UUID".into());}
        let digest=control::hash(&json(&(action,v))?);
        let mut pending_sound=None;
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        if let Some((prior,receipt))=tx.query_row("SELECT digest,receipt FROM pool_controller_action_requests WHERE request_id=?1",
            [request],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional().map_err(err)?{
            if prior!=digest{return Err("This request is already bound to different action or parameters".into());}
            return from_json(&receipt);
        }
        let chat_hint=v.get("chat_id").map(|value|value.as_str().ok_or("Invalid chat_id")).transpose()?;
        let chat_required=matches!(action,"archive_chat"|"delete_chat"|"select_recipient"|"update_settings");
        if chat_required && chat_hint.is_none(){return Err("Provide chat_id".into());}
        let lifecycle=matches!(action,"record_host"|"stop"|"settle"|"restore");
        if lifecycle && chat_hint.is_some(){
            let run=string(v,"run_id")?;
            let requested:Option<String>=tx.query_row("SELECT requested_chat FROM pool_runs WHERE id=?1",[run],|r|r.get(0))
                .optional().map_err(err)?.flatten();
            if requested.as_deref()!=chat_hint{return Err("Lifecycle chat hint does not match the exact run reservation.".into());}
        }
        let result=match action{
            "adopt_agent"=>Self::adopt_pending_agent_metadata_in(&tx,string(v,"agent_ref")?,string(v,"previous_run_id")?,string(v,"previous")?)?,
            "enroll_agent"=>Self::create_agent_identity_in(&tx,string(v,"agent_ref")?,string(v,"role")?,string(v,"model")?)?,
            "free_slot"=>{
                let run=string(v,"run_id")?;
                let confirm=v.get("confirm_local_only").map(|v|v.as_bool().ok_or("confirm_local_only must be a boolean")).transpose()?.unwrap_or(false);
                let changed=Self::forget_pool_runtime_in(&tx,run,confirm,"admin_action")?;
                json_macro!({"run_id":run,"slot_freed_locally":changed,"host_stopped":false,
                    "host_state_verified":false,"host_started":false})
            }
            "request_session_change"=>{
                let run=string(v,"run_id")?;
                let kind=string(v,"kind")?;
                if !matches!(kind,"restore"|"reset"){return Err("Choose restore or reset".into());}
                let id=Self::queue_pool_replacement_in(&tx,run,kind,Some("admin_action"))?;
                json_macro!({"run_id":run,"change_id":id,"kind":kind,"host_stopped":false,"host_started":false})
            }
            "cancel_session_change"=>{
                let id=string(v,"change_id")?;
                let rev=v.get("revision").and_then(Value::as_i64).ok_or("Provide the exact session-change revision")?;
                let retained=Self::cancel_pool_session_change_in(&tx,id,rev,"admin_action")?;
                json_macro!({"change_id":id,"cancelled":true,"replacement_needs_reconciliation":retained,"host_stopped":false})
            }
            "release_assignment"=>{
                let run=string(v,"run_id")?;
                let assignment=string(v,"assignment_id")?;
                if !pool_store::pool_assignment(&tx,run)?.is_some_and(|a|a.id==assignment){
                    return Err("The exact local assignment is no longer active".into());
                }
                if control::operations_pending(&tx,assignment)? ||
                    tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_assignments a JOIN chat_questions q
                        ON q.agent=a.chat_id WHERE a.id=?1 AND q.status='pending')",[assignment],|r|r.get::<_,bool>(0)).map_err(err)?{
                    return Err("Release requires no pending operations or open questions".into());
                }
                Self::release_pool_assignment_in(&tx,run,assignment,"admin_action")?;
                json_macro!({"run_id":run,"assignment_id":assignment,"assignment_released":true,"host_stopped":false})
            }
            "request_local_stop"=>{
                let run=string(v,"run_id")?;
                let created=control::queue_stop(&tx,run,"admin_action","Administration requested a graceful stop; host termination not established")?;
                json_macro!({"run_id":run,"stop_request_created":created,"host_stopped":false})
            }
            "set_orchestrator"=>{
                let enabled=v.get("enabled").and_then(Value::as_bool).ok_or("Provide enabled boolean")?;
                Self::set_pool_orchestrator_in(&tx,enabled)?;
                json_macro!({"orchestrator_enabled":enabled})
            }
            "archive_chat"=>{
                let chat=chat_hint.unwrap();
                require_live_chat(&tx,chat)?;
                let archived=v.get("archived").and_then(Value::as_bool).ok_or("Provide archived boolean")?;
                Self::archive_pool_chat_in(&tx,chat,archived)?;
                Self::audit(&tx,chat,"admin.chat_archive_changed",None,None,"admin_action")?;
                json_macro!({"chat_id":chat,"archived":archived})
            }
            "update_settings"=>self.update_admin_chat_settings(&tx,chat_hint.unwrap(),v)?,
            "create_chat"=>{
                let title=string(v,"title")?.trim();
                if title.is_empty()||title.len()>160||title.chars().any(char::is_control){return Err("Use a chat title of 1–160 UTF-8 bytes".into());}
                let new=format!("chat-{}",Uuid::new_v4().simple());
                tx.execute("INSERT INTO agents(id,name,resume) VALUES(?1,?2,?3)",params![new,title,approval::nonce()?]).map_err(err)?;
                tx.execute("INSERT INTO pool_chats(id,is_main) VALUES(?1,0)",[&new]).map_err(err)?;
                Self::install_new_chat_access_defaults(&tx,&new)?;
                json_macro!({"chat_id":new,"title":title,"created":true})
            }
            "delete_chat"=>{
                let chat=chat_hint.unwrap();
                require_live_chat(&tx,chat)?;
                if v.get("confirm_delete")!=Some(&Value::Bool(true)){
                    return Err("Chat deletion removes local messages. Send a new explicitly confirmed exact request with confirm_delete=true.".into());
                }
                Self::audit(&tx,chat,"admin.chat_delete_confirmed",None,None,"admin_action")?;
                Self::delete_pool_chat_in(&tx,chat)?;
                json_macro!({"chat_id":chat,"removed_from_active_chats":true,"history_preserved":false,"mode":"delete"})
            }
            "select_recipient"=>self.select_admin_recipient(&tx,chat_hint.unwrap(),v)?,
            "update_app_settings"=>{
                #[cfg(feature="desktop")]
                {
                    match (v.get("language"),v.get("notification_sound")){
                        (Some(language),None)=>self.set_desktop_language_in(&tx,language.as_str().ok_or("Choose en or ru")?)?,
                        (None,Some(sound))=>pending_sound=Some(sound.as_bool().ok_or("notification_sound must be boolean")?),
                        _=>return Err("Set exactly one desktop preference".into()),
                    }
                    json_macro!({"language":self.desktop_language_in(&tx)?.as_deref().unwrap_or(self.desktop_locale_default()),
                        "notification_sound":pending_sound.unwrap_or_else(||self.desktop_sound()),"sound_persistence":"current_process"})
                }
                #[cfg(not(feature="desktop"))]
                {return Err("Desktop settings are unavailable".into());}
            }
            "record_host"|"stop"|"settle"|"restore"=>self.admin_host_lifecycle(&tx,action,v)?,
            _=>unreachable!(),
        };
        tx.execute("INSERT INTO pool_controller_action_requests(request_id,digest,receipt,created_at) VALUES(?1,?2,?3,unixepoch())",
            params![request,digest,json(&result)?]).map_err(err)?;
        tx.commit().map_err(err)?;
        if action=="delete_chat"{let _=Self::collect_artifact_objects_in(&db);}
        #[cfg(feature="desktop")]
        if action=="update_app_settings"{
            if let Some(enabled)=pending_sound{self.set_desktop_sound(enabled);}else{self.notify_desktop_preferences();}
        }
        self.bump_agent_pass_generation();
        self.2.notify_waiters();
        Ok(result)
    }

    fn update_admin_chat_settings(&self,tx:&Connection,chat:&str,v:&Value)->Result<Value>{
        require_active_chat(tx,chat)?;
        let view=Self::controller_chat_settings(tx,chat)?;
        if v.get("expected_revision")!=view.get("revision"){
            return Err("Chat settings changed; reload settings before updating".into());
        }
        if !["title","detach_project","project_root","revoke_local_commands","command_profile","forbid_project_writes","project_shortcut_add","project_shortcut_remove"].iter().any(|k|v.get(*k).is_some()){
            return Err("Provide an explicit chat settings change".into());
        }
        for (name,add) in [("project_shortcut_add",true),("project_shortcut_remove",false)]{
            if let Some(value)=v.get(name){
                let root=value.as_str().ok_or("Provide the exact project shortcut path")?;
                if add{
                    let known=tx.query_row("SELECT EXISTS(SELECT 1 FROM chat_projects p JOIN pool_chats c ON c.id=p.agent
                        WHERE p.root=?1 AND c.archived=0 AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats d WHERE d.id=c.id))",
                        [root],|r|r.get::<_,bool>(0)).map_err(err)?;
                    if !known{return Err("Use an existing active Agent Chat project binding".into());}
                }
                Self::change_project_shortcut_in(tx,chat,std::path::Path::new(root),add)?;
            }
        }
        let flag=|name:&str|v.get(name).map(|p|p.as_bool().filter(|n|*n)
            .ok_or("Only explicit true is accepted for detaching or revoking")).transpose().map_err(str::to_owned);
        let detach=flag("detach_project")?.is_some();
        let revoke=flag("revoke_local_commands")?.is_some();
        let bind=v.get("project_root").map(|p|->Result<&str>{
            let wanted=p.as_str().ok_or("Project must be an exact approved binding")?;
            let known=tx.query_row("SELECT EXISTS(SELECT 1 FROM chat_projects p JOIN pool_chats c ON c.id=p.agent
                WHERE p.root=?1 AND c.archived=0 AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats d WHERE d.id=c.id))",
                [wanted],|r|r.get::<_,bool>(0)).map_err(err)?;
            if !known{return Err("Choose an existing active Agent Chat project binding".into());}
            let actual=crate::project_context::canonical_directory(std::path::Path::new(wanted))?;
            if actual.to_str()!=Some(wanted){return Err("The approved binding no longer resolves to the same folder".into());}
            Ok(wanted)
        }).transpose()?;
        if detach&&bind.is_some(){return Err("Detach or attach the project, not both".into());}
        let change_binding=if let Some(root)=bind{view["selected_project"].as_str()!=Some(root)}else{detach&&!view["selected_project"].is_null()};
        if change_binding&&tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_assignments a WHERE a.chat_id=?1 AND a.ended_at IS NULL)
             OR EXISTS(SELECT 1 FROM pool_runs WHERE requested_chat=?1 AND phase IN ('pending','accepted','connected','reconcile'))
             OR EXISTS(SELECT 1 FROM proxy_calls pc JOIN messages m ON m.id=pc.message_id WHERE m.agent=?1 AND pc.status='running')",
             [chat],|r|r.get::<_,bool>(0)).map_err(err)?{
            return Err("Settle the exact active assignment or reserved host before detaching its project".into());
        }
        if let Some(title)=v.get("title"){
            let title=title.as_str().ok_or("Title must be a string")?.trim();
            if title.is_empty()||title.len()>160||title.chars().any(char::is_control){return Err("Use a chat title of 1–160 UTF-8 bytes".into());}
            tx.execute("UPDATE agents SET name=?2 WHERE id=?1",params![chat,title]).map_err(err)?;
        }
        if revoke||change_binding{
            if tx.execute("DELETE FROM pool_host_profiles WHERE chat=?1",[chat]).map_err(err)?>0{
                Self::advance_managed_execution_epoch(tx,chat)?;
                Self::expire_queued_managed_host_operations(tx,chat,"Local commands revoked by administration settings request")?;
            }
        }
        if change_binding{
            Self::revoke_proxy(tx,chat)?;
            Self::revoke_execution_for_project(tx,chat)?;
            tx.execute("DELETE FROM pool_project_access WHERE assignment_id IN (SELECT id FROM pool_assignments WHERE chat_id=?1)",[chat]).map_err(err)?;
            if let Some(root)=bind{
                tx.execute("INSERT INTO chat_projects(agent,root) VALUES(?1,?2) ON CONFLICT(agent) DO UPDATE SET root=excluded.root",
                    params![chat,root]).map_err(err)?;
            }else{tx.execute("DELETE FROM chat_projects WHERE agent=?1",[chat]).map_err(err)?;}
        }
        if let Some(value)=v.get("forbid_project_writes"){
            let forbid=value.as_bool().ok_or("forbid_project_writes must be a boolean")?;
            let root=Self::project_binding(tx,chat)?.ok_or("Project write policy needs a selected project")?;
            Self::apply_project_write_policy_in(tx,chat,&root,forbid)?;
        }
        if let Some(value)=v.get("command_profile"){
            let profile=value.as_str().ok_or("Choose restricted or full")?;
            Self::set_admin_command_profile_in(tx,chat,profile)?;
        }
        Self::audit(tx,chat,"admin.chat_settings_updated",None,None,"admin_action")?;
        Ok(json_macro!({"settings":Self::controller_chat_settings(tx,chat)?}))
    }

    fn select_admin_recipient(&self,tx:&Connection,chat:&str,v:&Value)->Result<Value>{
        require_active_chat(tx,chat)?;
        let run=string(v,"run_id")?;
        let leader_chat=Self::pool_leader_chat_id(tx)?.as_deref()==Some(chat);
        let expected_role=if leader_chat{pool::LEADER}else{pool::WORKER};
        let ready=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_runs WHERE id=?1 AND role=?2 AND phase='connected'
            AND lease_expires_at>unixepoch() AND last_seen>=unixepoch()-?3)",
            params![run,expected_role,pool::HEARTBEAT_SECONDS],|r|r.get::<_,bool>(0)).map_err(err)?;
        if !ready{return Err("Select an exact connected recipient of the appropriate role".into());}
        let assignment=if let Some(a)=pool_store::pool_assignment(tx,run)?{
            if a.chat_id!=chat{return Err("The agent already has an active assignment in another chat".into());}
            a.id
        }else if leader_chat{
            return Err("The Leader is not assigned to its dedicated chat".into());
        }else{
            Self::claim_worker_for_owner_send(tx,run,chat)?
        };
        let rev=tx.query_row("SELECT coalesce(max(revision),0)+1 FROM inbox_entries WHERE agent=?1",
            [chat],|r|r.get::<_,i64>(0)).map_err(err)?;
        Ok(json_macro!({"run_id":run,"chat_id":chat,"assignment_id":assignment,"next_revision":rev,"selected":true,"host_claimed":false}))
    }

    fn admin_host_lifecycle(&self,tx:&Connection,action:&str,v:&Value)->Result<Value>{
        let run=string(v,"run_id")?;
        let reference=string(v,"host_ref")?;
        if reference.is_empty()||reference.len()>192||!reference.bytes().all(|b|b.is_ascii_alphanumeric()||b"._-:/".contains(&b)){
            return Err("Use only the exact opaque host route, never credentials".into());
        }
        let hash=control::hash(reference);
        let (phase,model,slot,run_chat,role):(String,String,i64,Option<String>,String)=tx.query_row(
            "SELECT phase,model,slot,requested_chat,role FROM pool_runs WHERE id=?1",[run],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional().map_err(err)?
            .ok_or("This exact Worker run is not controllable")?;
        if v.get("chat_id").is_some_and(|c|c.as_str()!=run_chat.as_deref()){
            return Err("Lifecycle chat hint does not match the exact run reservation.".into());
        }
        let report=tx.query_row("SELECT host_hash,host_state FROM pool_run_host_reports WHERE run=?1",[run],
            |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional().map_err(err)?;
        match action{
            "record_host"=>{
                if let Some((prior,state))=&report{
                    if prior!=&hash{return Err("The host reference does not match the recorded exact run".into());}
                    if state!="launch_reported"{return Err("This host already has a recorded lifecycle phase".into());}
                }
                let conflict=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_run_host_reports h WHERE h.run<>?1 AND h.host_hash=?2
                    AND h.host_state NOT IN ('completed','stopped','absent'))",params![run,hash],|r|r.get::<_,bool>(0)).map_err(err)?;
                if conflict{return Err("This host reference already belongs to a different or unsettled operation".into());}
                tx.execute("INSERT INTO pool_run_host_reports(run,host_hash,host_state) VALUES(?1,?2,'launch_reported')
                    ON CONFLICT(run) DO UPDATE SET host_hash=excluded.host_hash,host_state='launch_reported'",params![run,hash]).map_err(err)?;
                Ok(json_macro!({"run_id":run,"host_state":"launch_reported","local_phase":phase,"host_report_independently_verified":false}))
            }
            "stop"=>{
                let Some((prior,state))=&report else{return Err("Record the exact run host reference before requesting stop".into());};
                if prior!=&hash{return Err("The host reference does not match the recorded exact run".into());}
                if !matches!(state.as_str(),"launch_reported"|"stop_requested"){return Err("This host already has a terminal observation".into());}
                if matches!(phase.as_str(),"connected"|"accepted"|"reconcile"){
                    control::queue_stop(tx,run,"admin_action","Administration requested graceful stop for exact host; terminal state unverified")?;
                }
                tx.execute("UPDATE pool_run_host_reports SET host_state='stop_requested' WHERE run=?1",[run]).map_err(err)?;
                Ok(json_macro!({"run_id":run,"stop_requested":true,"host_stopped":false}))
            }
            "settle"=>{
                let Some((prior,state))=&report else{return Err("Record the exact run host reference before settlement".into());};
                if prior!=&hash{return Err("The host reference does not match the recorded exact run".into());}
                let terminal=string(v,"host_state")?;
                if !HOST_TERMINAL.contains(&terminal)||state!="stop_requested"{
                    return Err("Use a verified terminal observation of the exact host after requesting stop".into());
                }
                if !matches!(phase.as_str(),"disconnected"|"reconcile") || pool_store::pool_assignment(tx,run)?.is_some(){
                    return Err("Settlement requires the exact run to have disconnected without an active assignment".into());
                }
                let fresh=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_runs WHERE id=?1 AND phase='connected' AND
                    lease_expires_at>unixepoch() AND last_seen>=unixepoch()-?2)",params![run,pool::HEARTBEAT_SECONDS],|r|r.get::<_,bool>(0)).map_err(err)?;
                if fresh{return Err("Worker still contacts Agent Chat: wait for graceful disconnect before reporting terminal".into());}
                if let Some(stop)=control::stop_id(tx,run)?{
                    control::transition(tx,&stop,"confirmed","admin_action","Reported exact host terminal state; app did not stop host")?;
                }
                tx.execute("UPDATE pool_stop_requests SET phase='reported_stopped',invitation_hash=NULL WHERE run_id=?1",[run]).map_err(err)?;
                tx.execute("UPDATE pool_runs SET phase='disconnected',invitation_hash=NULL,runtime_hash=NULL WHERE id=?1",[run]).map_err(err)?;
                tx.execute("UPDATE pool_run_host_reports SET host_state=?2 WHERE run=?1",params![run,terminal]).map_err(err)?;
                Ok(json_macro!({"run_id":run,"local_phase":"disconnected","host_state_reported":terminal,"host_report_independently_verified":false}))
            }
            "restore"=>{
                let Some((prior,state))=&report else{return Err("Reconcile the exact old host before reserving a replacement".into());};
                if prior!=&hash{return Err("The host reference does not match the recorded exact run".into());}
                if !HOST_TERMINAL.contains(&state.as_str())||phase!="disconnected"{
                    return Err("Reconcile the exact old host before reserving a replacement".into());
                }
                let identity=tx.query_row("SELECT ar.agent_ref FROM pool_agent_runs ar JOIN pool_agent_identities i ON i.agent_ref=ar.agent_ref
                    WHERE ar.run_id=?1",[run],|r|r.get::<_,String>(0)).optional().map_err(err)?
                    .ok_or("This historical run has no enrolled identity; enrollment is required before a new runtime")?;
                let already=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_agent_runs ar JOIN pool_runs r ON r.id=ar.run_id
                    WHERE ar.agent_ref=?1 AND r.phase IN ('connected','reconcile','pending','accepted'))",[&identity],|r|r.get::<_,bool>(0)).map_err(err)?;
                if already{return Err("This agent already has an active or unreconciled local runtime".into());}
                Ok(json_macro!({"agent_ref":identity,"previous_run_id":run,"preferred_slot_id":slot,"model":model,"role":role,
                    "host_state_reported":state,"host_started":false,"host_report_independently_verified":false,
                    "next_action":if role==pool::LEADER{"request_owner_confirmed_transport_recovery"}else{"connect_new_worker"}}))
            }
            _=>unreachable!(),
        }
    }

    fn controller_chat_settings(db:&Connection,chat:&str)->Result<Value>{
        let (title,root,profile,parallel,blocked,write_epoch):(String,Option<String>,Option<String>,bool,bool,i64)=db.query_row(
            "SELECT a.name,p.root,h.profile_id,coalesce(h.mode='host_parallel',0),coalesce(w.forbid,0),coalesce(w.epoch,0)
             FROM agents a LEFT JOIN chat_projects p ON p.agent=a.id LEFT JOIN pool_host_profiles h ON h.chat=a.id
             LEFT JOIN pool_project_write_policy w ON w.root=p.root WHERE a.id=?1",[chat],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))).map_err(err)?;
        let shortcuts=Self::project_shortcuts_in(db,chat)?;
        let rev=control::hash(&json(&(chat,&title,&root,&profile,parallel,blocked,write_epoch,&shortcuts))?);
        Ok(json_macro!({"chat_id":chat,"title":title,"selected_project":root,"project_shortcuts":shortcuts,"command_profile":Self::managed_host_profile_kind(db,chat)?,
            "local_commands_profile_present":profile.is_some(),"local_commands_parallel_configured":parallel,
            "selected_project_write_forbidden":blocked,"revision":rev,
            "available_updates":["title","detach_project","project_root","revoke_local_commands"]}))
    }
}
