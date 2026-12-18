//! Scope preview for the existing Codex Configure action only.
use super::{State, c, l, tr, INK, MUTED};
use rune::{El, TextStyle, col};
use serde_json::Value;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Candidate {
    pub request_id:String,
    pub fingerprint:String,
    pub chat_id:String,
    pub workspace:Option<String>,
}

fn chat(s:&State)->Option<&crate::store::Agent> {
    let chat=s.active.as_deref()?;
    s.agents.iter().find(|a|a.id==chat&&a.managed&&!a.archived&&!s.is_leader_chat(chat))
}

pub(super) fn candidate(s:&State,list:&[Value])->Option<Candidate> {
    let [request]=list else{return None;};
    let expires=request.get("expires_at")?.as_u64()?;
    if expires<=crate::approval::now(){return None;}
    let chat=chat(s)?;
    Some(Candidate{
        request_id:request.get("request_id")?.as_str()?.into(),
        fingerprint:request.get("fingerprint")?.as_str()?.into(),
        chat_id:chat.id.clone(),
        workspace:chat.project_root.clone(),
    })
}

pub(super) fn preview(s:&State,list:&[Value])->Option<El> {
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
    let Some(c)=candidate(s,list) else{
        return Some(section.child(l(tr("Select a regular Agent Chat conversation to approve."),11.5,600.,MUTED).wrap()));
    };
    let name=chat(s)?.name.as_str();
    Some(section
        .child(l(format!("{} {name}",tr("Selected chat:")),12.,650.,INK).wrap_anywhere().key("dot-access-chat"))
        .child(l(match c.workspace.or_else(||s.store.local_managed_workspace_root(&c.chat_id).ok().flatten()).or_else(||s.store.local_shared_workspace().ok().flatten()){
            Some(root)=>format!("{} {root}",tr("Workspace:")),
            None=>tr("No workspace is available in this chat.").to_owned(),
        },11.5,500.,MUTED).wrap_anywhere().key("dot-access-workspace"))
        .child(l(tr("Configure grants the verified Dot app-wide Agent Chat administration. This does not grant OS or platform permissions."),11.5,500.,INK).wrap().key("dot-access-capabilities"))
        .child(l(tr("This key stays trusted until revoked. Only Dot can renew its one-hour access."),11.5,500.,MUTED).wrap())
        .child(l(tr("Dot instructions can use already enabled workspace capabilities. Configure does not enable shell access or grant host permissions."),11.5,500.,MUTED).wrap())
        .child(l(tr("Configure will approve this Dot as an Agent Chat administrator. Click only if the fingerprint exactly matches the one from your intended Dot in your private conversation."),11.5,650.,INK).wrap().key("dot-access-compare")))
}

pub(super) fn existing_admin_upgrade(s:&State)->Option<(String,String,String)>{
    let chat=chat(s)?;
    let grants=s.store.desktop_dot_access_grants(&chat.id).ok()?;
    let [grant]=grants.as_slice() else{return None;};
    if grant["app_admin"]==true{return None;}
    Some((grant["grant_id"].as_str()?.to_owned(),chat.id.clone(),grant["fingerprint"].as_str()?.to_owned()))
}
