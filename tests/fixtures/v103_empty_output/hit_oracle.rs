#![allow(dead_code)]
use std::{cell::Cell, hint::black_box, time::Instant};
const NO_CLIP: [f32;4] = [-1e6,-1e6,1e6,1e6];
mod el {
    #[derive(Clone,Copy,PartialEq)] pub enum WindowDrag { None, Move }
    #[derive(Clone,Default)] pub struct Handlers { pub primary: bool, pub edge_drags: Option<()>, pub drop: Option<()>, pub app_drop: Option<()> }
    impl Handlers { pub fn takes_hit(&self)->bool { self.primary } }
}
use el::{Handlers,WindowDrag};
#[derive(Clone,Default)] struct Cold<T>(Option<T>);
impl<T> Cold<T> { fn get(&self)->Option<&T>{self.0.as_ref()} }
#[derive(Clone,Default)] struct Flags { hit:bool, raise:bool }
impl Flags {fn hit(&self)->bool{self.hit} fn raise(&self)->bool{self.raise}}
#[derive(Clone,Default)] struct VisualCold { image_menu:Option<()> }
#[derive(Clone,Default)] struct Visual { cold: Cold<VisualCold> }
#[derive(Clone,Default)] struct Focus { enabled:bool }
#[derive(Clone,Default)] struct NodeCold { help:Option<()>, help_cut:bool, help_open:bool }
#[derive(Clone,Default)] struct Link { help:Option<()> }
#[derive(Clone,Default)] struct Bare { help:Option<()> }
#[derive(Clone,Default)] struct Pill { bare:Option<Box<Bare>> }
#[derive(Clone,Default)] struct TextCold { links:Vec<Link>, pills:Vec<Pill> }
#[derive(Clone,Default)] struct Text { cold: Cold<TextCold>, selectable:bool }
impl std::ops::Deref for Cold<TextCold> {type Target=TextCold;fn deref(&self)->&TextCold{ self.0.as_ref().unwrap() }}
#[derive(Clone)] struct Node {
    id:u64, parent:Option<usize>, vis_flags:Flags, handlers:Cold<Handlers>, input:Option<()>, role:&'static str,
    window_drag:WindowDrag, focus:Cold<Focus>, vis:Visual, text:Option<Text>, scroll:Option<()>, above:Option<()>, sticky:Option<()>, cold:Cold<NodeCold>,
    hidden:bool, exiting:bool, allowed:bool, line_widget:bool, cut:bool,
}
impl Node { fn text_cut(&self,_:f32)->bool { self.cut } }
struct Tree {nodes:Vec<Node>,has_link_help:bool,has_icon_help:bool}
struct Env {scale:f32}
struct Inh {clip:[f32;4]}
struct Paint {inh_scratch:Vec<Inh>}
#[derive(Clone,Debug,PartialEq,Eq)] struct Event {kind:u8,id:u64,rect:[u32;4],index:usize}
#[derive(Clone,Default,Debug,PartialEq,Eq)] struct Hit {events:Vec<Event>, count:usize, help_held:Option<u64>}
impl Hit {
    fn hits_len(&self)->usize {self.count}
    fn event(&mut self,kind:u8,id:u64,r:[f32;4],index:usize){ self.events.push(Event{kind,id,rect:r.map(f32::to_bits),index}); }
    fn push_hit(&mut self,id:u64,r:[f32;4]){self.event(0,id,r,self.count);self.count+=1;}
    fn push_overlay_hit(&mut self,r:[f32;4]){self.event(1,0,r,0);}
    fn push_wheel_hit(&mut self,id:u64,r:[f32;4]){self.event(2,id,r,0);}
    fn push_help_hit(&mut self,id:u64,r:[f32;4],index:usize,_:Option<usize>){self.event(3,id,r,index);}
    fn push_drop_hit(&mut self,id:u64,r:[f32;4],index:usize){self.event(6,id,r,index);}
}
struct RuntimeCore {env:Env,tree:Tree,hit:Hit,paint:Paint,visits:Cell<usize>}
impl RuntimeCore {
    fn is_text_hidden(&self,i:usize)->bool {
        let mut at=Some(i);
        while let Some(j)=at { self.visits.set(self.visits.get()+1); if self.tree.nodes[j].hidden{return true;} at=self.tree.nodes[j].parent; }
        false
    }
    fn is_selectable(&self,i:usize)->bool {self.tree.nodes[i].input.is_none() && self.tree.nodes[i].text.as_ref().is_some_and(|t|t.selectable) && !self.is_text_hidden(i)}
    fn is_line_widget_child(&self,i:usize)->bool{self.tree.nodes[i].line_widget}
    fn subtree_exiting(&self,i:usize)->bool{self.tree.nodes[i].exiting}
    fn allowed(&self,i:usize)->bool{self.tree.nodes[i].allowed}
    fn push_link_hits(&mut self,i:usize,_:[f32;4],r:[f32;4])->bool {
        let n=&self.tree.nodes[i]; if n.text.as_ref().is_some_and(|t|!t.cold.links.is_empty()) { self.hit.push_hit(n.id,r);true } else {false}
    }
    fn hit_screen_rect(&self,_:u64,r:[f32;4])->[f32;4]{r.map(|v|v*1.25)}
    fn push_link_help_hits(&mut self,i:usize,_:[f32;4],r:[f32;4],index:usize){self.hit.event(4,self.tree.nodes[i].id,r,index);}
    fn push_icon_help_hits(&mut self,i:usize,_:[f32;4],r:[f32;4],index:usize){self.hit.event(5,self.tree.nodes[i].id,r,index);}
}
include!("hit_impls.rs");
fn rng(s:&mut u64)->u64{*s^=*s<<13;*s^=*s>>7;*s^=*s<<17;*s}
fn bit(s:&mut u64)->bool{rng(s)&1!=0}
fn opt(s:&mut u64)->Option<()>{bit(s).then_some(())}
fn fixture(n:usize,seed:u64,mode:usize)->RuntimeCore{
    let mut s=seed;
    let nodes=(0..n).map(|i|{
        let parent=if i==0{None}else if mode==1{Some(i.saturating_sub(1).min(i/16*16))}else{Some((rng(&mut s) as usize)%i)};
        let mut a=Node{id:i as u64,parent,vis_flags:Flags{hit:bit(&mut s),raise:bit(&mut s)},handlers:Cold(Some(Handlers{primary:bit(&mut s),edge_drags:opt(&mut s),drop:opt(&mut s),app_drop:opt(&mut s)})),input:opt(&mut s),role:if bit(&mut s){"textbox"}else{"label"},window_drag:if bit(&mut s){WindowDrag::Move}else{WindowDrag::None},focus:Cold(Some(Focus{enabled:bit(&mut s)})),vis:Visual{cold:Cold(Some(VisualCold{image_menu:opt(&mut s)}))},text:Some(Text{cold:Cold(Some(TextCold{links:if bit(&mut s){vec![Link{help:opt(&mut s)}]}else{vec![]},pills:if bit(&mut s){vec![Pill{bare:Some(Box::new(Bare{help:opt(&mut s)}))}]}else{vec![]}})),selectable:bit(&mut s)}),scroll:opt(&mut s),above:opt(&mut s),sticky:opt(&mut s),cold:Cold(Some(NodeCold{help:opt(&mut s),help_cut:bit(&mut s),help_open:bit(&mut s)})),hidden:rng(&mut s)%7==0,exiting:bit(&mut s),allowed:bit(&mut s),line_widget:bit(&mut s),cut:bit(&mut s)};
        if mode==1 { a.vis_flags=Flags::default();a.handlers=Cold(None);a.input=None;a.role="label";a.window_drag=WindowDrag::None;a.focus=Cold(None);a.vis=Visual::default();a.text.as_mut().unwrap().selectable=true;a.hidden=false;a.exiting=false;a.allowed=true;a.scroll=None;a.above=None;a.sticky=None;a.line_widget=false; }
        a
    }).collect();
    RuntimeCore{env:Env{scale:1.25},tree:Tree{nodes,has_link_help:true,has_icon_help:true},hit:Hit::default(),paint:Paint{inh_scratch:vec![Inh{clip:NO_CLIP}]},visits:Cell::new(0)}
}
#[derive(Clone,Copy)] struct Arg {clip:[f32;4],opacity:f32,visible:bool,rect:[f32;4],press:(f32,[f32;2],[f32;2])}
fn args(s:&mut u64, i:usize, mode:usize)->Arg {
    let values=[0.0,-0.0,0.001,f32::from_bits(0.001f32.to_bits()+1),f32::NAN,f32::INFINITY,f32::NEG_INFINITY,1.0,0.25];
    let r=(i%64)as f32;
    Arg{clip:[0.0,0.0,100.0,100.0],opacity:if mode==0{values[(rng(s)%values.len() as u64)as usize]}else{1.0},visible:if mode==0{bit(s)}else{rng(s)%10==0},rect:[r,r,32.0+r,20.0+r],press:(if bit(s){1.0}else{0.8},[r,r],if bit(s){[0.0;2]}else{[2.0,-1.0]})}
}
#[inline(never)] fn invoke(rt:&mut RuntimeCore,i:usize,a:Arg,new:bool){if new{rt.new_hits(i,a.clip,(a.opacity,a.visible),a.rect,a.press)}else{rt.old_hits(i,a.clip,(a.opacity,a.visible),a.rect,a.press)}}
fn oracle(){
    let mut s=0x9a710fe5u64; let mut checks=0;let mut channels=[0usize;7];let(mut old_visits,mut new_visits)=(0,0);
    for mode in [0,1] {for _ in 0..192 {let seed=rng(&mut s);let (mut a,mut b)=(fixture(192,seed,mode),fixture(192,seed,mode)); for _ in 0..4{a.hit=Hit::default();b.hit=Hit::default();for i in 0..a.tree.nodes.len(){let arg=args(&mut s,i,mode);invoke(&mut a,i,arg,false);invoke(&mut b,i,arg,true);assert_eq!(a.hit,b.hit);checks+=1;}for e in &a.hit.events{channels[e.kind as usize]+=1;}}old_visits+=a.visits.get();new_visits+=b.visits.get();}}
    assert!(channels.iter().all(|n|*n>0));assert!(new_visits<old_visits);
    println!("model hit oracle PASS checks={checks} channels={channels:?} ancestor_visits={old_visits}/{new_visits}");
}
fn bench(){for (mode,name) in [(0,"mixed"),(1,"history")]{let n=2048;let mut s=0x72917aa;let input=(0..n).map(|i|args(&mut s,i,mode)).collect::<Vec<_>>();for new in [false,true,true,false]{let mut rt=fixture(n,0x781aa,mode);let start=Instant::now();let mut checksum=0;for _ in 0..200{rt.hit.events.clear();rt.hit.count=0;rt.hit.help_held=None;for(i,a)in input.iter().enumerate(){invoke(&mut rt,i,black_box(*a),new);}checksum+=rt.hit.events.len();black_box(&rt.hit.events);}println!("{name} new={new} ms={:.6} checksum={checksum} ancestor_visits={}",start.elapsed().as_secs_f64()*1000.0,rt.visits.get());}}}
fn main(){if std::env::args().nth(1).as_deref()==Some("bench"){bench()}else{oracle()}}
