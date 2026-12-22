//! Explicitly navigated global app settings page for the local Codex adapter.
use crate::ui::action_style::{ChromeControl,HoverSkin};
use super::{El, INK, MUTED, PANEL, State, c, col, i18n::tr, l, row};
use super::{action_style::text_button as btn, agent_pool::Form, controller_access_ui::{self,Candidate}, icons::Icon};
use crate::codex_mcp::{self, Action, Detail, Report, Status};
use std::{sync::mpsc::{self, Receiver, TryRecvError},time::{Duration,Instant}};

pub(super) struct Pane {
    pub enabled: bool,
    pub report: Report,
    job: Option<Receiver<Report>>,
    dot_pending:Vec<serde_json::Value>,
    job_action:Option<Action>,
    retry_sync:Option<(Instant,u8)>,
    dot_admin:Option<(String,bool)>,
    #[cfg(test)]
    pub fixture: Option<fn(Action, bool) -> Report>,
}
impl Default for Pane {
    fn default() -> Self {
        Self {
            enabled: false,
            report: Report::new(Status::Unknown,Detail::None),
            job: None,
            dot_pending:Vec::new(),job_action:None,retry_sync:None,dot_admin:None,
            #[cfg(test)]
            fixture: None,
        }
    }
}
impl Pane {
    fn start(&mut self, action: Action, current_endpoint: bool) {
        if !self.enabled || self.job.is_some() {return;}
        let (send,recv)=mpsc::sync_channel(1);
        #[cfg(test)]
        let Some(job) = self.fixture else { return; }; // Unit tests never access a real Codex home.
        #[cfg(not(test))]
        let job = codex_mcp::run;
        match std::thread::Builder::new().name("codex-mcp-settings".into()).spawn(move || {
            let _=send.send(job(action,current_endpoint));
        }) {
            Ok(_)=>{self.job=Some(recv);self.job_action=Some(action);},
            Err(_)=>self.report=Report::new(Status::CheckFailed,Detail::None),
        }
    }
    pub(super) fn poll(&mut self) -> bool {
        let Some(job)=self.job.as_ref() else {return false;};
        self.report=match job.try_recv() {
            Ok(report)=>report,
            Err(TryRecvError::Empty)=>return false,
            Err(TryRecvError::Disconnected)=>Report::new(Status::CheckFailed,Detail::None),
        };
        self.job=None;
        true
    }
}
impl State {
    fn run_codex_mcp(&mut self, action: Action) {
        self.codex_mcp.start(action,self.endpoint==codex_mcp::ENDPOINT);
    }

    fn refresh_configure_dot(&mut self)->bool {
        let pending=self.store.desktop_controller_access_pending().unwrap_or_default();
        let admin=self.store.desktop_controller_admin_state().unwrap_or_default();
        let changed=pending!=self.codex_mcp.dot_pending||admin!=self.codex_mcp.dot_admin;
        self.codex_mcp.dot_pending=pending;
        self.codex_mcp.dot_admin=admin;
        changed
    }

    fn configure_codex_mcp(&mut self, shown:Option<Candidate>, existing:Option<(String,String)>) {
        if self.endpoint!=codex_mcp::ENDPOINT||!self.codex_mcp.enabled{return;}
        let actual=match self.store.desktop_controller_access_pending(){Ok(p)=>p,Err(e)=>{self.error=e;return;}};
        if !actual.is_empty() && (shown.is_none()||shown!=controller_access_ui::candidate(&actual))
            || actual.is_empty()&&shown.is_some() {
            self.codex_mcp.dot_pending=actual;
            self.error=tr("The Dot access request changed. Check the fingerprint before configuring.").into();
            return;
        }
        // Consent is for the exact displayed proof in the local ledger.
        // Connector synchronization has its own independent safe CAS.
        if let Some(shown)=shown {
            match self.store.desktop_controller_configure_app_admin(&shown.request_id,&shown.fingerprint) {
                Ok(_)=>{self.error.clear();self.refresh_configure_dot();},
                Err(e)=>{self.error=tr(&e).into();self.refresh_configure_dot();return;},
            }
        }
        if let Some((id,fingerprint))=existing {
            if let Err(e)=self.store.desktop_controller_promote_existing_app_admin(&id,&fingerprint){
                self.error=tr(&e).into();self.refresh_configure_dot();return;
            }
            self.refresh_configure_dot();
        }
        self.codex_mcp.retry_sync=Some((Instant::now(),3));
        self.advance_codex_sync();
    }

    fn advance_codex_sync(&mut self)->bool{
        if self.codex_mcp.job.is_some(){return false;}
        let Some((at,left))=self.codex_mcp.retry_sync else{return false;};
        if Instant::now()<at{return false;}
        self.codex_mcp.retry_sync=(left>1).then(||(Instant::now()+Duration::from_secs(2),left-1));
        self.run_codex_mcp(Action::Connect);
        true
    }

    pub(super) fn poll_codex_mcp(&mut self)->bool {
        let visible=matches!(self.pool_ui.modal,Some(Form::CodexMcp));
        let changed=visible&&self.refresh_configure_dot();
        if !self.codex_mcp.poll(){return self.advance_codex_sync()||changed;}
        let action=self.codex_mcp.job_action.take();
        if matches!(self.codex_mcp.report.detail,Detail::Connected|Detail::Disconnected){
            self.store.clear_codex_mcp_observation();
        }
        if self.codex_mcp.report.detail==Detail::Disconnected {
            self.codex_mcp.retry_sync=None;
            self.codex_mcp.dot_admin=None;
            self.refresh_configure_dot();
        }
        if action==Some(Action::Connect)&&self.codex_mcp.report!=Report::new(Status::CheckFailed,Detail::ReadUnconfirmed) {
            // An uncertain write/explicit conflict always stops automatic writes.
            self.codex_mcp.retry_sync=None;
        }
        self.advance_codex_sync();
        true
    }

}

pub(super) fn entry() -> El {
    row().key("app-settings-codex-mcp").w_full().min_w(0.).min_h(34.)
        .px(9.).py(5.).gap(7.).items_center().radius(7.)
        .fill(c(PANEL)).chrome_hover(HoverSkin::Row).chrome_button().focusable(true).label("Codex MCP")
        .child(Icon::Plug.draw(15.,MUTED))
        .child(l("Codex MCP",12.,570.,INK).grow(1.).truncate().min_w(0.))
        .child(Icon::Go.draw(14.,MUTED))
        .on_press(|s: &mut State| {
            s.open_pool_form(Form::CodexMcp);
            s.refresh_configure_dot();
            s.run_codex_mcp(Action::Inspect);
        })
}
fn note(source: &str) -> El { l(tr(source),11.5,450.,MUTED).wrap().min_w(0.) }

fn status_text(status: Status) -> (&'static str,&'static str) {
    match status {
        Status::Unknown => ("Codex settings not checked", MUTED),
        Status::NotConnected => ("Agent Chat is not configured in Codex", MUTED),
        Status::UpgradeAvailable => ("Agent Chat Codex configuration update available", "#edb876"),
        Status::Configured => ("Agent Chat entry saved in Codex config", "#b6d480"),
        Status::Conflict => ("Conflicting Codex entry", "#edb876"),
        Status::CheckFailed => ("Could not check Codex settings", "#edb876"),
    }
}
fn detail_text(detail: Detail) -> Option<&'static str> {
    match detail {
        Detail::None => None,
        Detail::Connected => Some("Reload MCP in an already open Codex session to apply the updated settings."),
        Detail::Disconnected => Some("Removed from Codex settings. Restart MCP in Codex to unload it from an open client."),
        Detail::ToolsUnverified => None,
        Detail::WrongEndpoint => Some("This Agent Chat instance does not use port 8765."),
        Detail::ReadUnconfirmed => Some("Could not read the Codex config file. Check CODEX_HOME and file permissions. Nothing was written."),
        Detail::WriteRejected => Some("Could not safely update the Codex config file. Check file permissions or concurrent edits, then Verify."),
    }
}

fn tool_count()->El{
    l(format!("127.0.0.1:8765 · {} {}",codex_mcp::TOOLS.len(),tr("MCP tools")),11.5,450.,MUTED)
        .wrap().min_w(0.).key("codex-mcp-tool-count")
}
pub(super) fn body(s: &State) -> El {
    let p=&s.codex_mcp;
    let (status,tint)=if !p.enabled {("Unavailable in demo mode",MUTED)}
        else if p.job.is_some() {("Checking Codex…",MUTED)} else {status_text(p.report.status)};
    let mut body=col().key("codex-mcp-settings-page").w_full().min_w(0.).gap(10.)
        .child(row().items_center().gap(7.).min_w(0.)
            .child(col().size(7.,7.).radius(3.5).fill(c(tint)))
            .child(l(tr(status),13.,650.,tint).key("codex-mcp-status").min_w(0.).wrap()))
        .child(tool_count());
    if p.report.status==Status::Configured {
        let line=if s.store.codex_mcp_initialized_this_instance(){
            "MCP handshake seen. Codex tool loading is unverified."
        }else{"No Codex MCP handshake observed."};
        body=body.child(note(line).key("codex-mcp-handshake"));
    }
    if !p.enabled {return body;}
    body=body.children(controller_access_ui::preview(&p.dot_pending))
        .children(match &p.dot_admin {
            Some((_,true))=>Some(note("Dot administrator access is active.").key("codex-mcp-dot-confirmed")),
            Some((_,false))=>Some(note("Dot administrator key is registered. Access has expired; Dot can renew it.").key("codex-mcp-dot-expired")),
            None if p.dot_pending.is_empty()=>Some(note("No Dot administrator is registered.").key("codex-mcp-dot-unconfigured")),
            None=>None,
        });
    if p.job.is_none() {
        if let Some(detail)=detail_text(p.report.detail){body=body.child(note(detail).key("codex-mcp-result"));}
        match p.report.status {
            Status::Conflict=>body=body.child(note("The Codex config has a conflicting Agent Chat entry, unsupported TOML, or a redirected file. It was left unchanged.")),
            Status::CheckFailed if p.retry_sync.is_some()=>body=body.child(note("Retrying the Codex settings check without another approval.")),
            _=>{},
        }
        if s.endpoint!=codex_mcp::ENDPOINT && p.report.status==Status::NotConnected {
            body=body.child(note("This Agent Chat instance does not use port 8765."));
        }
    }
    let busy=p.job.is_some();
    let mut actions=row().gap(7.).min_w(0.);
    let candidate=controller_access_ui::candidate(&p.dot_pending);
    let existing=if p.dot_pending.is_empty(){s.store.desktop_controller_admin_candidate().ok().flatten()}else{None};
    if let Some((_,fingerprint))=existing.as_ref(){
        body=body.child(note(&format!("{} {}",tr("Configure grants this verified Dot app-wide Agent Chat administration:"),fingerprint)));
    }
    if s.endpoint==codex_mcp::ENDPOINT&&(matches!(p.report.status,Status::NotConnected|Status::UpgradeAvailable)
        ||!p.dot_pending.is_empty() || existing.is_some() || matches!(p.report.status,Status::CheckFailed)&&p.dot_admin.is_some()) {
        let button=btn("Configure",true).key("codex-mcp-connect").press_on_return()
            .disabled(candidate.is_none()&&(busy||!p.dot_pending.is_empty()));
        let button=if candidate.is_some(){button.label(tr("Configure approves the displayed Dot fingerprint for Agent Chat administration.")).help(tr("Configure approves the displayed Dot fingerprint for Agent Chat administration."))}else{button};
        actions=actions.child(button.on_press(move|s:&mut State|s.configure_codex_mcp(candidate.clone(),existing.clone())));
    }
    if p.dot_pending.is_empty()&&(p.report.status==Status::Configured||p.dot_admin.is_some()) {
        actions=actions.child(btn("Disconnect",false).key("codex-mcp-disconnect").disabled(busy)
            .on_press(|s:&mut State|{
                s.codex_mcp.retry_sync=None;
                if let Err(e)=s.store.desktop_controller_access_revoke_all(){s.error=tr(&e).into();return;}
                s.refresh_configure_dot();
                s.run_codex_mcp(Action::Disconnect);
            }));
    }
    body=body.child(actions.child(btn("Verify",false).key("codex-mcp-verify").disabled(busy)
        .on_press(|s:&mut State|s.run_codex_mcp(Action::Verify))));
    let footer=row().gap(7.).min_w(0.)
        .child(btn("Codex setup guide",false).key("codex-mcp-docs")
            .on_press(|_:&mut State,tx:&mut rune::Tx|{let _=tx.open_url(codex_mcp::DOCS);}));
    body.child(footer)
}


#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair,KeyPair};

    fn request(store:&crate::store::Store)->String {
        let der=Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap();
        let key=Ed25519KeyPair::from_pkcs8(der.as_ref()).unwrap();
        let challenge=store.request_controller_key_challenge(&crate::approval::b64(key.public_key().as_ref())).unwrap();
        let bytes=crate::approval::decode(challenge["challenge_payload"].as_str().unwrap()).unwrap();
        let id=challenge["request_id"].as_str().unwrap().to_owned();
        store.submit_controller_key_proof(&id,&crate::approval::b64(key.sign(&bytes).as_ref())).unwrap();
        id
    }

    #[test]
    fn native_configure_approves_exact_displayed_app_admin() {
        let store=crate::store::Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let chat=store.create_pool_chat("Synthetic selected chat",true).unwrap();
        let other=store.create_pool_chat("Other synthetic chat",false).unwrap();
        let id=request(&store);
        let mut state=State::new(store.clone(),codex_mcp::ENDPOINT.into());
        state.active=None;
        state.open_pool_form(Form::CodexMcp);
        state.codex_mcp.enabled=true;
        state.codex_mcp.report=Report::new(Status::NotConnected,Detail::None);
        state.codex_mcp.fixture=Some(|action,_|{
            assert_eq!(action,Action::Connect);
            Report::new(Status::Configured,Detail::Connected)
        });
        state.refresh_configure_dot();
        let fingerprint=controller_access_ui::candidate(&state.codex_mcp.dot_pending).unwrap().fingerprint;
        let mut rt=rune::Runtime::new(state,|s:&State,_:&mut rune::Cx<State>|{
            let _lang=super::super::i18n::enter(s.language);
            body(s)
        },(760.,680.),rune::Env::new(true,1.));
        for _ in 0..15{rt.frame(0.016);}
        let el=rt.elements();
        assert!(el.iter().any(|e|e.key.as_deref()==Some("dot-access-fingerprint")&&e.text.as_deref()==Some(fingerprint.as_str())));
        assert!(rt.find("dot-access-chat").is_none());
        assert!(rt.find("dot-access-workspace").is_none());
        assert!(rt.find("dot-access-approve").is_none(),"no second approval control");
        assert_eq!(rt.state.codex_mcp.dot_pending[0]["request_id"],id);
        assert!(store.desktop_controller_access_grants(&chat).unwrap().is_empty(),"opening settings grants nothing");
        let [x,y,w,h]=el.iter().find(|e|e.key.as_deref()==Some("codex-mcp-connect")).unwrap().rect;
        rt.pointer_down(x+w/2.,y+h/2.);
        rt.pointer_up(x+w/2.,y+h/2.);
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(2);
        while std::time::Instant::now()<deadline&&store.desktop_controller_access_grants(&chat).unwrap().is_empty(){
            rt.update(|s,_|{s.poll_codex_mcp();});
            rt.frame(0.016);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let grants=store.desktop_controller_access_grants(&chat).unwrap();
        assert_eq!(grants.len(),1);
        assert_eq!(grants[0]["fingerprint"],fingerprint);
        assert_eq!(grants[0]["app_admin"],true);
        assert_eq!(store.desktop_controller_access_grants(&other).unwrap()[0]["grant_id"],grants[0]["grant_id"]);
        rt.frame(0.016);
        assert!(rt.find("codex-mcp-dot-confirmed").is_some());
        for selected in [Some(chat.clone()),Some(other.clone()),None] {
            rt.update(|s,_|{if let Some(id)=selected{s.select(id);}else{s.active=None;}s.refresh_configure_dot();});
            for _ in 0..4{rt.frame(0.016);}
            assert!(rt.find("codex-mcp-dot-confirmed").is_some());
        }
        store.fixture_expire_controller_admin().unwrap();
        rt.update(|s,_|{s.refresh_configure_dot();});
        for _ in 0..4{rt.frame(0.016);}
        assert!(rt.find("codex-mcp-dot-expired").is_some());
        assert!(rt.find("codex-mcp-dot-unconfigured").is_none());
        assert!(rt.find("codex-mcp-dot-confirmed").is_none());
        for (locale,expected) in [
            (super::super::i18n::UiLanguage::English,"Dot administrator key is registered. Access has expired; Dot can renew it."),
            (super::super::i18n::UiLanguage::Russian,"Ключ администратора Dot зарегистрирован. Срок доступа истёк; Dot может его продлить."),
        ] {
            rt.update(|s,_|s.language=locale);
            for _ in 0..4{rt.frame(0.016);}
            assert!(rt.elements().iter().any(|e|e.text.as_deref()==Some(expected)));
        }

        let _one=request(&store);
        let _two=request(&store);
        rt.update(|s,_|{s.refresh_configure_dot();});
        for _ in 0..15{rt.frame(0.016);}
        assert!(controller_access_ui::candidate(&rt.state.codex_mcp.dot_pending).is_none());
        assert!(rt.find("dot-access-fingerprint").is_none(),"cannot pick an arbitrary request");
    }
    #[test]
    fn native_configure_read_failure_keeps_button_and_approves_once(){
        use std::sync::atomic::{AtomicU8,Ordering};
        static ATTEMPTS:AtomicU8=AtomicU8::new(0);
        let store=crate::store::Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let chat=store.create_pool_chat("Synthetic selected chat",true).unwrap();
        let id=request(&store);
        let mut state=State::new(store.clone(),codex_mcp::ENDPOINT.into());
        state.select(chat.clone());
        state.open_pool_form(Form::CodexMcp);
        state.codex_mcp.enabled=true;
        state.codex_mcp.report=Report::new(Status::CheckFailed,Detail::ReadUnconfirmed);
        state.codex_mcp.fixture=Some(|action,_|{
            assert_eq!(action,Action::Connect);
            if ATTEMPTS.fetch_add(1,Ordering::SeqCst)==0 { Report::new(Status::CheckFailed,Detail::ReadUnconfirmed) }
            else { Report::new(Status::Conflict,Detail::None) }
        });
        state.refresh_configure_dot();
        assert_eq!(state.codex_mcp.dot_pending[0]["request_id"],id);
        let original=controller_access_ui::candidate(&state.codex_mcp.dot_pending).unwrap();
        let mut rt=rune::Runtime::new(state,|s:&State,_:&mut rune::Cx<State>|body(s),(545.,680.),rune::Env::new(true,1.));
        for _ in 0..15{rt.frame(0.016);}
        let el=rt.elements();
        assert!(rt.find("codex-mcp-copy-toml").is_none());
        let [x,y,w,h]=el.iter().find(|e|e.key.as_deref()==Some("codex-mcp-connect")).unwrap().rect;
        assert!(x>=0.&&x+w<=545.);
        rt.pointer_down(x+w/2.,y+h/2.);
        rt.pointer_up(x+w/2.,y+h/2.);
        for _ in 0..4{rt.frame(0.016);}
        let grants=store.desktop_controller_access_grants(&chat).unwrap();
        assert_eq!(grants.len(),1,"local approval completes before any RPC result");
        assert_eq!(grants[0]["fingerprint"],original.fingerprint);
        rt.update(|s,_|{s.configure_codex_mcp(Some(original.clone()),None);}); // stale click cannot approve again
        let until=Instant::now()+Duration::from_secs(3);
        while Instant::now()<until&&rt.state.codex_mcp.report.status!=Status::Conflict{
            rt.update(|s,_|{
                if let Some((_,left))=s.codex_mcp.retry_sync{s.codex_mcp.retry_sync=Some((Instant::now(),left));}
                s.poll_codex_mcp();
            });
            rt.frame(0.016);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(rt.state.codex_mcp.report.status,Status::Conflict);
        assert!(rt.state.codex_mcp.retry_sync.is_none(),"a conflict never retries a write");
        assert_eq!(ATTEMPTS.load(Ordering::SeqCst),2);
        assert_eq!(store.desktop_controller_access_grants(&chat).unwrap(),grants);
        rt.frame(0.016);
        assert!(rt.find("codex-mcp-dot-confirmed").is_some());
    }

}
