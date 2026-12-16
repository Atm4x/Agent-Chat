#![allow(dead_code)]
mod render { #[derive(Clone,Copy,Debug,Default,PartialEq)] pub enum Blend { #[default] Normal, PlusLighter } }
mod titlebar { pub const FRAME_KEY: &str="titlebar-frame"; pub const BUTTONS_KEY: &str="titlebar-buttons"; pub const EDGES_KEY: &str="titlebar-edges"; }
mod frame { pub mod stage { pub enum FrameStage { FinalizeLists } pub struct StageGuard; impl StageGuard { pub fn enter(_:FrameStage)->Self { Self } } } }
mod text {
    #[derive(Clone,Default)] pub struct Bare { pub help: Option<()> }
    #[derive(Clone,Default)] pub struct PillChip { pub bare: Option<Box<Bare>>, pub image: bool }
    impl PillChip { pub fn has_image(&self)->bool { self.image } }
}
mod flight { include!("selects.rs"); }
mod runtime {
    use std::{cell::Cell,rc::Rc};
    use crate::{render::Blend,text::PillChip};
    pub mod element_path { include!("paths.rs"); }
    pub mod anchor { pub const MAX_ANCHOR_CHAIN:usize=32; }
    #[derive(Clone)] struct ColdBox<T>(Option<Box<T>>);
    impl<T> Default for ColdBox<T> {fn default()->Self {Self(None)}}
    impl<T> ColdBox<T> {fn get(&self)->Option<&T> {self.0.as_deref()} fn some(v:T)->Self{Self(Some(Box::new(v)))}}
    #[derive(Clone,Default)] struct Modal {scope:Option<String>}
    #[derive(Clone,Default)] struct Anchor {key:String}
    #[derive(Clone,Default)] struct Sticky {edge:Option<()>}
    #[derive(Clone,Default)] struct Cold {pixel_aspect:Option<()>,sticky:Option<Sticky>,above:Option<Anchor>,looping:Option<()>,live:Vec<()>}
    #[derive(Clone,Default)] struct Handlers {on_layout:Option<()>,on_screen_layout:Option<()>,on_drawn_layout:Option<()>,on_visible:Option<()>,on_visible_rows:Option<()>,on_scroll_offset:Option<()>,on_at_bottom:Option<()>,on_far_from_bottom:Option<()>,modal:Option<Modal>,drawn_rect:Option<()>,on_mount:Option<()>,key_layer_up:Option<()>,on_any_press:Option<()>,pointer_lock:Option<()>,on_hover_change:Option<()>,press_scale:Option<()>,press_offset:Option<()>}
    #[derive(Clone,Default)] struct Link {help:Option<()>}
    #[derive(Clone,Default)] struct TextCold {live:Option<()>,on_link_hover:Option<()>,links:Vec<Link>,pills:Vec<PillChip>}
    impl TextCold {fn get(&self)->Option<&Self>{Some(self)}}
    #[derive(Clone,Default)] struct TextSpec {cold:TextCold}
    #[derive(Clone,Default)] struct Shader {live:bool}
    impl Shader {fn has_live(&self)->bool{self.live}}
    #[derive(Clone,Default)] struct VisCold {shader:Option<Shader>,hover_alone:bool,hover_share:Option<()>,group_motion:Option<()>,hover_fill:Option<()>,hover_border:Option<()>,hover_brightness:Option<()>,press_color:Option<()>,press_fill:Option<()>,press_border:Option<()>,press_brightness:Option<()>,pixels:Option<()>}
    #[derive(Clone,Copy,Default)] struct Color {a:f32}
    #[derive(Clone,Default)] struct Visual {cold:ColdBox<VisCold>,hover:Color,press:Color,paint_order:i32}
    impl Visual {fn hover(&self)->Color{self.hover} fn press(&self)->Color{self.press}}
    #[derive(Clone,Default)] struct VisFlags {blend:Blend,cache:bool,raise:bool,hover_group:bool}
    impl VisFlags {fn blend(&self)->Blend{self.blend} fn cache(&self)->bool{self.cache} fn raise(&self)->bool{self.raise} fn hover_group(&self)->bool{self.hover_group}}
    #[derive(Clone,Default)] struct Focus {key_up:Option<()>}
    #[derive(Clone,Default)] struct FadeStyle(Option<[f32;2]>);
    impl FadeStyle {fn packed_stops(&self)->Option<[f32;2]>{self.0}}
    #[derive(Clone,Default)] struct ScrollEdges {fade_style:FadeStyle}
    #[derive(Clone)] struct Node {path:String,key:Option<String>,parent:Option<usize>,above:Option<Anchor>,handlers:ColdBox<Handlers>,cold:ColdBox<Cold>,vis:Visual,text:Option<Box<TextSpec>>,scroll:Option<()>,vis_flags:VisFlags,focus:ColdBox<Focus>,scroll_edges:ScrollEdges,exiting:bool,unmounted:bool,_payload:[u8;384]}
    include!("named.rs");
    mod old_lists {use super::*;include!("old_lists.rs");}
    pub mod node_lists {use super::*;include!("new_lists.rs");}
    mod old_modal {use super::*;include!("old_modal.rs");}
    mod new_modal {use super::*;include!("new_modal.rs");}
    macro_rules! tree {
        ($($flag:ident),*)=>{
            #[derive(Default)] pub struct TreeState {nodes:Vec<Node>, generation:u64,lists:node_lists::KeptLists,$($flag:bool,)*fade_stops:[f32;2]}
            impl TreeState {fn flags(&self)->([bool;21],[f32;2]){([$(self.$flag,)*],self.fade_stops)} fn nodes_gen(&self)->u64{self.generation}}
        };
    }
    tree!(has_dissolve,has_cache,has_pixel_aspect,has_drawn_layout,has_mount,has_key_up,has_any_press,has_link_hover,has_link_help,has_icon_help,has_pointer_lock,has_hover_alone,has_hover_share,has_hover_change,has_group_motion,has_hover_or_press_visuals,has_live_pixels,has_sticky,has_raise,has_paint_order,has_above);
    mod types {pub(super) use super::TreeState;}
    #[derive(Default)] struct Commit{generation:u64}
    impl Commit{fn commit_gen(&self)->u64{self.generation}}
    #[derive(Default)] struct RuntimeCore{tree:TreeState,commit:Commit,held:bool}
    impl RuntimeCore{fn holding(&self)->bool{self.held}}
    include!("old_flags.rs");include!("new_flags.rs");
    struct Rng(u64);
    impl Rng{fn next(&mut self)->u64{self.0^=self.0<<13;self.0^=self.0>>7;self.0^=self.0<<17;self.0}fn pick(&mut self,n:usize)->usize{self.next() as usize%n}fn yes(&mut self,d:usize)->bool{self.pick(d)==0}fn opt(&mut self)->Option<()>{self.yes(5).then_some(())}}
    fn nodes(r:&mut Rng,n:usize,mode:usize)->Vec<Node>{
        let mut out:Vec<Node>=Vec::with_capacity(n);
        for i in 0..n {
            let parent=(i>0).then(|| if mode==1{i-1}else if mode==2{(i-1)/2}else{r.pick(i)});
            let key=if i==0{"root".to_owned()}else if i%7==0{format!("row/{i}")}else{format!("n{i}")};
            let path=element_path::child_path(parent.map_or("",|p|out[p].path.as_str()),&key);
            let above=(i>0&&r.yes(9)).then(||Anchor{key:out[r.pick(i)].key.clone().unwrap()});
            let modal=if mode==0||!r.yes(17){None}else{Some(Modal{scope:if i>0&&r.yes(2){Some(out[r.pick(i)].key.clone().unwrap())}else if r.yes(4){Some("missing".into())}else{None}})};
            let handlers=if modal.is_some()||r.yes(2){ColdBox::some(Handlers{modal,on_layout:r.opt(),on_screen_layout:r.opt(),on_drawn_layout:r.opt(),on_visible:r.opt(),on_visible_rows:r.opt(),on_scroll_offset:r.opt(),on_at_bottom:r.opt(),on_far_from_bottom:r.opt(),drawn_rect:r.opt(),on_mount:r.opt(),key_layer_up:r.opt(),on_any_press:r.opt(),pointer_lock:r.opt(),on_hover_change:r.opt(),press_scale:r.opt(),press_offset:r.opt()})}else{ColdBox::default()};
            let cold=if r.yes(3){ColdBox::some(Cold{pixel_aspect:r.opt(),sticky:r.yes(3).then(||Sticky{edge:r.opt()}),above:above.clone(),looping:r.opt(),live:if r.yes(3){vec![()]}else{vec![]}})}else{ColdBox::default()};
            let vis=Visual{cold:if r.yes(3){ColdBox::some(VisCold{shader:r.yes(3).then(||Shader{live:r.yes(2)}),hover_alone:r.yes(3),hover_share:r.opt(),group_motion:r.opt(),hover_fill:r.opt(),hover_border:r.opt(),hover_brightness:r.opt(),press_color:r.opt(),press_fill:r.opt(),press_border:r.opt(),press_brightness:r.opt(),pixels:r.opt()})}else{ColdBox::default()},hover:Color{a:if r.yes(5){1.0}else{0.0}},press:Color{a:if r.yes(5){1.0}else{0.0}},paint_order:if r.yes(5){1}else{0}};
            let text=r.yes(2).then(||Box::new(TextSpec{cold:TextCold{live:r.opt(),on_link_hover:r.opt(),links:vec![Link{help:r.opt()}],pills:vec![PillChip{bare:r.yes(2).then(||Box::new(crate::text::Bare{help:r.opt()})),image:r.yes(3)}]}}));
            out.push(Node{path,key:Some(key),parent,above,handlers,cold,vis,text,scroll:r.opt(),vis_flags:VisFlags{blend:if r.yes(5){Blend::PlusLighter}else{Blend::Normal},cache:r.yes(5),raise:r.yes(5),hover_group:r.yes(5)},focus:ColdBox::some(Focus{key_up:r.opt()}),scroll_edges:ScrollEdges{fade_style:FadeStyle(r.yes(5).then_some([0.25,0.75]))},exiting:i>0&&r.yes(40),unmounted:i>0&&r.yes(40),_payload:[0;384]});
        } out
    }
    fn ancestry(nodes:&[Node],mut i:usize,exiting:bool,checks:&Cell<usize>)->bool{loop{checks.set(checks.get()+1);if if exiting{nodes[i].exiting}else{nodes[i].unmounted}{return true}match nodes[i].parent{Some(p)=>i=p,None=>return false}}}
    fn compare_modal(nodes:&[Node],indices:&[usize])->(usize,usize){
        let a=Cell::new(0);let b=Cell::new(0);
        let reference=old_modal::ModalScope::build(nodes,|i|ancestry(nodes,i,true,&a),|i|ancestry(nodes,i,false,&a));
        let candidate=new_modal::ModalScope::build(nodes,Some(indices),|i|ancestry(nodes,i,true,&b),|i|ancestry(nodes,i,false,&b));
        assert_eq!(reference.is_some(),candidate.is_some());
        if let (Some(a),Some(b))=(&reference,&candidate){assert_eq!(a.members,b.members);assert_eq!(a.has_window_modal,b.has_window_modal);assert_eq!(a.layers.len(),b.layers.len());for (a,b) in a.layers.iter().zip(&b.layers){assert_eq!((a.index,a.host,&a.own,&a.host_nodes),(b.index,b.host,&b.own,&b.host_nodes));}}
        (a.get(),b.get())
    }
    pub fn run(){
        let mut r=Rng(0x447f38a9);let mut rt=RuntimeCore::default();let mut cases=0;let mut total_nodes=0;let mut walks=[0,0];let mut no_modal=[0,0];let mut held_snapshot:Option<Rc<node_lists::NodeLists>>=None;
        for i in 0..1200{
            let n=if i%17==0{0}else{r.pick(160)+1};let mode=i%4;rt.tree.nodes=nodes(&mut r,n,mode);rt.tree.generation+=1;rt.commit.generation+=1;rt.held=r.yes(2);
            if i%7==0{rt.tree.lists.rest()}if i%11==0{rt.tree.lists.forget()}
            let snapshot_before=held_snapshot.as_ref().map(|x|(**x).clone());
            let loop_old=rt.refresh_old();let flags=rt.tree.flags();let old=old_lists::NodeLists::of(&rt.tree.nodes);
            let loop_new=rt.refresh_new();assert_eq!(flags,rt.tree.flags());assert_eq!(loop_old,loop_new);
            let lists=rt.tree.node_lists(rt.commit.generation);let full=node_lists::NodeLists::of(&rt.tree.nodes);assert_eq!(*lists,full);
            for (a,b) in old.lists().iter().zip(lists.lists()){assert_eq!(*a,b)}
            assert_eq!(lists.modals,rt.tree.nodes.iter().enumerate().filter(|(_,n)|n.handlers.get().is_some_and(|h|h.modal.is_some())).map(|(i,_)|i).collect::<Vec<_>>());
            let (a,b)=compare_modal(&rt.tree.nodes,&lists.modals);assert!(b<=a);walks[0]+=a;walks[1]+=b;if lists.modals.is_empty(){no_modal[0]+=a;no_modal[1]+=b;assert_eq!(b,0)}
            assert!(Rc::ptr_eq(&lists,&rt.tree.node_lists(rt.commit.generation)));
            if let Some(old)=held_snapshot.as_ref(){assert_eq!(**old,snapshot_before.unwrap());assert!(!Rc::ptr_eq(old,&lists))}
            held_snapshot=if i%3==0{Some(lists)}else{None};cases+=1;total_nodes+=n;
        }
        // Dense modal worst case: every node is modal, with alternating scoped
        // hosts, stale hosts, and explicit exiting/unmounted nodes.
        for mode in [1,2,3] {
            let mut dense=nodes(&mut r,48,mode);
            for i in 0..dense.len() {
                let scope=if i%3==0{None}else if i%3==1{Some(dense[0].key.clone().unwrap())}else{Some("missing".into())};
                let mut h=dense[i].handlers.get().cloned().unwrap_or_default();
                h.modal=Some(Modal{scope});dense[i].handlers=ColdBox::some(h);
                dense[i].exiting=i%7==6;dense[i].unmounted=i%11==10;
            }
            let lists=node_lists::NodeLists::of(&dense);assert_eq!(lists.modals.len(),dense.len());
            let (a,b)=compare_modal(&dense,&lists.modals);assert_eq!(a,b);
        }
        println!("PASS three fully modal trees (deep, balanced, random), no increase in ancestor visits");
        // Same buffer, length and commit, but a node-generation mutation. A held
        // reader must keep the previous list even if the new list is allocated.
        rt.tree.nodes=nodes(&mut r,24,0);rt.tree.generation+=1;
        let old=rt.tree.node_lists(rt.commit.generation);let old_copy=(*old).clone();
        let at=rt.tree.nodes.as_ptr();let n=rt.tree.nodes.len();
        rt.tree.nodes[0].handlers=ColdBox::some(Handlers{modal:Some(Modal::default()),on_layout:Some(()),..Handlers::default()});
        rt.tree.generation+=1;rt.tree.lists.forget();
        let next=rt.tree.node_lists(rt.commit.generation);assert_eq!(*next,node_lists::NodeLists::of(&rt.tree.nodes));assert_eq!(*old,old_copy);assert_eq!(next.modals,vec![0]);assert_eq!(at,rt.tree.nodes.as_ptr());assert_eq!(n,rt.tree.nodes.len());assert!(!Rc::ptr_eq(&old,&next));
        rt.tree.lists.rest();let rebuilt=rt.tree.node_lists(rt.commit.generation);assert_eq!(*next,*rebuilt);assert!(!Rc::ptr_eq(&next,&rebuilt));
        println!("PASS same-buffer/same-commit invalidation and rest with held readers");
        println!("PASS {cases} commits, {total_nodes} modeled nodes, exact flags (including held and fade), nine ordered observer lists, modal candidates, full modal scope layers/masks, held Rc snapshots, forget/rest, repeat cache identity");
        println!("Modeled node size {} B; modal ancestor visits reference/candidate {} / {}; modal-free {} / {}",std::mem::size_of::<Node>(),walks[0],walks[1],no_modal[0],no_modal[1]);
    }
}
fn main(){runtime::run()}
