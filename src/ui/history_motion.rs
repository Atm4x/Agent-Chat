//! Outer-scroll intent is independent of receipt admission and the SQLite projection.
use std::{cell::RefCell, rc::Rc};
use crate::{history_visibility::ViewToken, store::{HistoryBounds, HistoryEdge, HistorySlide}, tool_timeline::Entry, store::Message};

const EDGE_GAP:f32=96.;
const EDGE_ROWS:usize=2;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct Scope { view:ViewToken, source:HistoryBounds }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Motion { Direct, Momentum, Other }

#[derive(Default,Debug)]
struct ScrollSignal {
    scope:Option<Scope>,
    previous:Option<(f32,f32,f32)>,
    direction:Option<HistoryEdge>,
    pending:Option<HistoryEdge>,
    checked:bool,
    compact_exhaustion:bool,
    inner_direction:Option<HistoryEdge>,
    inner_older:bool,
    inner_newer:bool,
}
impl ScrollSignal {
    fn sync(&mut self,scope:Scope) {
        if self.scope!=Some(scope) {let previous=self.scope.filter(|old|old.source==scope.source&&old.view.same_generation(scope.view)).and(self.previous);*self=Self{scope:Some(scope),previous,..Self::default()};}
    }
    #[cfg(feature="rune-native-history")]
    fn observe_exhaustion(&mut self,scope:Scope,delta:f32)->bool {
        if self.scope!=Some(scope)||!delta.is_finite()||delta==0.{return false;}
        let Some((y,max,_))=self.previous else{return false;};
        let edge=if delta<0.{HistoryEdge::Older}else{HistoryEdge::Newer};
        let (outer,inner,at)=match edge{HistoryEdge::Older=>(scope.source.has_older,self.inner_older,y.abs()<=0.75),HistoryEdge::Newer=>(scope.source.has_newer,self.inner_newer,(max-y).abs()<=0.75)};
        if !at||(!outer&&!inner){return false;}
        if self.pending!=Some(edge){self.checked=false;}
        self.direction=Some(edge);if outer{self.pending=Some(edge);}self.inner_direction=Some(edge);
        self.compact_exhaustion=max<=2.*EDGE_GAP;
        true
    }
    fn observe(&mut self,scope:Scope,y:f32,max:f32,height:f32,motion:Motion) {
        if self.scope!=Some(scope){return;}
        if !y.is_finite()||!max.is_finite()||!height.is_finite()||max<0.||height<=0. {
            self.previous=None;self.direction=None;self.pending=None;self.checked=false;return;
        }
        let Some((old_y,old_max,old_height))=self.previous.replace((y,max,height)) else{return;};
        let dy=y-old_y;
        let moved=dy.abs()>0.01;
        if !moved&&max==old_max&&height==old_height {return;}
        // A better estimate of the distant tail does not invalidate an
        // already-confirmed physical start edge. Keep requiring a second poll
        // for fresh intent, movement, viewport change, or a changing end gap.
        let stable_start=motion==Motion::Other
            && self.pending==Some(HistoryEdge::Older)
            && y.abs()<=0.01&&old_y.abs()<=0.01
            && (height-old_height).abs()<=0.01;
        if !stable_start{self.checked=false;}
        if moved || max>2.*EDGE_GAP { self.compact_exhaustion=false; }
        let direction=if dy<0.{HistoryEdge::Older}else{HistoryEdge::Newer};
        if moved&&matches!(motion,Motion::Direct|Motion::Momentum){self.inner_direction=Some(direction);}
        let armed=self.pending;
        self.direction=match motion {
            Motion::Direct if moved=>Some(direction),
            Motion::Momentum if moved&&self.direction==Some(direction)=>Some(direction),
            _=>None,
        };
        self.pending=self.direction.or_else(||if motion==Motion::Other{armed}else{None}).filter(|edge|(max>2.*EDGE_GAP||self.compact_exhaustion)&&match edge {
            HistoryEdge::Older=>y<=EDGE_GAP,
            HistoryEdge::Newer=>max-y<=EDGE_GAP,
        });
    }
}

#[derive(Clone,Copy,Debug)]
struct VisibleSpan { first:i64, last:i64, raw_last:i64 }

fn raw_end(entry:&Entry,rows:&[Message])->i64 {
    match entry {Entry::Message(index)=>rows[*index].id,Entry::Tools(group)=>group.calls.last().expect("nonempty tool group").id}
}

#[derive(Default,Debug)]
pub(super) struct HistoryMotion {
    scroll:Rc<RefCell<ScrollSignal>>,
    visible:Option<(ViewToken,VisibleSpan)>,
    attempted:Option<(ViewToken,HistorySlide)>,
}
impl HistoryMotion {
    pub(super) fn sync(&mut self,view:ViewToken,source:HistoryBounds) {
        self.scroll.borrow_mut().sync(Scope{view,source});
        if self.visible.as_ref().is_some_and(|(token,_)|*token!=view){self.visible=None;}
    }
    pub(super) fn reset(&mut self) {
        // Revoke callbacks still holding the retired signal before replacing its identity.
        *self.scroll.borrow_mut()=ScrollSignal::default();
        *self=Self::default();
    }
    #[cfg(test)]
    pub(super) fn pending_edge_for_test(&self)->Option<HistoryEdge>{self.scroll.borrow().pending}
    pub(super) fn discard_intent(&mut self) {
        let mut scroll=self.scroll.borrow_mut();scroll.pending=None;scroll.direction=None;scroll.checked=false;scroll.compact_exhaustion=false;scroll.inner_direction=None;
    }
    pub(super) fn note_inner_edges(&self,edges:&[(i64,HistoryEdge)]){let mut s=self.scroll.borrow_mut();s.inner_older=edges.iter().any(|(_,e)|*e==HistoryEdge::Older);s.inner_newer=edges.iter().any(|(_,e)|*e==HistoryEdge::Newer);}
    pub(super) fn take_inner_direction(&self)->Option<HistoryEdge>{self.scroll.borrow_mut().inner_direction.take()}
    pub(super) fn observe_range(&mut self,view:ViewToken,entries:&[Entry],rows:&[Message]) {
        self.visible=entries.first().zip(entries.last()).map(|(first,last)|(view,VisibleSpan{
            first:first.id(rows),last:last.id(rows),raw_last:raw_end(last,rows),
        }));
    }
    pub(super) fn observer(&self,view:ViewToken,source:HistoryBounds)->impl Fn(rune::ScrollPos)+'static {
        let scroll=self.scroll.clone();let scope=Scope{view,source};
        move|pos|{
            let motion=match pos.source {rune::ScrollSource::Direct=>Motion::Direct,rune::ScrollSource::Momentum=>Motion::Momentum,_=>Motion::Other};
            scroll.borrow_mut().observe(scope,pos.offset[1],pos.max[1],pos.viewport[1],motion);
        }
    }
    #[cfg(feature="rune-native-history")]
    pub(super) fn exhaustion_observer(&self,view:ViewToken,source:HistoryBounds,allowed:bool)->impl Fn(f32)->bool+'static {
        let scroll=self.scroll.clone();let scope=Scope{view,source};
        move|delta|allowed&&scroll.borrow_mut().observe_exhaustion(scope,delta)
    }
    pub(super) fn candidate(&mut self,view:ViewToken,source:HistoryBounds,entries:&[Entry],rows:&[Message])->Option<HistorySlide> {
        let (edge, compact)={
            let mut scroll=self.scroll.borrow_mut();
            if scroll.scope!=Some(Scope{view,source}){return None;}
            // The Runtime can queue a momentum range after the frame's poll. One
            // subsequent poll with unchanged geometry lets that report land first.
            let edge=scroll.pending?;
            if !scroll.checked {scroll.checked=true;return None;}
            scroll.pending=None;(edge,std::mem::take(&mut scroll.compact_exhaustion))
        };
        let (token,span)=self.visible.as_ref()?;
        if *token!=view{return None;}
        let first=entries.binary_search_by_key(&span.first,|e|e.id(rows)).ok()?;
        let last=entries.binary_search_by_key(&span.last,|e|e.id(rows)).ok()?;
        if first>last||!match edge {
            HistoryEdge::Older=>source.has_older&&first<=EDGE_ROWS,
            HistoryEdge::Newer=>source.has_newer&&entries.len()-last-1<=EDGE_ROWS,
        }{return None;}
        let last_visible=raw_end(&entries[last],rows);
        // A live tool run may extend after this observation, but its original
        // end must still belong to the same group. Protect the entire new run.
        if last_visible<span.raw_last||match &entries[last] {
            Entry::Message(_)=>last_visible!=span.raw_last,
            Entry::Tools(group)=>group.calls.binary_search_by_key(&span.raw_last,|c|c.id).is_err(),
        }{return None;}
        // A physically short projection (possibly all its logical rows are
        // visible) must move with real wheel intent as well. Keep the durable
        // boundary row/group rather than requiring the new bounded window to
        // retain the entire outgoing page. Actual anchor geometry is Rune's.
        let (first_visible,last_visible)=if compact {
            let at=match edge {HistoryEdge::Older=>first,HistoryEdge::Newer=>last};
            (entries[at].id(rows),raw_end(&entries[at],rows))
        }else{(span.first,last_visible)};
        let slide=HistorySlide{source,first_visible,last_visible,edge};
        if self.attempted==Some((view,slide)){return None;}
        self.attempted=Some((view,slide));
        Some(slide)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{history_visibility::HistoryVisibility,tool_timeline};
    fn row(id:i64,role:&str)->Message {Message{reply_to:None,id,role:role.into(),text:String::new(),read:false,delivered:false,signature_check:None,kind:"final".into(),sent_at_local:None,image:None,attachments:vec![],question_answer:None,origin:None,document:None}}
    #[cfg(feature="rune-native-history")]
    #[test]
    fn continuous_history_exhaustion_obeys_scope_geometry_and_dedup() {
        let visibility=HistoryVisibility::default();let view=visibility.view_token(1);
        let source=HistoryBounds{first:1,last:20,has_older:true,has_newer:true};
        let rows=(1..=20).map(|id|row(id,"agent")).collect::<Vec<_>>();let entries=tool_timeline::group(&rows);
        let mut m=HistoryMotion::default();m.sync(view,source);m.observe_range(view,&entries[..2],&rows);
        let scope=Scope{view,source};let event=m.exhaustion_observer(view,source,true);
        assert!(!event(-80.));assert_eq!(m.pending_edge_for_test(),None,"no measured geometry");
        m.scroll.borrow_mut().observe(scope,0.,100.,400.,Motion::Other);
        assert!(event(-80.),"explicit wheel starts from a short viewport");
        assert_eq!(m.candidate(view,source,&entries,&rows),None);
        assert!(m.candidate(view,source,&entries,&rows).is_some());
        m.attempted=None;
        m.scroll.borrow_mut().observe(scope,100.,2000.,400.,Motion::Other);
        assert!(!event(-80.));assert_eq!(m.pending_edge_for_test(),None,"not physically at edge");
        m.scroll.borrow_mut().observe(scope,0.,2000.,400.,Motion::Other);
        assert!(!event(f32::NAN));assert!(!event(0.));assert!(!event(80.));assert_eq!(m.pending_edge_for_test(),None);
        let blocked=m.exhaustion_observer(view,source,false);assert!(!blocked(-80.));assert_eq!(m.pending_edge_for_test(),None);
        assert!(event(-80.));assert_eq!(m.candidate(view,source,&entries,&rows),None);
        assert!(event(-80.));let slide=m.candidate(view,source,&entries,&rows).unwrap();assert_eq!(slide.edge,HistoryEdge::Older);
        event(-80.);assert_eq!(m.candidate(view,source,&entries,&rows),None);assert_eq!(m.candidate(view,source,&entries,&rows),None);
        m.observe_range(view,&entries[18..],&rows);
        m.scroll.borrow_mut().observe(scope,2000.,2000.,400.,Motion::Other);
        event(80.);assert_eq!(m.candidate(view,source,&entries,&rows),None);assert_eq!(m.candidate(view,source,&entries,&rows).unwrap().edge,HistoryEdge::Newer);
        let next=visibility.view_token(2);m.sync(next,source);m.observe_range(next,&entries[..2],&rows);
        m.scroll.borrow_mut().observe(Scope{view:next,source},0.,2000.,400.,Motion::Other);
        assert!(!event(-80.));assert_eq!(m.pending_edge_for_test(),None,"stale handler must not arm replacement scope");
        let boundary=HistoryBounds{has_older:false,..source};m.sync(next,boundary);
        m.scroll.borrow_mut().observe(Scope{view:next,source:boundary},0.,2000.,400.,Motion::Other);
        let at_start=m.exhaustion_observer(next,boundary,true);assert!(!at_start(-80.));assert_eq!(m.pending_edge_for_test(),None,"real history end retains native bounce");
        m.sync(next,source);m.scroll.borrow_mut().observe(Scope{view:next,source},0.,2000.,400.,Motion::Other);
        let retired=m.exhaustion_observer(next,source,true);m.reset();m.sync(next,source);
        m.scroll.borrow_mut().observe(Scope{view:next,source},0.,2000.,400.,Motion::Other);
        assert!(!retired(-80.),"retired callback must not consume input even if its old scope recurs");
        assert_eq!(m.pending_edge_for_test(),None);
    }
    #[test]
    fn continuous_history_motion_is_scoped_directional_and_deduplicated() {
        let mut visibility=HistoryVisibility::default();let view=visibility.view_token(1);
        let source=HistoryBounds{first:1,last:30,has_older:true,has_newer:true};
        let scope=Scope{view,source};
        let rows=(1..=30).map(|id|row(id,if (2..=10).contains(&id)|| (25..=30).contains(&id){"tool"}else{"agent"})).collect::<Vec<_>>();
        let entries=tool_timeline::group(&rows);
        let mut m=HistoryMotion::default();m.sync(view,source);m.observe_range(view,&entries[..2],&rows);
        let signal=|m:&HistoryMotion,y,max,motion|m.scroll.borrow_mut().observe(scope,y,max,400.,motion);
        signal(&m,400.,2000.,Motion::Other);signal(&m,0.,2000.,Motion::Other);
        assert_eq!(m.candidate(view,source,&entries,&rows),None,"search jump");
        signal(&m,150.,2000.,Motion::Other);signal(&m,90.,2000.,Motion::Direct);signal(&m,90.,2000.,Motion::Other);
        assert_eq!(m.candidate(view,source,&entries,&rows),None,"first poll only confirms geometry");
        let slide=m.candidate(view,source,&entries,&rows).unwrap();assert_eq!((slide.first_visible,slide.last_visible,slide.edge),(1,10,HistoryEdge::Older));
        signal(&m,80.,2000.,Motion::Direct);assert_eq!(m.candidate(view,source,&entries,&rows),None);assert_eq!(m.candidate(view,source,&entries,&rows),None,"same attempt");
        signal(&m,100.,2000.,Motion::Other);signal(&m,0.,2000.,Motion::Momentum);assert_eq!(m.candidate(view,source,&entries,&rows),None,"unarmed momentum");
        m.observe_range(view,&entries[entries.len()-2..],&rows);
        signal(&m,1700.,2000.,Motion::Other);signal(&m,1800.,2000.,Motion::Direct);signal(&m,1950.,2000.,Motion::Momentum);
        assert_eq!(m.candidate(view,source,&entries,&rows),None,"first poll only confirms geometry");
        let slide=m.candidate(view,source,&entries,&rows).unwrap();assert_eq!((slide.first_visible,slide.last_visible,slide.edge),(24,30,HistoryEdge::Newer));
        signal(&m,100.,150.,Motion::Other);signal(&m,0.,150.,Motion::Direct);assert_eq!(m.candidate(view,source,&entries,&rows),None,"short list");
        signal(&m,100.,2000.,Motion::Other);signal(&m,0.,2000.,Motion::Direct);assert_eq!(m.candidate(view,source,&entries,&rows),None);assert_eq!(m.candidate(view,source,&entries,&rows),None,"wrong logical edge");
        visibility.reset();let next=visibility.view_token(2);m.sync(next,source);m.observe_range(next,&entries[..2],&rows);
        signal(&m,150.,2000.,Motion::Other);signal(&m,0.,2000.,Motion::Direct);assert_eq!(m.candidate(next,source,&entries,&rows),None,"stale handler");
        let scope=Scope{view:next,source};m.scroll.borrow_mut().observe(scope,150.,2000.,400.,Motion::Other);m.scroll.borrow_mut().observe(scope,0.,2000.,400.,Motion::Direct);
        assert_eq!(m.candidate(next,source,&entries,&rows),None);
        m.scroll.borrow_mut().observe(scope,0.,2020.,400.,Motion::Other);
        assert!(m.candidate(next,source,&entries,&rows).is_some(),
            "a revised estimate at the opposite edge must not disarm a confirmed start");
    }
}
