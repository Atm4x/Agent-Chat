//! Explicitly navigated global app settings page for the local Codex adapter.
use super::{El, INK, MUTED, PANEL, State, c, col, i18n::tr, l, row};
use super::{agent_pool::{Form, btn}, icons::Icon};
use crate::codex_mcp::{self, Action, Detail, Report, Status};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub(super) struct Pane {
    pub enabled: bool,
    pub report: Report,
    job: Option<Receiver<Report>>,
    #[cfg(test)]
    pub fixture: Option<fn(Action, bool) -> Report>,
}
impl Default for Pane {
    fn default() -> Self {
        Self {
            enabled: false,
            report: Report::new(Status::Unknown,Detail::None),
            job: None,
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
            Ok(_)=>self.job=Some(recv),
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
}

pub(super) fn entry() -> El {
    row().key("app-settings-codex-mcp").w_full().min_w(0.).min_h(34.)
        .px(9.).py(5.).gap(7.).items_center().radius(7.)
        .fill(c(PANEL)).hover(c(super::HOVER)).role("button").focusable(true).label("Codex MCP")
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
        Status::Unknown => ("Not checked", MUTED),
        Status::NotConnected => ("Not connected", MUTED),
        Status::UpgradeAvailable => ("Agent Chat tools update available", "#edb876"),
        Status::Configured => ("Configured in Codex", "#b6d480"),
        Status::Conflict => ("Conflicting Codex entry", "#edb876"),
        Status::CliUnavailable => ("Supported Codex CLI unavailable", "#edb876"),
        Status::CheckFailed => ("Could not check Codex settings", "#edb876"),
    }
}
fn detail_text(detail: Detail) -> Option<&'static str> {
    match detail {
        Detail::None => None,
        Detail::Connected => Some("Saved. Restart MCP in Codex to apply it to an open client."),
        Detail::Disconnected => Some("Removed from Codex settings. Restart MCP in Codex to unload it from an open client."),
        Detail::ToolsVerified|Detail::ToolsUnverified => None,
        Detail::WrongEndpoint => Some("This Agent Chat instance does not use port 8765."),
        Detail::WriteRejected => Some("Codex did not confirm the change. Check again before retrying; another configuration edit may have intervened."),
    }
}

fn tool_count()->El{
    l(format!("{} {}",tr("Agent Chat tools on local loopback:"),codex_mcp::TOOLS.len()),11.5,450.,MUTED)
        .wrap().min_w(0.).key("codex-mcp-tool-count")
}
fn verification_note(detail:Detail)->El{
    let line=match detail{
        Detail::ToolsVerified=>format!("{} {}. {}",tr("Agent Chat tools confirmed by Codex:"),
            codex_mcp::TOOLS.len(),tr("No model was started.")),
        Detail::ToolsUnverified=>tr("The entry is saved, but Codex did not verify the current Agent Chat tool list and schemas. Start the updated Agent Chat on port 8765 and reload MCP in Codex.").into(),
        other=>detail_text(other).map(tr).unwrap_or_default().into(),
    };
    l(line,11.5,450.,MUTED).wrap().min_w(0.).key("codex-mcp-result")
}
pub(super) fn body(s: &State) -> El {
    let p=&s.codex_mcp;
    let (status,tint)=if !p.enabled {("Unavailable in demo mode",MUTED)}
        else if p.job.is_some() {("Checking Codex…",MUTED)} else {status_text(p.report.status)};
    let mut body=col().key("codex-mcp-settings-page").w_full().min_w(0.).gap(10.)
        .child(row().items_center().gap(7.).min_w(0.)
            .child(col().size(7.,7.).radius(3.5).fill(c(tint)))
            .child(l(tr(status),13.,650.,tint).key("codex-mcp-status").min_w(0.).wrap()))
        .child(l(codex_mcp::ENDPOINT,11.5,550.,INK).key("codex-mcp-endpoint").min_w(0.).wrap_anywhere().selectable(true))
        .child(tool_count())
        .child(note("Restore and Reset need the exact private code from the owner."))
        .child(note("Configure saves no credentials and starts no model."));
    if !p.enabled {return body;}
    if p.job.is_none() {
        if p.report.detail!=Detail::None {body=body.child(verification_note(p.report.detail));}
        match p.report.status {
            Status::Conflict=>body=body.child(note("Another agent_chat entry already exists. Agent Chat will not replace or remove it.")),
            Status::CliUnavailable|Status::CheckFailed=>body=body.child(note(
                "For manual setup, first check Codex’s MCP settings; only add agent_chat if that name is free."
            )),
            _=>{},
        }
        if s.endpoint!=codex_mcp::ENDPOINT && p.report.status==Status::NotConnected {
            body=body.child(note("This Agent Chat instance does not use port 8765."));
        }
    }
    let busy=p.job.is_some();
    let mut actions=row().gap(7.).min_w(0.);
    match p.report.status {
        Status::NotConnected | Status::UpgradeAvailable if s.endpoint==codex_mcp::ENDPOINT => {
            actions=actions.child(btn("Configure",true).key("codex-mcp-connect").disabled(busy)
                .on_press(|s:&mut State|s.run_codex_mcp(Action::Connect)));
        }
        Status::Configured => {
            actions=actions.child(btn("Disconnect",false).key("codex-mcp-disconnect").disabled(busy)
                .on_press(|s:&mut State|s.run_codex_mcp(Action::Disconnect)));
        }
        _=>{},
    }
    body=body.child(actions.child(btn("Verify",false).key("codex-mcp-verify").disabled(busy)
        .on_press(|s:&mut State|s.run_codex_mcp(Action::Verify))));
    let footer=row().gap(7.).min_w(0.)
        .child(btn("Codex setup guide",false).key("codex-mcp-docs")
            .on_press(|_:&mut State,tx:&mut rune::Tx|{let _=tx.open_url(codex_mcp::DOCS);}));
    if matches!(p.report.status,Status::CliUnavailable|Status::CheckFailed) && p.job.is_none() {
        body.child(footer.child(btn("Copy TOML",false).key("codex-mcp-copy-toml")
            .on_press(|_:&mut State,tx:&mut rune::Tx|tx.copy(codex_mcp::manual_toml()))))
    } else {body.child(footer)}
}
