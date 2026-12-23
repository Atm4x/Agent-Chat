//! Explicitly navigated global app settings page for the local Codex adapter.
use crate::ui::action_style::{ChromeControl,HoverSkin};
use super::{El, INK, MUTED, PANEL, State, c, col, i18n::tr, l, row};
use super::{action_style::text_button as btn, agent_pool::Form, icons::Icon};
use crate::codex_mcp::{self, Action, Detail, Report, Status};
use std::{sync::mpsc::{self, Receiver, TryRecvError},time::{Duration,Instant}};

pub(super) struct Pane {
    pub enabled: bool,
    pub report: Report,
    job: Option<Receiver<Report>>,
    job_action:Option<Action>,
    retry_sync:Option<(Instant,u8)>,
    #[cfg(test)]
    pub fixture: Option<fn(Action, bool) -> Report>,
}
impl Default for Pane {
    fn default() -> Self {
        Self {
            enabled: false,
            report: Report::new(Status::Unknown,Detail::None),
            job: None,job_action:None,retry_sync:None,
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

    fn configure_codex_mcp(&mut self) {
        if self.endpoint!=codex_mcp::ENDPOINT||!self.codex_mcp.enabled{return;}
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
        if !self.codex_mcp.poll(){return self.advance_codex_sync();}
        let action=self.codex_mcp.job_action.take();
        if matches!(self.codex_mcp.report.detail,Detail::Connected|Detail::Disconnected){
            self.store.clear_codex_mcp_observation();
        }
        if self.codex_mcp.report.detail==Detail::Disconnected {
            self.codex_mcp.retry_sync=None;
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
    if s.endpoint==codex_mcp::ENDPOINT&&matches!(p.report.status,Status::NotConnected|Status::UpgradeAvailable|Status::CheckFailed) {
        actions=actions.child(btn("Configure",true).key("codex-mcp-connect").press_on_return()
            .disabled(busy).on_press(|s:&mut State|s.configure_codex_mcp()));
    }
    if p.report.status==Status::Configured {
        actions=actions.child(btn("Disconnect",false).key("codex-mcp-disconnect").disabled(busy)
            .on_press(|s:&mut State|{
                s.codex_mcp.retry_sync=None;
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

    #[test]
    fn configure_starts_unsigned_codex_sync_and_stops_on_conflict() {
        use std::sync::atomic::{AtomicU8,Ordering};
        static ATTEMPTS:AtomicU8=AtomicU8::new(0);
        let store=crate::store::Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let mut state=State::new(store,codex_mcp::ENDPOINT.into());
        state.open_pool_form(Form::CodexMcp);
        state.codex_mcp.enabled=true;
        state.codex_mcp.report=Report::new(Status::NotConnected,Detail::None);
        state.codex_mcp.fixture=Some(|action,_|{
            assert_eq!(action,Action::Connect);
            if ATTEMPTS.fetch_add(1,Ordering::SeqCst)==0 { Report::new(Status::CheckFailed,Detail::ReadUnconfirmed) }
            else { Report::new(Status::Conflict,Detail::None) }
        });
        state.configure_codex_mcp();
        let deadline=Instant::now()+Duration::from_secs(3);
        while Instant::now()<deadline&&state.codex_mcp.report.status!=Status::Conflict{
            state.poll_codex_mcp();
            if let Some((_,left))=state.codex_mcp.retry_sync {
                state.codex_mcp.retry_sync=Some((Instant::now(),left));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(Instant::now()<deadline,"sync must complete");
        assert_eq!(state.codex_mcp.report.status,Status::Conflict);
        assert!(state.codex_mcp.retry_sync.is_none(),"a conflict never retries a write");
        assert_eq!(ATTEMPTS.load(Ordering::SeqCst),2);
    }

    #[test]
    fn settings_page_has_no_dot_grant_controls_or_copy() {
        let store=crate::store::Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let mut state=State::new(store,codex_mcp::ENDPOINT.into());
        state.open_pool_form(Form::CodexMcp);
        state.codex_mcp.enabled=true;
        state.codex_mcp.report=Report::new(Status::NotConnected,Detail::None);
        let mut rt=rune::Runtime::new(state,|s:&State,_:&mut rune::Cx<State>|body(s),(545.,680.),rune::Env::new(true,1.));
        for _ in 0..15{rt.frame(0.016);}
        assert!(rt.find("codex-mcp-connect").is_some());
        assert!(rt.find("dot-access-approve").is_none());
        assert!(rt.find("dot-access-fingerprint").is_none());
        assert!(rt.elements().iter().all(|e|e.text.as_deref().is_none_or(|t|!t.to_ascii_lowercase().contains("dot administrator"))));
    }
}
