//! Bounded admission for the local executor, not a model/RPC quota.
use std::{collections::HashMap, path::Path};

pub(super) const MAX_QUEUED_CONTEXT:i64=64;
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
    // Managed shell scheduling uses the enrolled workspace, not a sandbox.
    Shell { root:String, parallel:bool },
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
pub(super) fn roots_overlap(a:&str,b:&str)->bool {
    let(a,b)=(Path::new(a),Path::new(b));
    // Unclassified/relative roots must never be treated as independent.
    !a.is_absolute()||!b.is_absolute()||path_prefix(a,b)||path_prefix(b,a)
}
impl Effect {
    fn root(&self)->Option<&str>{match self{Self::Workspace(root)|Self::Shell{root,..}=>Some(root),_=>None}}
    fn shares_capacity(&self,other:&Self)->bool {
        match (self.root(),other.root()){(Some(a),Some(b))=>roots_overlap(a,b),_=>true}
    }
    fn conflicts(&self,other:&Self)->bool {
        match(self,other){
            (Self::ParallelShell,Self::ParallelShell)=>false,
            (Self::Shell{parallel:true,..},Self::Shell{parallel:true,..})=>false,
            _=>self.shares_capacity(other),
        }
    }
}

/// Every Worker run (slot execution context) has independent permits; scope only coordinates effects.
pub(super) struct EffectAdmissions {
    active:Vec<(String,Effect)>,
    earlier:Vec<Effect>,
}
impl EffectAdmissions {
    pub(super) fn new(active:Vec<(String,Effect)>)->Self {Self{active,earlier:Vec::new()}}

    pub(super) fn reserve(&mut self,context:&str,candidate:Effect)->Result<(),&'static str>{
        let reason=if self.earlier.iter().any(|e|e.conflicts(&candidate)){
            "earlier_conflicting_operation"
        }else if self.active.iter().any(|(_,e)|e.conflicts(&candidate)){
            "conflicting_operation_active"
        }else if self.active.iter().filter(|(owner,_)|owner==context).count()>=MAX_EFFECTS {
            "local_effect_capacity"
        }else{
            self.active.push((context.into(),candidate));return Ok(());
        };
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
    #[cfg(windows)] const ROOT:&str="C:/fixture";
    #[cfg(not(windows))] const ROOT:&str="/fixture";
    #[test]
    fn fair_reads_loan_every_spare_permit_and_prioritize_underrepresented_chats() {
        let mut active=HashMap::from([("busy".to_owned(),12)]);
        assert_eq!(fair_read_index([(0,"busy",1)],&active),Some(0),"selection alone does not impose capacity; admission filters by context");
        assert_eq!(fair_read_index([(0,"busy",1),(1,"new",42)],&active),Some(1));
        active.insert("new".to_owned(),0);
        assert_eq!(fair_read_index([(0,"busy",1),(2,"third",43),(1,"new",42)],&active),Some(1));
    }
    #[test]
    fn independent_worker_contexts_have_bidirectional_capacity_even_on_same_root(){
        let a=format!("{ROOT}/a");let b=format!("{ROOT}/b");
        for (one,two) in [("chat-a","chat-b"),("chat-b","chat-a")] {
            let shell=|root:&str,parallel|Effect::Shell{root:root.into(),parallel};
            let mut effects=EffectAdmissions::new(vec![]);
            for _ in 0..MAX_EFFECTS {assert!(effects.reserve(one,shell(&a,true)).is_ok());}
            assert_eq!(effects.reserve(one,shell(&a,true)),Err("local_effect_capacity"));
            // Explicit existing shell-only opt-in demonstrates per-chat permits
            // even with exactly the same project. Default shell still conflicts.
            assert!(effects.reserve(two,shell(&a,true)).is_ok());
            assert_eq!(effects.reserve(two,shell(&a,false)),Err("earlier_conflicting_operation"));
            assert!(effects.reserve(two,shell(&b,false)).is_ok());
            assert!(effects.reserve(two,Effect::Workspace(format!("{a}/nested"))).is_err());
            let cap=read_capacity();let active=HashMap::from([(one.to_owned(),cap),(two.to_owned(),0)]);
            assert_eq!(fair_read_index([(0,one,1),(1,two,2)].into_iter().filter(|(_,chat,_)|active.get(*chat).copied().unwrap_or(0)<cap),&active),Some(1));
        }
    }

    #[test]
    fn conflicting_older_effect_is_not_starved_but_disjoint_patch_can_proceed() {
        let mut policy=EffectAdmissions::new(vec![("a".into(),Effect::Workspace(format!("{ROOT}/a")))]);
        assert_eq!(policy.reserve("a",Effect::Workspace(format!("{ROOT}/a/nested"))),Err("conflicting_operation_active"));
        assert_eq!(policy.reserve("a",Effect::Workspace(format!("{ROOT}/a/nested/sub"))),Err("earlier_conflicting_operation"));
        assert!(policy.reserve("a",Effect::Workspace(format!("{ROOT}/b"))).is_ok());
        assert!(policy.reserve("a",Effect::ParallelShell).is_err(),"an unsandboxed shell conflicts with typed effects");
        let mut policy=EffectAdmissions::new(vec![]);
        for _ in 0..MAX_EFFECTS {assert!(policy.reserve("a",Effect::ParallelShell).is_ok());}
        assert_eq!(policy.reserve("a",Effect::ParallelShell),Err("local_effect_capacity"));
    }
}
