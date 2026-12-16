#![allow(dead_code)]
mod text {
    pub fn common_start(a: &[u8], b: &[u8]) -> usize { a.iter().zip(b).take_while(|(x,y)| x==y).count() }
    pub fn common_end(a: &[u8], b: &[u8]) -> usize { a.iter().rev().zip(b.iter().rev()).take_while(|(x,y)| x==y).count() }
}
mod runtime {
    use std::{rc::Rc, hint::black_box, time::Instant};
    mod commit {
        use super::*;
        mod memo_reuse {
            #[derive(Clone,Copy,Debug)]
            pub struct ReusedSpan { pub new_start:usize, pub old_start:usize, pub len:usize, pub same_path:bool, pub moved:bool }
        }
        use memo_reuse::ReusedSpan;
        #[derive(Clone,Copy,Debug,PartialEq,Eq)] struct NodeId(u64);
        #[derive(Clone,Copy,Debug,PartialEq,Eq)] struct SlotId(usize);
        #[derive(Clone,Debug,PartialEq)] struct Cold { pixel_aspect:Option<f32> }
        #[derive(Clone,Debug,PartialEq)] struct ColdBox(Option<Box<Cold>>);
        impl ColdBox { fn get(&self)->Option<&Cold>{self.0.as_deref()} }
        #[derive(Clone,Debug,PartialEq)] struct Pixels(u32,u32);
        impl Pixels { fn size(&self)->(u32,u32){(self.0,self.1)} }
        mod flatten { include!("ratio.rs"); }
        #[derive(Clone,Debug,PartialEq)] struct Visual { pixels:Option<Pixels> }
        #[derive(Clone,Debug,PartialEq)] struct TextSpec { shape:Option<(u64,u64)>, content:String, paragraph:bool }
        impl TextSpec { fn by_paragraph(&self,_:bool)->bool{self.paragraph} }
        #[derive(Clone,Debug,PartialEq)] enum TextLayout { Paragraphs(Rc<u64>), Single(Rc<u64>) }
        impl TextLayout {fn count(&self)->usize {match self {Self::Paragraphs(r)|Self::Single(r)=>Rc::strong_count(r)}}}
        #[derive(Clone,Debug,PartialEq)] struct Node {
            id:NodeId, taffy:SlotId, path:String, moved_stub:bool, input:Option<()>, cold:ColdBox, vis:Visual,
            text:Option<Box<TextSpec>>, text_layout:Option<TextLayout>, parent:Option<usize>, target:[i32;4], local:[i32;4], inset:[i32;4], scale_track:bool, group_fade:bool,
            elided:Option<()>, run:Option<()>, tabular:Option<()>, _payload:[u8;352],
        }
        impl Node {
            fn is_moved_stub(&self)->bool { self.moved_stub }
            fn clear_run_layout(&mut self){self.run=None}
            fn clear_tabular_layout(&mut self){self.tabular=None}
            // Models the fields of the actual moved_stub relevant to these functions.
            fn stub(&self)->Self{Self{path:String::new(),text:None,text_layout:None,input:None,cold:ColdBox(None),vis:Visual{pixels:None},moved_stub:true,elided:None,run:None,tabular:None,..self.clone()}}
        }
        struct LayoutEngine { mounted:Vec<Option<usize>>, available:Vec<bool> }
        impl LayoutEngine {
            fn can_reuse(&self,key:u64,slot:SlotId)->bool{key as usize==slot.0&&self.available.get(slot.0).copied().unwrap_or(false)}
            fn mounted_node_index(&self,key:u64)->Option<usize>{self.mounted.get(key as usize).copied().flatten()}
        }
        #[derive(Default,Debug,PartialEq)] struct TextSystem { events:Vec<u64> }
        impl TextSystem {fn supersede(&mut self,shape:u64){self.events.push(shape)}}
        include!("before_release.rs"); include!("after_release.rs");
        include!("before_validate.rs"); include!("after_validate.rs");
        include!("edited.rs"); include!("restore.rs");
        struct Rng(u64);
        impl Rng {fn next(&mut self)->u64{self.0^=self.0<<13;self.0^=self.0>>7;self.0^=self.0<<17;self.0}fn pick(&mut self,n:usize)->usize{self.next() as usize%n}fn yes(&mut self,n:usize)->bool{self.pick(n)==0}}
        fn make_node(i:usize, r:&mut Rng)->Node {
            Node{id:NodeId(i as u64),taffy:SlotId(i),path:format!("node/{i}"),moved_stub:false,input:r.yes(13).then_some(()),
                cold:ColdBox(r.yes(8).then(||Box::new(Cold{pixel_aspect:Some(2.0)}))),vis:Visual{pixels:Some(Pixels(4,2))},
                text:r.yes(2).then(||Box::new(TextSpec{shape:Some((0,i as u64)),content:"some text and a long prefix".into(),paragraph:r.yes(2)})),
                text_layout:if r.yes(3){None}else if r.yes(2){Some(TextLayout::Paragraphs(Rc::new(i as u64)))}else{Some(TextLayout::Single(Rc::new(i as u64)))},
                parent:i.checked_sub(1),target:[i as i32,0,10,20],local:[1,2,3,4],inset:[1,1,1,1],scale_track:r.yes(2),group_fade:r.yes(2),elided:Some(()),run:Some(()),tabular:Some(()),_payload:[0;352]}
        }
        fn shuffle<T>(x:&mut [T],r:&mut Rng){for i in (1..x.len()).rev(){x.swap(i,r.pick(i+1))}}
        type Case=(Vec<Node>,Vec<Node>,LayoutEngine,Vec<ReusedSpan>);
        fn make_case(seed:u64,n:usize,mode:usize)->Case {
            let mut r=Rng(seed);let old:Vec<_>=(0..n).map(|i|make_node(i,&mut r)).collect();build_case(old, &mut r, mode)
        }
        fn build_case(mut old:Vec<Node>, r:&mut Rng, mode:usize)->Case {
            let n=old.len();let mut new=Vec::new();let mut spans=Vec::new();let mut mounted=vec![None;n];let mut i=0;
            while i<n {
                if mode!=0&&r.yes(2){
                    let len=(r.pick(17)+1).min(n-i);let moved=mode!=2 && (mode==1||r.yes(2));let same_path=moved||r.yes(2);
                    let new_start=new.len();
                    for k in i..i+len{
                        mounted[k]=Some(new.len());
                        if moved {old[k].input=None;}
                        let mut node=if moved {let stub=old[k].stub();std::mem::replace(&mut old[k],stub)}else{old[k].clone()};
                        if !r.yes(3) {node.text_layout=None;}
                        if !same_path{node.id=NodeId((n+k) as u64);node.path=format!("rebased/{k}");mounted[k]=None;}
                        new.push(node);
                    }
                    spans.push(ReusedSpan{new_start,old_start:i,len,same_path,moved});i+=len;
                }else{
                    if !r.yes(3){
                        mounted[i]=Some(new.len());let mut node=old[i].clone();node.text_layout=None;
                        if let Some(t)=node.text.as_mut(){t.content.push('!');t.shape=Some((1,(n+i) as u64));}
                        if r.yes(7){node.id=NodeId((2*n+i) as u64)}
                        new.push(node);
                    }i+=1;
                }
            }
            if mode==3 {shuffle(&mut spans,r)}
            if n>0&&mode==3{spans.push(ReusedSpan{new_start:0,old_start:n/2,len:0,same_path:false,moved:false});}
            (old,new,LayoutEngine{mounted,available:vec![true;n]},spans)
        }
        fn snapshot(nodes:&[Node])->Vec<Option<usize>>{nodes.iter().map(|n|n.text_layout.as_ref().map(TextLayout::count)).collect()}
        fn check_release(seed:u64,n:usize,mode:usize,retry:bool)->(usize,usize){
            let (mut a,mut an,mut ae,mut ar)=make_case(seed,n,mode);let (mut b,mut bn,mut be,mut br)=make_case(seed,n,mode);
            let mut at=TextSystem::default();let mut bt=TextSystem::default();
            // Exercise exact restoration on moved spans before a retried pass.
            if retry {
                let a_copy=a.clone();let b_copy=b.clone();
                restore_moved_nodes(&mut a,&mut an,&ar,&[]);restore_moved_nodes(&mut b,&mut bn,&br,&[]);
                assert_eq!(a,b);assert_eq!(an,bn);
                for s in ar.iter().filter(|s|s.moved){for k in 0..s.len{let i=s.old_start+k;assert!(!a[i].is_moved_stub());assert_eq!(a[i].target,a_copy[i].target);assert_eq!(b[i].local,b_copy[i].local);assert!(a[i].text_layout.is_none());}}
                drop((a_copy,b_copy,an,bn));
                // Re-flatten the restored old nodes into fresh spans, with a different traversal.
                let retry_mode=(mode+1)%4;
                (a,an,ae,ar)=build_case(a,&mut Rng(seed^0xf21adf),retry_mode);
                (b,bn,be,br)=build_case(b,&mut Rng(seed^0xf21adf),retry_mode);
            }
            release_before(&mut a,&mut an,&ae,&mut at,&ar);release_after(&mut b,&mut bn,&be,&mut bt,&br);
            assert_eq!(a,b);assert_eq!(an,bn);assert_eq!(at,bt);assert_eq!(snapshot(&a),snapshot(&b));assert_eq!(snapshot(&an),snapshot(&bn));
            let all=ar.iter().map(|s|s.len).sum();let skipped=ar.iter().filter(|s|s.moved).map(|s|s.len).sum();(all,skipped)
        }
        fn check_validate()->usize {
            let mut r=Rng(0xa43925ee);let mut checks=0;
            for t in 0..6000 {
                let n=if t%17==0{0}else{r.pick(300)+1};let mut nodes:Vec<_>=(0..n).map(|i|make_node(i,&mut r)).collect();let mut e=LayoutEngine{mounted:vec![None;n],available:vec![true;n]};
                if n>0 {let i=r.pick(n);match t%9{0=>nodes[i].moved_stub=true,1=>nodes[i].path.clear(),2=>e.available[i]=false,3=>nodes[i].taffy=SlotId(n),4=>{nodes[i].cold=ColdBox(Some(Box::new(Cold{pixel_aspect:Some(2.0)})));nodes[i].vis.pixels=Some(Pixels(1,2))},5=>{nodes[i].cold=ColdBox(Some(Box::new(Cold{pixel_aspect:Some(2.0)})));nodes[i].vis.pixels=None},6=>{nodes[i].cold=ColdBox(Some(Box::new(Cold{pixel_aspect:Some(f32::NAN)})))},7=>{for n in &mut nodes{n.input=None}},_=>{}}}
                assert_eq!(validate_before(&nodes,&e),validate_after(&nodes,&e));checks+=n;
            }checks
        }
        fn time_validate(n:usize, mode:usize, candidate:bool)->f64 {
            let mut r=Rng(0x698bc33);let mut nodes:Vec<_>=(0..n).map(|i|make_node(i,&mut r)).collect();let mut e=LayoutEngine{mounted:vec![None;n],available:vec![true;n]};
            match mode{0=>for n in &mut nodes{n.input=None},1=>{},2=>{e.available[n-1]=false},3=>{nodes[0].cold=ColdBox(Some(Box::new(Cold{pixel_aspect:Some(4.0)})))},_=>unreachable!()}
            let start=Instant::now();for _ in 0..3000{let f=if candidate{validate_after}else{validate_before};black_box(f(black_box(&nodes),black_box(&e)));}start.elapsed().as_secs_f64()*1000.0
        }
        fn time_release(n:usize,mode:usize,candidate:bool)->f64 {
            // Repeated release of already empty layouts deliberately isolates old-node scanning and sorting.
            // Non-empty layouts, transfer and drops are tested above, not timed here.
            let (mut old,mut new,e,spans)=make_case(0x137cb9,n,mode);let mut t=TextSystem::default();
            release_before(&mut old,&mut new,&e,&mut t,&spans);
            for n in &mut old{n.text=None;n.text_layout=None;}
            let start=Instant::now();for _ in 0..1500 {let f=if candidate{release_after}else{release_before};f(black_box(&mut old),black_box(&mut new),black_box(&e),black_box(&mut t),black_box(&spans));}start.elapsed().as_secs_f64()*1000.0
        }
        pub fn run(){
            let mut total=[0usize;2];let mut n_total=0;
            for i in 0..1800 {let n=if i%17==0{0}else{i%211+1};let (a,b)=check_release(0x971a01+i as u64,n,i%4,false);total[0]+=a;total[1]+=b;n_total+=n;}
            println!("PASS release cases=1800 nodes={n_total} reused_old_writes={} eliminated_writes={} remaining_writes={}",total[0],total[1],total[0]-total[1]);
            let mut retries=0;for i in 0..200{let n=i%131+1;check_release(0x8822a1+i as u64,n,i%4,true);retries+=n;}println!("PASS fresh re-flatten after restored moved ranges cases=200 nodes={retries}");
            println!("PASS validation cases=6000 nodes={}",check_validate());
            println!("modeled Node bytes={}",std::mem::size_of::<Node>());
            if std::env::args().any(|a|a=="--timing"){
                for n in [256,4096,16384]{for mode in 0..4{for (name,f) in [("validate",time_validate as fn(usize,usize,bool)->f64),("release",time_release as fn(usize,usize,bool)->f64)]{let v=[f(n,mode,false),f(n,mode,true),f(n,mode,true),f(n,mode,false)];println!("{name} n={n} mode={mode} ABBA_ms={v:?}");}}}
            }
        }
    }
    pub fn run(){commit::run()}
}
fn main(){runtime::run()}
