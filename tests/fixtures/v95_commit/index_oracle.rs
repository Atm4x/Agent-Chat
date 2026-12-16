#![allow(dead_code)]
use std::hint::black_box;
use std::time::Instant;
use rustc_hash::FxHashMap as HashMap;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct NodeId(u64);
#[derive(Clone)]
struct Node { id: NodeId, payload: [u8; 504] }
mod runtime {
    use super::{HashMap, Node, NodeId, black_box, Instant};
    pub mod node_index { include!("index.rs"); }
    use node_index::PreviousIndex;
    mod baseline { use super::*; include!("old_finder.rs"); }
    mod optimized { use super::*; include!("new_finder.rs"); }
    pub(super) mod rest { pub fn shrink_clear<T>(v: &mut Vec<T>, _: usize) { v.clear(); } }
    fn nodes(ids: impl IntoIterator<Item=u64>) -> Vec<Node> {
        ids.into_iter().map(|id| Node { id: NodeId(id), payload: [0; 504] }).collect()
    }
    fn random(seed: &mut u64) -> u64 { *seed ^= *seed<<13; *seed ^= *seed>>7; *seed ^= *seed<<17; *seed }
    pub fn oracle() {
        let mut seed=0x9cdb22541a65f01b;
        let mut previous=PreviousIndex::default();
        let mut checks=0;
        for n in [0,1,2,7,32,63,64,65,257,1024,2048] {
            for k in 0..50 {
                let mut ids: Vec<_>=(0..n as u64).map(|id|match k%4 {
                    0=>id+1, 1=>id*4096+1, 2=>random(&mut seed), _=>id/2+1,
                }).collect();
                for i in (1..ids.len()).rev(){let j=(random(&mut seed) as usize)%(i+1);ids.swap(i,j);}
                let old=nodes(ids.iter().copied());
                previous.begin();
                let mut a=[baseline::Finder::default(),baseline::Finder::default(),baseline::Finder::default(),baseline::Finder::default()];
                let mut b=[optimized::Finder::default(),optimized::Finder::default(),optimized::Finder::default(),optimized::Finder::default()];
                for i in 0..1024 {
                    let cursor=i%4;
                    if i%17==0 {let at=(random(&mut seed) as usize)%(n+2);a[cursor].advance(at);b[cursor].advance(at);}
                    let id=NodeId(if n!=0 && i%5!=0 {ids[(random(&mut seed) as usize)%n]} else {random(&mut seed)});
                    assert_eq!(a[cursor].find(&old,id),b[cursor].find(&old,id,&mut previous),"n={n} k={k} i={i}");
                    checks+=1;
                }
                if k%10==0 {previous.rest();}
            }
        }
        println!("PASS exact lookup oracle: {checks} interleaved checks across 550 commits (including reset, duplicates, sparse ids, cursor advances, empty trees)");
    }
    fn queries(old:&[Node],mode:&str,passes:usize)->Vec<Vec<NodeId>> {
        let ids:Vec<_>=old.iter().map(|n|n.id).collect();
        (0..passes).map(|pass| {
            let mut q=ids.clone();
            match mode {
                "ordered"=>{},
                "append"=>q.extend([NodeId(u64::MAX-1),NodeId(u64::MAX)]),
                "reorder"|"sparse"=>{let len=q.len();q.rotate_left((pass+1)*len/5);q.insert(len/3,NodeId(u64::MAX));},
                _=>unreachable!(),
            }
            q
        }).collect()
    }
    pub fn profile() {
        const N:usize=2048;const FRAMES:usize=300;
        for mode in ["ordered","append","reorder","sparse"] {
            let old=nodes((0..N as u64).map(|id|if mode=="sparse"{id*4096+1}else{id+1}));
            let mut cold=PreviousIndex::default();
            cold.begin();let cold_stats=crate::test_alloc::measure(||{black_box(cold.lookup(&old,old[N-1].id));});
            let release_stats=crate::test_alloc::measure(||cold.rest());
            assert_eq!(cold_stats.live_delta,-release_stats.live_delta);
            println!("{mode} cold index: {cold_stats:?} released={release_stats:?}");
            for passes in [1,4] {
            let q=queries(&old,mode,passes);
            let run_old=||{let mut sum=0;for _ in 0..FRAMES {for queries in &q {let mut f=baseline::Finder::default();for &id in queries {sum^=black_box(f.find(black_box(&old),black_box(id))).unwrap_or(usize::MAX);}}}black_box(sum);};
            let mut prev=PreviousIndex::default();
            // Warm the reusable backing index on the exact same fixture, not a different tree.
            prev.begin();let _=prev.lookup(&old,old[N-1].id);
            let mut run_new=||{let mut sum=0;for _ in 0..FRAMES {prev.begin();for queries in &q {let mut f=optimized::Finder::default();for &id in queries {sum^=black_box(f.find(black_box(&old),black_box(id),&mut prev)).unwrap_or(usize::MAX);}}}black_box(sum);};
            let a=crate::test_alloc::measure(run_old);let b=crate::test_alloc::measure(&mut run_new);
            let start=Instant::now();run_old();let ta=start.elapsed().as_secs_f64()*1000.;
            let start=Instant::now();run_new();let tb=start.elapsed().as_secs_f64()*1000.;
            let start=Instant::now();run_new();let tc=start.elapsed().as_secs_f64()*1000.;
            let start=Instant::now();run_old();let td=start.elapsed().as_secs_f64()*1000.;
            println!("{mode} n={N} passes={passes} frames={FRAMES}: old={a:?} new={b:?} old_ms={ta:.3},{td:.3} new_ms={tb:.3},{tc:.3}");
            }
        }
    }
}
mod test_alloc { include!("test_alloc.rs"); }
fn main(){runtime::oracle();runtime::profile();}
