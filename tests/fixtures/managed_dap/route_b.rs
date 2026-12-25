#[derive(Clone,Copy)] struct View { selected:u32, revision:u32, pending:bool }
#[inline(never)]
fn commit(v:View, id:u32, generation:u32, valid:bool)->bool {
    let selected=v.selected; let revision=v.revision; let pending=v.pending;
    let accept=valid && pending && id==selected && generation==revision;
    std::hint::black_box(accept);
    accept
}
fn select(mut v:View,id:u32)->View{ v.selected=id; v.revision+=1;v.pending=true;v }
fn run(revision:u32,old:bool)->bool{
    let before=View{selected:5,revision,pending:false};
    let after=select(before,9);
    let generation=if old {before.revision} else {before.revision};
    commit(after,9,generation,true)
}
fn main(){println!("committed={}",run(28,false));}
#[test] fn current_result_commits(){assert!(run(28,false));}
#[test] fn stale_result_rejected(){assert!(!run(28,true));}
