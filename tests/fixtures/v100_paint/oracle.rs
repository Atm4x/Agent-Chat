#![allow(dead_code)]
use rustc_hash::FxHashMap as HashMap;
use std::{hint::black_box,time::Instant};
mod test_alloc;
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
struct NodeId(u64);
const NONE:u32=u32::MAX;
#[derive(Clone,Copy)]
struct ModelNode { id:NodeId, parent:Option<usize>, pad:[u64;61] }
include!("helpers.rs");

fn next(s:&mut u64)->u64 { *s^=*s<<13; *s^=*s>>7; *s^=*s<<17; *s }
fn tree(s:&mut u64,n:usize,arbitrary:bool)->Vec<ModelNode> {
    let mut nodes=Vec::with_capacity(n);let mut open=Vec::new();
    for i in 0..n {
        let r=next(s);
        let parent=if i==0 {None} else if arbitrary {if r%9==0 {None}else{Some((r as usize)%i)}} else {
            let keep=(r as usize)% (open.len()+1); open.truncate(keep);open.last().copied()
        };
        let id=NodeId((next(s)%((n+1)*3) as u64).wrapping_mul(0x100001));
        nodes.push(ModelNode{id,parent,pad:[r;61]});open.push(i);
    }
    nodes
}
fn records(nodes:&[ModelNode])->Vec<PaintRec> {
    nodes.iter().enumerate().map(|(i,n)|PaintRec{id:n.id,epoch:i as u32,up:n.parent.map_or(0,|p|(i-p) as u32),own:i as u64*7,..Default::default()}).collect()
}
fn clean(nodes:&[ModelNode], prev:&[PaintRec], old:impl Fn(usize)->u32, parent:impl Fn(usize)->Option<usize>, salts:&[u64])->Vec<bool> {
    let mut v=vec![false;nodes.len()];
    for i in 0..nodes.len() {
        let o=old(i);let p=parent(i);let salt=salts[i];
        v[i]=salt%7!=0 && o!=NONE && salt%11!=0 && {
            let r=&prev[o as usize];let up=p.map_or(0,|p|(i-p)as u32);
            r.epoch==i as u32 && r.up==up && r.own==i as u64*7 && p.is_none_or(|p|old(p)!=NONE && old(p)+up==o)
        };
    }
    for i in (1..nodes.len()).rev(){if !v[i] && let Some(p)=parent(i){v[p]=false;}}
    v
}
fn oracle(){
    let mut rng=0xfedcb98712345678;let mut k=OldScratch::default();let mut top=PaintTopology::default();let mut pos=PreviousPositions::default();let mut stack=vec![];let mut prev:Vec<PaintRec>=Vec::new();let mut cert=None;let mut generation=0;let mut nodes=vec![];let mut checked=0;let mut identity=0;let mut cold=0;let mut malformed=0;let mut same=0;let mut builds=0;let mut reads=0;
    for frame in 0..3600 {
        if frame%5==0 || frame%37==0 {
            let n=(next(&mut rng)%512) as usize;
            if frame%10==0 && !nodes.is_empty(){let n=nodes.len();nodes=tree(&mut rng,n,frame%3==0);}else{nodes=tree(&mut rng,n,frame%3==0);}
            generation+=1;builds+=1;
        } else {same+=1;}
        if frame%23==0 {top.stamp=None;top.rows.clear();pos.identity=false;pos.indexed.clear();pos.by_id.clear();}
        if frame%17==0 {prev.clear();cert=None;cold+=1;}
        if frame%31==0 && !prev.is_empty(){let len=prev.len();prev[(next(&mut rng)as usize)%len].id=NodeId(u64::MAX);cert=None;malformed+=1;}
        k.prev.clone_from(&prev);
        k.recs=records(&nodes);let mut now=k.recs.clone();
        if frame%29==0 && !now.is_empty(){let i=(next(&mut rng)as usize)%now.len();now[i].id=NodeId(u64::MAX);k.recs[i].id=NodeId(u64::MAX);}
        k.prepare(&nodes);top.prepare(generation,nodes.len(),&mut stack,|i|{reads+=1;(nodes[i].id,nodes[i].parent)});
        pos.prepare(&top,&prev,cert);identity+=usize::from(pos.identity);
        assert!(stack.is_empty());
        for i in 0..nodes.len(){assert_eq!(k.old[i],pos.at(i),"position {frame}/{i}");assert_eq!(k.end[i]as usize,top.end(i),"end {frame}/{i}");assert_eq!(nodes[i].parent,top.rows[i].parent());checked+=1;}
        let salts=(0..nodes.len()).map(|_|next(&mut rng)).collect::<Vec<_>>();
        assert_eq!(clean(&nodes,&prev,|i|k.old[i],|i|nodes[i].parent,&salts),clean(&nodes,&prev,|i|pos.at(i),|i|top.rows[i].parent(),&salts));
        k.finish(&nodes);let current=top.finish(&mut now);
        assert_eq!(now.iter().map(|r|r.end).collect::<Vec<_>>(),k.recs.iter().map(|r|r.end).collect::<Vec<_>>());
        assert_eq!(current.is_some(),nodes.iter().zip(&now).all(|(n,r)|n.id==r.id));
        // Completed records are transferred; an off paint or aborted paint never gets a cert.
        if frame%19==0 {prev.clear();cert=None;} else if frame%41==0 {prev=vec![PaintRec::default();nodes.len()];cert=None;} else {prev=now;cert=current;}
    }
    println!("oracle PASS: 3600 paints, {checked} rows, {builds} generation changes, {same} unchanged, {identity} identity preparations, {cold} explicit empty buffers, {malformed} corrupted previous slices, {reads} source topology reads (debug assertions may read on hits)");
}

fn fixture(n:usize,variants:usize)->Vec<Vec<ModelNode>> {
    let mut s=0x123456789ab;let mut result=vec![];
    let mut nodes=tree(&mut s,n,false);
    for (i,node) in nodes.iter_mut().enumerate(){node.id=NodeId(i as u64);}
    for k in 0..variants {
        let mut v=nodes.clone();
        if k!=0 {for (i,node) in v.iter_mut().enumerate(){node.id=NodeId(((i+k*31)%n)as u64);}}
        result.push(v);
    }
    result
}
fn bench(f:&[Vec<ModelNode>],stride:usize,optimized:bool,iterations:usize)->(f64,test_alloc::Stats) {
    let n=f[0].len();let mut old=OldScratch::default();let mut top=PaintTopology::default();let mut pos=PreviousPositions::default();let mut stack=vec![];let mut recs=vec![PaintRec::default();n];let mut prev=vec![PaintRec::default();n];let mut cert=None;
    old.recs.resize(n,PaintRec::default());old.prev.resize(n,PaintRec::default());
    let begin=Instant::now();let stats=test_alloc::measure(||{
        for frame in 0..iterations {
            let generation=frame/stride;let v=&f[generation%f.len()];
            // Same record creation in both arms. Excludes real painting, own/dynamic checks and GPU.
            if optimized {
                top.prepare(generation as u64,n,&mut stack,|i|(v[i].id,v[i].parent));pos.prepare(&top,&prev,cert);
                for i in 0..n{recs[i].id=v[i].id;black_box(pos.at(i));black_box(top.end(i));}
                cert=top.finish(&mut recs);std::mem::swap(&mut recs,&mut prev);black_box(&prev);
            } else {
                old.prepare(v);for i in 0..n{old.recs[i].id=v[i].id;black_box(old.old[i]);black_box(old.end[i]);}
                old.finish(v);std::mem::swap(&mut old.recs,&mut old.prev);black_box(&old.prev);
            }
        }
    });(begin.elapsed().as_secs_f64()*1000.0,stats)
}
fn benchmarks(){
    let f=fixture(2048,16);
    println!("model node={} bytes, PaintRec={} bytes, compact row={} bytes",size_of::<ModelNode>(),size_of::<PaintRec>(),size_of::<TopologyRow>());
    for (label,stride) in [("stable",usize::MAX),("mixed-8",8),("every-generation",1)] {
        for b in [false,true,true,false] {let (ms,stats)=bench(&f,stride,b,400);println!("{label},{}: {ms:.4} ms allocations={} reallocations={} requested={} retained={} peak={}",if b{"candidate"}else{"baseline"},stats.allocations,stats.reallocations,stats.requested,stats.live_delta,stats.peak_delta);}
    }
}
fn main(){oracle();if std::env::args().any(|a|a=="--bench"){benchmarks();}}
