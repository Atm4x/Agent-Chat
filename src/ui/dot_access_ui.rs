//! Scope preview for the existing Codex Configure action only.
use super::{c, l, tr, INK, MUTED};
use rune::{El, TextStyle, col};
use serde_json::Value;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Candidate {
    pub request_id:String,
    pub fingerprint:String,
}

pub(super) fn candidate(list:&[Value])->Option<Candidate> {
    let [request]=list else{return None;};
    let expires=request.get("expires_at")?.as_u64()?;
    if expires<=crate::approval::now(){return None;}
    Some(Candidate{
        request_id:request.get("request_id")?.as_str()?.into(),
        fingerprint:request.get("fingerprint")?.as_str()?.into(),
    })
}

pub(super) fn preview(list:&[Value])->Option<El> {
    if list.is_empty(){return None;}
    let section=col().key("codex-mcp-dot-preview").w_full().min_w(0.).gap(5.)
        .child(l(tr("Dot requests access to Agent Chat"),12.5,650.,INK).wrap());
    let [request]=list else{
        return Some(section.child(l(tr("Multiple Dot requests are pending. Configure will not approve an ambiguous request."),11.5,500.,MUTED).wrap()));
    };
    let fingerprint=request.get("fingerprint")?.as_str()?;
    let section=section
        .child(l(tr("Dot public-key fingerprint (SHA-256)"),11.,600.,MUTED).wrap())
        .child(rune::text(fingerprint).font(TextStyle::new(12.,500.).mono()).color(c(INK))
            .w_full().min_w(0.).wrap_anywhere().selectable(true).key("dot-access-fingerprint"));
    Some(section
        .child(l(tr("Configure grants the verified Dot app-wide Agent Chat administration. This does not grant OS or platform permissions."),11.5,500.,INK).wrap().key("dot-access-capabilities"))
        .child(l(tr("This key stays trusted until revoked. Only Dot can renew its one-hour access."),11.5,500.,MUTED).wrap())
        .child(l(tr("Only configure a Dot whose fingerprint matches the one it sent you privately."),11.5,650.,INK).wrap().key("dot-access-compare")))
}
