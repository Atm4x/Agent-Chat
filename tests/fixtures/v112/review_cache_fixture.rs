// Real ReviewCache and ReviewJobs above; only persistence and Rune-owned handles are replaced.
use super::{DiffState, DiffMode, PreparedModeLayout, PreparedFiles, FileDiff, valid, next};
use std::{cell::RefCell,rc::Rc,sync::Arc,time::{Duration,Instant}};
use crate::review_jobs::{Completion,ReviewJobs};
type DiffFile = FileDiff;
const SNAPSHOT_MAX_LINES:usize=200_000;
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
struct Scope {message:i64,block:usize}
struct NativeReview {view:Rc<RefCell<DiffState>>,source_rows:usize}
struct PreparedReview {files:PreparedFiles,mode:DiffMode,source_rows:usize}
impl PreparedReview {
    fn new(file:DiffFile,split:bool)->Result<Self,String> {
        let source_rows=file.hunks.iter().map(|h|h.lines.len()+1).sum();
        let mode=review_mode(split);
        Ok(Self{files:PreparedFiles::new(vec![file],mode,true),mode,source_rows})
    }
}
impl NativeReview {
    fn adopt(p:PreparedReview)->Self {
        let mut s=DiffState{files:Arc::new(p.files.files),ui:p.files.ui,gaps:p.files.gaps,mode:p.mode,embedded_hunks:true,..Default::default()};
        s.install_rows(p.files.layout);
        Self{view:Rc::new(RefCell::new(s)),source_rows:p.source_rows}
    }
}
fn wait(cache:&mut ReviewCache) {
    let deadline=Instant::now()+Duration::from_secs(5);
    while !cache.poll(){assert!(Instant::now()<deadline);std::thread::sleep(Duration::from_millis(1));}
}
pub(super) fn run() {
    let mut seed=0x341928ba_u64;
    let store=crate::store::Store(Arc::new(vec![valid(&mut seed,1),valid(&mut seed,2)]));
    let scope=Scope{message:7,block:0};
    let mut cache=ReviewCache::default();
    let key="root-diff-0";
    assert!(cache.open_stored(store.clone(),"fixture",0,scope,key,false).unwrap().is_none());
    assert!(cache.open_stored(store.clone(),"fixture",1,scope,"root-diff-1",true).unwrap().is_none());
    wait(&mut cache);
    let review=cache.get(scope,key).unwrap();
    assert_eq!(review.view.borrow().mode,DiffMode::Unified);
    assert!(cache.get(scope,"root-diff-1").is_none());
    assert!(cache.open_stored(store.clone(),"fixture",1,scope,"root-diff-1",true).unwrap().is_none());
    wait(&mut cache);
    assert_eq!(cache.get(scope,"root-diff-1").unwrap().view.borrow().mode,DiffMode::Split);
    assert!(Rc::ptr_eq(&review,&cache.open_stored(store.clone(),"fixture",0,scope,key,true).unwrap().unwrap()));
    assert_eq!(review.view.borrow().mode,DiffMode::Unified);
    cache.select_mode(scope,"root",DiffMode::Unified);
    wait(&mut cache);
    assert_eq!(review.view.borrow().mode,DiffMode::Unified);
    cache.open_stored(store.clone(),"fixture",0,scope,key,true).unwrap();
    {
        let mut view=review.view.borrow_mut();
        view.ui[0].folded_hunks[0]=true;
        view.rebuild();
    }
    wait(&mut cache);
    assert_eq!(review.view.borrow().mode,DiffMode::Unified);
    cache.open_stored(store.clone(),"fixture",0,scope,key,true).unwrap();
    wait(&mut cache);
    assert_eq!(review.view.borrow().mode,DiffMode::Split);
    assert!(review.view.borrow().ui[0].folded_hunks[0]);
    cache.open_stored(store.clone(),"fixture",0,scope,key,false).unwrap();
    cache.close(scope,key);
    wait(&mut cache);
    assert!(cache.get(scope,key).is_none());
    assert!(Rc::ptr_eq(&review,&cache.open_stored(store.clone(),"fixture",0,scope,key,true).unwrap().unwrap()));
    assert!(!cache.jobs.busy());
    assert_eq!(review.view.borrow().mode,DiffMode::Split);
    let failed = ReviewRequest {key:(scope,key.to_owned()),mode:DiffMode::Unified,relayout:true};
    assert!(cache.jobs.start(failed,||Err("mode fixture failure".into())).unwrap());
    wait(&mut cache);
    assert_eq!(cache.mode_error(scope,key,DiffMode::Unified),Some("mode fixture failure"));
    assert!(cache.open_stored(store.clone(),"fixture",0,scope,key,false).unwrap().is_some());
    assert!(!cache.jobs.busy());
    assert_eq!(review.view.borrow().mode,DiffMode::Split);
    cache.select_mode(scope,"other-root",DiffMode::Unified);
    assert!(cache.mode_error(scope,key,DiffMode::Unified).is_some());
    cache.select_mode(scope,"root",DiffMode::Unified);
    assert!(cache.mode_error(scope,key,DiffMode::Unified).is_none());
    cache.open_stored(store.clone(),"fixture",0,scope,key,false).unwrap();
    cache.select_mode(scope,"other-root",DiffMode::Split);
    wait(&mut cache);
    assert_eq!(review.view.borrow().mode,DiffMode::Unified);
    cache.open_stored(store.clone(),"fixture",0,scope,key,true).unwrap();
    wait(&mut cache);
    assert_eq!(review.view.borrow().mode,DiffMode::Split);
    assert!(cache.open_stored(store.clone(),"fixture",2,scope,"missing",false).unwrap().is_none());
    wait(&mut cache);
    assert_eq!(cache.open_stored(store.clone(),"fixture",2,scope,"missing",false).err().as_deref(),Some("missing fixture"));
    cache.open_stored(store.clone(),"fixture",0,scope,key,false).unwrap();
    cache.retain(&std::collections::HashSet::new());
    wait(&mut cache);
    assert!(cache.open.is_empty()&&cache.closed.is_empty()&&cache.errors.is_empty()&&cache.mode_errors.is_empty());
    assert_eq!(review.view.borrow().mode,DiffMode::Split);
    println!("actual cache/worker lifecycle (isolated persistence and UI handles): PASS");
    random_lifecycle();
}

fn random_lifecycle() {
    let mut seed=0x9123fedd01_u64;
    let store=crate::store::Store(Arc::new((0..4).map(|i|valid(&mut seed,i)).collect()));
    let scope=Scope{message:7,block:0};
    let keys=(0..4).map(|i|format!("stress-diff-{i}")).collect::<Vec<_>>();
    let mut cache=ReviewCache::default();
    let mut opened=[false;4];
    let mut mode=DiffMode::Unified;
    let render=|cache:&mut ReviewCache,opened:&[bool;4],mode:DiffMode| {
        for (i,key) in keys.iter().enumerate() {
            if opened[i] {cache.open_stored(store.clone(),"fixture",i,scope,key,mode==DiffMode::Split).unwrap();}
        }
    };
    let settle_one=|cache:&mut ReviewCache,opened:&[bool;4],mode:DiffMode| {
        if !cache.jobs.busy(){return;}
        let before=keys.iter().map(|k|cache.get(scope,k).map(|e|{let old=e.view.borrow().mode;(e,old)})).collect::<Vec<_>>();
        wait(cache);
        for (i,key) in keys.iter().enumerate() {
            let after=cache.get(scope,key);
            if !opened[i] {assert!(after.is_none());}
            if let (Some((old,old_mode)),Some(new))=(&before[i],after) {
                if Rc::ptr_eq(old,&new) && new.view.borrow().mode!=*old_mode {
                    assert_eq!(new.view.borrow().mode,mode,"stale requested mode published");
                }
            }
        }
    };
    for _ in 0..1024 {
        let i=next(&mut seed)%4;
        match next(&mut seed)%5 {
            0 => {opened[i]=!opened[i];if !opened[i]{cache.close(scope,&keys[i]);}},
            1 => {mode=if mode==DiffMode::Split{DiffMode::Unified}else{DiffMode::Split};cache.select_mode(scope,"stress",mode);},
            2 => {if let Some(entry)=cache.get(scope,&keys[i]) {let mut v=entry.view.borrow_mut();let folded=&mut v.ui[0].folded_hunks[0];*folded=!*folded;v.rebuild();}},
            3 => {settle_one(&mut cache,&opened,mode);},
            _ => {cache.select_mode(scope,"unrelated",mode);},
        }
        render(&mut cache,&opened,mode);
        if next(&mut seed)%3==0 {settle_one(&mut cache,&opened,mode);}
    }
    for _ in 0..12 {
        render(&mut cache,&opened,mode);
        settle_one(&mut cache,&opened,mode);
    }
    assert!(!cache.jobs.busy());
    for (i,key) in keys.iter().enumerate() {
        if opened[i] {assert_eq!(cache.get(scope,key).unwrap().view.borrow().mode,mode);}
        else {assert!(cache.get(scope,key).is_none());}
    }
    assert!(cache.errors.is_empty()&&cache.mode_errors.is_empty());
    cache.reset(scope);
    assert!(cache.open.is_empty()&&cache.closed.is_empty());
    println!("1024 randomized cache/render/toggle/fold/close transitions: PASS");
}
