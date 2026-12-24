use super::*;
use crate::project_context::{self, ProjectContext};
#[derive(Clone,Debug,PartialEq,Eq,Serialize)]
pub(crate) struct Project {pub id:String,pub root:String,pub title:String}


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
    pub(super) fn project_default_title(root:&str)->String{
        let title=root.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().filter(|x|!x.is_empty()).unwrap_or(root);
        let mut out=String::new();for c in title.chars().filter(|c|!c.is_control()){if out.len()+c.len_utf8()>160{break;}out.push(c);}
        if out.trim().is_empty(){"Project".into()}else{out}
    }
    pub(super) fn project_catalog_in(db:&Connection)->Result<Vec<Project>>{
        let mut q=db.prepare("SELECT id,root,title FROM projects ORDER BY title COLLATE NOCASE,id").map_err(err)?;
        q.query_map([],|r|Ok(Project{id:r.get(0)?,root:r.get(1)?,title:r.get(2)?})).map_err(err)?.collect::<rusqlite::Result<_>>().map_err(err)
    }
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn local_projects(&self)->Result<Vec<Project>>{
        Self::project_catalog_in(&self.0.lock().unwrap())
    }
    #[cfg(any(test,all(feature="desktop",debug_assertions)))]
    pub(super) fn register_project_in(db:&Connection,root:&str)->Result<String>{
        let id=Uuid::new_v4().simple().to_string();let title=Self::project_default_title(root);
        db.execute("INSERT OR IGNORE INTO projects(id,root,title) VALUES(?1,?2,?3)",params![id,root,title]).map_err(err)?;
        db.query_row("SELECT id FROM projects WHERE root=?1",[root],|r|r.get(0)).map_err(err)
    }
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn create_project(&self,title:&str,path:&Path)->Result<String>{
        self.require_pool_owner()?;let root=project_context::canonical_directory(path)?.to_string_lossy().into_owned();
        let title=title.trim();let title=if title.is_empty(){Self::project_default_title(&root)}else{title.to_owned()};
        if !pool_store::good_text(&title,160){return Err("Enter a project title (1-160 bytes)".into());}
        let id=Uuid::new_v4().simple().to_string();let db=self.0.lock().unwrap();
        if db.query_row("SELECT EXISTS(SELECT 1 FROM projects WHERE root=?1)",[&root],|r|r.get::<_,bool>(0)).map_err(err)?{return Err("This folder already belongs to a project".into());}
        db.execute("INSERT INTO projects(id,root,title) VALUES(?1,?2,?3)",params![id,root,title]).map_err(err)?;drop(db);self.2.notify_waiters();Ok(id)
    }
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn update_project(&self,id:&str,title:&str,path:&Path)->Result<()> {
        self.require_pool_owner()?;let root=project_context::canonical_directory(path)?.to_string_lossy().into_owned();
        let title=title.trim();if !pool_store::good_text(title,160){return Err("Enter a project title (1-160 bytes)".into());}
        let mut db=self.0.lock().unwrap();let tx=db.transaction().map_err(err)?;
        let old:String=tx.query_row("SELECT root FROM projects WHERE id=?1",[id],|r|r.get(0)).optional().map_err(err)?.ok_or("Unknown project")?;
        if old!=root{
            if tx.query_row("SELECT EXISTS(SELECT 1 FROM projects WHERE root=?1)",[&root],|r|r.get::<_,bool>(0)).map_err(err)?{return Err("This folder already belongs to a project".into());}
            let chats={let mut q=tx.prepare("SELECT agent FROM chat_projects WHERE root=?1").map_err(err)?;q.query_map([&old],|r|r.get::<_,String>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?};
            // Same fence as per-chat root change; no grant is transferred to a different directory.
            for chat in &chats{Self::prepare_project_binding_change(&tx,chat)?;}
        }
        tx.execute("UPDATE projects SET title=?2,root=?3 WHERE id=?1",params![id,title,root]).map_err(err)?;tx.commit().map_err(err)?;drop(db);self.2.notify_waiters();Ok(())
    }
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn move_chat_to_project(&self,chat:&str,project:Option<&str>)->Result<()> {
        self.require_pool_owner()?;let mut db=self.0.lock().unwrap();let tx=db.transaction().map_err(err)?;
        let root=project.map(|id|tx.query_row("SELECT root FROM projects WHERE id=?1",[id],|r|r.get::<_,String>(0)).optional().map_err(err)?.ok_or_else(||"Unknown project".to_owned())).transpose()?;
        if let Some(root)=&root{if project_context::canonical_directory(Path::new(root))?.to_str()!=Some(root){return Err("Project folder is unavailable or changed".into());}}
        Self::set_project_binding_in(&tx,chat,root.as_deref())?;tx.commit().map_err(err)?;drop(db);self.2.notify_waiters();Ok(())
    }
    fn prepare_project_binding_change(db:&Connection,id:&str)->Result<()> {
        if db.query_row("SELECT EXISTS(SELECT 1 FROM proxy_calls p JOIN messages m ON m.id=p.message_id WHERE m.agent=?1 AND p.status='running')",[id],|r|r.get::<_,bool>(0)).map_err(err)? {return Err("Wait for the local tool to finish before changing the project".into());}
        Self::revoke_proxy(db,id)?;Self::revoke_execution_for_project(db,id)?;
        db.execute("DELETE FROM pool_project_access WHERE assignment_id IN (SELECT id FROM pool_assignments WHERE chat_id=?1)",[id]).map_err(err)?;Ok(())
    }
    pub(super) fn set_project_binding_in(db:&Connection,id:&str,root:Option<&str>)->Result<()> {
        if !db.query_row("SELECT EXISTS(SELECT 1 FROM agents WHERE id=?1)",[id],|r|r.get::<_,bool>(0)).map_err(err)?{return Err("Unknown conversation".into());}
        if Self::project_binding(db,id)?.as_deref()==root{return Ok(());}
        Self::prepare_project_binding_change(db,id)?;
        if let Some(root)=root{db.execute("INSERT INTO chat_projects(agent,root) VALUES(?1,?2) ON CONFLICT(agent) DO UPDATE SET root=excluded.root",params![id,root]).map_err(err)?;}
        else{db.execute("DELETE FROM chat_projects WHERE agent=?1",[id]).map_err(err)?;}
        Ok(())
    }
    /// Fixture and debug demo setup: uses the same durable catalog and binding.
    /// A project directory is not an authorization grant.
    #[cfg(any(test,all(feature="desktop",debug_assertions)))]
    pub fn set_project_root(&self,id:&str,path:Option<&Path>)->Result<()> {
        if !self.3.desktop {return Err("Project selection requires the local desktop interface".into());}
        let root=path.map(project_context::canonical_directory).transpose()?.map(|p|p.to_string_lossy().into_owned());
        let mut conn=self.0.lock().unwrap();let db=conn.transaction().map_err(err)?;
        if let Some(root)=&root{Self::register_project_in(&db,root)?;}
        Self::set_project_binding_in(&db,id,root.as_deref())?;
        db.commit().map_err(err)?;drop(conn);self.2.notify_waiters();Ok(())
    }
}

#[cfg(test)]mod tests {
    use super::*;
    #[test]
    fn persistent_project_v16_migrates_all_old_paths_and_preserves_chat_history(){
        let parent=std::env::current_dir().unwrap().join("target").join(format!("project-migration-{}",Uuid::new_v4()));
        let one=parent.join("one");let two=parent.join("two");std::fs::create_dir_all(&one).unwrap();std::fs::create_dir(&two).unwrap();
        let path=parent.join("state.sqlite3");let s=Store::open_with_desktop(&path,true).unwrap();
        let c=s.connect("old","Legacy fixture",None).unwrap();let mid=s.send_agent("old",&c.session_token,"Existing history","original").unwrap();
        let root1=project_context::canonical_directory(&one).unwrap().to_string_lossy().into_owned();let root2=project_context::canonical_directory(&two).unwrap().to_string_lossy().into_owned();
        {let db=s.0.lock().unwrap();db.execute_batch("DROP TABLE chat_projects; DROP TABLE projects; DROP TABLE chat_title_suggestions; DROP TABLE chat_title_receipts; DELETE FROM schema_migrations WHERE version>=16; CREATE TABLE chat_projects(agent TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,root TEXT NOT NULL); CREATE TABLE chat_project_shortcuts(chat TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,root TEXT NOT NULL,PRIMARY KEY(chat,root));").unwrap();
        db.execute("INSERT INTO chat_projects VALUES('old',?1)",[&root1]).unwrap();db.execute("INSERT INTO chat_project_shortcuts VALUES('old',?1),('old',?2)",params![root1,root2]).unwrap();}
        drop(s);let s=Store::open_with_desktop(&path,true).unwrap();let projects=s.local_projects().unwrap();assert_eq!(projects.len(),2);assert_eq!(s.local_project_context("old").unwrap().root.as_deref(),Some(root1.as_str()));assert_eq!(s.history("old").unwrap()[0].id,mid);
        {let db=s.0.lock().unwrap();assert_eq!(db.query_row("SELECT count(*) FROM schema_migrations WHERE version=16",[],|r|r.get::<_,i64>(0)).unwrap(),1);assert!(!db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='chat_project_shortcuts')",[],|r|r.get::<_,bool>(0)).unwrap());}
        drop(s);let s=Store::open_with_desktop(&path,true).unwrap();assert_eq!(s.local_projects().unwrap(),projects);
        let second=projects.iter().find(|p|p.root==root2).unwrap();s.move_chat_to_project("old",Some(&second.id)).unwrap();assert_eq!(s.local_project_context("old").unwrap().root.as_deref(),Some(root2.as_str()));assert_eq!(s.history("old").unwrap()[0].text,"Existing history");
    }
    #[test]
    fn project_folder_change_retires_access_without_losing_exact_queued_recipient(){
        let parent=std::env::current_dir().unwrap().join("target").join(format!("project-root-fence-{}",Uuid::new_v4()));
        let one=parent.join("one");let two=parent.join("two");std::fs::create_dir_all(&one).unwrap();std::fs::create_dir(&two).unwrap();
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let project=s.create_project("Scope fixture",&one).unwrap();let chat=s.create_new_pool_chat("New chat",None).unwrap();s.move_chat_to_project(&chat,Some(&project)).unwrap();
        s.fixture_grant_managed_host(&chat,"host").unwrap();assert!(s.local_managed_host_access(&chat).unwrap().profile_id.is_some());
        let (worker,_)=s.connect_fresh_worker("gpt-6.2-sol",Some(1),None,None).unwrap();
        let mid=s.send_user_to_recipient(&chat,Some(OutboundRecipient::Identity(&worker)),"Queued fixture",&[],None).unwrap();
        let prior=s.history(&chat).unwrap().into_iter().find(|m|m.id==mid).unwrap();assert!(!prior.delivered);
        s.update_project(&project,"Renamed fixture",&two).unwrap();
        assert_eq!(s.local_project_context(&chat).unwrap().root.as_deref(),project_context::canonical_directory(&two).unwrap().to_str());assert!(s.local_managed_host_access(&chat).unwrap().profile_id.is_none());
        let after=s.history(&chat).unwrap().into_iter().find(|m|m.id==mid).unwrap();assert_eq!(after.text,prior.text);assert!(!after.delivered);
        let snapshot=s.pool_snapshot().unwrap();assert!(snapshot.slots.iter().any(|r|r.chat_id.as_deref()==Some(&chat)),"the exact assignment is not silently released");
    }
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
