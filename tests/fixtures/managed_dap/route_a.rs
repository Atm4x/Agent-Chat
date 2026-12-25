#[derive(Clone,Copy)] struct Route { active:bool, epoch:u32, cursor:u32 }
#[inline(never)]
fn decide(s:Route, ready:bool, msg_epoch:u32, seq:u32) -> bool {
    let a=s.active; let epoch=s.epoch; let cursor=s.cursor;
    let valid=a && ready && msg_epoch==epoch && seq>cursor;
    std::hint::black_box(valid);
    valid
}
fn finish(mut s:Route) -> Route { s.epoch+=1; s }
fn snapshot(s:Route) -> (u32,u32) { (s.epoch,s.cursor) }
fn run(epoch:u32, cursor:u32, stale:bool)->bool {
    let before=Route{active:true,epoch,cursor};
    let (old_epoch,last)=snapshot(before);
    let after=finish(before);
    let candidate_epoch=if stale {old_epoch} else {old_epoch};
    decide(after,true,candidate_epoch,last+1)
}
fn main(){println!("delivery={}",run(17,34,false));}
#[test] fn new_message_after_finish(){assert!(run(17,34,false));}
#[test] fn old_route_rejected(){assert!(!run(17,34,true));}
