//! Persistent, explicit owner profile for local commands in one managed chat.
//! Runtime assignment and signed-instruction checks are independent of this
//! profile. A starting directory is not a Windows sandbox.
use super::pool_store::ManagedWorkspace;
use super::*;

struct HostProfile {
    id:String,
    root:String,
    source:String,
    mode:String,
    project_write_epoch:i64,
}

#[cfg(any(feature="desktop",test))]
pub(crate) struct ManagedHostView {
    pub root:Option<String>,
    pub source:&'static str,
    pub profile_id:Option<String>,
    pub state:&'static str,
    pub parallel:bool,
    pub restricted:bool,
    pub owner_full:bool,
    pub max_shell_timeout_seconds:u64,
}

impl Store {
    pub(super) fn managed_shell_timeout_seconds(db:&Connection,chat:&str)->Result<u64>{
        Ok(db.query_row("SELECT max_seconds FROM pool_chat_shell_timeout WHERE chat=?1",[chat],|r|r.get::<_,i64>(0))
            .optional().map_err(err)?.map(|value|value as u64).unwrap_or(crate::terminal::DEFAULT_SHELL_TIMEOUT_SECONDS))
    }

    #[cfg(any(feature="desktop",test))]
    pub(crate) fn set_local_shell_timeout(&self,chat:&str,seconds:u64)->Result<()> {
        self.require_pool_owner()?;
        if !matches!(seconds,0|600|1800|3600|7200|14400){return Err("Choose a supported command timeout".into());}
        let mut conn=self.0.lock().unwrap();
        let db=conn.transaction().map_err(err)?;
        Self::require_managed_host_chat(&db,chat)?;
        db.execute("INSERT INTO pool_chat_shell_timeout(chat,max_seconds) VALUES(?1,?2)
            ON CONFLICT(chat) DO UPDATE SET max_seconds=excluded.max_seconds",params![chat,seconds as i64]).map_err(err)?;
        Self::audit(&db,chat,"managed_host.local_timeout_changed",None,None,&seconds.to_string())?;
        db.commit().map_err(err)?;
        self.2.notify_waiters();
        Ok(())
    }

    fn default_chat_access_in(db:&Connection)->Result<(String,u64)> {
        let (profile,seconds):(String,i64)=db.query_row("SELECT profile,max_seconds FROM pool_chat_access_defaults WHERE singleton=1",[],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;
        Ok((profile,u64::try_from(seconds).map_err(|_|"Invalid stored default timeout".to_owned())?))
    }
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn default_chat_access(&self)->Result<(String,u64)> {
        self.require_pool_owner()?;
        Self::default_chat_access_in(&self.0.lock().unwrap())
    }
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn set_default_chat_profile(&self,profile:&str)->Result<()> {
        self.require_pool_owner()?;
        if !matches!(profile,"restricted"|"full"){return Err("Choose restricted or full".into());}
        if profile=="full"&&!cfg!(all(windows,feature="desktop")){return Err("Full Access requires Agent Chat Desktop on Windows".into());}
        self.0.lock().unwrap().execute("UPDATE pool_chat_access_defaults SET profile=?1 WHERE singleton=1",[profile]).map_err(err)?;
        self.2.notify_waiters();Ok(())
    }
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn set_default_chat_timeout(&self,seconds:u64)->Result<()> {
        self.require_pool_owner()?;
        if !matches!(seconds,0|600|1800|3600|7200|14400){return Err("Choose a supported command timeout".into());}
        self.0.lock().unwrap().execute("UPDATE pool_chat_access_defaults SET max_seconds=?1 WHERE singleton=1",[i64::try_from(seconds).map_err(|_|"Timeout too large".to_owned())?]).map_err(err)?;
        self.2.notify_waiters();Ok(())
    }
    // Called exactly once on creation of a new Worker conversation in the same
    // transaction. Existing chats never consult the global preference for access.
    pub(super) fn install_new_chat_access_defaults(db:&Connection,chat:&str)->Result<()> {
        let (profile,seconds)=Self::default_chat_access_in(db)?;
        db.execute("INSERT INTO pool_chat_shell_timeout(chat,max_seconds) VALUES(?1,?2)",params![chat,i64::try_from(seconds).map_err(|_|"Timeout too large".to_owned())?]).map_err(err)?;
        if profile!="full"{return Ok(());}
        let Some(workspace)=Self::owner_host_workspace(db,chat)?else{
            return Self::audit(db,chat,"managed_host.default_profile_not_applied",None,None,"workspace_unavailable");
        };
        if Self::validate_host_workspace(&workspace).is_err(){
            return Self::audit(db,chat,"managed_host.default_profile_not_applied",None,None,"invalid_workspace");
        }
        if Self::managed_workspace_write_policy(db,&workspace)?.0{
            return Self::audit(db,chat,"managed_host.default_profile_not_applied",None,None,"project_write_blocked");
        }
        Self::set_admin_command_profile_in(db,chat,"full")
    }

    pub(super) fn init_managed_host_profiles(db:&Connection)->Result<()> {
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS pool_host_profiles(
                chat TEXT PRIMARY KEY NOT NULL REFERENCES pool_chats(id) ON DELETE CASCADE,
                profile_id TEXT UNIQUE NOT NULL,
                root TEXT NOT NULL,
                source TEXT NOT NULL CHECK(source IN ('default_workspace','selected_project')),
                mode TEXT NOT NULL CHECK(mode IN ('host','host_parallel')),
                project_write_epoch INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS pool_host_appcontainer(
                chat TEXT PRIMARY KEY NOT NULL REFERENCES pool_chats(id) ON DELETE CASCADE,
                profile_id TEXT NOT NULL,
                root TEXT NOT NULL,
                sid TEXT NOT NULL,
                provisioned_name TEXT
            );
            CREATE TABLE IF NOT EXISTS pool_default_windows_isolation(root TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE, sid TEXT NOT NULL UNIQUE);
            CREATE TABLE IF NOT EXISTS pool_owner_full_host(
                chat TEXT PRIMARY KEY NOT NULL REFERENCES pool_chats(id) ON DELETE CASCADE,
                profile_id TEXT NOT NULL
            );
            -- Older releases wrote a durable baseline for a TEMP assignment
            -- grant. That old intent is not consent for a persistent profile.
            UPDATE execution_access SET root='',mode='disabled',native_shell=0,epoch=epoch+1
             WHERE (mode<>'disabled' OR native_shell<>0) AND agent IN (SELECT id FROM pool_chats);",
        ).map_err(err)
    }

    // Preserve chat identity/history/cwd. No old credential or shell grant becomes
    // a new-profile opt-in. Exact explicit profiles survive subsequent opens.
    pub(super) fn migrate_unified_chat_access(db:&Connection)->Result<()> {
        let tx=db.unchecked_transaction().map_err(err)?;
        let former={
            let mut q=tx.prepare("SELECT id FROM agents WHERE NOT EXISTS (SELECT 1 FROM pool_chats WHERE pool_chats.id=agents.id)").map_err(err)?;
            q.query_map([],|r|r.get::<_,String>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?
        };
        for chat in former{
            Self::revoke_agent(&tx,&chat,"Converted to managed chat")?;
            Self::revoke_proxy(&tx,&chat)?;
            Self::revoke_managed_assignment_execution(&tx,&chat)?;
            tx.execute("UPDATE agents SET session=NULL WHERE id=?1",[&chat]).map_err(err)?;
            tx.execute("DELETE FROM pool_legacy_slots WHERE agent=?1",[&chat]).map_err(err)?;
            tx.execute("INSERT INTO pool_chats(id) VALUES(?1)",[&chat]).map_err(err)?;
        }
        let old={
            let mut q=tx.prepare("SELECT h.chat FROM pool_host_profiles h
                 WHERE NOT EXISTS(SELECT 1 FROM pool_owner_full_host f WHERE f.chat=h.chat AND f.profile_id=h.profile_id)
                   AND NOT EXISTS(SELECT 1 FROM pool_host_appcontainer a WHERE a.chat=h.chat AND a.profile_id=h.profile_id AND a.root=h.root)").map_err(err)?;
            q.query_map([],|r|r.get::<_,String>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?
        };
        for chat in old{
            tx.execute("DELETE FROM pool_host_profiles WHERE chat=?1",[&chat]).map_err(err)?;
            Self::advance_managed_execution_epoch(&tx,&chat)?;
            Self::expire_queued_managed_host_operations(&tx,&chat,"Command profile changed to Restricted")?;
            Self::audit(&tx,&chat,"managed_host.legacy_profile_retired",None,None,"default_off")?;
        }
        tx.commit().map_err(err)
    }

    fn managed_host_profile(db:&Connection,chat:&str)->Result<Option<HostProfile>> {
        db.query_row("SELECT profile_id,root,source,mode,project_write_epoch FROM pool_host_profiles WHERE chat=?1",
            [chat],|r|Ok(HostProfile{id:r.get(0)?,root:r.get(1)?,source:r.get(2)?,mode:r.get(3)?,project_write_epoch:r.get(4)?}))
            .optional().map_err(err)
    }

    fn managed_host_state(db:&Connection,profile:Option<&HostProfile>,workspace:Option<&ManagedWorkspace>)->Result<&'static str> {
        let Some(workspace)=workspace else {return Ok("workspace_unavailable")};
        let (blocked,policy_epoch)=Self::managed_workspace_write_policy(db,workspace)?;
        if blocked {return Ok("project_write_blocked")}
        match profile {
            None if workspace.source=="default_workspace"=>Ok("isolation_pending"),
            None=>Ok("isolation_scope_unavailable"),
            Some(p) if p.root==workspace.root && p.source==workspace.source && p.project_write_epoch==policy_epoch=>Ok("enabled"),
            Some(_)=>Ok("scope_reapproval_required"),
        }
    }

    pub(super) fn managed_host_profile_status(db:&Connection,chat:&str,workspace:Option<&ManagedWorkspace>)->Result<&'static str> {
        let profile=Self::managed_host_profile(db,chat)?;
        Self::managed_host_state(db,profile.as_ref(),workspace)
    }

    pub(super) fn managed_host_profile_kind(db:&Connection,chat:&str)->Result<&'static str> {
        Ok(db.query_row("SELECT CASE
            WHEN EXISTS(SELECT 1 FROM pool_owner_full_host f WHERE f.chat=h.chat AND f.profile_id=h.profile_id) THEN 'full'
            WHEN EXISTS(SELECT 1 FROM pool_host_appcontainer a WHERE a.chat=h.chat AND a.profile_id=h.profile_id AND a.root=h.root) THEN 'restricted'
            ELSE 'legacy' END FROM pool_host_profiles h WHERE h.chat=?1",
            [chat],|r|match r.get::<_,String>(0)?.as_str(){"full"=>Ok("full"),"restricted"=>Ok("restricted"),_=>Ok("legacy")})
            .optional().map_err(err)?.unwrap_or("restricted"))
    }

    pub(super) fn set_admin_command_profile_in(db:&Connection,chat:&str,choice:&str)->Result<()>{
        Self::require_managed_host_chat(db,chat)?;
        if !matches!(choice,"restricted"|"full"){return Err("Choose restricted or full".into());}
        if Self::managed_host_profile_kind(db,chat)?==choice{return Ok(());}
        if db.query_row("SELECT EXISTS(SELECT 1 FROM proxy_calls pc JOIN messages m ON m.id=pc.message_id
             WHERE m.agent=?1 AND pc.status='running')",[chat],|r|r.get::<_,bool>(0)).map_err(err)?{
            return Err("Settle live commands before changing the execution environment".into());
        }
        let workspace=Self::owner_host_workspace(db,chat)?;
        let mut prepared=None;
        if choice=="full" {
            if !cfg!(all(windows,feature="desktop")){return Err("Full Access requires Agent Chat Desktop on Windows".into());}
            let ws=workspace.as_ref().ok_or("The app workspace is unavailable")?;
            Self::validate_host_workspace(ws)?;
            let (blocked,epoch)=Self::managed_workspace_write_policy(db,ws)?;
            if blocked{return Err("Project writes are forbidden by the current policy".into());}
            prepared=Some((Uuid::new_v4().to_string(),ws,epoch));
        }
        // An older private AppContainer is adopted as a workspace identity
        // only if no competing registration exists; do not broaden its ACL.
        db.execute("INSERT OR IGNORE INTO pool_default_windows_isolation(root,name,sid)
            SELECT root,provisioned_name,sid FROM pool_host_appcontainer WHERE chat=?1 AND provisioned_name IS NOT NULL",[chat]).map_err(err)?;
        if db.query_row("SELECT EXISTS(SELECT 1 FROM pool_host_appcontainer a WHERE a.chat=?1
            AND a.provisioned_name IS NOT NULL AND NOT EXISTS(SELECT 1 FROM pool_default_windows_isolation w WHERE w.root=a.root AND w.sid=a.sid))",
            [chat],|r|r.get::<_,bool>(0)).map_err(err)? {
            return Err("Multiple registrations refer to this isolated workspace. The profile was not changed.".into());
        }
        db.execute("DELETE FROM pool_host_appcontainer WHERE chat=?1",[chat]).map_err(err)?;
        db.execute("DELETE FROM pool_owner_full_host WHERE chat=?1",[chat]).map_err(err)?;
        db.execute("DELETE FROM pool_host_profiles WHERE chat=?1",[chat]).map_err(err)?;
        if let Some((id,ws,epoch))=prepared{
            db.execute("INSERT INTO pool_host_profiles(chat,profile_id,root,source,mode,project_write_epoch)
                VALUES(?1,?2,?3,?4,'host',?5)",params![chat,id,ws.root,ws.source,epoch]).map_err(err)?;
            db.execute("INSERT INTO pool_owner_full_host VALUES(?1,?2)",params![chat,id]).map_err(err)?;
        }
        Self::advance_managed_execution_epoch(db,chat)?;
        Self::expire_queued_managed_host_operations(db,chat,"Command profile changed; queued command cancelled")?;
        Self::audit(db,chat,"managed_host.admin_profile_changed",None,None,choice)
    }

    pub(super) fn full_host_profile_selected(db:&Connection,chat:&str)->Result<bool>{
        db.query_row("SELECT EXISTS(SELECT 1 FROM pool_owner_full_host f JOIN pool_host_profiles h ON h.chat=f.chat AND h.profile_id=f.profile_id WHERE f.chat=?1)",[chat],|r|r.get(0)).map_err(err)
    }

    // Scheduler may inspect the existing profile, but only the authenticated
    // exact assignment and current signed instruction may admit a host effect.
    pub(super) fn managed_host_schedule_mode(db:&Connection,chat:&str,workspace:&ManagedWorkspace)->Result<Option<&'static str>> {
        let profile=Self::managed_host_profile(db,chat)?;
        if Self::managed_host_state(db,profile.as_ref(),Some(workspace))?!="enabled" {return Ok(None)}
        Ok(profile.as_ref().map(|p|if p.mode=="host_parallel"{"host_parallel"}else{"host"}))
    }

    pub(super) fn has_managed_host_access(db:&Connection,chat:&str,assignment:&str,workspace:&ManagedWorkspace)->Result<bool> {
        if Self::managed_host_profile_status(db,chat,Some(workspace))?!="enabled" {return Ok(false)}
        db.query_row("SELECT EXISTS(SELECT 1 FROM pool_assignments a JOIN pool_runs r ON r.id=a.run_id
           WHERE a.chat_id=?1 AND a.id=?2 AND a.ended_at IS NULL
             AND r.role='worker' AND r.phase='connected' AND r.lease_expires_at>unixepoch())",
           params![chat,assignment],|r|r.get(0)).map_err(err)
    }

    fn require_managed_host_chat(db:&Connection,chat:&str)->Result<()> {
        let worker_chat=db.query_row("SELECT EXISTS(SELECT 1 FROM pool_chats WHERE id=?1)
           AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats WHERE id=?1)
           AND NOT EXISTS(SELECT 1 FROM pool_leader_chat WHERE chat_id=?1)",
           [chat],|r|r.get::<_,bool>(0)).map_err(err)?;
        if !worker_chat {return Err("Local commands are only available for a managed Worker chat".into())}
        Ok(())
    }

    // This is an owner-UI preview, not a way for a free Worker to obtain a
    // workspace. Managed operations still use managed_workspace_db + route.
    fn owner_host_workspace(db:&Connection,chat:&str)->Result<Option<ManagedWorkspace>> {
        if let Some(root)=Self::project_binding(db,chat)? {
            return Ok(Some(ManagedWorkspace{root,source:"selected_project"}))
        }
        let root=db.query_row("SELECT root FROM temp.pool_default_workspace WHERE singleton=1",[],|r|r.get(0))
            .optional().map_err(err)?;
        Ok(root.map(|root|ManagedWorkspace{root,source:"default_workspace"}))
    }

    fn validate_host_workspace(workspace:&ManagedWorkspace)->Result<()> {
        let path=Path::new(&workspace.root);
        if workspace.source=="default_workspace" {crate::managed_path::validate_default_workspace(path)}
        else {crate::managed_path::check_root(path)}
    }

    #[cfg(feature="desktop")]
    pub(crate) fn local_composer_full_access(&self,chat:&str)->Result<bool>{
        Self::full_host_profile_selected(&self.0.lock().unwrap(),chat)
    }
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn local_managed_host_access(&self,chat:&str)->Result<ManagedHostView> {
        self.require_pool_owner()?;
        let db=self.0.lock().unwrap();
        Self::require_managed_host_chat(&db,chat)?;
        let workspace=Self::owner_host_workspace(&db,chat)?;
        let profile=Self::managed_host_profile(&db,chat)?;
        let available=workspace.as_ref().is_some_and(|w|Self::validate_host_workspace(w).is_ok());
        let state=Self::managed_host_state(&db,profile.as_ref(),workspace.as_ref().filter(|_|available))?;
        let (root,source)=workspace.map_or((None,"none"),|w|(Some(w.root),w.source));
        let parallel=state=="enabled"&&profile.as_ref().is_some_and(|p|p.mode=="host_parallel");
        let restricted=db.query_row("SELECT EXISTS(SELECT 1 FROM pool_host_appcontainer WHERE chat=?1)",[chat],|r|r.get::<_,bool>(0)).map_err(err)?;
        let owner_full=Self::full_host_profile_selected(&db,chat)?;
        Ok(ManagedHostView{root,source,profile_id:profile.map(|p|p.id),state,parallel,restricted,owner_full,max_shell_timeout_seconds:Self::managed_shell_timeout_seconds(&db,chat)?})
    }

    /// Initial default binding happens only inside the authenticated command
    /// admission transaction, after current signed-task and workspace checks.
    #[cfg(all(windows,feature="desktop"))]
    pub(super) fn bind_default_windows_isolation(db:&Connection,chat:&str,work:&ManagedWorkspace)
        ->Result<Option<crate::windows_pty::ProvisionedWorkspace>>{
        if Self::managed_host_profile(db,chat)?.is_some(){return Ok(None);}
        if work.source!="default_workspace"{return Err("Restricted commands require the app-owned workspace, not a selected project or another approved folder. Use that project's scoped file tools, or move the chat to standalone chats to run in the app workspace.".into());}
        let path=Path::new(&work.root);
        crate::managed_path::validate_default_workspace(path)?;
        let registered:Option<(String,String)>=db.query_row(
            "SELECT name,sid FROM pool_default_windows_isolation WHERE root=?1",[&work.root],
            |r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)?;
        let mut prepared=None;
        let (name,sid)=if let Some(pair)=registered{pair}else{
            if std::fs::read_dir(path).map_err(|e|format!("Cannot inspect the restricted workspace: {e}"))?.next().is_some(){
                return Err("Restricted isolation is not initialized: the app workspace already contains files. Move its contents to a safe location, then retry; Agent Chat will not change permissions on existing files.".into());
            }
            let profile=crate::windows_pty::ProvisionedWorkspace::create(path)?;
            let pair=(profile.name.clone(),profile.sid.clone());
            db.execute("INSERT INTO pool_default_windows_isolation(root,name,sid) VALUES(?1,?2,?3)",
                params![work.root,pair.0,pair.1]).map_err(err)?;
            prepared=Some(profile);pair
        };
        let id=Uuid::new_v4().to_string();
        let (blocked,epoch)=Self::managed_workspace_write_policy(db,work)?;
        if blocked{return Err("Project writes are forbidden by the owner".into());}
        db.execute("INSERT INTO pool_host_profiles(chat,profile_id,root,source,mode,project_write_epoch)
            VALUES(?1,?2,?3,'default_workspace','host',?4)",params![chat,id,work.root,epoch]).map_err(err)?;
        // Identity lives in the workspace registry; removing a chat profile
        // must not delete the isolated workspace or break other chats.
        db.execute("INSERT INTO pool_host_appcontainer(chat,profile_id,root,sid,provisioned_name)
            VALUES(?1,?2,?3,?4,NULL)",params![chat,id,work.root,sid]).map_err(err)?;
        Self::audit(db,chat,"managed_host.default_isolation_bound",None,None,"default_workspace")?;
        let _=name;
        Ok(prepared)
    }

    #[cfg(all(windows,feature="desktop",test))]
    pub(crate) fn fixture_remove_default_windows_isolation(&self,root:&Path){
        let db=self.0.lock().unwrap();
        let identity=db.query_row("SELECT name,sid FROM pool_default_windows_isolation WHERE root=?1",
            [root.to_str().unwrap()],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional().unwrap();
        if let Some((name,sid))=identity {
            crate::windows_pty::ProvisionedWorkspace::remove(&name,&sid,root).unwrap();
            db.execute("DELETE FROM pool_default_windows_isolation WHERE root=?1",[root.to_str().unwrap()]).unwrap();
        }
    }

    #[cfg(all(test,feature="desktop"))]
    pub(crate) fn enable_managed_host_profile(&self,chat:&str,root:&str,source:&str,expected:Option<&str>)->Result<()> {
        self.set_managed_host_profile(chat,root,source,expected,"host",false,false)
    }

    #[cfg(all(windows,feature="desktop"))]
    pub(crate) fn enable_owner_full_default_commands(&self,chat:&str,root:&str,expected:Option<&str>)->Result<()> {
        self.set_managed_host_profile(chat,root,"default_workspace",expected,"host",false,true)
    }

    #[cfg(all(windows,feature="desktop"))]
    pub(crate) fn enable_owner_full_project_commands(&self,chat:&str,root:&str,expected:Option<&str>)->Result<()> {
        self.set_managed_host_profile(chat,root,"selected_project",expected,"host",false,true)
    }

    #[cfg(all(test,feature="desktop"))]
    pub(crate) fn set_managed_host_parallel(&self,chat:&str,root:&str,source:&str,expected:&str,parallel:bool)->Result<()> {
        self.set_managed_host_profile(chat,root,source,Some(expected),if parallel{"host_parallel"}else{"host"},true,false)
    }

    #[cfg(any(feature="desktop",test))]
    fn set_managed_host_profile(&self,chat:&str,root:&str,source:&str,expected:Option<&str>,mode:&str,change_only:bool,owner_full:bool)->Result<()> {
        self.require_pool_owner()?;
        self.require_app_running()?;
        let mut connection=self.0.lock().unwrap();
        let db=connection.transaction().map_err(err)?;
        Self::require_managed_host_chat(&db,chat)?;
        let workspace=Self::owner_host_workspace(&db,chat)?
            .filter(|w|w.root==root && w.source==source)
            .ok_or("Working folder changed; reopen Access")?;
        let prior=Self::managed_host_profile(&db,chat)?;
        let already_full=Self::full_host_profile_selected(&db,chat)?;
        if already_full && !owner_full {return Err("Turn off the explicit owner-only profile before changing modes".into());}
        if owner_full && db.query_row("SELECT EXISTS(SELECT 1 FROM pool_host_appcontainer WHERE chat=?1)",[chat],|r|r.get::<_,bool>(0)).map_err(err)?{
            return Err("Turn off the restricted profile before changing modes".into());
        }
        if prior.as_ref().map(|p|p.id.as_str())!=expected {return Err("Chat profile changed; reopen Access".into())}
        let (blocked,project_epoch)=Self::managed_workspace_write_policy(&db,&workspace)?;
        if blocked {return Err("Project writes are forbidden by the owner".into())}
        Self::validate_host_workspace(&workspace)?;
        let enabled=Self::managed_host_state(&db,prior.as_ref(),Some(&workspace))?=="enabled";
        if change_only && !enabled {return Err("Enable local commands for this working folder first".into())}
        if enabled && already_full==owner_full && prior.as_ref().is_some_and(|p|p.mode==mode) {return Ok(())}
        if enabled {
            let reserved:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM proxy_calls p
              JOIN proxy_process_observation o ON o.message_id=p.message_id
              JOIN messages m ON m.id=p.message_id
              WHERE m.agent=?1 AND p.status='running')",[chat],|r|r.get(0)).map_err(err)?;
            if reserved{return Err("Wait for active local commands before changing parallel scheduling".into());}
            // Changing the scheduling promise never silently converts an old
            // queued operation into a parallel operation. The same scheduler
            // transaction protects reserved-but-not-started processes too.
            Self::expire_queued_managed_host_operations(&db,chat,"Local command scheduling changed; resubmit only after inspecting the old operation")?;
        }
        // No authority changes on assignment, and no new Hello prompt. A
        // first opt-in can enable the already-current, correctly signed task.
        // Explicit revocation and directory changes still fence older receipts.
        let profile_id=Uuid::new_v4().to_string();
        db.execute("INSERT INTO pool_host_profiles(chat,profile_id,root,source,mode,project_write_epoch) VALUES(?1,?2,?3,?4,?5,?6)
            ON CONFLICT(chat) DO UPDATE SET profile_id=excluded.profile_id,root=excluded.root,source=excluded.source,
            mode=excluded.mode,project_write_epoch=excluded.project_write_epoch",
            params![chat,profile_id,root,source,mode,project_epoch]).map_err(err)?;
        if owner_full {
            db.execute("INSERT INTO pool_owner_full_host(chat,profile_id) VALUES(?1,?2) ON CONFLICT(chat) DO UPDATE SET profile_id=excluded.profile_id",
                params![chat,profile_id]).map_err(err)?;
            Self::advance_managed_execution_epoch(&db,chat)?;
            Self::expire_queued_managed_host_operations(&db,chat,"Owner switched to owner-signed host commands")?;
            Self::audit(&db,chat,"managed_host.owner_full_selected",None,None,source)?;
        }
        Self::audit(&db,chat,if change_only{"managed_host.schedule_changed"}else{"managed_host.profile_enabled"},None,None,
            if change_only{mode}else{source})?;
        db.commit().map_err(err)?;
        drop(connection);
        self.2.notify_waiters();
        Ok(())
    }

    #[cfg(any(feature="desktop",test))]
    pub(crate) fn revoke_managed_host_profile(&self,chat:&str,profile_id:&str)->Result<()> {
        self.require_pool_owner()?;
        self.require_app_running()?;
        let mut connection=self.0.lock().unwrap();
        let db=connection.transaction().map_err(err)?;
        Self::require_managed_host_chat(&db,chat)?;
        #[cfg(all(windows,feature="desktop"))]
        let provisioned=db.query_row("SELECT provisioned_name,sid,root FROM pool_host_appcontainer
            WHERE chat=?1 AND profile_id=?2 AND provisioned_name IS NOT NULL",params![chat,profile_id],
            |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).optional().map_err(err)?;
        #[cfg(all(windows,feature="desktop"))]
        if provisioned.is_some() && db.query_row("SELECT EXISTS(SELECT 1 FROM proxy_calls p JOIN messages m ON m.id=p.message_id
                          WHERE m.agent=?1 AND p.status='running')",[chat],|r|r.get::<_,bool>(0)).map_err(err)? {
            return Err("Wait for active commands before removing the restricted profile".into());
        }
        if db.execute("DELETE FROM pool_host_profiles WHERE chat=?1 AND profile_id=?2",params![chat,profile_id]).map_err(err)?!=1 {
            return Err("Chat profile changed; reopen Access".into());
        }
        db.execute("DELETE FROM pool_host_appcontainer WHERE chat=?1 AND profile_id=?2 AND provisioned_name IS NULL",params![chat,profile_id]).map_err(err)?;
        // Fence queued host operations and pre-effect admissions. No claim
        // that this terminated or undid an already launched host process.
        db.execute("DELETE FROM pool_owner_full_host WHERE chat=?1 AND profile_id=?2",params![chat,profile_id]).map_err(err)?;
        Self::advance_managed_execution_epoch(&db,chat)?;
        Self::expire_queued_managed_host_operations(&db,chat,"Command profile changed; queued command cancelled")?;
        Self::audit(&db,chat,"managed_host.profile_revoked",None,None,"current_chat")?;
        db.commit().map_err(err)?;
        drop(connection);
        #[cfg(all(windows,feature="desktop"))]
        if let Some((name,sid,root))=provisioned {
            // Keep the restrictive binding on cleanup failure, never fall
            // through to an uncontained shell.
            crate::windows_pty::ProvisionedWorkspace::remove(&name,&sid,Path::new(&root))?;
            self.0.lock().unwrap().execute("DELETE FROM pool_host_appcontainer WHERE chat=?1 AND profile_id=?2 AND sid=?3",
                params![chat,profile_id,sid]).map_err(err)?;
        }
        self.2.notify_waiters();
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn fixture_grant_managed_host(&self,chat:&str,mode:&str)->Result<()> {
        let v=self.local_managed_host_access(chat)?;
        self.set_managed_host_profile(chat,&v.root.ok_or("No fixture working folder")?,v.source,v.profile_id.as_deref(),mode,false,false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn managed_host_chat_profile_migration_scope_and_stale_owner_actions_are_fail_closed() {
        let base=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
        let sandbox=base.join(format!("agent-chat-profile-scope-{}",Uuid::new_v4()));
        fs::create_dir(&sandbox).unwrap();
        let one=sandbox.join("project-one");let two=sandbox.join("project-two");
        fs::create_dir(&one).unwrap();fs::create_dir(&two).unwrap();
        let db_path=sandbox.join("migration.sqlite3");
        let s=Store::open_with_desktop(&db_path,true).unwrap();
        let chat=s.create_pool_chat("Synthetic managed chat",true).unwrap();
        let legacy=s.connect("legacy","Legacy",None).unwrap();
        s.set_project_root(&chat,Some(&one)).unwrap();
        s.set_project_root(&legacy.agent_id,Some(&one)).unwrap();
        let bound=crate::project_context::canonical_directory(&one).unwrap();
        let first=bound.to_str().unwrap();
        s.set_execution_access(&legacy.agent_id,"host").unwrap();
        // Previous application wrote this durable mirror of its TEMP grant.
        s.0.lock().unwrap().execute("INSERT INTO execution_access(agent,root,mode,epoch,native_shell)
            VALUES(?1,?2,'host',23,1) ON CONFLICT(agent) DO UPDATE SET root=excluded.root,mode='host',epoch=23,native_shell=1",
            params![chat,first]).unwrap();
        drop(s);
        let s=Store::open_with_desktop(&db_path,true).unwrap();
        let initial=s.local_managed_host_access(&chat).unwrap();
        assert_eq!(initial.state,"isolation_scope_unavailable");
        assert!(initial.profile_id.is_none());
        let snapshot=Store::execution_access_db(&s.0.lock().unwrap(),&chat).unwrap();
        assert_eq!(snapshot.epoch,24);assert!(!snapshot.native_shell);
        assert!(!Store::execution_access_db(&s.0.lock().unwrap(),&legacy.agent_id).unwrap().native_shell);
        assert!(s.enable_managed_host_profile(&chat,first,"default_workspace",None).is_err());
        s.enable_managed_host_profile(&chat,first,"selected_project",None).unwrap();
        let stable=s.local_managed_host_access(&chat).unwrap().profile_id.unwrap();
        s.set_project_root(&chat,Some(&one)).unwrap();
        assert_eq!(s.local_managed_host_access(&chat).unwrap().profile_id.as_deref(),Some(stable.as_str()));

        s.set_pool_project_write_forbidden(&chat,first,true).unwrap();
        assert_eq!(s.local_managed_host_access(&chat).unwrap().state,"project_write_blocked");
        assert!(s.enable_managed_host_profile(&chat,first,"selected_project",Some(&stable)).is_err());
        s.set_pool_project_write_forbidden(&chat,first,false).unwrap();
        assert_eq!(s.local_managed_host_access(&chat).unwrap().state,"scope_reapproval_required");
        s.enable_managed_host_profile(&chat,first,"selected_project",Some(&stable)).unwrap();
        assert!(s.revoke_managed_host_profile(&chat,&stable).is_err(),"an old UI action cannot revoke the replacement profile");

        s.set_project_root(&chat,Some(&two)).unwrap();
        assert_eq!(s.local_managed_host_access(&chat).unwrap().state,"isolation_scope_unavailable");
        assert!(s.enable_managed_host_profile(&chat,first,"selected_project",None).is_err());
        s.set_project_root(&chat,Some(&one)).unwrap();
        assert_eq!(s.local_managed_host_access(&chat).unwrap().state,"isolation_scope_unavailable","returning to an old folder cannot silently revive a profile");
        drop(s);
        for name in ["migration.sqlite3","migration.sqlite3-wal","migration.sqlite3-shm"]{
            let path=sandbox.join(name);if path.is_file(){fs::remove_file(path).unwrap();}
        }
        fs::remove_dir(one).unwrap();fs::remove_dir(two).unwrap();fs::remove_dir(sandbox.join("migration.sqlite3.artifacts")).unwrap();fs::remove_dir(sandbox).unwrap();
    }
}
