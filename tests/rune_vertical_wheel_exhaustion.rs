#![cfg(feature = "rune-native-history")]

use rune::{Cx, El, Env, GesturePhase, Runtime, ScrollSpec, WheelEvent, col, el};
use std::{cell::{Cell, RefCell}, rc::Rc};

#[derive(Default)]
struct Fixture {
    calls: Rc<RefCell<Vec<(&'static str, f32)>>>,
    offsets: Rc<Cell<usize>>,
    consume: bool,
    modal: bool,
    fits: bool,
    generation: u32,
    no_outer_listener: bool,
    claim_elastic: bool,
}

fn view(s: &Fixture, _: &mut Cx<Fixture>) -> El {
    let (outer, inner, offsets) = (s.calls.clone(), s.calls.clone(), s.offsets.clone());
    let label=if s.generation==0{"outer"}else{"outer-new"};
    let claim=s.claim_elastic;
    let mut viewport=col().key("outer").size(300., 200.).scroll(ScrollSpec{stick_bottom:false})
        .on_scroll_offset(move |_| offsets.set(offsets.get()+1))
        .child(el().w_full().h(if s.fits {0.} else {460.}))
        .child(col().key("inner").size(260.,120.).scroll(ScrollSpec{stick_bottom:false})
            .on_vertical_wheel_exhausted(move |dy| {inner.borrow_mut().push(("inner",dy));false})
            .child(el().key("body").w_full().h(if s.fits{60.}else{800.})
                .on_wheel(|s:&mut Fixture,_,_| s.consume)));
    if !s.no_outer_listener{viewport=viewport.on_vertical_wheel_exhausted(move |dy| {outer.borrow_mut().push((label,dy));claim});}
    let mut root = el().key("root").size(340., 240.).child(viewport)
        .child(el().key("rail").absolute(310.,0.).size(30.,200.).on_drag(|_:&mut Fixture,_,_|{}).wheel_scrolls("outer"));
    if s.modal {
        root=root.child(el().key("modal").pin(Some(12.),Some(12.),None,None).size(80.,60.).modal_trap());
    }
    root
}

fn settle(rt:&mut Runtime<Fixture>) {for _ in 0..40{rt.frame(0.016);}}
fn rig(fits:bool) -> Runtime<Fixture> {
    let mut rt=Runtime::new(Fixture{fits,..Fixture::default()},view,(340.,240.),Env::new(true,1.));
    rt.set_trackpad_momentum(false);settle(&mut rt);rt
}
fn offset(rt:&Runtime<Fixture>,key:&str)->f64 {rt.scroll_offset_f64(key).unwrap().1}
fn max(rt:&Runtime<Fixture>,key:&str)->f64 {rt.scroll_max_f64(key).unwrap().1}
fn point(rt:&Runtime<Fixture>,key:&str)->(f32,f32) {
    let rect=|name:&str|rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(name)).unwrap().rect;
    let [x,y,w,h]=rect(key);let [ox,oy,ow,oh]=rect("outer");
    let left=x.max(ox);let right=(x+w).min(ox+ow);let top=y.max(oy);let bottom=(y+h).min(oy+oh);
    assert!(right-left>4.&&bottom-top>4.,"not visible: {key}: {x} {y} {w} {h} / {ox} {oy} {ow} {oh}");
    ((left+right)/2.,(top+bottom)/2.)
}
fn wheel(rt:&mut Runtime<Fixture>,p:(f32,f32),dy:f32,notch:bool) {
    rt.wheel_event(WheelEvent::new(0.,dy).at(p.0,p.1).notch(notch));settle(rt);
}
fn take(rt:&Runtime<Fixture>)->Vec<(&'static str,f32)> {std::mem::take(&mut *rt.state.calls.borrow_mut())}

#[test]
fn routed_exhaustion_only_terminal_viewport_and_no_offset_report() {
    let mut rt=rig(false);
    assert!(max(&rt,"outer")>300.&&max(&rt,"inner")>600.);
    let old_reports=rt.state.offsets.get();
    wheel(&mut rt,(100.,80.),60.,true);
    assert_eq!(offset(&rt,"outer"),0.);
    assert_eq!(take(&rt),vec![("outer",-60.)]);
    assert_eq!(rt.state.offsets.get(),old_reports,"offset observers must not receive fictitious motion");
    rt.update(|_,tx|{tx.scroll_to_bottom_instant("outer");tx.scroll_to_instant("inner",0.,0.);});settle(&mut rt);
    assert!(take(&rt).is_empty(),"programmatic edge navigation must not notify");
    assert_eq!(offset(&rt,"outer"),max(&rt,"outer"));
    let p=point(&rt,"inner");wheel(&mut rt,p,-70.,false);
    assert!(offset(&rt,"inner")>0.);assert_eq!(offset(&rt,"outer"),max(&rt,"outer"));
    assert!(take(&rt).is_empty(),"inner with room owns the wheel");
    rt.update(|_,tx|tx.scroll_to_bottom_instant("inner"));settle(&mut rt);
    let p=point(&rt,"inner");wheel(&mut rt,p,-60.,false);
    assert_eq!(offset(&rt,"inner"),max(&rt,"inner"));assert_eq!(offset(&rt,"outer"),max(&rt,"outer"));
    assert_eq!(take(&rt),vec![("outer",60.)],"only the terminal scrollable viewport hears the exhausted chain");
    let outer_max=max(&rt,"outer");rt.update(|_,tx|tx.scroll_to_instant("outer",0.,(outer_max-55.) as f32));settle(&mut rt);
    let before=offset(&rt,"outer");let p=point(&rt,"inner");wheel(&mut rt,p,-20.,false);
    assert!(offset(&rt,"outer")>before+1.);assert!(take(&rt).is_empty(),"outer with room still scrolls normally");
    rt.update(|_,tx|tx.scroll_to_bottom_instant("outer"));settle(&mut rt);
    let p=point(&rt,"inner");wheel(&mut rt,p,-50.,true);
    assert_eq!(take(&rt),vec![("outer",50.)],"eased notch uses the same exhaustion route");
}

#[test]
fn routed_exhaustion_respects_handled_horizontal_modal_momentum_and_phase() {
    let mut rt=rig(false);
    rt.update(|s,tx|{s.consume=true;tx.scroll_to_bottom_instant("outer");tx.scroll_to_bottom_instant("inner");});settle(&mut rt);
    let (x,y)=point(&rt,"inner");wheel(&mut rt,(x,y),-40.,false);
    assert!(take(&rt).is_empty(),"handled input cannot leak into native routing");
    rt.update(|s,_|s.consume=false);settle(&mut rt);
    rt.wheel_event(WheelEvent::new(50.,0.).at(x,y));settle(&mut rt);assert!(take(&rt).is_empty(),"horizontal-only input");
    rt.wheel_event(WheelEvent::new(0.,-50.).at(x,y).momentum(true));settle(&mut rt);assert!(take(&rt).is_empty(),"OS momentum must not create exhaustion intent");
    rt.update(|s,_|s.modal=true);settle(&mut rt);
    wheel(&mut rt,(x,y),-40.,true);assert!(take(&rt).is_empty(),"modal blocks background scroll chain");
    rt.update(|s,_|s.modal=false);settle(&mut rt);
    rt.wheel_event(WheelEvent::new(0.,-25.).at(x,y).precise(true).phase(GesturePhase::Began));settle(&mut rt);
    assert_eq!(take(&rt),vec![("outer",25.)],"fresh direct precision delta with elastic synthesis off");
    rt.wheel_event(WheelEvent::new(0.,0.).at(x,y).precise(true).phase(GesturePhase::Ended));settle(&mut rt);
    assert!(take(&rt).is_empty(),"no direction on phase end");
    rt.set_trackpad_momentum(true);
    rt.wheel_event(WheelEvent::new(0.,-25.).at(x,y).precise(true).phase(GesturePhase::Began));settle(&mut rt);
    assert_eq!(take(&rt),vec![("outer",25.)],"fresh elastic pull offers its terminal owner the claim");
    assert!(offset(&rt,"inner")>max(&rt,"inner"),"declining preserves native inner rubber-band");
    rt.wheel_event(WheelEvent::new(0.,0.).at(x,y).precise(true).phase(GesturePhase::Ended));settle(&mut rt);
}

#[test]
fn routed_exhaustion_follows_named_handoff_and_reaches_opted_in_zero_range() {
    let mut rt=rig(false);
    wheel(&mut rt,(325.,60.),-40.,false);
    assert!(offset(&rt,"outer")>0.,"named hand-off must route ordinary motion first");
    assert!(take(&rt).is_empty());
    rt.update(|_,tx|tx.scroll_to_instant("outer",0.,0.));settle(&mut rt);
    wheel(&mut rt,(325.,60.),30.,true);
    assert_eq!(take(&rt),vec![("outer",-30.)]);
    rt.update(|s,_|s.generation=1);settle(&mut rt);
    wheel(&mut rt,(325.,60.),30.,true);
    assert_eq!(take(&rt),vec![("outer-new",-30.)],"latest committed handler must receive the event");
    let mut rt=rig(true);
    assert_eq!(max(&rt,"outer"),0.);assert_eq!(max(&rt,"inner"),0.);
    wheel(&mut rt,(100.,60.),30.,true);wheel(&mut rt,(100.,60.),-30.,true);
    assert_eq!(take(&rt),vec![("outer",-30.),("outer",30.)],
        "only the outer opted-in history can claim a fitting window");
    assert_eq!(offset(&rt,"outer"),0.,"edge observation invents no offset");
}

#[test]
fn routed_exhaustion_does_not_break_latched_inner_or_bubble_to_inner_listener() {
    let mut rt=rig(false);
    let m=max(&rt,"inner");rt.update(|_,tx|{tx.scroll_to_bottom_instant("outer");tx.scroll_to_instant("inner",0.,(m-20.) as f32);});settle(&mut rt);
    let (x,y)=point(&rt,"inner");
    rt.wheel_event(WheelEvent::new(0.,-50.).at(x,y).precise(true).phase(GesturePhase::Began));rt.frame(0.016);
    assert_eq!(offset(&rt,"inner"),max(&rt,"inner"));assert!(take(&rt).is_empty());
    rt.wheel_event(WheelEvent::new(0.,-30.).at(x,y).precise(true).phase(GesturePhase::Moved));rt.frame(0.016);
    assert!(take(&rt).is_empty(),"held inner pan must not be re-routed to the parent at its edge");
    rt.wheel_event(WheelEvent::new(0.,0.).at(x,y).precise(true).phase(GesturePhase::Ended));settle(&mut rt);
    rt.wheel_event(WheelEvent::new(0.,-30.).at(x,y).precise(true).phase(GesturePhase::Began));settle(&mut rt);
    assert_eq!(take(&rt),vec![("outer",30.)]);
    rt.wheel_event(WheelEvent::new(0.,0.).at(x,y).precise(true).phase(GesturePhase::Ended));settle(&mut rt);
    rt.update(|s,_|s.no_outer_listener=true);settle(&mut rt);
    wheel(&mut rt,(x,y),-30.,false);
    assert!(take(&rt).is_empty(),"no terminal listener must not grant an inner listener the event");
}

#[test]
fn routed_exhaustion_waits_until_eased_destination_is_physically_clamped() {
    let mut rt=rig(false);
    rt.set_wheel_glide(true);
    let m=max(&rt,"inner");rt.update(|_,tx|{tx.scroll_to_bottom_instant("outer");tx.scroll_to_instant("inner",0.,(m-80.) as f32);});settle(&mut rt);
    let (x,y)=point(&rt,"inner");
    rt.wheel_event(WheelEvent::new(0.,-200.).at(x,y).notch(true));rt.frame(0.016);
    assert!(offset(&rt,"inner")<m,"a real easing trajectory must still be in flight");
    assert!(take(&rt).is_empty());
    // Move the unphased wheel outside its latching slop, remaining over the same inner scroll area.
    rt.wheel_event(WheelEvent::new(0.,-40.).at(x+80.,y).notch(true));rt.frame(0.016);
    assert!(take(&rt).is_empty(),"a target at the end is not a physically clamped chain");
    settle(&mut rt);
    assert_eq!(offset(&rt,"inner"),m);assert_eq!(offset(&rt,"outer"),max(&rt,"outer"));
    wheel(&mut rt,(x,y),-40.,true);
    assert_eq!(take(&rt),vec![("outer",40.)]);
}


fn precise(rt:&mut Runtime<Fixture>,p:(f32,f32),dy:f32,phase:GesturePhase) {
    rt.wheel_event(WheelEvent::new(0.,dy).at(p.0,p.1).precise(true).phase(phase));
    rt.frame(0.016);
}

#[test]
fn routed_elastic_claim_is_once_per_attempt_and_does_not_move_or_coast() {
    let mut rt=rig(false);rt.set_trackpad_momentum(true);
    rt.update(|s,tx|{s.claim_elastic=true;tx.scroll_to_bottom_instant("outer");tx.scroll_to_bottom_instant("inner");});settle(&mut rt);
    let (a,b)=(max(&rt,"outer"),max(&rt,"inner"));let p=point(&rt,"inner");
    let reports=rt.state.offsets.get();
    precise(&mut rt,p,-35.,GesturePhase::Began);
    assert_eq!(take(&rt),vec![("outer",35.)]);assert_eq!((offset(&rt,"outer"),offset(&rt,"inner")),(a,b));
    for dy in [-60.,-20.,80.,-15.] {precise(&mut rt,p,dy,GesturePhase::Moved);}
    assert!(take(&rt).is_empty(),"remaining deltas of a claimed attempt are consumed, even reversal");
    assert_eq!((offset(&rt,"outer"),offset(&rt,"inner")),(a,b));assert_eq!(rt.state.offsets.get(),reports);
    precise(&mut rt,p,0.,GesturePhase::Ended);settle(&mut rt);
    assert_eq!((offset(&rt,"outer"),offset(&rt,"inner")),(a,b),"no synthesized coast after claim");
    precise(&mut rt,p,-20.,GesturePhase::Began);
    assert_eq!(take(&rt),vec![("outer",20.)],"fresh attempt can be claimed again");
    precise(&mut rt,p,0.,GesturePhase::Ended);settle(&mut rt);
    precise(&mut rt,p,30.,GesturePhase::Began);
    assert!(offset(&rt,"inner")<b,"new inward gesture has normal pan ownership");assert!(take(&rt).is_empty());
    precise(&mut rt,p,0.,GesturePhase::Ended);settle(&mut rt);
}

#[test]
fn routed_elastic_does_not_claim_held_inner_and_decline_bounces() {
    let mut rt=rig(false);rt.set_trackpad_momentum(true);
    let b=max(&rt,"inner");rt.update(|s,tx|{s.claim_elastic=true;tx.scroll_to_bottom_instant("outer");tx.scroll_to_instant("inner",0.,(b-30.) as f32);});settle(&mut rt);
    let p=point(&rt,"inner");precise(&mut rt,p,-70.,GesturePhase::Began);precise(&mut rt,p,-45.,GesturePhase::Moved);
    assert!(take(&rt).is_empty(),"held inner pan never leaks to the terminal owner");
    assert!(offset(&rt,"inner")>b,"held pan retains elastic behavior");
    precise(&mut rt,p,0.,GesturePhase::Ended);for _ in 0..180{rt.frame(0.016);}
    assert!((offset(&rt,"inner")-b).abs()<0.1);
    rt.update(|s,_|s.claim_elastic=false);settle(&mut rt);
    precise(&mut rt,p,-45.,GesturePhase::Began);
    assert_eq!(take(&rt),vec![("outer",45.)]);assert!(offset(&rt,"inner")>b);
    precise(&mut rt,p,-30.,GesturePhase::Moved);assert!(take(&rt).is_empty(),"declined gesture owns its original pan");
    precise(&mut rt,p,0.,GesturePhase::Ended);for _ in 0..180{rt.frame(0.016);}
    assert!((offset(&rt,"inner")-b).abs()<0.1);
}

#[test]
fn routed_elastic_cancelled_terminal_delta_never_claims_fresh_pull() {
    let mut rt=rig(false);rt.set_trackpad_momentum(true);
    rt.update(|s,tx|{s.claim_elastic=true;tx.scroll_to_bottom_instant("outer");tx.scroll_to_bottom_instant("inner");});settle(&mut rt);
    let p=point(&rt,"inner");let (a,b)=(max(&rt,"outer"),max(&rt,"inner"));
    precise(&mut rt,p,0.,GesturePhase::Began);
    rt.wheel_event(WheelEvent::new(0.,-35.).at(p.0,p.1).precise(true).phase(GesturePhase::Ended).cancelled(true));
    for _ in 0..180{rt.frame(0.016);}
    assert!(take(&rt).is_empty(),"a terminal cancellation must not start a new edge intent");
    assert!((offset(&rt,"inner")-b).abs()<0.1);assert!((offset(&rt,"outer")-a).abs()<0.1);
    precise(&mut rt,p,-20.,GesturePhase::Began);assert_eq!(take(&rt),vec![("outer",20.)]);
    rt.wheel_event(WheelEvent::new(0.,0.).at(p.0,p.1).precise(true).phase(GesturePhase::Ended).cancelled(true));settle(&mut rt);
    precise(&mut rt,p,-20.,GesturePhase::Began);assert_eq!(take(&rt),vec![("outer",20.)],"cancel clears gesture ownership");
    precise(&mut rt,p,0.,GesturePhase::Ended);settle(&mut rt);
}
