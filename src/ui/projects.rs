//! Persistent catalog UI; chat assignment and project root policy stay in Store.
use super::*;
use rune_kit::Dialog;

#[derive(Clone,Debug,PartialEq,Eq)]
enum Form { Create, Edit(String), Move(String) }
pub(super) struct DraftChat {
    pub id:String,
    pub project:Option<String>,
    pub recipient:Option<String>,
    pub profile:Option<String>,
    pub timeout:Option<u64>,
}
pub(super) struct ProjectUi {
    pub draft:Option<DraftChat>,
    pub catalog:Vec<crate::store::Project>,
    form:Option<Form>,
    title:TextEdit,
    path:TextEdit,
    picking:bool,
    error:String,
}
impl Default for ProjectUi {fn default()->Self {Self{draft:None,catalog:vec![],form:None,title:TextEdit::new(""),path:TextEdit::new(""),picking:false,error:String::new()}}}
impl State {
    pub(super) fn is_draft_chat(&self,id:&str)->bool{self.projects.draft.as_ref().is_some_and(|d|d.id==id)}
    pub(super) fn active_draft(&self)->Option<&DraftChat>{self.projects.draft.as_ref().filter(|d|self.active.as_deref()==Some(&d.id))}
    pub(super) fn draft_agent(&self)->Option<Agent>{
        let d=self.active_draft()?;
        Some(Agent{id:d.id.clone(),name:tr("New chat").into(),online:false,listening:false,unread:0,wait_remaining_ms:0,activity:None,
            project_root:d.project.as_ref().and_then(|id|self.projects.catalog.iter().find(|p|&p.id==id)).map(|p|p.root.clone()),
            steering_mode:"inline".into(),steering_paused:false,pending_inbox:0,observation:Default::default(),last_contact_age_minutes:None,
            execution_access:String::new(),pending_operation_permissions:0,pending_questions:0,managed:true,is_main:false,archived:false})
    }
    fn open_project_form(&mut self,form:Form){
        self.close_controls();self.pool_ui.row_menu=None;self.pool_ui.chat_menu=false;self.pool_ui.sidebar_menu=false;
        self.projects.error.clear();self.projects.title.replace_text("");self.projects.path.replace_text("");
        if let Form::Edit(id)=&form{if let Some(p)=self.projects.catalog.iter().find(|p|&p.id==id){self.projects.title.replace_text(p.title.clone());self.projects.path.replace_text(p.root.clone());}}
        self.projects.form=Some(form);
    }
    pub(super) fn new_project(&mut self){self.open_project_form(Form::Create);}
    pub(super) fn edit_project(&mut self,id:&str){self.open_project_form(Form::Edit(id.into()));}
    pub(super) fn move_project_dialog(&mut self,chat:&str){self.open_project_form(Form::Move(chat.into()));}
    fn close_project_form(&mut self){self.projects.form=None;self.projects.error.clear();}
    fn browse_project_folder(&mut self,tx:&mut rune::Tx){
        if self.projects.picking{return;}
        let Some(form)=self.projects.form.clone()else{return;};self.projects.picking=true;
        tx.open_folder(rune::FileDialogOptions{title:tr("Choose project directory").into(),..Default::default()}.add_to_recent(false),move|s:&mut State,result,_|{
            s.projects.picking=false;if s.projects.form.as_ref()!=Some(&form){return;}
            match result{Ok(Some(p))=>s.projects.path.replace_text(p.to_string_lossy().into_owned()),Ok(None)=>{},Err(e)=>s.projects.error=e.to_string()}
        });
    }
    fn save_project_form(&mut self){
        let path=std::path::PathBuf::from(self.projects.path.text.trim());let title=self.projects.title.text.trim();
        let result=match &self.projects.form{Some(Form::Create)=>self.store.create_project(title,&path).map(|_|()),Some(Form::Edit(id))=>self.store.update_project(id,title,&path),_=>return};
        match result{Ok(())=>{self.close_project_form();self.refresh();},Err(e)=>self.projects.error=tr(&e).into()}
    }
    pub(super) fn move_chat_project(&mut self,chat:&str,id:Option<&str>){
        if self.is_draft_chat(chat){
            self.projects.draft.as_mut().unwrap().project=id.map(str::to_owned);
            self.close_controls();self.error.clear();return;
        }
        match self.store.move_chat_to_project(chat,id){Ok(())=>{if let Some(p)=self.projects.catalog.iter().find(|p|Some(p.id.as_str())==id){self.pool_ui.collapsed_projects.remove(&p.root);}self.close_project_form();self.close_controls();self.error.clear();self.refresh();},Err(e)=>{if self.projects.form.is_some(){self.projects.error=tr(&e).into();}else{self.error=tr(&e).into();}}}
    }
}
fn field(edit:&TextEdit,key:&str,label:&str,placeholder:&str)->El{
    text_input(edit,TextStyle::new(13.,450.).lh(20.)).single_line().key(key).label(tr(label)).w_full().min_w(0.).padding(9.).radius(7.).fill(c(BG)).color(c(INK)).placeholder(tr(placeholder),c(MUTED))
}
fn choice(title:&str,subtitle:Option<&str>,id:&str,selected:bool)->El{
    row().key(id).w_full().min_w(0.).padding(8.).gap(8.).radius(7.).items_center()
        .fill(c(if selected{action_style::ACTION_TILE}else{PANEL})).hover(c("#363636")).press(c(EDGE))
        .chrome_button().focusable(true).press_on_return().cursor(rune::Cursor::Pointer).label(title)
        .child(Icon::Folder.draw(16.,MUTED))
        .child(col().grow(1.).min_w(0.).gap(2.).child(l(title,12.5,600.,INK).truncate())
            .children(subtitle.map(|t|l(t,11.,400.,MUTED).truncate().help(t))))
        .children(selected.then(||Icon::Check.draw(16.,INK)))
}
pub(super) fn choices(s:&State,a:&Agent,allow_unassigned:bool)->El{
    let mut list=col().w_full().gap(4.);
    if allow_unassigned{
        let chat=a.id.clone();list=list.child(choice(tr("No project"),None,"choose-no-project",a.project_root.is_none()).on_press(move|s:&mut State|s.move_chat_project(&chat,None)));
    }
    for p in &s.projects.catalog {
        let selected=a.project_root.as_deref()==Some(&p.root);let chat=a.id.clone();let id=p.id.clone();
        list=list.child(choice(&p.title,Some(&p.root),&format!("choose-project-{}",p.id),selected).on_press(move|s:&mut State|s.move_chat_project(&chat,Some(&id))));
    }
    if s.projects.catalog.is_empty(){list=list.child(l(tr("No projects yet"),12.,450.,MUTED).wrap());}
    list
}
pub(super) fn overlay(s:&State,k:&Kit,layer:&mut Vec<El>){
    let Some(form)=s.projects.form.as_ref()else{return;};
    let error=(!s.projects.error.is_empty()).then(||l(&s.projects.error,12.,450.,"#ff858d").wrap());
    if let Form::Move(chat)=form{
        let Some(a)=s.agents.iter().find(|a|&a.id==chat)else{return;};let chat=chat.clone();
        let body=col().w_full().gap(7.).child(l(&a.name,13.,600.,INK).truncate())
            .child(col().w_full().max_h(310.).min_h(0.).scroll(ScrollSpec{stick_bottom:false}).child(choices(s,a,false))
                .children(a.project_root.is_some().then(||choice(tr("Move to chats"),None,"move-chat-unassigned",false).on_press(move|s:&mut State|s.move_chat_project(&chat,None)))))
            .children(error);
        Dialog::new("project-move",tr("Move chat to project")).width(400.).fit().open(true).body_padded(true).child(body)
            .footer(row().child(action_style::text_button("Cancel",true).on_press(|s:&mut State|s.close_project_form())))
            .on_close(|s:&mut State|s.close_project_form()).build(k,layer);return;
    }
    let edit=matches!(form,Form::Edit(_));
    let body=col().w_full().gap(9.)
        .child(l(tr("Project name"),12.,600.,INK))
        .child(field(&s.projects.title,"project-name-input","Project name","Project name").on_edit(|s:&mut State|&mut s.projects.title))
        .child(l(tr("Project folder"),12.,600.,INK))
        .child(row().w_full().gap(6.).items_center().child(field(&s.projects.path,"project-path-input","Absolute project directory","Choose project directory").grow(1.).on_edit(|s:&mut State|&mut s.projects.path))
            .child(action_style::text_button("Browse…",true).key("project-browse").shrink_by(0.).disabled(s.projects.picking).on_press(|s:&mut State,tx:&mut rune::Tx|s.browse_project_folder(tx))))
        .children(edit.then(||{let root=s.projects.path.text.clone();action_style::text_button("Open folder",true).key("project-open-folder").on_press(move|s:&mut State,tx:&mut rune::Tx|match crate::project_context::canonical_directory(std::path::Path::new(&root)).and_then(|p|tx.open_path(p).map_err(|e|e.to_string())){Ok(())=>s.projects.error.clear(),Err(e)=>s.projects.error=e})}))
        .children(error);
    Dialog::new("project-settings",tr(if edit{"Project settings"}else{"New project"})).width(440.).fit().open(true).body_padded(true).child(body)
        .footer(row().gap(8.).child(action_style::text_button("Cancel",false).on_press(|s:&mut State|s.close_project_form()))
            .child(action_style::text_button(if edit{"Save"}else{"Add project"},true).key("project-save").disabled(s.projects.picking||s.projects.path.text.trim().is_empty()||(edit&&s.projects.title.text.trim().is_empty())).press_on_return().on_press(|s:&mut State|s.save_project_form())))
        .on_close(|s:&mut State|s.close_project_form()).build(k,layer);
}

#[cfg(test)]
mod tests{
    use super::*;
    fn settle(rt:&mut rune::Runtime<State>){for _ in 0..24{rt.frame(0.016);}}
    fn click(rt:&mut rune::Runtime<State>,key:&str){let [x,y,w,h]=rect(rt,key);rt.pointer_move(x+w/2.,y+h/2.);rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);}
    fn rect(rt:&rune::Runtime<State>,key:&str)->[f32;4]{rt.elements().iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap_or_else(||panic!("missing {key}")).rect}
    fn visible(rt:&rune::Runtime<State>,key:&str)->bool{rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some(key))}
    fn capture(rt:&mut rune::Runtime<State>,name:&str){if let Some(dir)=std::env::var_os("AGENT_CHAT_PROJECTS_PNG_DIR"){
        rt.settle_all();rt.frame(0.016);let mut painter=rune::render::cpu_boot::CpuPainter::new(1);painter.capture_subtree(rt,"kit-root").unwrap().with_rgba(|w,h,b|image::save_buffer(std::path::Path::new(&dir).join(name),b,w,h,image::ColorType::Rgba8).unwrap()).unwrap();}}
    #[test]
    fn native_persistent_project_catalog_create_move_edit_and_new_composer(){
        let parent=std::env::current_dir().unwrap().join("target").join(format!("project-catalog-fixture-{}",uuid::Uuid::new_v4()));
        let (one,two,three)=(parent.join("one"),parent.join("two"),parent.join("three"));
        for p in [&one,&two,&three]{std::fs::create_dir_all(p).unwrap();}
        let db=parent.join("state.sqlite3");let store=Store::open_with_desktop(&db,true).unwrap();
        let main=store.create_pool_chat("Main fixture",true).unwrap();let standalone=store.create_pool_chat("Standalone fixture",false).unwrap();
        let (worker,credentials)=store.connect_fresh_worker("gpt-6.3-astra",Some(1),None,None).unwrap();
        let mut state=State::new(store.clone(),"fixture".into());state.set_ui_language(UiLanguage::Russian);state.select(main.clone());
        let mut rt=rune::Runtime::new(state,super::super::view,(1200.,760.),rune::Env::new(true,1.));settle(&mut rt);
        for (path,title) in [(&one,"NeuroMita fixture"),(&two,"Agent Chat fixture")]{
            click(&mut rt,"sidebar-add-project");
            rt.update(|s,_|{s.projects.path.replace_text(path.to_string_lossy().into_owned());s.projects.title.replace_text(title);});settle(&mut rt);
            capture(&mut rt,"project-create.png");click(&mut rt,"project-save");assert!(rt.state.projects.form.is_none());
        }
        let catalog=store.local_projects().unwrap();assert_eq!(catalog.len(),2);
        let p1=catalog.iter().find(|p|p.title=="NeuroMita fixture").unwrap().clone();let p2=catalog.iter().find(|p|p.title=="Agent Chat fixture").unwrap().clone();
        assert!(rect(&rt,"sidebar-projects-heading")[1]<rect(&rt,"sidebar-chats-heading")[1]);
        assert!(visible(&rt,&format!("chat-project-{}",p1.root))&&visible(&rt,&format!("chat-project-{}",p2.root)),"empty projects persist as rows");
        capture(&mut rt,"project-sidebar-empty.png");
        click(&mut rt,&format!("chat-row-more-{standalone}"));click(&mut rt,"chat-move-project");capture(&mut rt,"project-move.png");
        click(&mut rt,&format!("choose-project-{}",p1.id));assert_eq!(store.local_project_context(&standalone).unwrap().root.as_deref(),Some(p1.root.as_str()));assert_eq!(rt.state.active.as_deref(),Some(main.as_str()));
        click(&mut rt,&format!("project-settings-{}",p1.id));capture(&mut rt,"project-settings.png");
        click(&mut rt,"project-open-folder");let requests=rt.take_path_requests();assert_eq!(requests.len(),1);assert_eq!(requests[0].path,crate::project_context::canonical_directory(&one).unwrap());
        rt.update(|s,_|{s.projects.title.replace_text("NeuroMita renamed");s.projects.path.replace_text(three.to_string_lossy().into_owned());});settle(&mut rt);click(&mut rt,"project-save");
        let edited=store.local_projects().unwrap().into_iter().find(|p|p.id==p1.id).unwrap();assert_eq!(edited.title,"NeuroMita renamed");assert_eq!(store.local_project_context(&standalone).unwrap().root.as_deref(),Some(edited.root.as_str()));
        assert!(store.local_managed_host_access(&standalone).unwrap().profile_id.is_none());
        click(&mut rt,&format!("chat-row-more-{standalone}"));click(&mut rt,"chat-move-project");click(&mut rt,"move-chat-unassigned");assert!(store.local_project_context(&standalone).unwrap().root.is_none());
        click(&mut rt,&format!("chat-row-more-{standalone}"));click(&mut rt,"chat-move-project");click(&mut rt,&format!("choose-project-{}",p1.id));assert_eq!(store.local_project_context(&standalone).unwrap().root.as_deref(),Some(edited.root.as_str()));
        let before_chats=store.agents().unwrap().len();
        click(&mut rt,&format!("chat-project-compose-{}",p2.root));assert_eq!(rt.state.active_draft().unwrap().project.as_deref(),Some(p2.id.as_str()));
        assert_eq!(store.agents().unwrap().len(),before_chats);
        click(&mut rt,"pool-new-chat");let chat=rt.state.active.clone().unwrap();assert!(rt.state.active_draft().unwrap().project.is_none());
        assert_eq!(store.agents().unwrap().len(),before_chats);assert!(!visible(&rt,&format!("agent-{chat}")));assert_ne!(chat,main);assert_ne!(chat,standalone);assert!(rt.state.pool_ui.modal.is_none());assert!(visible(&rt,"new-chat-centered-composer"));
        let frame=rect(&rt,"composer-frame");assert!(frame[1]>200.&&frame[1]+frame[3]<600.,"composer not centered: {frame:?}");
        capture(&mut rt,"project-new-chat-wide.png");
        click(&mut rt,"composer-access");click(&mut rt,"draft-access-picker");click(&mut rt,"draft-access-restricted");
        click(&mut rt,"managed-timeout-picker");click(&mut rt,"managed-timeout-7200");
        assert_eq!(rt.state.active_draft().unwrap().timeout,Some(7200));capture(&mut rt,"project-draft-access.png");
        rt.key(rune::KeyEvent::from(rune::Key::Escape));settle(&mut rt);
        click(&mut rt,"composer-project");assert!(visible(&rt,"choose-no-project"));assert!(!visible(&rt,"project-path-input"));
        capture(&mut rt,"project-choose.png");click(&mut rt,&format!("choose-project-{}",p2.id));assert_eq!(rt.state.active_draft().unwrap().project.as_deref(),Some(p2.id.as_str()));
        click(&mut rt,"composer-project");click(&mut rt,"choose-no-project");assert!(rt.state.active_draft().unwrap().project.is_none());
        click(&mut rt,"composer-project");click(&mut rt,&format!("choose-project-{}",p2.id));
        // Switch to the connected actual recipient, then send through the UI.
        click(&mut rt,"pool-pick");click(&mut rt,"picker-slot-1");
        capture(&mut rt,"project-new-chat-selected-wide.png");
        rt.set_viewport((430.,740.),1.);settle(&mut rt);capture(&mut rt,"project-new-chat-narrow.png");
        click(&mut rt,"pool-mobile-chats");capture(&mut rt,"project-sidebar-narrow.png");
        click(&mut rt,&format!("project-settings-{}",p2.id));capture(&mut rt,"project-settings-narrow.png");
        let popup=rect(&rt,"project-name-input");assert!(popup[0]>=0.&&popup[0]+popup[2]<=430.5);
        let path=rect(&rt,"project-path-input");let browse=rect(&rt,"project-browse");assert!(path[0]+path[2]<=browse[0]+0.5&&browse[0]+browse[2]<=430.5&&path[3]<42.,"path field overflows the browse control: {path:?} {browse:?}");rt.key(rune::KeyEvent::from(rune::Key::Escape));settle(&mut rt);assert!(rt.state.projects.form.is_none());
        if rt.state.pool_ui.chat_list{click(&mut rt,"close-narrow-chats");}

        let controls=["attach-files","composer-access","composer-signing","pool-pick","composer-microphone","send-message"].map(|key|rect(&rt,key));
        for pair in controls.windows(2){assert!(pair[0][0]+pair[0][2]<=pair[1][0]+0.5,"composer order/overlap: {pair:?}");}
        rt.update(|s,_|s.speech.set_test_root(parent.join("speech")));click(&mut rt,"composer-microphone");click(&mut rt,"speech-open-settings");assert!(visible(&rt,"speech-install"));click(&mut rt,"settings-back");assert_eq!(store.agents().unwrap().len(),before_chats);
        let attachment=parent.join("draft-attachment.txt");std::fs::write(&attachment,"draft attachment fixture").unwrap();
        rt.update(|s,_|{s.draft.replace_text("Synthetic first question");s.attach_artifact_files(&[attachment.clone()]);});
        for _ in 0..100 {rt.update(|s,_|{s.poll_artifact_import();});if !rt.state.artifacts.importing(&chat){break;}std::thread::sleep(std::time::Duration::from_millis(5));}
        assert_eq!(rt.state.artifacts.draft(&chat).len(),1);
        rt.update(|s,_|{s.select(main.clone());s.select(chat.clone());});settle(&mut rt);
        assert_eq!(rt.state.draft.text,"Synthetic first question");assert_eq!(rt.state.artifacts.draft(&chat).len(),1);
        assert_eq!(store.agents().unwrap().len(),before_chats);
        click(&mut rt,"send-message");
        assert!(rt.state.active_draft().is_none(),"send failed: {}",rt.state.error);assert_eq!(store.agents().unwrap().len(),before_chats+1);assert_eq!(store.history(&chat).unwrap().len(),1);assert_eq!(store.local_managed_host_access(&chat).unwrap().max_shell_timeout_seconds,7200);assert!(!visible(&rt,"new-chat-centered-composer"));assert!(rect(&rt,"composer-frame")[1]>500.);
        assert_eq!(store.chat_recipient_selections().unwrap().get(&chat).map(String::as_str),Some(worker.as_str()));
        let assignment=store.pool_snapshot().unwrap().slots.into_iter().find(|r|r.run_id==credentials.run_id).unwrap().assignment_id.unwrap();
        let messages=store.managed_inbox(&credentials.run_id,&credentials.runtime_token,&assignment).unwrap();assert!(messages[0].chat_title_suggestion.is_some());
        store.ack_managed_message(&credentials.run_id,&credentials.runtime_token,&assignment,messages[0].id).unwrap();
        store.managed_set_chat_title(&credentials.run_id,&credentials.runtime_token,&assignment,"native-title-fixture","Обзор проекта").unwrap();
        rt.update(|s,_|{s.refresh();});settle(&mut rt);assert!(rt.elements().iter().any(|e|!e.exiting&&e.text.as_deref()==Some("Обзор проекта")));
        assert!(!visible(&rt,"composer-project"));
        capture(&mut rt,"project-existing-chat-narrow.png");rt.set_viewport((1200.,760.),1.);settle(&mut rt);capture(&mut rt,"project-sidebar-existing.png");
        // The two project rows (ordered alphabetically after rename) have the
        // same dense row pitch as standalone chats when collapsed.
        click(&mut rt,&format!("chat-project-{}",p2.root));
        assert!(!visible(&rt,&format!("agent-{chat}")));
        let top=rect(&rt,&format!("chat-project-row-{}",p2.root));
        let next=rect(&rt,&format!("chat-project-row-{}",edited.root));
        assert!((next[1]-(top[1]+top[3])).abs()<=2.,"collapsed project gap: {top:?} {next:?}");
        let dots=rect(&rt,&format!("project-settings-{}",p2.id));let compose=rect(&rt,&format!("chat-project-compose-{}",p2.root));
        assert!(dots[0]+dots[2]<=compose[0]+0.5);
        capture(&mut rt,"project-sidebar-folded.png");
        click(&mut rt,&format!("chat-project-{}",p2.root));
        assert!(visible(&rt,&format!("agent-{chat}")));
        let child=rect(&rt,&format!("agent-{chat}"));
        let next=rect(&rt,&format!("chat-project-row-{}",edited.root));
        assert!((5. ..=12.).contains(&(next[1]-child[1]-child[3])),"expanded child gap: {child:?} {next:?}");

        drop(rt);drop(store);let reopened=Store::open_with_desktop(&db,true).unwrap();assert_eq!(reopened.local_projects().unwrap().len(),2);
        assert_eq!(reopened.local_project_context(&chat).unwrap().root.as_deref(),Some(p2.root.as_str()));assert!(reopened.history(&chat).unwrap()[0].text.starts_with("Synthetic first question"));assert_eq!(reopened.list_chat_artifacts(&chat).unwrap().len(),1);
    }
}
