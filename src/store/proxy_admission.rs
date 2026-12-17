//! Bounded admission for the local executor, not a model/RPC quota.
use std::{collections::HashMap, path::Path};

pub(super) const MAX_QUEUED_ALL:i64=2048;
pub(super) const MAX_QUEUED_CHAT:i64=64;
pub(super) const MAX_EFFECTS:usize=24;

pub(super) fn read_capacity()->usize {
    std::thread::available_parallelism().map_or(8,usize::from).clamp(8,32)
}

#[derive(Clone,Debug)]
pub(super) enum Effect {
    // Nothing claims to infer the effects of command text or external tools.
    Exclusive,
    // Explicit owner opt-in to shell + shell overlap, not a sandbox.
    ParallelShell,
    Workspace(String),
}
fn path_prefix(prefix:&Path,path:&Path)->bool{
    #[cfg(windows)]
    {
        let mut path=path.components();
        return prefix.components().all(|part|path.next().is_some_and(|p|
            part.as_os_str().to_string_lossy().to_lowercase()==p.as_os_str().to_string_lossy().to_lowercase()));
    }
    #[cfg(not(windows))]
    path.starts_with(prefix)
}
impl Effect {
    fn conflicts(&self,other:&Self)->bool {
        match(self,other){
            (Self::ParallelShell,Self::ParallelShell)=>false,
            (Self::Workspace(a),Self::Workspace(b))=>{
                let(a,b)=(Path::new(a),Path::new(b));
                path_prefix(a,b)||path_prefix(b,a)
            }
            _=>true,
        }
    }
}

pub(super) struct EffectAdmissions {
    active:Vec<Effect>,
    earlier:Vec<Effect>,
}
impl EffectAdmissions {
    pub(super) fn new(active:Vec<Effect>)->Self {Self{active,earlier:Vec::new()}}

    pub(super) fn reserve(&mut self,candidate:Effect)->Result<(),&'static str>{
        let reason=if self.earlier.iter().any(|e|e.conflicts(&candidate)){
            "earlier_conflicting_operation"
        }else if self.active.iter().any(|e|e.conflicts(&candidate)){
            "conflicting_operation_active"
        }else if self.active.len()>=MAX_EFFECTS {
            "local_effect_capacity"
        }else{
            self.active.push(candidate);return Ok(());
        };
        // More recent conflicting work must not starve an older ticket.
        // Truly independent work needn't wait behind it.
        self.earlier.push(candidate);
        Err(reason)
    }
}

pub(super) fn fair_read_index<'a>(
    pending:impl IntoIterator<Item=(usize,&'a str,i64)>, active:&HashMap<String,usize>,
)->Option<usize>{
    pending.into_iter().min_by_key(|(_,chat,id)|(active.get(*chat).copied().unwrap_or(0),*id))
        .map(|(index,_,_)|index)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn fair_reads_loan_every_spare_permit_and_prioritize_underrepresented_chats() {
        let mut active=HashMap::from([("busy".to_owned(),12)]);
        assert_eq!(fair_read_index([(0,"busy",1)],&active),Some(0),"no fixed per-chat concurrency limit");
        assert_eq!(fair_read_index([(0,"busy",1),(1,"new",42)],&active),Some(1));
        active.insert("new".to_owned(),0);
        assert_eq!(fair_read_index([(0,"busy",1),(2,"third",43),(1,"new",42)],&active),Some(1));
    }
    #[test]
    fn conflicting_older_effect_is_not_starved_but_disjoint_patch_can_proceed() {
        let mut policy=EffectAdmissions::new(vec![Effect::Workspace("/fixture/a".into())]);
        assert_eq!(policy.reserve(Effect::Workspace("/fixture/a/nested".into())),Err("conflicting_operation_active"));
        assert_eq!(policy.reserve(Effect::Workspace("/fixture/a/nested/sub".into())),Err("earlier_conflicting_operation"));
        assert!(policy.reserve(Effect::Workspace("/fixture/b".into())).is_ok());
        assert!(policy.reserve(Effect::ParallelShell).is_err(),"an unsandboxed shell conflicts with typed effects");
        let mut policy=EffectAdmissions::new(vec![]);
        for _ in 0..MAX_EFFECTS {assert!(policy.reserve(Effect::ParallelShell).is_ok());}
        assert_eq!(policy.reserve(Effect::ParallelShell),Err("local_effect_capacity"));
    }
}
