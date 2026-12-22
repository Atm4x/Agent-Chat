//! Local effects of a desktop-approved, signed Dot request.
use super::{controller_access::ControllerAccessScope,pool_control as control,pool_store,*};
use crate::pool;
use serde_json::{Value,json};

fn string<'a>(input:&'a Value,key:&str)->Result<&'a str>{
    input.get(key).and_then(Value::as_str).ok_or_else(||format!("Provide {key}"))
}
fn limit_keys(input:&Value,keys:&[&str])->Result<()>{
    if input.as_object().is_none_or(|o|o.keys().any(|k|!keys.contains(&k.as_str()))){
        return Err("Unexpected parameters for this signed Dot action".into());
    }
    Ok(())
}
const HOST_TERMINAL:&[&str]=&["completed","stopped","absent"];

impl Store{
    #[cfg(test)]
    pub(crate) fn fixture_native_dot_stale(&self, run: &str) -> Result<()> {
        self.0.lock().unwrap().execute("UPDATE pool_runs SET last_seen=0 WHERE id=?1",[run]).map_err(err)?;
        Ok(())
    }
    pub(super) fn init_controller_actions(db:&Connection)->Result<()>{
        db.execute_batch("CREATE TABLE IF NOT EXISTS pool_native_dot_runs(
            run TEXT PRIMARY KEY REFERENCES pool_runs(id), grant_id TEXT NOT NULL REFERENCES pool_dot_access_grants(id),
            claim_id TEXT NOT NULL, host_hash TEXT, host_state TEXT NOT NULL DEFAULT 'not_reported',
            old_run TEXT UNIQUE REFERENCES pool_native_dot_runs(run));
        CREATE TABLE IF NOT EXISTS pool_admin_dot_senders(
            run TEXT PRIMARY KEY REFERENCES pool_runs(id), chat TEXT NOT NULL REFERENCES pool_chats(id),
            grant_id TEXT NOT NULL REFERENCES pool_dot_access_grants(id), claim_id TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS pool_native_dot_chats(
            chat TEXT PRIMARY KEY REFERENCES pool_chats(id), grant_id TEXT NOT NULL REFERENCES pool_dot_access_grants(id));
        CREATE TABLE IF NOT EXISTS pool_native_dot_requests(
            grant_id TEXT NOT NULL REFERENCES pool_dot_access_grants(id), request_id TEXT NOT NULL,
            digest TEXT NOT NULL, receipt TEXT NOT NULL,
            PRIMARY KEY(grant_id,request_id));").map_err(err)
    }
    pub(super) fn require_controller_launch_invitation(db:&Connection,run:&str)->Result<()>{
        let live=db.query_row("SELECT g.id IS NOT NULL FROM pool_native_dot_runs n
            LEFT JOIN pool_dot_access_grants g ON g.id=n.grant_id AND g.revoked_at IS NULL AND g.expires_at>unixepoch() WHERE n.run=?1",[run],|r|r.get::<_,bool>(0))
            .optional().map_err(err)?;
        if live==Some(false){return Err("Dot's local access for this exact invitation is no longer active".into());}
        Ok(())
    }

    pub(crate) fn apply_controller_action(&self,scope:&ControllerAccessScope,action:&str,v:&Value,ordinary_slot:bool)->Result<Value>{
        self.require_app_running()?;
        let selected=v.get("chat_id").map(|value|value.as_str().ok_or("Invalid chat_id")).transpose()?;
        let lifecycle=matches!(action,"record_host"|"stop"|"settle"|"restore"|"request_local_stop"|"release_assignment"|"cancel_session_change"|"request_session_change"|"free_slot");
        let scoped_chat=scope.chat_id.as_deref();
        let destination=selected.or(scoped_chat);
        let chat=destination.unwrap_or_default();
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let grant_sql=if lifecycle {"SELECT EXISTS(SELECT 1 FROM pool_dot_access_grants WHERE id=?1 AND chat IS ?2 AND revoked_at IS NULL AND expires_at>unixepoch())"} else {"SELECT EXISTS(SELECT 1 FROM pool_dot_access_grants_live WHERE id=?1 AND chat IS ?2)"};
        let in_scope=|tx:&Connection| tx.query_row(grant_sql,
            params![scope.grant_id,scope.chat_id],|r|r.get::<_,bool>(0)).map_err(err);
        if !in_scope(&tx)?{return Err("The signed Dot grant is no longer active".into());}
        let admin=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_dot_app_admin WHERE id=?1)",
            [&scope.grant_id],|r|r.get::<_,bool>(0)).map_err(err)?;
        if admin!=scoped_chat.is_none(){return Err("Dot grant has an invalid authority scope".into());}
        if admin&&!lifecycle&&!matches!(action,"list_chats"|"archive_chat"|"delete_chat")&&!tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_chats c WHERE c.id=?1
            AND c.archived=0 AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats x WHERE x.id=c.id))",
            [chat],|r|r.get::<_,bool>(0)).map_err(err)? && selected.is_some(){
            return Err("The requested chat is not active".into());
        }
        if !admin && !lifecycle && Some(chat)!=scoped_chat && !tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_native_dot_chats d
            JOIN pool_chats c ON c.id=d.chat AND c.archived=0 LEFT JOIN chat_projects p ON p.agent=d.chat
            WHERE d.grant_id=?1 AND d.chat=?2 AND (p.root IS ?3 OR p.root IS NULL) AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats x WHERE x.id=d.chat))",
            params![scope.grant_id,chat,scope.workspace_root],|r|r.get::<_,bool>(0)).map_err(err)?{
            return Err("This chat is not in the approved Dot scope".into());
        }
        #[cfg(feature="desktop")]
        if action=="get_app_settings" {
            if !admin{return Err("Application administrator required".into());}
            limit_keys(v,&[])?;
            return Ok(json!({"language":self.desktop_language_in(&tx)?.as_deref().unwrap_or(self.desktop_locale_default()),
                "notification_sound":self.desktop_sound(),"sound_persistence":"current_process"}));
        }
        if action=="find_repository"{
            limit_keys(v,&["chat_id","name"])?;
            if admin {string(v,"chat_id")?;}
            let name=string(v,"name")?;
            let enrolled=Self::enrolled_workspace_db(&tx,chat)?.or(Self::shared_workspace_db(&tx)?);
            let project=if admin{Self::project_binding(&tx,chat)?}else{scope.workspace_root.clone()};
            let Some(root)=project.as_deref().or(enrolled.as_deref()) else{
                return Ok(json!({"status":"no_approved_workspace","matches":[]}));
            };
            if project.is_none(){Self::validate_enrolled_workspace(std::path::Path::new(root))?;}
            let mut found=crate::project_context::discover_repositories(std::path::Path::new(root),name)?;
            found["status"]=json!("searched");
            return Ok(found);
        }
        if action=="get_settings"{
            limit_keys(v,&["chat_id"])?;string(v,"chat_id")?;
            let mut result=Self::controller_chat_settings(&tx,chat)?;
            let options=if admin{
                let mut stmt=tx.prepare("SELECT DISTINCT p.root FROM chat_projects p JOIN pool_chats c ON c.id=p.agent
                   WHERE c.archived=0 AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats x WHERE x.id=c.id) ORDER BY p.root LIMIT 100").map_err(err)?;
                stmt.query_map([],|r|r.get::<_,String>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?
            } else {scope.workspace_root.iter().cloned().collect()};
            result["approved_project_options"]=json!(options);
            if admin {result["available_updates"]=json!(["title","detach_project","project_root","command_profile","forbid_project_writes","project_shortcut_add","project_shortcut_remove"]);}
            return Ok(result);
        }
        if action=="list_chats" || action=="open_chat"{
            if action=="list_chats"{limit_keys(v,&["before_chat_id","limit","include_archived"])?;}else{limit_keys(v,&["chat_id"])?;string(v,"chat_id")?;}
            let archived=admin&&v.get("include_archived")==Some(&Value::Bool(true));
            let n=v.get("limit").map(|i|i.as_i64().filter(|n|(1..=16).contains(n)).ok_or("Use a page size from 1 to 16")).transpose()?.unwrap_or(8);
            let before=v.get("before_chat_id").map(|i|i.as_str().filter(|s|s.len()<=64).ok_or("Invalid chat cursor")).transpose()?.unwrap_or("~");
            let mut query=tx.prepare("SELECT c.id,a.name,c.archived FROM pool_chats c JOIN agents a ON a.id=c.id
                LEFT JOIN chat_projects p ON p.agent=c.id WHERE (?8 OR c.archived=0) AND c.id<?3 AND (?7 OR p.root IS ?4 OR p.root IS NULL)
                AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats x WHERE x.id=c.id)
                AND (?7 OR c.id=?1 OR EXISTS(SELECT 1 FROM pool_native_dot_chats n WHERE n.chat=c.id AND n.grant_id=?2))
                AND (?5 IS NULL OR c.id=?5) ORDER BY c.id DESC LIMIT ?6").map_err(err)?;
            let exact=(action=="open_chat").then_some(chat);
            let mut chats=query.query_map(params![scope.chat_id,scope.grant_id,before,scope.workspace_root,exact,n+1,admin,archived],
                |r|Ok(json!({"chat_id":r.get::<_,String>(0)?,"title":r.get::<_,String>(1)?,"archived":r.get::<_,bool>(2)?}))).map_err(err)?
                .collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
            if action=="open_chat"{
                let mut value=chats.pop().ok_or("This approved chat is no longer available")?;
                let revision=tx.query_row("SELECT coalesce(max(revision),0)+1 FROM inbox_entries WHERE agent=?1",
                    [chat],|r|r.get::<_,i64>(0)).map_err(err)?;
                value["next_revision"]=revision.into();
                return Ok(value);
            }
            let more=chats.len()>n as usize;chats.truncate(n as usize);
            let cursor=if more{chats.last().map(|x|x["chat_id"].clone())}else{None};
            return Ok(json!({"chats":chats,"next_before_chat_id":cursor,"has_more":more}));
        }
        if action=="snapshot"||action=="history"{
            if action=="snapshot"{limit_keys(v,&[])?;}else{limit_keys(v,&["chat_id","before_id","limit"])?;string(v,"chat_id")?;}
            let mut view=Self::scoped_host_read_in(&tx,(chat.to_owned(),scope.expires_at),action,
                v.get("chat_id").and_then(Value::as_str),
                v.get("before_id").map(|i|i.as_i64().ok_or("Invalid before_id")).transpose()?,
                v.get("limit").map(|i|i.as_i64().ok_or("Invalid limit")).transpose()?)?;
            if action=="snapshot"{
                let mut stmt=tx.prepare("SELECT n.run,r.slot,r.model,r.phase,n.claim_id,n.host_state,n.host_hash IS NOT NULL,r.role
                    FROM pool_native_dot_runs n JOIN pool_runs r ON r.id=n.run
                    WHERE n.grant_id=?1 AND NOT EXISTS(SELECT 1 FROM pool_native_dot_runs t WHERE t.old_run=n.run)
                    ORDER BY r.slot LIMIT ?2").map_err(err)?;
                let rows=stmt.query_map(params![scope.grant_id,pool::SLOT_COUNT], |r|Ok(json!({
                    "run_id":r.get::<_,String>(0)?,"slot":r.get::<_,i64>(1)?,"model":r.get::<_,String>(2)?,
                    "phase":r.get::<_,String>(3)?,"claim_id":r.get::<_,String>(4)?,"host_state":r.get::<_,String>(5)?,
                    "host_ref_recorded":r.get::<_,bool>(6)?,"role":r.get::<_,String>(7)?
                }))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
                view["chat_id"]=json!(scoped_chat);
                view["authority_scope"]=json!(if admin{"application_admin"}else{"chat"});
                view["controlled_runs"]=json!(rows);
                if admin {
                    view["orchestrator_enabled"]=json!(control::orchestrator_preference(&tx)?);
                    view["leader_chat_id"]=json!(Self::pool_leader_chat_id(&tx)?);
                    let mut changes=tx.prepare("SELECT id,run_id,kind,state,revision FROM pool_controls
                        WHERE kind IN ('restore','reset') AND state IN ('pending','accepted') ORDER BY rowid DESC LIMIT ?1").map_err(err)?;
                    view["pending_session_changes"]=json!(changes.query_map([pool::SLOT_COUNT],|r|Ok(json!({
                        "change_id":r.get::<_,String>(0)?,"run_id":r.get::<_,String>(1)?,"kind":r.get::<_,String>(2)?,
                        "state":r.get::<_,String>(3)?,"revision":r.get::<_,i64>(4)?
                    }))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?);

                    let mut local=tx.prepare("SELECT r.slot,r.id,a.id,a.chat_id FROM pool_runs r
                       LEFT JOIN pool_assignments a ON a.run_id=r.id AND a.ended_at IS NULL
                       WHERE r.phase IN ('pending','accepted','connected','reconcile') ORDER BY r.slot LIMIT ?1").map_err(err)?;
                    view["agent_identities"]=json!(Self::list_agent_identities_in(&tx)?);
                    let free=pool_store::free_slots(&tx)?;
                    let mut physical=tx.prepare("SELECT r.slot,r.id,i.agent_ref,r.role,r.phase,h.host_session_ref
                        FROM pool_runs r LEFT JOIN pool_agent_runs i ON i.run_id=r.id
                        LEFT JOIN pool_host_session_refs h ON h.agent_ref=i.agent_ref
                        WHERE r.phase IN ('pending','accepted','connected','reconcile')").map_err(err)?;
                    let routes=physical.query_map([],|r|Ok((r.get::<_,i64>(0)?,json!({
                        "run_id":r.get::<_,String>(1)?,"agent_ref":r.get::<_,Option<String>>(2)?,
                        "role":r.get::<_,String>(3)?,"phase":r.get::<_,String>(4)?,
                        "agent_name":r.get::<_,Option<String>>(5)?
                    })))).map_err(err)?.collect::<rusqlite::Result<std::collections::BTreeMap<_,_>>>().map_err(err)?;
                    let mut previous=tx.prepare("SELECT l.slot,r.id,i.agent_ref,h.host_session_ref
                        FROM pool_slot_last_identity l JOIN pool_runs r ON r.id=l.run_id
                        JOIN pool_agent_runs i ON i.run_id=l.run_id
                        LEFT JOIN pool_host_session_refs h ON h.agent_ref=i.agent_ref").map_err(err)?;
                    let previous=previous.query_map([],|r|Ok((r.get::<_,i64>(0)?,json!({
                        "run_id":r.get::<_,String>(1)?,"agent_ref":r.get::<_,String>(2)?,
                        "agent_name":r.get::<_,Option<String>>(3)?
                    })))).map_err(err)?.collect::<rusqlite::Result<std::collections::BTreeMap<_,_>>>().map_err(err)?;
                    view["slot_directory"]=json!(free.iter().enumerate().map(|(index,free)|
                        json!({"slot_id":index+1,"available":free,"runtime":routes.get(&((index+1) as i64)),
                            "last_binding":previous.get(&((index+1) as i64))})
                    ).collect::<Vec<_>>());
                    view["local_routes"]=json!(local.query_map([pool::SLOT_COUNT],|r|Ok(json!({
                        "slot":r.get::<_,i64>(0)?,"run_id":r.get::<_,String>(1)?,
                        "assignment_id":r.get::<_,Option<String>>(2)?,"chat_id":r.get::<_,Option<String>>(3)?
                    }))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?);
                }

                if let Some(chat)=scoped_chat {
                    view["next_revision"]=tx.query_row("SELECT coalesce(max(revision),0)+1 FROM inbox_entries WHERE agent=?1",
                        [chat],|r|r.get::<_,i64>(0)).map_err(err)?.into();
                }
            }
            return Ok(view)
        }
        let keys:&[&str]=match action{
            "adopt_agent"=>&["request_id","agent_ref","previous_run_id","previous","credential_hash"],
            "enroll_agent"|"rotate_agent"=>&["request_id","agent_ref","credential_hash","role","model"],
            "reserve"=>&["chat_id","request_id","slot","model"],
            "choose_leader"=>&["request_id","model"],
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
            _=>return Err("Unknown signed Dot action".into()),
        };
        limit_keys(v,keys)?;
        if !matches!(action,"create_chat"|"set_orchestrator"|"choose_leader"|"update_app_settings"|"enroll_agent"|"rotate_agent"|"adopt_agent")
            && !(admin&&action=="reserve") && !lifecycle {string(v,"chat_id")?;}
        let request=string(v,"request_id")?;
        if Uuid::parse_str(request).is_err(){return Err("Provide a unique request UUID".into());}
        let digest=control::hash(&json(&(action,v))?);
        if let Some((prior,receipt))=tx.query_row("SELECT digest,receipt FROM pool_native_dot_requests WHERE grant_id=?1 AND request_id=?2",
            params![scope.grant_id,request],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional().map_err(err)?{
            if prior!=digest{return Err("This request is already bound to different action or parameters".into());}
            return from_json(&receipt)
        }
        #[cfg(feature="desktop")]
        let pending_sound=if action=="update_app_settings"{
            if !admin{return Err("Application administrator required".into());}
            match (v.get("language"),v.get("notification_sound")){
                (Some(language),None)=>{self.set_desktop_language_in(&tx,language.as_str().ok_or("Choose en or ru")?)?;None}
                (None,Some(sound))=>Some(sound.as_bool().ok_or("notification_sound must be boolean")?),
                _=>return Err("Set exactly one desktop preference".into()),
            }
        }else{None};
        let result=if action=="update_app_settings"{
            #[cfg(feature="desktop")]
            {json!({"language":self.desktop_language_in(&tx)?.as_deref().unwrap_or(self.desktop_locale_default()),
                "notification_sound":pending_sound.unwrap_or_else(||self.desktop_sound()),"sound_persistence":"current_process"})}
            #[cfg(not(feature="desktop"))]
            {return Err("Desktop settings are unavailable".into());}
        }else if action=="adopt_agent"{
            if !admin{return Err("Application administrator required".into());}
            Self::adopt_pending_agent_in(&tx,&scope.grant_id,string(v,"agent_ref")?,string(v,"previous_run_id")?,string(v,"previous")?,string(v,"credential_hash")?)?
        }else if matches!(action,"enroll_agent"|"rotate_agent"){
            if !admin{return Err("Application administrator required".into());}
            Self::enroll_agent_identity_in(&tx,&scope.grant_id,string(v,"agent_ref")?,string(v,"credential_hash")?,string(v,"role")?,string(v,"model")?,action=="rotate_agent")?
        }else if action=="choose_leader"{
            return Err("Enroll a Leader identity, then connect it directly".into());
        }else if action=="free_slot"{
            if !admin{return Err("Application administrator required".into());}
            let run=string(v,"run_id")?;
            let confirm=v.get("confirm_local_only").map(|v|v.as_bool().ok_or("confirm_local_only must be a boolean")).transpose()?.unwrap_or(false);
            let changed=Self::forget_pool_runtime_in(&tx,run,confirm,"dot_signed")?;
            json!({"run_id":run,"slot_freed_locally":changed,"host_stopped":false,
                "host_state_verified":false,"host_started":false})
        }else if action=="request_session_change"{
            if !admin{return Err("Application administrator required".into());}
            let run=string(v,"run_id")?;
            let kind=string(v,"kind")?;
            if !matches!(kind,"restore"|"reset"){return Err("Choose restore or reset".into());}
            let id=Self::queue_pool_replacement_in(&tx,run,kind,None)?;
            json!({"run_id":run,"change_id":id,"kind":kind,"host_stopped":false,"host_started":false})
        }else if action=="cancel_session_change"{
            if !admin{return Err("Application administrator required".into());}
            let id=string(v,"change_id")?;
            let rev=v.get("revision").and_then(Value::as_i64).ok_or("Provide the exact session-change revision")?;
            let retained=Self::cancel_pool_session_change_in(&tx,id,rev,"dot_signed")?;
            json!({"change_id":id,"cancelled":true,"replacement_needs_reconciliation":retained,"host_stopped":false})
        }else if action=="release_assignment"{
            if !admin{return Err("Application administrator required".into());}
            let run=string(v,"run_id")?;
            let assignment=string(v,"assignment_id")?;
            if !pool_store::pool_assignment(&tx,run)?.is_some_and(|a|a.id==assignment){
                return Err("The exact local assignment is no longer active".into());
            }
            if ordinary_slot && (control::operations_pending(&tx,assignment)? ||
                tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_assignments a JOIN chat_questions q
                    ON q.agent=a.chat_id WHERE a.id=?1 AND q.status='pending')",
                    [assignment],|r|r.get::<_,bool>(0)).map_err(err)?) {
                return Err("Ordinary release requires no pending operations or open questions".into());
            }
            Self::release_pool_assignment_in(&tx,run,assignment,"dot_signed")?;
            json!({"run_id":run,"assignment_id":assignment,"assignment_released":true,"host_stopped":false})
        }else if action=="request_local_stop"{
            if !admin{return Err("Application administrator required".into());}
            let run=string(v,"run_id")?;
            let created=control::queue_stop(&tx,run,"dot_signed","App administrator requested a graceful stop; host termination not established")?;
            json!({"run_id":run,"stop_request_created":created,"host_stopped":false})
        }else if action=="set_orchestrator"{
            if !admin{return Err("Application administrator required".into());}
            let enabled=v.get("enabled").and_then(Value::as_bool).ok_or("Provide enabled boolean")?;
            Self::set_pool_orchestrator_in(&tx,enabled)?;
            json!({"orchestrator_enabled":enabled})
        }else if action=="archive_chat"{
            if !admin{return Err("Application administrator required".into());}
            let archived=v.get("archived").and_then(Value::as_bool).ok_or("Provide archived boolean")?;
            Self::archive_pool_chat_in(&tx,chat,archived)?;
            Self::audit(&tx,chat,"dot.chat_archive_changed",None,None,"signed_app_admin")?;
            json!({"chat_id":chat,"archived":archived})
        }else if action=="update_settings"{
            let view=Self::controller_chat_settings(&tx,chat)?;
            if v.get("expected_revision")!=view.get("revision"){
                return Err("Chat settings changed; reload settings before updating".into());
            }
            if !["title","detach_project","project_root","revoke_local_commands","command_profile","forbid_project_writes","project_shortcut_add","project_shortcut_remove"].iter().any(|k|v.get(*k).is_some()){
                return Err("Provide an explicit chat settings change".into());
            }
            for (name,add) in [("project_shortcut_add",true),("project_shortcut_remove",false)]{
                if let Some(value)=v.get(name){
                    if !admin{return Err("Application administrator required".into());}
                    let root=value.as_str().ok_or("Provide the exact project shortcut path")?;
                    if add{
                        let known=tx.query_row("SELECT EXISTS(SELECT 1 FROM chat_projects p JOIN pool_chats c ON c.id=p.agent
                            WHERE p.root=?1 AND c.archived=0 AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats d WHERE d.id=c.id))",
                            [root],|r|r.get::<_,bool>(0)).map_err(err)?;
                        if !known{return Err("Use an existing active Agent Chat project binding".into());}
                    }
                    Self::change_project_shortcut_in(&tx,chat,std::path::Path::new(root),add)?;
                }
            }
            let flag=|name:&str|v.get(name).map(|p|p.as_bool().filter(|n|*n)
                .ok_or("Only explicit true is accepted for detaching or revoking")).transpose().map_err(str::to_owned);
            let detach=flag("detach_project")?.is_some();
            let revoke=flag("revoke_local_commands")?.is_some();
            let bind=v.get("project_root").map(|p|->Result<&str>{
                let wanted=p.as_str().ok_or("Project must be an exact approved binding")?;
                if admin{
                    if !tx.query_row("SELECT EXISTS(SELECT 1 FROM chat_projects p JOIN pool_chats c ON c.id=p.agent
                        WHERE p.root=?1 AND c.archived=0 AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats d WHERE d.id=c.id))",
                        [wanted],|r|r.get::<_,bool>(0)).map_err(err)?{return Err("Choose an existing active Agent Chat project binding".into());}
                }else if scope.workspace_root.as_deref()!=Some(wanted){return Err("Project is not among this Configure scope's approved bindings".into());}
                let actual=crate::project_context::canonical_directory(std::path::Path::new(wanted))?;
                if actual.to_str()!=Some(wanted){return Err("The approved binding no longer resolves to the same folder".into());}
                Ok(wanted)
            }).transpose()?;
            if detach&&bind.is_some(){return Err("Detach or attach the project, not both".into());}
            let change_binding=if let Some(root)=bind{view["selected_project"].as_str()!=Some(root)}else{detach&&!view["selected_project"].is_null()};
            if change_binding&&tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_assignments a WHERE a.chat_id=?1 AND a.ended_at IS NULL)
                 OR EXISTS(SELECT 1 FROM pool_runs WHERE requested_chat=?1 AND phase IN ('pending','accepted','connected','reconcile'))
                 OR EXISTS(SELECT 1 FROM proxy_calls pc JOIN messages m ON m.id=pc.message_id WHERE m.agent=?1 AND pc.status='running')",
                 [chat],|r|r.get::<_,bool>(0)).map_err(err)? {
                return Err("Settle the exact active assignment or reserved host before detaching its project".into());
            }
            if let Some(title)=v.get("title"){
                let title=title.as_str().ok_or("Title must be a string")?.trim();
                if title.is_empty()||title.len()>160||title.chars().any(char::is_control){return Err("Use a chat title of 1–160 UTF-8 bytes".into());}
                tx.execute("UPDATE agents SET name=?2 WHERE id=?1",params![chat,title]).map_err(err)?;
            }
            if revoke||change_binding{
                if tx.execute("DELETE FROM pool_host_profiles WHERE chat=?1",[chat]).map_err(err)?>0{
                    Self::advance_managed_execution_epoch(&tx,chat)?;
                    Self::expire_queued_managed_host_operations(&tx,chat,"Local commands revoked by signed Dot settings request")?;
                }
            }
            if change_binding {
                Self::revoke_proxy(&tx,chat)?;
                Self::revoke_execution_for_project(&tx,chat)?;
                tx.execute("DELETE FROM pool_project_access WHERE assignment_id IN (SELECT id FROM pool_assignments WHERE chat_id=?1)",[chat]).map_err(err)?;
                if let Some(root)=bind{
                    tx.execute("INSERT INTO chat_projects(agent,root) VALUES(?1,?2) ON CONFLICT(agent) DO UPDATE SET root=excluded.root",
                        params![chat,root]).map_err(err)?;
                }else{tx.execute("DELETE FROM chat_projects WHERE agent=?1",[chat]).map_err(err)?;}

            }
            if !admin&&(v.get("command_profile").is_some()||v.get("forbid_project_writes").is_some()){
                return Err("This Dot was configured for a chat only, not as application administrator".into());
            }
            if let Some(value)=v.get("forbid_project_writes"){
                let forbid=value.as_bool().ok_or("forbid_project_writes must be a boolean")?;
                let root=Self::project_binding(&tx,chat)?.ok_or("Project write policy needs a selected project")?;
                Self::apply_project_write_policy_in(&tx,chat,&root,forbid)?;
            }
            if let Some(value)=v.get("command_profile"){
                let profile=value.as_str().ok_or("Choose restricted or full")?;
                Self::set_admin_command_profile_in(&tx,chat,profile)?;
            }
            Self::audit(&tx,chat,"dot.chat_settings_updated",None,None,"signed_dot")?;
            json!({"settings":Self::controller_chat_settings(&tx,chat)?,"scope_change_may_require_new_configure":!admin&&change_binding&&Some(chat)==scoped_chat})
        }else if action=="create_chat"{
            let title=string(v,"title")?.trim();
            if title.is_empty()||title.len()>160||title.chars().any(char::is_control){return Err("Use a chat title of 1–160 UTF-8 bytes".into());}
            let new=format!("chat-{}",Uuid::new_v4().simple());
            tx.execute("INSERT INTO agents(id,name,resume) VALUES(?1,?2,?3)",params![new,title,approval::nonce()?]).map_err(err)?;
            tx.execute("INSERT INTO pool_chats(id,is_main) VALUES(?1,0)",[&new]).map_err(err)?;
            if let Some(root)=scope.workspace_root.as_deref().filter(|_|!admin){
                tx.execute("INSERT INTO chat_projects(agent,root) VALUES(?1,?2)",params![new,root]).map_err(err)?;
            }
            tx.execute("INSERT INTO pool_native_dot_chats(chat,grant_id) VALUES(?1,?2)",params![new,scope.grant_id]).map_err(err)?;
            json!({"chat_id":new,"title":title,"created":true})
        }else if action=="delete_chat"&&admin{
            if v.get("confirm_delete")!=Some(&Value::Bool(true)){
                return Err("Chat deletion removes local messages. Send a new explicitly confirmed exact request with confirm_delete=true.".into());
            }
            Self::audit(&tx,chat,"dot.chat_delete_confirmed",None,None,"signed_app_admin")?;
            Self::delete_pool_chat_in(&tx,chat)?;
            json!({"chat_id":chat,"removed_from_active_chats":true,"history_preserved":false,"mode":"delete"})
        }else if action=="delete_chat"{
            if !admin&&Some(chat)==scoped_chat{return Err("Chat-only access cannot remove its authorized chat".into());}
            if tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_leader_chat WHERE chat_id=?1)",[chat],|r|r.get::<_,bool>(0)).map_err(err)? {return Err("The Leader chat cannot be removed here".into());}
            let busy=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_assignments WHERE chat_id=?1 AND ended_at IS NULL)
                OR EXISTS(SELECT 1 FROM pool_runs WHERE requested_chat=?1 AND phase IN ('pending','accepted','connected','reconcile'))
                OR EXISTS(SELECT 1 FROM pool_controls WHERE chat_id=?1 AND state IN ('pending','accepted'))
                OR EXISTS(SELECT 1 FROM proxy_calls pc JOIN messages m ON m.id=pc.message_id WHERE m.agent=?1 AND pc.status='running')",
                [chat],|r|r.get::<_,bool>(0)).map_err(err)?;
            if busy{return Err("Cannot remove a chat with an active assignment, reserved host, or ongoing operation".into());}
            tx.execute("UPDATE pool_chats SET archived=1 WHERE id=?1",[chat]).map_err(err)?;
            json!({"chat_id":chat,"removed_from_active_chats":true,"history_preserved":true,"mode":"archive"})
        }else if action=="select_recipient"{
            if !admin&&Self::project_binding(&tx,chat)?!=scope.workspace_root{
                return Err("Attach this chat's approved project binding before choosing a Worker".into());
            }
            let run=string(v,"run_id")?;
            let leader_chat=Self::pool_leader_chat_id(&tx)?.as_deref()==Some(chat);
            if admin && (leader_chat || tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_agent_runs WHERE run_id=?1)",[run],|r|r.get::<_,bool>(0)).map_err(err)? || !tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_native_dot_runs WHERE run=?1)",[run],|r|r.get::<_,bool>(0)).map_err(err)?) {
                let ready=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_runs WHERE id=?1 AND role=?3 AND phase='connected'
                    AND lease_expires_at>unixepoch() AND last_seen>=unixepoch()-?2)",
                    params![run,pool::HEARTBEAT_SECONDS,if leader_chat {pool::LEADER}else{pool::WORKER}],|r|r.get::<_,bool>(0)).map_err(err)?;
                if !ready{return Err("Select an exact connected recipient of the appropriate role".into());}
                if pool_store::pool_assignment(&tx,run)?.map_or(leader_chat,|a|a.chat_id!=chat){
                    return Err("The Worker already has an active assignment in another chat".into());
                }
                let existing:Option<(String,String,String)>=tx.query_row("SELECT chat,grant_id,claim_id FROM pool_admin_dot_senders WHERE run=?1",
                    [run],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(err)?;
                let claim=existing.filter(|(c,g,_)|c==chat&&g==&scope.grant_id).map(|(_,_,key)|key)
                    .unwrap_or_else(||Uuid::new_v4().to_string());
                tx.execute("INSERT INTO pool_admin_dot_senders(run,chat,grant_id,claim_id) VALUES(?1,?2,?3,?4)
                    ON CONFLICT(run) DO UPDATE SET chat=excluded.chat,grant_id=excluded.grant_id,claim_id=excluded.claim_id",
                    params![run,chat,scope.grant_id,claim]).map_err(err)?;
                let rev=tx.query_row("SELECT coalesce(max(revision),0)+1 FROM inbox_entries WHERE agent=?1",
                    [chat],|r|r.get::<_,i64>(0)).map_err(err)?;
                let reply=json!({"run_id":run,"chat_id":chat,"claim_id":claim,"next_revision":rev,"selected":true,"host_claimed":false});
                tx.execute("INSERT INTO pool_native_dot_requests(grant_id,request_id,digest,receipt) VALUES(?1,?2,?3,?4)",
                    params![scope.grant_id,request,digest,json(&reply)?]).map_err(err)?;
                tx.commit().map_err(err)?;
                return Ok(reply)
            }
            let old=tx.query_row("SELECT r.requested_chat FROM pool_native_dot_runs n JOIN pool_runs r ON r.id=n.run
                WHERE n.grant_id=?1 AND n.run=?2 AND r.phase='connected' AND n.host_state IN ('not_reported','launch_reported')
                AND r.lease_expires_at>unixepoch() AND r.last_seen>=unixepoch()-?3",
                params![scope.grant_id,run,pool::HEARTBEAT_SECONDS],|r|r.get::<_,String>(0)).optional().map_err(err)?
                .ok_or("Choose a freshly connected Worker in this Dot scope")?;
            if old!=chat{
                if pool_store::pool_assignment(&tx,run)?.is_some(){
                    return Err("The exact Worker has an active assignment; finish it before choosing this Worker in another chat".into());
                }
                tx.execute("UPDATE pool_runs SET requested_chat=?2 WHERE id=?1",params![run,chat]).map_err(err)?;
                tx.execute("UPDATE pool_host_dot_senders SET chat=?2 WHERE run=?1",params![run,chat]).map_err(err)?;
            }
            let rev=tx.query_row("SELECT coalesce(max(revision),0)+1 FROM inbox_entries WHERE agent=?1",[chat],|r|r.get::<_,i64>(0)).map_err(err)?;
            json!({"run_id":run,"chat_id":chat,"next_revision":rev,"selected":true})
        }else if action=="reserve"{
            return Err("Slot reservation retired; connect a new Worker directly with its model label".into());
        }else{
            let run=string(v,"run_id")?;
            let reference=string(v,"host_ref")?;
            if reference.is_empty()||reference.len()>192||!reference.bytes().all(|b|b.is_ascii_alphanumeric()||b"._-:/".contains(&b)){
                return Err("Use only the exact opaque host route, never credentials".into());
            }
            let hash=control::hash(reference);
            let (prior,state,phase,slot,model,run_chat,role):(Option<String>,String,String,i64,String,Option<String>,String)=tx.query_row(
                "SELECT n.host_hash,n.host_state,r.phase,r.slot,r.model,r.requested_chat,r.role FROM pool_native_dot_runs n JOIN pool_runs r ON r.id=n.run
                WHERE n.grant_id=?1 AND n.run=?2
                AND NOT EXISTS(SELECT 1 FROM pool_native_dot_runs newer WHERE newer.old_run=n.run)",
                params![scope.grant_id,run],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?)))
                .optional().map_err(err)?.ok_or("This exact Worker run is not controllable under this grant")?;
            if selected.is_some_and(|id| Some(id) != run_chat.as_deref()) {
                return Err("Lifecycle chat hint does not match the exact run reservation".into());
            }
            if (action!="record_host"||prior.is_some()) && prior.as_deref()!=Some(&hash){
                return Err("The host reference does not match the recorded exact run".into());
            }
            match action{
                "record_host"=>{
                    if !matches!(state.as_str(),"not_reported"|"launch_reported"){return Err("Host already in reconciliation".into());}
                    let conflict=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_native_dot_runs n WHERE n.run<>?1 AND n.host_hash=?2
                        AND (n.grant_id<>?3 OR n.host_state NOT IN ('completed','stopped','absent')))",
                        params![run,hash,scope.grant_id],|r|r.get::<_,bool>(0)).map_err(err)?;
                    if conflict{return Err("This host reference already belongs to a different or unsettled operation".into());}
                    tx.execute("UPDATE pool_native_dot_runs SET host_hash=?2,host_state='launch_reported' WHERE run=?1",params![run,hash]).map_err(err)?;
                    json!({"run_id":run,"host_state":"launch_reported","local_phase":phase,"host_report_independently_verified":false})
                }
                "stop"=>{
                    if !matches!(state.as_str(),"launch_reported"|"stop_requested"){return Err("This host already has a terminal observation".into());}
                    if matches!(phase.as_str(),"connected"|"accepted"|"reconcile"){
                        control::queue_stop(&tx,run,"dot_signed","Dot requested graceful stop for exact host; terminal state unverified")?;
                    }
                    tx.execute("UPDATE pool_native_dot_runs SET host_state='stop_requested' WHERE run=?1",[run]).map_err(err)?;
                    json!({"run_id":run,"stop_requested":true,"host_stopped":false})
                }
                "settle"=>{
                    let terminal=string(v,"host_state")?;
                    if !HOST_TERMINAL.contains(&terminal)||state!="stop_requested"{
                        return Err("Use a verified terminal observation of the exact host after requesting stop".into());
                    }
                    if ordinary_slot && (!matches!(phase.as_str(),"disconnected"|"reconcile")
                        || pool_store::pool_assignment(&tx,run)?.is_some()) {
                        return Err("Ordinary settlement requires the exact run to have disconnected without an active assignment".into());
                    }
                    let fresh=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_runs WHERE id=?1 AND phase='connected' AND
                        lease_expires_at>unixepoch() AND last_seen>=unixepoch()-?2)",
                        params![run,pool::HEARTBEAT_SECONDS],|r|r.get::<_,bool>(0)).map_err(err)?;
                    if fresh{return Err("Worker still contacts Agent Chat: wait for graceful disconnect before reporting terminal".into());}
                    if let Some(a)=pool_store::pool_assignment(&tx,run)?{
                        Self::release_pool_db(&tx,run,&a.id,"Exact Dot host terminal report; local route revoked","dot_signed")?;
                    }
                    if let Some(stop)=control::stop_id(&tx,run)?{
                        control::transition(&tx,&stop,"confirmed","dot_signed","Signed Dot reported exact host terminal; app did not stop host")?;
                    }
                    tx.execute("UPDATE pool_stop_requests SET phase='reported_stopped',invitation_hash=NULL WHERE run_id=?1",[run]).map_err(err)?;
                    tx.execute("UPDATE pool_runs SET phase='disconnected',invitation_hash=NULL,runtime_hash=NULL WHERE id=?1",[run]).map_err(err)?;
                    tx.execute("UPDATE pool_native_dot_runs SET host_state=?2 WHERE run=?1",params![run,terminal]).map_err(err)?;
                    json!({"run_id":run,"local_phase":"disconnected","host_state_reported":terminal,"host_report_independently_verified":false})
                }
                "restore"=>{
                    if !HOST_TERMINAL.contains(&state.as_str())||phase!="disconnected"{
                        return Err("Reconcile the exact old host before reserving a replacement".into());
                    }
                    let identity=tx.query_row("SELECT ar.agent_ref FROM pool_agent_runs ar JOIN pool_agent_identities i ON i.agent_ref=ar.agent_ref
                        WHERE ar.run_id=?1 AND i.grant_id=?2",params![run,scope.grant_id],|r|r.get::<_,String>(0))
                        .optional().map_err(err)?.ok_or("This historical run has no enrolled identity; owner-approved enrollment is required before a new runtime")?;
                    let already=tx.query_row("SELECT EXISTS(SELECT 1 FROM pool_agent_runs ar JOIN pool_runs r ON r.id=ar.run_id
                        WHERE ar.agent_ref=?1 AND r.phase IN ('connected','reconcile','pending','accepted'))",[&identity],|r|r.get::<_,bool>(0)).map_err(err)?;
                    if already{return Err("This agent already has an active or unreconciled local runtime".into());}
                    // This is an exact confirmed target for a supported external
                    // re-entry, not a local run allocation or permission to launch
                    // an additional host. The enrolled runtime itself connects.
                    json!({"agent_ref":identity,"previous_run_id":run,"preferred_slot_id":slot,"model":model,"role":role,
                        "host_state_reported":state,"host_started":false,"host_report_independently_verified":false,
                        "next_action":"connect_enrolled_agent_after_verified_host_reentry"})
                }
                _=>unreachable!(),
            }
        };
        let persisted=if result.get("invitation").is_some(){
            json!({"run_id":result["run_id"],"handoff_already_issued":true,"may_launch_again":false,"host_started":false})
        }else{result.clone()};
        tx.execute("INSERT INTO pool_native_dot_requests(grant_id,request_id,digest,receipt) VALUES(?1,?2,?3,?4)",
            params![scope.grant_id,request,digest,json(&persisted)?]).map_err(err)?;
        tx.commit().map_err(err)?;
        #[cfg(feature="desktop")]
        if action=="update_app_settings"{
            if let Some(enabled)=pending_sound{self.set_desktop_sound(enabled);}else{self.notify_desktop_preferences();}
        }
        self.bump_agent_pass_generation();
        self.2.notify_waiters();
        Ok(result)
    }
    fn controller_chat_settings(db:&Connection,chat:&str)->Result<Value>{
        let (title,root,profile,parallel,blocked,write_epoch):(String,Option<String>,Option<String>,bool,bool,i64)=db.query_row(
            "SELECT a.name,p.root,h.profile_id,coalesce(h.mode='host_parallel',0),coalesce(w.forbid,0),coalesce(w.epoch,0)
             FROM agents a LEFT JOIN chat_projects p ON p.agent=a.id LEFT JOIN pool_host_profiles h ON h.chat=a.id
             LEFT JOIN pool_project_write_policy w ON w.root=p.root WHERE a.id=?1",[chat],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))).map_err(err)?;
        let shortcuts=Self::project_shortcuts_in(db,chat)?;
        let rev=control::hash(&json!((chat,&title,&root,&profile,parallel,blocked,write_epoch,&shortcuts)).to_string());
        Ok(json!({"chat_id":chat,"title":title,"selected_project":root,"project_shortcuts":shortcuts,"command_profile":Self::managed_host_profile_kind(db,chat)?,
            "local_commands_profile_present":profile.is_some(),"local_commands_parallel_configured":parallel,
            "selected_project_write_forbidden":blocked,"revision":rev,
            "available_updates":["title","detach_project","project_root","revoke_local_commands"]}))
    }
    fn reserve_controller_launch_in(db:&Connection,scope:&ControllerAccessScope,chat:Option<&str>,slot:Option<i64>,model:&str,old:Option<&str>,role:&str)->Result<Value>{
        let run=Uuid::new_v4().to_string();
        let claim=Uuid::new_v4().to_string();
        let expires=scope.expires_at.min(approval::now() as i64+pool::INVITATION_SECONDS);
        let token=approval::nonce()?;
        if role==pool::LEADER{
            Self::choose_pool_leader_in(db,&run,Some(model),slot)?;
        }else{
            Self::queue_pool_launch_in(db,&run,chat,slot,model,pool::WORKER,20)?;
        }
        let actual:i64=db.query_row("SELECT slot FROM pool_runs WHERE id=?1",[&run],|r|r.get(0)).map_err(err)?;
        db.execute("INSERT INTO pool_native_dot_runs(run,grant_id,claim_id,old_run) VALUES(?1,?2,?3,?4)",
            params![run,scope.grant_id,claim,old]).map_err(err)?;
        db.execute("UPDATE pool_runs SET invitation_hash=?2,invitation_expires_at=?3 WHERE id=?1",
            params![run,control::hash(&token),expires]).map_err(err)?;
        db.execute("INSERT INTO pool_launch_host_claims(run,invitation_hash,claim_id,expires_at,claimed_at) VALUES(?1,?2,?3,?4,unixepoch())",
            params![run,format!("native:{}",scope.grant_id),claim,scope.expires_at]).map_err(err)?;
        if let Some(chat)=chat {
        db.execute("INSERT INTO pool_host_dot_senders(run,chat,claim_id,public_key,expires_at) VALUES(?1,?2,?3,?4,?5)",
            params![run,chat,claim,scope.public_key,scope.expires_at]).map_err(err)?;
        }
        pool_store::event(db,&run,"invitation.issued","dot_signed",chat,"Exact Dot-authorized role invitation issued; native host not started")?;
        Ok(json!({"run_id":run,"claim_id":claim,"chat_id":chat,"slot":actual,"model":model,"role":role,
            "invitation":token,"expires_at":expires,"may_launch_once":true,"host_started":false,"replaces_run_id":old}))
    }
}
