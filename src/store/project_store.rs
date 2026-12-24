use super::*;
use crate::project_context::{self, ProjectContext};

impl Store {
    pub(super) fn project_binding(db: &Connection,id:&str)->Result<Option<String>> {
        db.query_row("SELECT root FROM chat_projects WHERE agent=?1",[id],|r|r.get(0)).optional().map_err(err)
    }
    pub(super) fn effective_execution_root(db:&Connection,id:&str)->Result<std::path::PathBuf> {
        project_context::effective_execution_root(Self::project_binding(db,id)?.as_deref())
    }
    pub(super) fn execution_context_db(db:&Connection,id:&str)->Result<ProjectContext> {
        Ok(project_context::execution_context(Self::project_binding(db,id)?.as_deref()))
    }
    pub fn execution_context(&self,id:&str,t:&str)->Result<ProjectContext> {
        let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;
        Self::execution_context_db(&db,id)
    }
    #[cfg(feature="desktop")]
    pub fn local_execution_context(&self,id:&str)->Result<ProjectContext> {
        Self::execution_context_db(&self.0.lock().unwrap(),id)
    }
    pub fn project_context(&self,id:&str,t:&str)->Result<ProjectContext> {
        let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;
        Ok(project_context::context(Self::project_binding(&db,id)?.as_deref()))
    }
    #[cfg(any(feature="desktop",test))]
    pub fn local_project_context(&self,id:&str)->Result<ProjectContext> {
        let db=self.0.lock().unwrap();
        let bound=Self::project_binding(&db,id)?;
        if bound.is_none()&&Self::is_pool_chat(&db,id)? {
            return Ok(ProjectContext{root:None,source:"none",available:false,detail:Some("No project selected".into())});
        }
        Ok(project_context::context(bound.as_deref()))
    }
    /// Desktop click navigation only. For a managed chat, use the actual
    /// selected/enrolled/default workspace, never guess from application CWD.
    #[cfg(feature="desktop")]
    pub(crate) fn local_navigation_root(&self,id:&str)->Result<std::path::PathBuf> {
        let db=self.0.lock().unwrap();
        let root=if Self::is_pool_chat(&db,id)? {
            Self::managed_workspace_db(&db,id,None)?.map(|w|w.root)
        } else {
            let context=project_context::context(Self::project_binding(&db,id)?.as_deref());
            if !context.available{return Err(context.detail.unwrap_or_else(||"No local path base is available".into()));}
            context.root
        }.ok_or("No local path base is available; use an absolute path")?;
        let path=Path::new(&root);
        let canonical=project_context::canonical_directory(path)?;
        if canonical!=path{return Err("Local path base changed; select it again".into());}
        Ok(canonical)
    }
    #[cfg(feature="desktop")]
    pub(crate) fn local_project_shortcuts(&self,id:&str)->Result<Vec<String>> {
        self.require_pool_owner()?;
        let db=self.0.lock().unwrap();
        Self::project_shortcuts_in(&db,id)
    }
    pub(super) fn project_shortcuts_in(db:&Connection,id:&str)->Result<Vec<String>> {
        let mut q=db.prepare("SELECT root FROM chat_project_shortcuts WHERE chat=?1 UNION SELECT root FROM chat_projects WHERE agent=?1 ORDER BY root").map_err(err)?;
        q.query_map([id],|r|r.get(0)).map_err(err)?.collect::<rusqlite::Result<_>>().map_err(err)
    }
    #[cfg(feature="desktop")]
    pub(crate) fn change_project_shortcut(&self,id:&str,path:&Path,add:bool)->Result<()> {
        self.require_pool_owner()?;
        Self::change_project_shortcut_in(&self.0.lock().unwrap(),id,path,add)
    }
    pub(super) fn change_project_shortcut_in(db:&Connection,id:&str,path:&Path,add:bool)->Result<()> {
        let root=if add{project_context::canonical_directory(path)?.to_string_lossy().into_owned()}else{path.to_string_lossy().into_owned()};
        if add {
            let count:i64=db.query_row("SELECT count(*) FROM chat_project_shortcuts WHERE chat=?1",[id],|r|r.get(0)).map_err(err)?;
            if count>=64{return Err("Project shortcut list is full".into());}
            db.execute("INSERT OR IGNORE INTO chat_project_shortcuts(chat,root) VALUES(?1,?2)",params![id,root]).map_err(err)?;
        } else {
            db.execute("DELETE FROM chat_project_shortcuts WHERE chat=?1 AND root=?2",params![id,root]).map_err(err)?;
        }
        Ok(())
    }
    /// Local owner UI only: a project directory is not an authorization grant.
    #[cfg(any(feature="desktop",test))]
    pub fn set_project_root(&self,id:&str,path:Option<&Path>)->Result<()> {
        if !self.3.desktop {return Err("Project selection requires the local desktop interface".into());}
        let root=path.map(project_context::canonical_directory).transpose()?.map(|p|p.to_string_lossy().into_owned());
        let mut conn=self.0.lock().unwrap();let db=conn.transaction().map_err(err)?;
        if !db.query_row("SELECT EXISTS(SELECT 1 FROM agents WHERE id=?1)",[id],|r|r.get::<_,bool>(0)).map_err(err)? {return Err("Unknown conversation".into());}
        if Self::project_binding(&db,id)?==root {return Ok(());}
        if db.query_row("SELECT EXISTS(SELECT 1 FROM proxy_calls p JOIN messages m ON m.id=p.message_id WHERE m.agent=?1 AND p.status='running')",[id],|r|r.get::<_,bool>(0)).map_err(err)? {return Err("Wait for the local tool to finish before changing the project".into());}
        Self::revoke_proxy(&db,id)?;Self::revoke_execution_for_project(&db,id)?;
        db.execute("DELETE FROM pool_project_access WHERE assignment_id IN (SELECT id FROM pool_assignments WHERE chat_id=?1)",[id]).map_err(err)?;
        match root {
            Some(root)=>{db.execute("INSERT INTO chat_projects(agent,root) VALUES(?1,?2) ON CONFLICT(agent) DO UPDATE SET root=excluded.root",params![id,root]).map_err(err)?;},
            None=>{db.execute("DELETE FROM chat_projects WHERE agent=?1",[id]).map_err(err)?;},
        }
        db.commit().map_err(err)?;drop(conn);self.2.notify_waiters();Ok(())
    }
}

#[cfg(test)]mod tests {
    use super::*;
    #[test]fn binding_is_per_chat_persistent_and_local_only(){
        let dir=std::env::temp_dir().join(Uuid::new_v4().to_string());std::fs::create_dir_all(dir.join("one")).unwrap();std::fs::create_dir(dir.join("two")).unwrap();
        let path=dir.join("chat.sqlite3");let s=Store::open_with_desktop(&path,true).unwrap();
        let a=s.connect("a","A",None).unwrap();let b=s.connect("b","B",None).unwrap();
        s.set_project_root("a",Some(&dir.join("one"))).unwrap();s.set_project_root("b",Some(&dir.join("two"))).unwrap();
        let ca=s.project_context("a",&a.session_token).unwrap();let cb=s.project_context("b",&b.session_token).unwrap();assert_ne!(ca.root,cb.root);assert_eq!(ca.source,"chat");assert!(s.project_context("b",&a.session_token).is_err());
        let (mid,call)=s.fixture_local_tool("a",&a.session_token,"status",crate::local_tool::Operation::GitStatus).unwrap();assert_eq!(Some(call.root),ca.root);
        s.set_project_root("a",Some(&dir.join("two"))).unwrap();assert_eq!(s.local_tool_result("a",&a.session_token,mid).unwrap().status,"expired");assert!(s.decide_local_tool(mid,true).is_err());
        s.disconnect("a",&a.session_token).unwrap();drop(s);
        let s=Store::open(&path).unwrap();let a=s.connect("a","A",Some(&a.resume_token)).unwrap();assert_eq!(s.project_context("a",&a.session_token).unwrap().root,cb.root);assert!(s.set_project_root("a",None).is_err());
        drop(s);std::fs::remove_dir_all(dir).ok();
    }
    #[test]fn approved_operation_uses_bound_root_and_keeps_other_project_untouched(){
        let parent=std::env::temp_dir().join(Uuid::new_v4().to_string());let one=parent.join("one");let two=parent.join("two");std::fs::create_dir_all(&one).unwrap();std::fs::create_dir_all(&two).unwrap();
        for p in [&one,&two]{std::fs::write(p.join("fixture.txt"),b"temporary test fixture").unwrap();}
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();let a=s.connect("a","A",None).unwrap();let b=s.connect("b","B",None).unwrap();s.set_project_root("a",Some(&one)).unwrap();s.set_project_root("b",Some(&two)).unwrap();
        let(mid,call)=s.fixture_local_tool("a",&a.session_token,"remove-fixture",crate::local_tool::Operation::DeleteFile{path:"fixture.txt".into()}).unwrap();assert_eq!(Path::new(&call.root),project_context::canonical_directory(&one).unwrap());assert!(one.join("fixture.txt").exists());s.set_project_root("a",Some(&one)).unwrap();assert_eq!(s.local_tool_result("a",&a.session_token,mid).unwrap().status,"pending");
        s.decide_local_tool(mid,true).unwrap();let start=Instant::now();let result=loop{let r=s.local_tool_result("a",&a.session_token,mid).unwrap();if r.status!="running"{break r;}assert!(start.elapsed()<Duration::from_secs(5));std::thread::sleep(Duration::from_millis(10));};assert_eq!(result.status,"succeeded","{result:?}");assert!(!one.join("fixture.txt").exists());assert!(two.join("fixture.txt").exists());assert!(s.local_tool_result("b",&b.session_token,mid).is_err());
        s.delete_chat("a").unwrap();assert!(Store::project_binding(&s.0.lock().unwrap(),"a").unwrap().is_none());assert_eq!(s.project_context("b",&b.session_token).unwrap().source,"chat");std::fs::remove_dir_all(parent).unwrap();
    }
    #[test]fn additive_migration_preserves_existing_history(){
        let path=std::env::temp_dir().join(format!("ac23-{}.sqlite3",Uuid::new_v4()));
        let s=Store::open(&path).unwrap();let a=s.connect("old","Legacy",None).unwrap();let mid=s.send_agent("old",&a.session_token,"Old conversation","original").unwrap();s.0.lock().unwrap().execute("DROP TABLE chat_projects",[]).unwrap();drop(s);
        let s=Store::open(&path).unwrap();assert_eq!(s.history("old").unwrap()[0].id,mid);assert_eq!(s.history("old").unwrap()[0].text,"Old conversation");assert!(Store::project_binding(&s.0.lock().unwrap(),"old").unwrap().is_none());drop(s);let _=std::fs::remove_file(path);
    }

}
