//! Presentation-only pass viewport and retained clocks.
use crate::ui::action_style::ChromeControl;
use super::{State, UiLanguage, tr, l, c, MUTED, INK};
use crate::store::AgentPass;
use rune::{El, Shape, TextStyle, canvas, col, row};
use std::{cell::RefCell,collections::{HashMap,HashSet},time::Instant};

#[derive(Default)]
pub(super) struct PassClocks {
    clocks:RefCell<HashMap<i64,Clock>>,
    visible:HashSet<i64>,
    hovered:Option<i64>,
}
struct Clock { since:Instant, at_start:u64, locale:UiLanguage, text:rune::LiveText }

pub(super) fn elapsed(ms:u64, locale:UiLanguage)->String {
    let labels=match locale { UiLanguage::Russian=>["\u{0434}","\u{0447}","\u{043c}","\u{0441}"], _=>["d","h","m","s"] };
    if ms<1000{return format!("<1{}",labels[3]);}
    let mut remaining=ms/1000;
    let mut parts=Vec::new();
    for (unit,label) in [86400,3600,60,1].into_iter().zip(labels){
        let n=remaining/unit;remaining%=unit;
        if n>0||unit==1||(unit==60&&!parts.is_empty()){parts.push(format!("{n}{label}"));}
    }
    parts.join(" ")
}
fn duration(p:&AgentPass, now:i64)->u64 {
    p.ended_ms.unwrap_or(now).min(p.paused_since_ms.unwrap_or(i64::MAX)).saturating_sub(p.started_ms).saturating_sub(p.paused_total_ms).max(0) as u64
}
impl PassClocks {
    fn clock(&self,p:&AgentPass,language:UiLanguage)->rune::LiveText {
        let mut clocks=self.clocks.borrow_mut();
        let clock=clocks.entry(p.id).or_insert_with(||{
            let at_start=duration(p,crate::local_tool::unix_ms());
            Clock{since:Instant::now(),at_start,locale:language,text:rune::LiveText::new(elapsed(at_start,language))}
        });
        if clock.locale!=language{
            clock.locale=language;
            clock.text.set_instant(elapsed(clock.at_start.saturating_add(clock.since.elapsed().as_millis() as u64),language));
        }
        clock.text.clone()
    }
    pub(super) fn observe(&mut self, id:i64,on:bool){
        if on{self.visible.insert(id);}else{self.visible.remove(&id);}
    }
    pub(super) fn prune(&mut self,keep:impl Fn(i64)->bool){
        self.visible.retain(|id|keep(*id));self.clocks.get_mut().retain(|id,_|keep(*id));
    }
    pub(super) fn retain_visible(&mut self,keep:impl Fn(i64)->bool){self.visible.retain(|id|keep(*id));}
    pub(super) fn tick(&mut self,visible:bool){
        if !visible {return;}
        for id in &self.visible{
            if let Some(clock)=self.clocks.get_mut().get(id){
                let next=elapsed(clock.at_start.saturating_add(clock.since.elapsed().as_millis() as u64),clock.locale);
                if clock.text.get().as_ref()!=next{clock.text.set_instant(next);}
            }
        }
    }
}
impl State {
    /// Activity stays expanded by default while running. A completed pass
    /// starts closed, regardless of its previous running disclosure.
    pub(super) fn pass_is_closed(&self,p:&AgentPass)->bool {
        if p.ended_ms.is_some(){!self.expanded_completed_passes.contains(&p.id)}
        else{self.collapsed_passes.contains(&p.id)}
    }
}

fn steering_label(count:u32,language:UiLanguage)->String {
    if language==UiLanguage::Russian {
        let noun=if (11..=14).contains(&(count%100)) {"\u{0443}\u{0442}\u{043e}\u{0447}\u{043d}\u{0435}\u{043d}\u{0438}\u{0439}"}
        else {match count%10 {
            1=>"\u{0443}\u{0442}\u{043e}\u{0447}\u{043d}\u{0435}\u{043d}\u{0438}\u{0435}",
            2..=4=>"\u{0443}\u{0442}\u{043e}\u{0447}\u{043d}\u{0435}\u{043d}\u{0438}\u{044f}",
            _=>"\u{0443}\u{0442}\u{043e}\u{0447}\u{043d}\u{0435}\u{043d}\u{0438}\u{0439}"
        }};
        format!("{count} {noun}")
    }else if count==1{"1 clarification".into()}else{format!("{count} clarifications")}
}

pub(super) fn header_key(id:i64,with_reference:bool)->String {
    if with_reference{format!("pass-header-{id}-reply")}else{format!("pass-header-{id}")}
}

pub(super) fn transcript_author(name:&str,role:&str)->String {
    if role==crate::pool::LEADER {format!("{name} · {}",tr(crate::pool::role_label(role)))}else{name.to_owned()}
}

/// Determine disclosure from durable pass membership, not the mounted slice.
fn has_activity(p:&AgentPass)->bool {
    p.steering_count>0 || p.first_row_id.is_some_and(|id|Some(id)!=p.final_message_id)
        || p.last_row_id.is_some_and(|id|Some(id)!=p.final_message_id)
}

pub(super) fn header(s:&State,p:&AgentPass,with_reference:bool)->El {
    let id=p.id;
    let closed=s.pass_is_closed(p);
    let running=p.ended_ms.is_none();
    let expandable=has_activity(p);
    let ink=if expandable&&s.pass_clocks.hovered==Some(id){INK}else{MUTED};
    let waiting=p.outcome=="waiting";
    let label=tr(if waiting{"Waiting for reconnection"}else if running{"Working for"}else{"Worked for"});
    let arrow=if closed{vec![[5.,4.],[9.,8.],[5.,12.]]}else{vec![[4.,6.],[8.,10.],[12.,6.]]};
    let arrow=canvas(Shape::new().stroke(arrow,1.4,c(ink)).view_box(16.,16.)).size(14.,14.).shrink();
    let clock=if running&&!waiting{
        let live=s.pass_clocks.clock(p,s.language);
        let epoch=s.history_view_epoch;
        rune::text(live.get().to_string()).font(TextStyle::new(12.,500.).mono()).color(c(ink)).truncate()
            .key(format!("pass-clock-{id}")).min_w(0.).live_text(&live)
            .on_visible(move|s:&mut State,on,tx|{
                if s.history_view_epoch==epoch{s.pass_clocks.observe(id,on);}
                tx.live_only();
            })
    }else{
        l(elapsed(duration(p,p.paused_since_ms.unwrap_or(0)),s.language),12.,500.,ink).truncate().min_w(0.).key(format!("pass-clock-{id}"))
    };
    let name=crate::pool::model_label(&p.model);
    let identity=transcript_author(name,&p.role);
    let timing=row().min_w(0.).h(26.).items_center().gap(4.)
        .child(l(label,12.,500.,ink).shrink()).child(clock)
        .children((p.steering_count>0).then(||row().h(19.).min_w(0.).px(6.).radius(6.).fill(c(super::SURFACE)).items_center()
            .key(format!("pass-steering-count-{id}"))
            .child(l(steering_label(p.steering_count,s.language),10.5,550.,ink).truncate().min_w(0.))));
    let timing=if expandable {timing.key(format!("pass-toggle-{id}"))
            .chrome_button().focusable(true).press_on_return()
            .label(if p.steering_count>0 {format!("{}, {}",tr(if closed{"Expand agent activity"}else{"Collapse agent activity"}),steering_label(p.steering_count,s.language))}else{tr(if closed{"Expand agent activity"}else{"Collapse agent activity"}).into()})
            .child(arrow)
            .help(format!("{}: {} · {}: {}",tr("Tool calls"),p.tool_count,tr("Activity records"),p.member_count+p.steering_count))
            .on_hover_change(move|s:&mut State,on,_|{
                if on{s.pass_clocks.hovered=Some(id);}
                else if s.pass_clocks.hovered==Some(id){s.pass_clocks.hovered=None;}
            })
            .on_press(move|s:&mut State,tx:&mut rune::Tx|{
                s.history_motion.discard_intent();
                tx.keep_on_screen(header_key(id,with_reference));
                let newly_closed=if running{
                    if s.collapsed_passes.remove(&id){false}else{s.collapsed_passes.insert(id);true}
                }else if s.expanded_completed_passes.remove(&id){true}else{
                    s.expanded_completed_passes.insert(id);
                    false
                };
                if newly_closed{
                    s.inner_requests.remove(&id);
                    s.tool_viewport.retain(|surface|!s.pass_by_row.get(&surface.message).is_some_and(|p|p.id==id));
                }
                s.visual.active_popup=None;
                s.refresh();
                tx.instant();
            })}else{timing.key(format!("pass-duration-{id}"))};
    row().key(header_key(id,with_reference)).w_full().min_w(0.).h(28.).items_center().gap(10.)
        .child(super::transcript_agent_icon(name,p.role==crate::pool::LEADER).a11y_hidden())
        .child(l(identity,11.5,650.,super::ACCENT).key(format!("pass-author-{id}")).truncate().min_w(0.))
        .child(timing)
}

/// A compact boundary, not a second scroller or numbered page. The normal
/// wheel/drag route requests it when approaching from the matching direction.
/// Click is a fallback for a physically short viewport with no scroll motion.
pub(super) fn inner_edge(_s:&State,id:i64,older:bool)->El{
    // Invisible edge witness for normal wheel/drag prefetch, not a row or
    // pagination control in the conversation.
    col().key(format!("pass-inner-edge-{id}-{}",if older{"older"}else{"newer"})).w_full().h(1.).a11y_hidden()
}

pub(super) fn footer(p:&AgentPass)->El {
    let text=match p.outcome {
        "failed"=>"Agent activity failed",
        "cancelled"=>"Agent activity cancelled",
        "disconnected"=>"Agent disconnected without a final reply",
        _=>"Agent finished without a final reply",
    };
    col().key(format!("pass-footer-{}",p.id)).w_full().min_w(0.).min_h(25.).pl(37.)
        .child(l(tr(text),11.5,450.,MUTED).wrap())
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn duration_counts_days_hours_minutes_seconds_in_order(){
        assert_eq!(elapsed(0,UiLanguage::English),"<1s");
        assert_eq!(elapsed(3_605_000,UiLanguage::English),"1h 0m 5s");
        assert_eq!(elapsed(183_845_000,UiLanguage::English),"2d 3h 4m 5s");
        assert_eq!(elapsed(183_845_000,UiLanguage::Russian),"2\u{0434} 3\u{0447} 4\u{043c} 5\u{0441}");
    }
    #[test]
    fn native_self_started_pass_has_no_owner_bubble_and_keeps_final_visible(){
        let store=crate::store::Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let chat=store.create_pool_chat("Self-start fixture",true).unwrap();
        let run=uuid::Uuid::new_v4().to_string();store.queue_pool_launch(&run,Some(&chat),None,"gpt-6.2-sol","worker",20).unwrap();
        let handoff=store.pool_handoff(&run).unwrap();let invitation=handoff["invitation"].as_str().unwrap();
        store.ack_pool_launch(&run,invitation,true).unwrap();let worker=store.connect_pool_runtime_fixture(&run,invitation).unwrap();
        let a=worker.assignment.as_ref().unwrap();let auth=&worker.runtime_token;
        let id=store.start_managed_work(&run,auth,&a.id).unwrap()["logical_turn_id"].as_i64().unwrap();
        let progress=store.send_pool_message(&run,auth,&a.id,"Self progress","self-progress","intermediate").unwrap();
        let mut state=State::new(store.clone(),"http://127.0.0.1:0/mcp".into());state.active=Some(chat.clone());state.refresh();
        let mut rt=rune::Runtime::new(state,super::super::view,(1120.,930.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..28{rt.frame(0.016);}};
        let exists=|rt:&rune::Runtime<State>,key:&str|rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some(key));
        settle(&mut rt);assert!(exists(&rt,&format!("pass-header-{id}")));assert!(exists(&rt,&format!("entry-{progress}")));
        let answer=store.send_pool_message(&run,auth,&a.id,"Self final","self-final","final").unwrap();
        rt.update(|s,_|{s.refresh();});settle(&mut rt);
        assert!(exists(&rt,&format!("pass-header-{id}")));assert!(exists(&rt,&format!("entry-{answer}")));assert!(!exists(&rt,&format!("entry-{progress}")));
        assert!(!store.history(&chat).unwrap().iter().any(|m|m.role=="user"));
    }
    #[test]
    fn native_pass_groups_progress_across_steering_and_keeps_final_visible(){
        use crate::store::Store;
        let fixture=std::env::current_dir().unwrap().join("target").join(format!("pass-collapse-{}.sqlite3",uuid::Uuid::new_v4()));
        let store=Store::open_with_desktop(&fixture,true).unwrap();
        let chat=store.create_pool_chat("Pass fixture",true).unwrap();
        let other=store.create_pool_chat("Other fixture",false).unwrap();
        let run=uuid::Uuid::new_v4().to_string();
        store.queue_pool_launch(&run,Some(&chat),None,"gpt-6.2-sol","worker",20).unwrap();
        let handoff=store.pool_handoff(&run).unwrap();
        let invitation=handoff["invitation"].as_str().unwrap();
        store.ack_pool_launch(&run,invitation,true).unwrap();
        let worker=store.connect_pool_runtime_fixture(&run,invitation).unwrap();
        let a=worker.assignment.as_ref().unwrap();
        let auth=&worker.runtime_token;
        let owner=|text:&str|{
            let mid=store.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Assignment(&a.id)),text,&[],None).unwrap();
            store.managed_inbox(&run,auth,&a.id).unwrap();
            store.ack_managed_message(&run,auth,&a.id,mid).unwrap();
            mid
        };
        let root=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
        store.set_project_root(&chat,Some(&root)).unwrap();
        let first=owner("Initial fixture task");
        let p1=store.send_pool_message(&run,auth,&a.id,"Fixture progress one","progress-1","intermediate").unwrap();
        let scope=store.code_scope(&run,auth,&a.id).unwrap();
        let tool=store.begin_code_observation(&run,auth,&a.id,"pass-codex-style","return 23;",&scope).unwrap();
        store.publish_code_observation(tool,"pass-codex-style","Retained fixture output.".into(),83,Some(("completed",None))).unwrap();
        let next=owner("Steer the same fixture task");
        let p2=store.send_pool_message(&run,auth,&a.id,"Fixture progress two","progress-2","intermediate").unwrap();
        let next2=owner("Second clarification of the same task");
        let ids=[first,p1,tool,next,p2,next2];
        let pass=store.agent_passes_for_rows(&chat,&ids).unwrap();
        let id=pass[&p1].id;
        assert_eq!(pass[&p2].id,id);
        assert_eq!(pass[&tool].id,id);
        assert_eq!(pass[&next].id,id);
        assert_eq!(pass[&next2].steering_count,2);
        assert!(!pass.contains_key(&first));
        assert!(pass[&p1].ended_ms.is_none());
        assert!(store.agent_passes_for_rows(&other,&ids).unwrap().is_empty());

        let mut state=State::new(store.clone(),"http://127.0.0.1:0/mcp".into());
        state.active=Some(chat.clone());state.refresh();
        let mut rt=rune::Runtime::new(state,super::super::view,(1120.,930.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..28{rt.frame(0.016);}};
        let key=format!("pass-header-{id}");
        let exists=|rt:&rune::Runtime<State>,key:&str|rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some(key));
        let rect=|rt:&rune::Runtime<State>|rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key.as_str())).unwrap().rect;
        let click=|rt:&mut rune::Runtime<State>|{
            let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(&format!("pass-toggle-{id}"))).unwrap().rect;
            rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);
        };
        settle(&mut rt);
        assert!(exists(&rt,&format!("entry-{p1}"))&&exists(&rt,&format!("entry-{p2}")));
        assert_eq!(rt.elements().iter().filter(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("pass-author-")||k.starts_with("message-author-"))&&e.text.as_deref()==Some("GPT-6.2 Sol")).count(),1);
        assert!(exists(&rt,&format!("tool-group-{tool}")));
        let before=rect(&rt);
        click(&mut rt);
        assert!(rt.state.collapsed_passes.contains(&id));
        assert!(!exists(&rt,&format!("entry-{p1}"))&&!exists(&rt,&format!("entry-{p2}")));
        assert!(!exists(&rt,&format!("tool-group-{tool}")));
        assert!(exists(&rt,&format!("entry-{first}")),"collapse owner missing: rows={:?}, quiet={:?}, entries={:?}",rt.state.history.rows.iter().map(|m|(m.id,m.role.as_str())).collect::<Vec<_>>(),rt.state.quiet_passes.keys(),rt.elements().iter().filter_map(|e|e.key.as_deref()).filter(|k|k.starts_with("entry-")||k.starts_with("pass-header-")).collect::<Vec<_>>());
        assert!(!exists(&rt,&format!("entry-{next}"))&&!exists(&rt,&format!("entry-{next2}")));
        assert!(exists(&rt,&format!("pass-steering-count-{id}")));
        assert_eq!(rect(&rt)[3],before[3]);
        click(&mut rt);
        assert!(exists(&rt,&format!("entry-{p2}")),"the pass is open just before terminal transition");
        let (answer,_)=store.send_pool_composed_bound(&run,auth,&a.id,"Actual final answer","actual-final","final",None,Some(next2)).unwrap();
        rt.update(|s,_|{s.refresh();});settle(&mut rt);
        assert!(exists(&rt,&format!("entry-{answer}"))&&!exists(&rt,&format!("entry-{p2}")));
        let done=store.agent_passes_for_rows(&chat,&[answer]).unwrap()[&answer].clone();
        assert_eq!(done.final_message_id,Some(answer));
        assert!(done.ended_ms.is_some());
        assert_eq!(done.steering_count,2,"count includes steering outside projected IDs");
        assert!(!exists(&rt,&format!("entry-{next}"))&&!exists(&rt,&format!("entry-{next2}")));
        assert_eq!(rect(&rt)[3],before[3]);
        let before_reopen=rect(&rt);
        click(&mut rt);
        assert!((rect(&rt)[1]-before_reopen[1]).abs()<1.,"manual toggle preserves the visible header anchor: before={before_reopen:?}, after={:?}",rect(&rt));
        rt.update(|s,_|{s.refresh();});settle(&mut rt);
        assert!(exists(&rt,&format!("entry-{p2}")),"every refresh must not re-collapse the finished pass");
        assert!(exists(&rt,&format!("entry-{next}"))&&exists(&rt,&format!("entry-{next2}"))&&exists(&rt,&format!("entry-{answer}")));
        drop(rt);
        drop(store);

        let reopened=Store::open_with_desktop(&fixture,true).unwrap();
        let mut state=State::new(reopened,"http://127.0.0.1:0/mcp".into());
        state.active=Some(chat);state.refresh();
        let mut rt=rune::Runtime::new(state,super::super::view,(1120.,930.),rune::Env::new(true,1.));
        settle(&mut rt);
        assert!(!exists(&rt,&format!("entry-{p2}")),"history starts closed on reopen");
        assert!(!exists(&rt,&format!("entry-{next}"))&&!exists(&rt,&format!("entry-{next2}"))&&exists(&rt,&format!("entry-{answer}")));
        rt.update(|s,tx|s.reveal_history_search_result(next,tx));settle(&mut rt);
        assert!(exists(&rt,&format!("entry-{p2}"))&&exists(&rt,&format!("entry-{next}")));
    }


    #[test]
    fn native_long_collapsed_pass_history_can_reach_older_rows_and_follow_new_messages(){
        use crate::store::{Store,OutboundRecipient};
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();store.authorize_synthetic_owner_for_acceptance();
        let chat=store.create_pool_chat("Long pass history",true).unwrap();
        let (identity,worker)=store.connect_fresh_worker("gpt-6.2-sol",Some(1),None,None).unwrap();let run=&worker.run_id;let auth=&worker.runtime_token;
        let owner=|text:&str|{let m=store.send_user_to_recipient(&chat,Some(OutboundRecipient::Identity(&identity)),text,&[],None).unwrap();let state=store.pool_runtime_state(run,auth).unwrap();let a=state["assignment"]["id"].as_str().unwrap().to_owned();store.managed_inbox(run,auth,&a).unwrap();store.ack_managed_message(run,auth,&a,m).unwrap();(m,a)};
        let mut older=0;
        for n in 0..40{let (m,a)=owner(&format!("Earlier task {n}"));let (r,_)=store.send_pool_composed_bound(run,auth,&a,&format!("Earlier response {n}"),&format!("earlier-{n}"),"final",None,Some(m)).unwrap();older=r;}
        let (first,a)=owner("Long task begins here");
        for n in 0..100{store.send_pool_message(run,auth,&a,&format!("Hidden progress {n}"),&format!("long-progress-{n}"),"intermediate").unwrap();}
        let (answer,_)=store.send_pool_composed_bound(run,auth,&a,&format!("Long final answer.\n\n{}", "A line of details in the final answer.\n\n".repeat(16)),"long-final","final",None,Some(first)).unwrap();
        let pass=store.agent_passes_for_rows(&chat,&[answer]).unwrap()[&answer].id;
        let mut s=State::new(store.clone(),"fixture".into());s.focused=true;s.active=Some(chat.clone());s.refresh();
        let mut rt=rune::Runtime::new(s,super::super::view,(1080.,710.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..28{rt.frame(0.016);}};
        let poll=|rt:&mut rune::Runtime<State>|{rt.update(|s,tx|{s.last_tick=None;super::super::poll_ui(s,0.,tx);});settle(rt);};
        let key=rt.state.history_key();settle(&mut rt);
        assert_eq!(rt.state.history.bounds.last,answer);assert!(rt.state.history.bounds.has_older);
        let [x,y,w,h]=rt.elements().into_iter().find(|e|e.key.as_deref()==Some(key.as_str())).unwrap().rect;
        for _ in 0..12{rt.wheel(x+w/2.,y+h/2.,700.);settle(&mut rt);poll(&mut rt);poll(&mut rt);if rt.state.history.bounds.first<=older{break;}}
        assert!(rt.state.history.bounds.first<=older,"could not reach prior turn: bounds={:?} pass={pass}",rt.state.history.bounds);
        assert_eq!(rt.state.history_key(),key);
        // An archived window which actually ends at the global tail must
        // resume live mode on the next arrival without a jump-button click.
        rt.update(|s,tx|{s.change_history(crate::store::HistoryRequest::Window(answer),tx);tx.scroll_to_bottom_instant(s.history_key());});settle(&mut rt);poll(&mut rt);
        assert!(!rt.state.live_history());assert!(!rt.state.history.bounds.has_newer);
        rt.update(|s,_|s.focused=false); // background polling must still render, never ACK offscreen.
        let (newer,a)=owner("New owner message at the tail");poll(&mut rt);
        assert_eq!(rt.state.history.bounds.last,newer);assert!(rt.find(&format!("entry-{newer}")).is_some(),"newer not mounted: bounds={:?}, tail={:?}/{:?}, visible={:?}",rt.state.history.bounds,rt.scroll_offset_f64(&rt.state.history_key()),rt.scroll_max_f64(&rt.state.history_key()),rt.elements().iter().filter_map(|e|e.key.as_deref()).filter(|k|k.starts_with("entry-")||k.starts_with("pass-header-")).collect::<Vec<_>>());
        let progress=store.send_pool_message(run,auth,&a,"New agent response at the tail","tail-progress","intermediate").unwrap();poll(&mut rt);
        assert_eq!(rt.state.history.bounds.last,progress);assert!(rt.find(&format!("entry-{progress}")).is_some());
        assert!(rt.state.live_history());assert!(rt.elements().iter().any(|e|e.text.as_deref()==Some("New agent response at the tail")),"unfocused arriving reply is visible in full, not stalled on a reveal prefix");
        assert!((rt.scroll_max_f64(&rt.state.history_key()).unwrap().1-rt.scroll_offset_f64(&rt.state.history_key()).unwrap().1).abs()<=1.);
        if let Some(dir)=std::env::var_os("AGENT_CHAT_HISTORY_REPAIR_PNG_DIR"){
            let mut painter=rune::render::cpu_boot::CpuPainter::new(1);painter.capture_subtree(&mut rt,"kit-root").unwrap().with_rgba(|w,h,b|image::save_buffer(std::path::Path::new(&dir).join("long-history-tail.png"),b,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
        }
        let key=rt.state.history_key();
        let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some("thumb")&&e.rect[2]>0.&&e.rect[3]>0.).unwrap().rect;
        let bottom=rt.scroll_offset_f64(&key).unwrap().1;
        rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_move(x+w/2.,y+h/2.-100.);rt.pointer_up(x+w/2.,y+h/2.-100.);settle(&mut rt);
        let up=rt.scroll_offset_f64(&key).unwrap().1;assert!(up<bottom-5.,"native thumb actually drags the history: {bottom} -> {up}");
        let next=store.send_pool_message(run,auth,&a,"Another message while reading above","tail-progress-2","intermediate").unwrap();poll(&mut rt);
        assert!(rt.scroll_offset_f64(&key).unwrap().1<rt.scroll_max_f64(&key).unwrap().1-5.);
        assert!(rt.find("history-jump-latest").is_some());assert!(rt.state.history.bounds.last==next||rt.state.history.bounds.has_newer);
    }

    #[test]
    fn native_disconnected_twelve_hour_pass_keeps_preceding_history_reachable(){
        use crate::store::{Store,OutboundRecipient};
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();store.authorize_synthetic_owner_for_acceptance();
        let chat=store.create_pool_chat("Disconnected 12h pass",true).unwrap();
        let (identity,worker)=store.connect_fresh_worker("gpt-6.2-sol",Some(1),None,None).unwrap();let run=&worker.run_id;let auth=&worker.runtime_token;
        let owner=|text:&str|{let m=store.send_user_to_recipient(&chat,Some(OutboundRecipient::Identity(&identity)),text,&[],None).unwrap();let state=store.pool_runtime_state(run,auth).unwrap();let a=state["assignment"]["id"].as_str().unwrap().to_owned();store.managed_inbox(run,auth,&a).unwrap();store.ack_managed_message(run,auth,&a,m).unwrap();(m,a)};
        let mut previous=0;
        for n in 0..76{let (m,a)=owner(&format!("Earlier task {n}"));let (r,_)=store.send_pool_composed_bound(run,auth,&a,&format!("Earlier response {n}"),&format!("previous-{n}"),"final",None,Some(m)).unwrap();previous=r;}
        let (first,a)=owner("A twelve-hour task starts here");
        let root=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();store.set_project_root(&chat,Some(&root)).unwrap();
        let scope=store.code_scope(run,auth,&a).unwrap();let mut member=0;let mut last_tool=0;
        for n in 0..591{
            if n<39{member=store.send_pool_message(run,auth,&a,&format!("Hidden progress {n}"),&format!("disconnect-progress-{n}"),"intermediate").unwrap();}
            let id=store.begin_code_observation(run,auth,&a,&format!("disconnect-tool-{n}"),"return 23;",&scope).unwrap();last_tool=id;
            store.publish_code_observation(id,&format!("disconnect-tool-{n}"),"Fixture settled tool".into(),1,Some(("completed",None))).unwrap();
        }
        let pass=store.agent_passes_for_rows(&chat,&[member]).unwrap()[&member].id;
        store.finish_exit().unwrap();store.fixture_closed_pass_elapsed(pass,43_272_000).unwrap();
        let record=store.agent_passes_for_rows(&chat,&[member]).unwrap()[&member].clone();assert_eq!(record.outcome,"disconnected");assert!(record.final_message_id.is_none());assert_eq!(record.member_count,630);assert_eq!(record.tool_count,591);
        let mut projection=crate::store::HistoryProjection::default();
        let now=std::time::Instant::now();projection.refresh_desktop(&store,&chat,crate::store::HistoryRequest::Latest,crate::store::ToolDetails::default(),None,crate::store::LiveWindowPolicy::FollowTail,crate::store::DesktopPassSpec::default(),None).unwrap();
        let collapsed=projection.desktop_materialization.clone();assert_eq!(collapsed.inner,0);assert_eq!(collapsed.decoded,collapsed.selected);assert!(collapsed.selected<=80);assert!(projection.rows.iter().all(|m|m.id<=first));
        let raw=store.history_page(&chat,crate::store::HistoryRequest::Latest,&[]).unwrap().0;assert!(raw.len()>630);
        println!("12h before raw rows={}, compact outer decoded={} bytes={} inner={} elapsed={:?}",raw.len(),collapsed.decoded,collapsed.decoded_text_bytes,collapsed.inner,now.elapsed());
        let mut s=State::new(store.clone(),"fixture".into());s.set_ui_language(UiLanguage::Russian);s.active=Some(chat.clone());s.refresh();
        let mut rt=rune::Runtime::new(s,super::super::view,(1080.,710.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..28{rt.frame(0.016);}};
        settle(&mut rt);let key=rt.state.history_key();
        assert!(rt.state.history.bounds.first<=previous);assert!(rt.state.history.bounds.has_older);
        assert!(rt.find(&format!("pass-header-{pass}")).is_some());
        let capture=|rt:&mut rune::Runtime<State>,name:&str|if let Some(dir)=std::env::var_os("AGENT_CHAT_HISTORY_REPAIR_PNG_DIR"){
            let mut painter=rune::render::cpu_boot::CpuPainter::new(1);painter.capture_subtree(rt,"kit-root").unwrap().with_rgba(|w,h,b|image::save_buffer(std::path::Path::new(&dir).join(name),b,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
        };
        capture(&mut rt,"disconnected-12h-before.png");
        let [x,y,w,h]=rt.elements().into_iter().find(|e|e.key.as_deref()==Some(key.as_str())).unwrap().rect;
        let bottom=rt.scroll_offset_f64(&key).unwrap().1;
        assert!(bottom>100.,"visible preceding context must give real scrollbar range");
        rt.wheel(x+w/2.,y+h/2.,160.);settle(&mut rt);for _ in 0..2{rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(&mut rt);}
        assert!(rt.state.history.bounds.first<=previous,"collapsed disconnected pass prevented preceding page: {:?}",rt.state.history.bounds);
        assert!(rt.scroll_offset_f64(&key).unwrap().1<bottom-5.);
        let earlier_visible=rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref().and_then(|k|k.strip_prefix("entry-")).and_then(|k|k.parse::<i64>().ok()).is_some_and(|id|id<first));
        assert!(earlier_visible,"prior turn must actually mount while scrolling above the pass");
        capture(&mut rt,"disconnected-12h-older.png");
        // Expand in the existing scrollport, then navigate several pages with
        // actual wheel gestures; no page/next-button click is used.
        rt.update(|s,tx|tx.scroll_to_bottom_instant(s.history_key()));settle(&mut rt);
        let toggle=format!("pass-toggle-{pass}");let click=|rt:&mut rune::Runtime<State>,key:&str|{let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap().rect;rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);};
        click(&mut rt,&toggle);
        let page=rt.state.history.inner_pages.get(&pass).unwrap();assert!(page.weight()<=crate::store::INNER_WINDOW_PX);assert!(page.has_newer);let first_page=rt.state.history.desktop_materialization.clone();assert_eq!(first_page.inner,page.ids.len());assert!(first_page.decoded<=page.ids.len());assert!(rt.state.history.rows.len()<=collapsed.selected+page.ids.len());
        let mut starts=std::collections::BTreeSet::from([page.units[0].id]);
        println!("first inner page: {:?}",first_page);
        capture(&mut rt,"disconnected-12h-expanded.png");
        for _ in 0..45{
            rt.wheel(x+w/2.,y+h/2.,-420.);settle(&mut rt);for _ in 0..2{rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(&mut rt);}
            let page=rt.state.history.inner_pages.get(&pass).unwrap();starts.insert(page.units[0].id);assert!(page.weight()<=crate::store::INNER_WINDOW_PX);assert!(rt.state.history.rows.len()<=collapsed.selected+page.ids.len());
            if starts.len()>=2{break;}
        }
        assert!(starts.len()>=2,"automatic inner forward scroll stalled: starts={starts:?}, page={:?}, edges={:?}, offset={:?}/{:?}",rt.state.history.inner_pages[&pass],rt.state.visible_inner_edges,rt.scroll_offset_f64(&key),rt.scroll_max_f64(&key));
        let latest_start=rt.state.history.inner_pages[&pass].units.first().unwrap().id;
        for _ in 0..25{rt.wheel(x+w/2.,y+h/2.,420.);settle(&mut rt);for _ in 0..2{rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(&mut rt);}if rt.state.history.inner_pages[&pass].units[0].id<latest_start{break;}}
        assert!(rt.state.history.inner_pages[&pass].units[0].id<latest_start,"automatic backward inner scroll stalled: starts={starts:?}, page={:?}, edges={:?}, offset={:?}/{:?}",rt.state.history.inner_pages[&pass],rt.state.visible_inner_edges,rt.scroll_offset_f64(&key),rt.scroll_max_f64(&key));
        println!("automatic inner page starts={starts:?}, final materialization={:?}",rt.state.history.desktop_materialization);
        capture(&mut rt,"disconnected-12h-paged.png");
        rt.update(|s,tx|s.reveal_history_search_result(last_tool,tx));settle(&mut rt);
        assert!(rt.state.history.inner_pages[&pass].ids.contains(&last_tool));assert!(rt.find(&format!("tool-entry-{last_tool}")).is_some(),"exact hidden tool search reveal");assert!(rt.state.history.rows.len()<=collapsed.selected+rt.state.history.inner_pages[&pass].ids.len());
        // Collapse evicts the inner bodies and parsed rows rather than hiding them.
        rt.update(|s,tx|tx.scroll_center_in_instant(s.history_key(),format!("history-rows/pass-header-{pass}")));settle(&mut rt);click(&mut rt,&toggle);
        assert!(!rt.state.history.inner_pages.contains_key(&pass));assert!(rt.state.history.rows.len()<=collapsed.selected);assert!(!rt.state.parsed.contains_key(&member));

    }

    #[test]
    fn native_weighted_group_130_calls_is_one_collapsed_visual_row(){
        use crate::store::{Store,OutboundRecipient};use crate::local_tool::Operation;use crate::coding::Tool;
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();store.authorize_synthetic_owner_for_acceptance();
        let chat=store.create_pool_chat("130-call visual fixture",true).unwrap();let (identity,worker)=store.connect_fresh_worker("gpt-6.2-sol",Some(1),None,None).unwrap();let run=&worker.run_id;let auth=&worker.runtime_token;
        let owner=store.send_user_to_recipient(&chat,Some(OutboundRecipient::Identity(&identity)),"Inspect the project",&[],None).unwrap();let state=store.pool_runtime_state(run,auth).unwrap();let a=state["assignment"]["id"].as_str().unwrap();store.managed_inbox(run,auth,a).unwrap();store.ack_managed_message(run,auth,a,owner).unwrap();
        let root=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();store.set_project_root(&chat,Some(&root)).unwrap();let scope=store.code_scope(run,auth,a).unwrap();
        let prose=store.send_pool_message(run,auth,a,"I will inspect the relevant code.","130-progress","intermediate").unwrap();
        let create=|n:usize|{let key=format!("visual-130-{n}");let id=store.begin_code_observation(run,auth,a,&key,"return 23;",&scope).unwrap();store.publish_code_observation(id,&key,format!("Result for operation {n}"),1,Some(("completed",None))).unwrap();let operation=match n {
            0..=104=>Operation::ReadFiles{files:vec![]},
            105..=117=>Operation::Terminal{backend:crate::terminal::Backend::PowerShell,command:"Get-ChildItem".into(),timeout_seconds:30},
            118..=125=>Operation::Coding{tool:Tool::Search{path:".".into(),query:"fixture".into(),scope:"text".into(),limit:5,options:Default::default(),assignment_key:String::new()}},
            126..=127=>Operation::ReadFile{path:"fixture.rs".into()},
            _=>Operation::ApplyPatch{patch:"*** Begin Patch\n*** End Patch".into()},
        };store.fixture_visible_history_call(id,operation,if n==129{673}else{10},"succeeded").unwrap();id};
        let ids=(0..130).map(create).collect::<Vec<_>>();let gid=ids[0];let pass=store.agent_passes_for_rows(&chat,&[prose]).unwrap()[&prose].id;
        let mut state=State::new(store.clone(),"fixture".into());state.set_ui_language(UiLanguage::Russian);state.active=Some(chat.clone());state.focused=true;state.refresh();
        let mut rt=rune::Runtime::new(state,super::super::view,(1080.,710.),rune::Env::new(true,1.));let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..28{rt.frame(0.016);}};let poll=|rt:&mut rune::Runtime<State>|{rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(rt);};settle(&mut rt);
        let capture=|rt:&mut rune::Runtime<State>,name:&str|if let Some(dir)=std::env::var_os("AGENT_CHAT_HISTORY_REPAIR_PNG_DIR"){let mut painter=rune::render::cpu_boot::CpuPainter::new(1);painter.capture_subtree(rt,"kit-root").unwrap().with_rgba(|w,h,b|image::save_buffer(std::path::Path::new(&dir).join(name),b,w,h,image::ColorType::Rgba8).unwrap()).unwrap();};
        let page=&rt.state.history.inner_pages[&pass];assert!(!page.has_older&&!page.has_newer);assert_eq!(page.units.len(),2);assert_eq!(page.units[1].px,30);assert_eq!(page.groups[&gid].total,130);assert!(page.groups[&gid].children.is_empty());assert_eq!(page.groups[&gid].headline,ids[129]);assert!(page.ids.len()<=4);
        let group=crate::tool_timeline::find_group(&rt.state.tool_timeline,&rt.state.history.rows,gid).unwrap();assert_eq!(group.total_count(),130);assert_eq!(group.headline().title(),"apply_patch");assert_eq!(group.headline().call.as_ref().unwrap().elapsed_ms,Some(673));assert!(group.calls.len()<=3);assert_eq!(group.child_count(),0);
        let text=rt.elements().iter().filter_map(|e|e.text.clone()).collect::<Vec<_>>();assert!(text.iter().any(|t|t.contains("130 вызовов")),"{text:?}");assert!(!text.iter().any(|t|t.contains("загружено")));assert!(rt.find(&format!("pass-inner-edge-{pass}-older")).is_none());assert!(rt.find(&format!("pass-inner-edge-{pass}-newer")).is_none());
        println!("collapsed 130: visual units {}, group weight {}px, materialization {:?}",page.units.len(),page.units[1].px,rt.state.history.desktop_materialization);capture(&mut rt,"weighted-130-collapsed.png");
        // Counts and headline are over the entire durable run, even when
        // these middle operations have no materialized summary yet.
        for (mid,status) in [(ids[10],"running"),(ids[11],"pending"),(ids[12],"failed")]{store.fixture_visible_history_call(mid,Operation::ReadFiles{files:vec![]},10,status).unwrap();}poll(&mut rt);
        let g=crate::tool_timeline::find_group(&rt.state.tool_timeline,&rt.state.history.rows,gid).unwrap();assert_eq!(g.headline().id,ids[10]);assert_eq!((g.running_count(),g.pending_count(),g.review_count(),g.issue_count()),(1,1,1,1));assert!(g.calls.len()<=3);
        for mid in [ids[10],ids[11],ids[12]]{store.fixture_visible_history_call(mid,Operation::ReadFiles{files:vec![]},10,"succeeded").unwrap();}poll(&mut rt);
        let header=format!("tool-group-header-{gid}");let click=|rt:&mut rune::Runtime<State>,key:&str|{let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap().rect;rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);};
        click(&mut rt,&header);let initial=&rt.state.history.inner_pages[&pass];assert!(initial.has_newer);assert_eq!(initial.groups[&gid].children[0],gid);assert!(initial.groups[&gid].children.len()>64);assert!(initial.groups[&gid].children.len()<130);assert!(initial.weight()<=crate::store::INNER_WINDOW_PX);let loaded_first=initial.groups[&gid].children.clone();capture(&mut rt,"weighted-130-expanded.png");
        let key=rt.state.history_key();let [x,y,w,h]=rt.elements().into_iter().find(|e|e.key.as_deref()==Some(key.as_str())).unwrap().rect;
        let mut reached_64=false;for _ in 0..45{rt.wheel(x+w/2.,y+h/2.,-420.);settle(&mut rt);poll(&mut rt);poll(&mut rt);reached_64|=rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some(&format!("tool-entry-{}",ids[65])));let page=&rt.state.history.inner_pages[&pass];if !page.has_newer{break;}}
        let last=&rt.state.history.inner_pages[&pass];assert!(reached_64,"wheel never actually mounted the 66th child");assert!(!last.has_newer,"wheel did not reach tail: {last:?}");assert_eq!(last.groups[&gid].children.last(),Some(&ids[129]));assert_eq!(last.groups[&gid].total,130);assert_eq!(crate::tool_timeline::find_group(&rt.state.tool_timeline,&rt.state.history.rows,gid).unwrap().id(),gid);let tail_start=last.groups[&gid].children[0];assert!(tail_start>gid);capture(&mut rt,"weighted-130-tail.png");
        for _ in 0..40{rt.wheel(x+w/2.,y+h/2.,420.);settle(&mut rt);poll(&mut rt);poll(&mut rt);if rt.state.history.inner_pages[&pass].groups[&gid].children[0]<tail_start{break;}}assert!(rt.state.history.inner_pages[&pass].groups[&gid].children[0]<tail_start);
        let older=rt.state.history.inner_pages[&pass].groups[&gid].children.clone();let extra=create(130);poll(&mut rt);assert_eq!(rt.state.history.inner_pages[&pass].groups[&gid].total,131);assert_eq!(rt.state.history.inner_pages[&pass].groups[&gid].children,older);assert!(!older.contains(&extra));
        rt.update(|s,tx|s.reveal_history_search_result(ids[129],tx));settle(&mut rt);assert!(rt.find(&format!("tool-entry-{}",ids[129])).is_some());assert_eq!(rt.state.expanded_tools.get(&ids[129]),Some(&gid));
        rt.update(|s,tx|tx.scroll_center_in_instant(s.history_key(),format!("history-rows/tool-group-{gid}")));settle(&mut rt);click(&mut rt,&header);assert_eq!(rt.state.history.inner_pages[&pass].groups[&gid].total,131);assert!(rt.state.history.inner_pages[&pass].groups[&gid].children.is_empty());assert!(rt.state.history.inner_pages[&pass].ids.len()<=4);
        println!("expanded first children={} weight={}px, tail first id={} stable group={}, appended id={extra}",loaded_first.len(),loaded_first.len()*30,tail_start,gid);
    }

    #[test]
    fn native_long_mixed_pass_scroll_stability_400_calls(){
        use crate::store::{Store,OutboundRecipient};use crate::local_tool::Operation;
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();store.authorize_synthetic_owner_for_acceptance();
        let chat=store.create_pool_chat("Long mixed native fixture",true).unwrap();let (identity,w)=store.connect_fresh_worker("fixture",Some(1),None,None).unwrap();let run=&w.run_id;let auth=&w.runtime_token;
        let owner=store.send_user_to_recipient(&chat,Some(OutboundRecipient::Identity(&identity)),"Inspect",&[],None).unwrap();let state=store.pool_runtime_state(run,auth).unwrap();let a=state["assignment"]["id"].as_str().unwrap();store.managed_inbox(run,auth,a).unwrap();store.ack_managed_message(run,auth,a,owner).unwrap();
        let root=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();store.set_project_root(&chat,Some(&root)).unwrap();let scope=store.code_scope(run,auth,a).unwrap();
        let prose=|n:usize|{let body=(0..12+n%3).map(|i|format!("Fixture report {n}, paragraph {i}: substantive text for a long realistic document.\n\n")).collect::<String>();store.send_pool_message(run,auth,a,&body,&format!("mixed-prose-{n}"),"intermediate").unwrap()};
        let create=|n:usize|{let request=format!("mixed-call-{n}");let id=store.begin_code_observation(run,auth,a,&request,"return 23;",&scope).unwrap();store.publish_code_observation(id,&request,format!("Fixture output {n}"),1,Some(("completed",None))).unwrap();store.fixture_visible_history_call(id,Operation::ReadFiles{files:vec![]},10,"succeeded").unwrap();id};
        let p0=prose(0);let first=(0..200).map(create).collect::<Vec<_>>();let p1=prose(1);let p2=prose(2);let second=(200..400).map(create).collect::<Vec<_>>();let p3=prose(3);let p4=prose(4);let p5=prose(5);let pass=store.agent_passes_for_rows(&chat,&[p0]).unwrap()[&p0].id;
        let mut state=State::new(store.clone(),"fixture".into());state.active=Some(chat.clone());state.focused=true;state.refresh();let mut rt=rune::Runtime::new(state,super::super::view,(1080.,710.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..28{rt.frame(0.016);}};let poll=|rt:&mut rune::Runtime<State>|{rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(rt);};settle(&mut rt);
        let key=rt.state.history_key();let [x,y,w,h]=rt.elements().into_iter().find(|e|e.key.as_deref()==Some(key.as_str())).unwrap().rect;
        let capture=|rt:&mut rune::Runtime<State>,name:&str|if let Some(dir)=std::env::var_os("AGENT_CHAT_HISTORY_REPAIR_PNG_DIR"){let mut painter=rune::render::cpu_boot::CpuPainter::new(1);painter.capture_subtree(rt,"kit-root").unwrap().with_rgba(|w,h,b|image::save_buffer(std::path::Path::new(&dir).join(name),b,w,h,image::ColorType::Rgba8).unwrap()).unwrap();};
        let visible=|rt:&mut rune::Runtime<State>|rt.elements().into_iter().filter(|e|!e.exiting&&e.rect[1]<y+h&&e.rect[1]+e.rect[3]>y).filter_map(|e|{let k=e.key?;if k.starts_with("entry-")||k.starts_with("tool-group-")&&!k.starts_with("tool-group-header-")||k.starts_with("tool-entry-"){Some((k,e.rect[1]))}else{None}}).collect::<std::collections::BTreeMap<_,_>>();
        let mut seen=std::collections::BTreeSet::new();let mut transitions=0;let mut max_jump=0f32;let mut lost=0usize;
        capture(&mut rt,"mixed-400-initial.png");
        // While reading within the live tail window (not yet at its older
        // boundary), a streaming peer appends a sizable prose row. This is
        // the dangerous case: geometry must not repaginate to the new tail.
        rt.wheel(x+w/2.,y+h/2.,180.);settle(&mut rt);let prior=visible(&mut rt);let prior_start=rt.state.history.inner_pages[&pass].units[0].id;let before_append=rt.scroll_offset_f64(&key).unwrap().1;
        let p6=prose(6);let p7=prose(7);let p8=prose(8);poll(&mut rt);poll(&mut rt);let appended=visible(&mut rt);let appended_start=rt.state.history.inner_pages[&pass].units[0].id;
        let common=prior.iter().filter_map(|(k,y)|appended.get(k).map(|v|(k,(y-v).abs()))).collect::<Vec<_>>();println!("mixed live append while reading: start {prior_start}->{appended_start}; offset {before_append}->{:?}; visible before {prior:?} after {appended:?}; common {common:?}",rt.scroll_offset_f64(&key));capture(&mut rt,"mixed-400-live-append.png");
        assert_eq!(prior_start,appended_start,"live append repaged a history window while the user was reading");assert!(!common.is_empty());assert!(common.iter().all(|(_,d)|*d<=2.),"live append moved visible rows: {common:?}");
        for (i,d) in std::iter::repeat_n(100.,40).chain(std::iter::repeat_n(-100.,40)).chain(std::iter::repeat_n(420.,15)).chain(std::iter::repeat_n(-420.,15)).enumerate(){
            rt.wheel(x+w/2.,y+h/2.,d);settle(&mut rt);let before=visible(&mut rt);let old_page=rt.state.history.inner_pages[&pass].units.iter().map(|u|u.id).collect::<Vec<_>>();
            poll(&mut rt);poll(&mut rt);let after=visible(&mut rt);let new_page=rt.state.history.inner_pages[&pass].units.iter().map(|u|u.id).collect::<Vec<_>>();seen.extend(after.keys().cloned());
            if old_page!=new_page{transitions+=1;let drift=before.iter().filter_map(|(key,y)|after.get(key).map(|other|(key,(y-other).abs()))).min_by(|a,b|a.1.total_cmp(&b.1));if let Some((_,d))=drift{max_jump=max_jump.max(d);}else if !before.is_empty()&&!after.is_empty(){lost+=1;}println!("mixed scroll {i}: delta {d}, page {:?} -> {:?}, common={drift:?}, offset {:?}",old_page,new_page,rt.scroll_offset_f64(&key));if drift.is_some_and(|(_,d)|d>2.){println!("mixed drift before={before:?} after={after:?}");capture(&mut rt,&format!("mixed-drift-{i}.png"));}if transitions==1{capture(&mut rt,"mixed-400-first-page-transition.png");}}
            if i==12{store.fixture_visible_history_call(second[57],Operation::ReadFiles{files:vec![]},10,"running").unwrap();poll(&mut rt);store.fixture_visible_history_call(second[57],Operation::ReadFiles{files:vec![]},12,"succeeded").unwrap();poll(&mut rt);}
        }
        println!("mixed-400 collapsed transitions={transitions} max_shared_drift={max_jump} lost_anchors={lost} seen={seen:?}");capture(&mut rt,"mixed-400-collapsed-tail.png");
        for p in [p0,p1,p2,p3,p4,p5,p6,p7,p8]{assert!(seen.contains(&format!("entry-{p}")),"never visibly mounted prose {p}");}
        for gid in [first[0],second[0]]{assert!(seen.contains(&format!("tool-group-{gid}")),"never visibly mounted collapsed group {gid}");}
        assert_eq!(lost,0,"lost visible anchor while changing inner pages");assert!(max_jump<=2.,"inner page changes moved shared anchor by {max_jump}px");
        // Explicit expansion preserves the clicked header and actual wheel
        // reaches children across a 200-call group, then back to prose.
        let gid=first[0];rt.update(|s,tx|s.reveal_history_search_result(p0,tx));settle(&mut rt);rt.update(|s,tx|tx.scroll_center_in_instant(s.history_key(),format!("history-rows/tool-group-{gid}")));settle(&mut rt);
        let header=format!("tool-group-header-{gid}");let position=|rt:&mut rune::Runtime<State>|rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(header.as_str())).unwrap().rect;let [hx,hy,hw,hh]=position(&mut rt);rt.pointer_down(hx+hw/2.,hy+hh/2.);rt.pointer_up(hx+hw/2.,hy+hh/2.);settle(&mut rt);let after=position(&mut rt);assert!((after[1]-hy).abs()<=2.,"expanded header drift {}",(after[1]-hy).abs());capture(&mut rt,"mixed-400-expanded.png");
        let mut reached=std::collections::BTreeSet::new();for _ in 0..65{rt.wheel(x+w/2.,y+h/2.,-420.);settle(&mut rt);poll(&mut rt);poll(&mut rt);reached.extend(visible(&mut rt).keys().cloned());if reached.contains(&format!("entry-{p1}")){break;}}assert!(reached.contains(&format!("tool-entry-{}",first[150])));assert!(reached.contains(&format!("entry-{p1}")));capture(&mut rt,"mixed-400-expanded-later.png");
    }

    #[test]
    fn native_weighted_prose_tracks_line_count_and_measured_height(){
        use crate::store::{Store,OutboundRecipient};let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();store.authorize_synthetic_owner_for_acceptance();
        let chat=store.create_pool_chat("Weighted prose fixture",true).unwrap();let (identity,worker)=store.connect_fresh_worker("gpt-6.2-sol",Some(1),None,None).unwrap();let run=&worker.run_id;let auth=&worker.runtime_token;
        let owner=store.send_user_to_recipient(&chat,Some(OutboundRecipient::Identity(&identity)),"Compare the visual weight",&[],None).unwrap();let state=store.pool_runtime_state(run,auth).unwrap();let a=state["assignment"]["id"].as_str().unwrap();store.managed_inbox(run,auth,a).unwrap();store.ack_managed_message(run,auth,a,owner).unwrap();
        let short=store.send_pool_message(run,auth,a,"Short text","weighted-short","intermediate").unwrap();let body=(0..35).map(|i|format!("Line {i}\n\n")).collect::<String>();let long=store.send_pool_message(run,auth,a,&body,"weighted-long","intermediate").unwrap();
        let pass=store.agent_passes_for_rows(&chat,&[short]).unwrap()[&short].id;let mut s=State::new(store.clone(),"fixture".into());s.active=Some(chat.clone());s.refresh();let mut rt=rune::Runtime::new(s,super::super::view,(1080.,710.),rune::Env::new(true,1.));let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..28{rt.frame(0.016);}};settle(&mut rt);
        let page=&rt.state.history.inner_pages[&pass];let px=|mid|page.units.iter().find(|u|u.id==mid).unwrap().px;let (sw,lw)=(px(short),px(long));assert!(lw>sw*10,"weights short={sw}, long={lw}");assert!(page.weight()<=crate::store::INNER_WINDOW_PX);
        let measure=|rt:&mut rune::Runtime<State>,mid:i64|{let row=format!("entry-{mid}");rt.update(|s,tx|tx.scroll_center_in_instant(s.history_key(),format!("history-rows/{row}")));settle(rt);rt.elements().iter().find(|e|!e.exiting&&e.key.as_deref()==Some(row.as_str())).unwrap().rect[3]};let sh=measure(&mut rt,short);let lh=measure(&mut rt,long);assert!(lh>sh*5.,"native measured short={sh} long={lh}");println!("weighted prose estimate short={sw}px long={lw}px; native measured short={sh}px long={lh}px");
    }

    #[test]
    fn native_weighted_user_disclosure_charges_only_visible_excerpt_until_open(){
        use crate::store::{Store,OutboundRecipient};let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();store.authorize_synthetic_owner_for_acceptance();
        let chat=store.create_pool_chat("Weighted steering preview",true).unwrap();let (identity,worker)=store.connect_fresh_worker("gpt-6.2-sol",Some(1),None,None).unwrap();let run=&worker.run_id;let auth=&worker.runtime_token;
        let owner=store.send_user_to_recipient(&chat,Some(OutboundRecipient::Identity(&identity)),"Start",&[],None).unwrap();let state=store.pool_runtime_state(run,auth).unwrap();let a=state["assignment"]["id"].as_str().unwrap();store.managed_inbox(run,auth,a).unwrap();store.ack_managed_message(run,auth,a,owner).unwrap();let progress=store.send_pool_message(run,auth,a,"Progress","weighted-steer-progress","intermediate").unwrap();
        let body=(0..100).map(|i|format!("Steering paragraph {i}\n\n")).collect::<String>();let mid=store.send_user_to_recipient(&chat,Some(OutboundRecipient::Identity(&identity)),&body,&[],None).unwrap();store.managed_inbox(run,auth,a).unwrap();store.ack_managed_message(run,auth,a,mid).unwrap();
        let pass=store.agent_passes_for_rows(&chat,&[progress]).unwrap()[&progress].id;let mut s=State::new(store.clone(),"fixture".into());s.active=Some(chat.clone());s.refresh();let mut rt=rune::Runtime::new(s,super::super::view,(1080.,710.),rune::Env::new(true,1.));let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..28{rt.frame(0.016);}};settle(&mut rt);
        let weight=|rt:&rune::Runtime<State>|rt.state.history.inner_pages[&pass].units.iter().find(|u|u.id==mid).unwrap().px;let folded=weight(&rt);assert!(folded<500);assert!(rt.find(&format!("user-message-preview-{mid}")).is_some());let toggle=format!("user-message-toggle-{mid}");
        let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(toggle.as_str())).unwrap().rect;rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(&mut rt);
        assert!(rt.state.expanded_user_messages.contains(&mid));let expanded=weight(&rt);assert!(expanded>folded*4);assert!(rt.state.history.inner_pages[&pass].weight()<=crate::store::INNER_WINDOW_PX);assert!(!rt.state.history.inner_pages[&pass].has_newer);println!("folded steering visual weight {folded}px -> {expanded}px when explicitly opened");
    }

    #[test]
    fn native_active_inner_history_keeps_old_page_then_resumes_live_tail(){
        use crate::store::{Store,OutboundRecipient};
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();store.authorize_synthetic_owner_for_acceptance();
        let chat=store.create_pool_chat("Active paged pass",true).unwrap();
        let (identity,worker)=store.connect_fresh_worker("gpt-6.2-sol",Some(1),None,None).unwrap();let run=&worker.run_id;let auth=&worker.runtime_token;
        let first=store.send_user_to_recipient(&chat,Some(OutboundRecipient::Identity(&identity)),"Active task",&[],None).unwrap();
        let state=store.pool_runtime_state(run,auth).unwrap();let a=state["assignment"]["id"].as_str().unwrap();store.managed_inbox(run,auth,a).unwrap();store.ack_managed_message(run,auth,a,first).unwrap();
        let ids:Vec<_>=(0..100).map(|n|store.send_pool_message(run,auth,a,&format!("Progress row {n}"),&format!("active-page-{n}"),"intermediate").unwrap()).collect();
        let pass=store.agent_passes_for_rows(&chat,&[ids[0]]).unwrap()[&ids[0]].id;
        let mut state=State::new(store.clone(),"fixture".into());state.active=Some(chat.clone());state.focused=true;state.refresh();
        let mut rt=rune::Runtime::new(state,super::super::view,(1080.,710.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..28{rt.frame(0.016);}};
        let poll=|rt:&mut rune::Runtime<State>|{rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(rt);};
        settle(&mut rt);assert_eq!(rt.state.history.inner_pages[&pass].ids.last(),ids.last());
        rt.update(|s,tx|s.reveal_history_search_result(ids[5],tx));settle(&mut rt);poll(&mut rt);
        assert!(rt.state.history.inner_pages[&pass].has_newer);let older=rt.state.history.inner_pages[&pass].ids.clone();let key=rt.state.history_key();let y=rt.scroll_offset_f64(&key).unwrap().1;
        let added=store.send_pool_message(run,auth,a,"New progress during old page","active-page-new","intermediate").unwrap();poll(&mut rt);
        assert_eq!(rt.state.history.inner_pages[&pass].ids,older);assert!(!rt.state.history.rows.iter().any(|m|m.id==added));
        assert!((rt.scroll_offset_f64(&key).unwrap().1-y).abs()<=1.0);assert!(rt.find("history-jump-latest").is_some());
        let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some("history-jump-latest")).unwrap().rect;
        rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(&mut rt);poll(&mut rt);
        assert_eq!(rt.state.history.inner_pages[&pass].ids.last(),Some(&added));assert!(!rt.state.history.inner_pages[&pass].has_newer);let key=rt.state.history_key();
        let subsequent=store.send_pool_message(run,auth,a,"New progress at live tail","active-page-next","intermediate").unwrap();poll(&mut rt);
        assert_eq!(rt.state.history.inner_pages[&pass].ids.last(),Some(&subsequent));assert!(rt.find(&format!("entry-{subsequent}")).is_some());
        assert!((rt.scroll_max_f64(&key).unwrap().1-rt.scroll_offset_f64(&key).unwrap().1).abs()<=1.0);
    }

    #[test]
    fn native_pass_recovery_preserves_four_accepted_clarifications(){
        use crate::store::{Store,OutboundRecipient};
        use rune::render::{Gpu,OFFSCREEN_FORMAT,Offscreen,Renderer};
        let root=std::env::current_dir().unwrap().join("target").join(format!("pass-recovery-{}",uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();let path=root.join("fixture.sqlite3");
        let store=Store::open_with_desktop(&path,true).unwrap();store.authorize_synthetic_owner_for_acceptance();
        let chat=store.create_pool_chat("Recovery history fixture",false).unwrap();
        let other=store.create_pool_chat("Other history",false).unwrap();
        let (identity,worker)=store.connect_fresh_worker("gpt-6.2-sol",Some(1),None,None).unwrap();
        let run=worker.run_id.clone();let a=store.assign_pool_runtime(&run,&chat).unwrap();let auth=&worker.runtime_token;
        let owner=|text:&str|{
            let mid=store.send_user_to_recipient(&chat,Some(OutboundRecipient::Assignment(&a.id)),text,&[],None).unwrap();
            store.managed_inbox(&run,auth,&a.id).unwrap();store.ack_managed_message(&run,auth,&a.id,mid).unwrap();mid
        };
        let first=owner("Initial task");
        let progress=store.send_pool_message(&run,auth,&a.id,"Work started","recovery-progress","intermediate").unwrap();
        let steering:Vec<_>=(1..=4).map(|i|owner(&format!("Clarification {i}"))).collect();
        let pass=store.agent_passes_for_rows(&chat,&[progress]).unwrap()[&progress].clone();let id=pass.id;
        assert_eq!(pass.steering_count,4);
        let mut state=State::new(store.clone(),"http://127.0.0.1:0/mcp".into());state.set_ui_language(UiLanguage::Russian);state.active=Some(chat.clone());state.refresh();
        let mut rt=rune::Runtime::new(state,super::super::view,(1120.,1080.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..28{rt.frame(0.016);}};
        let exists=|rt:&rune::Runtime<State>,key:String|rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some(key.as_str()));
        let mut gpu=if std::env::var("AGENT_CHAT_RECOVERY_PASS_CAPTURE").as_deref()==Ok("1"){
            let g=Gpu::test_headless().expect("offscreen Rune GPU");let renderer=Renderer::new(&g.device,OFFSCREEN_FORMAT);let surface=Offscreen::new(&g.device,1120,1080);Some((g,renderer,surface))
        }else{None};
        let capture=|rt:&mut rune::Runtime<State>,name:&str,gpu:&mut Option<(Gpu,Renderer,Offscreen)>|{
            if let Some((g,renderer,surface))=gpu.as_mut(){
                let path=std::path::Path::new("target").join(name);
                rt.update(|_,tx|tx.capture_frame(move |_:&mut State,r,_|{let p=r.unwrap();image::save_buffer(path.clone(),&p.rgba,p.width,p.height,image::ColorType::Rgba8).unwrap();}));
                rt.frame(0.016);renderer.render_runtime_to_offscreen(&g.device,&g.queue,surface,rt);rt.frame(0.016);
            }
        };
        settle(&mut rt);assert!(steering.iter().all(|mid|exists(&rt,format!("entry-{mid}"))));
        assert!(exists(&rt,format!("entry-{first}")));capture(&mut rt,"recovery-pass-before.png",&mut gpu);
        drop(rt);store.retire_mcp_transport(&run,auth).unwrap();store.finish_exit().unwrap();drop(store);
        let store=Store::open_with_desktop(&path,true).unwrap();store.authorize_synthetic_owner_for_acceptance();store.queue_pool_replacement(&run,"restore").unwrap();
        let transport=[27u8;32];let restored=store.request_agent_recovery(transport,Some(&identity),Some(1),None,None).unwrap();
        assert_eq!(restored["state"],"connected");assert_eq!(restored["recovery"]["second_owner_confirmation_required"],false);assert!(store.pool_snapshot().unwrap().recovery_requests.is_empty());
        assert_eq!(restored["assignment_id"],a.id);let token=restored["runtime_token"].as_str().unwrap();
        let messages=store.managed_inbox(&run,token,&a.id).unwrap();assert_eq!(messages.len(),5);
        let projected=store.agent_passes_for_rows(&chat,&steering).unwrap();
        assert!(steering.iter().all(|mid|projected[mid].id==id&&projected[mid].steering_count==4&&projected[mid].outcome=="disconnected"));
        assert!(store.agent_passes_for_rows(&other,&steering).unwrap().is_empty());
        assert!(!store.agent_passes_for_rows(&chat,&[first]).unwrap().contains_key(&first));
        let current=store.send_user_to_recipient(&chat,Some(OutboundRecipient::Assignment(&a.id)),"Continue with a new verified instruction",&[],None).unwrap();
        let page=store.managed_inbox(&run,token,&a.id).unwrap();let rev=page.iter().find(|m|m.id==current).unwrap().revision.unwrap();
        store.report_signature_check(&run,token,&a.id,current,rev,"checking").unwrap();
        let superseded=store.report_signature_check(&run,token,&a.id,current,rev,"verified").unwrap();assert_eq!(superseded.len(),5);
        let slot=store.pool_snapshot().unwrap().slots.into_iter().find(|s|s.run_id==run).unwrap();
        assert!(!slot.replacement_in_progress&&!slot.replacement_reserved);assert_eq!(slot.replacement_state.as_deref(),Some("confirmed"));
        assert_ne!(slot.status(),"Waiting for replacement connection");
        assert!(store.connect_fresh_worker("gpt-6.2-sol",Some(1),None,None).unwrap_err().contains("Slot has a live Worker"));
        let mut state=State::new(store.clone(),"http://127.0.0.1:0/mcp".into());state.set_ui_language(UiLanguage::Russian);state.active=Some(chat.clone());state.refresh();
        let mut rt=rune::Runtime::new(state,super::super::view,(1120.,1080.),rune::Env::new(true,1.));settle(&mut rt);
        assert!(exists(&rt,format!("entry-{first}"))&&exists(&rt,format!("entry-{current}")),"recovery rows={:?}, quiet={:?}, entries={:?}",rt.state.history.rows.iter().map(|m|(m.id,m.role.as_str())).collect::<Vec<_>>(),rt.state.quiet_passes.keys(),rt.elements().iter().filter_map(|e|e.key.as_deref()).filter(|k|k.starts_with("entry-")||k.starts_with("pass-header-")).collect::<Vec<_>>());
        assert!(steering.iter().all(|mid|!exists(&rt,format!("entry-{mid}"))));
        assert!(exists(&rt,format!("pass-steering-count-{id}")));
        capture(&mut rt,"recovery-pass-after-collapsed.png",&mut gpu);
        let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(&format!("pass-toggle-{id}"))).unwrap().rect;
        rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(&mut rt);
        assert!(steering.iter().all(|mid|exists(&rt,format!("entry-{mid}"))));assert!(exists(&rt,format!("entry-{progress}")));
        assert!(exists(&rt,format!("entry-{first}"))&&exists(&rt,format!("entry-{current}")),"recovery rows={:?}, quiet={:?}, entries={:?}",rt.state.history.rows.iter().map(|m|(m.id,m.role.as_str())).collect::<Vec<_>>(),rt.state.quiet_passes.keys(),rt.elements().iter().filter_map(|e|e.key.as_deref()).filter(|k|k.starts_with("entry-")||k.starts_with("pass-header-")).collect::<Vec<_>>());
        assert!(!rt.state.pass_by_row.contains_key(&current));capture(&mut rt,"recovery-pass-after-expanded.png",&mut gpu);
    }

    #[test]
    fn native_pass_russian_capture() {
        use crate::store::{Store,OutboundRecipient};
        use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
        if std::env::var("AGENT_CHAT_PASS_CAPTURE").as_deref()!=Ok("1"){return;}
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let chat=store.create_pool_chat("Проверка калькулятора",true).unwrap();
        let run=uuid::Uuid::new_v4().to_string();
        store.queue_pool_launch(&run,Some(&chat),None,"gpt-6.2-sol","worker",20).unwrap();
        let handoff=store.pool_handoff(&run).unwrap();
        let invitation=handoff["invitation"].as_str().unwrap();
        store.ack_pool_launch(&run,invitation,true).unwrap();
        let worker=store.connect_pool_runtime_fixture(&run,invitation).unwrap();
        let a=worker.assignment.as_ref().unwrap();
        let auth=&worker.runtime_token;
        let root=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
        store.set_project_root(&chat,Some(&root)).unwrap();
        let first=store.send_user_to_recipient(&chat,Some(OutboundRecipient::Assignment(&a.id)),"Проверь, правильно ли калькулятор складывает числа.",&[],None).unwrap();
        store.managed_inbox(&run,auth,&a.id).unwrap();
        store.ack_managed_message(&run,auth,&a.id,first).unwrap();
        let progress=store.send_pool_message(&run,auth,&a.id,"Проверяю сложение на положительных и отрицательных числах.","capture-progress","intermediate").unwrap();
        let scope=store.code_scope(&run,auth,&a.id).unwrap();
        let tool=store.begin_code_observation(&run,auth,&a.id,"calculator-check","return 16;",&scope).unwrap();
        store.publish_code_observation(tool,"calculator-check","3 checks passed".into(),154,Some(("completed",None))).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(2));
        let (answer,_)=store.send_pool_composed_bound(&run,auth,&a.id,"Сложение работает правильно. Все три проверки прошли: положительные числа, отрицательные числа и ноль.","capture-final","final",None,Some(first)).unwrap();
        let id=store.agent_passes_for_rows(&chat,&[tool]).unwrap()[&tool].id;
        let mut state=State::new(store,"http://127.0.0.1:0/mcp".into());
        state.set_ui_language(UiLanguage::Russian);state.active=Some(chat);state.refresh();
        let mut rt=rune::Runtime::new(state,super::super::view,(1000.,650.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>| {for _ in 0..28 {rt.frame(0.016);}};
        let gpu=Gpu::test_headless().expect("offscreen Rune GPU");
        let mut renderer=Renderer::new(&gpu.device,OFFSCREEN_FORMAT);
        let target=Offscreen::new(&gpu.device,1000,650);
        let capture=|rt:&mut rune::Runtime<State>, name:&str, renderer:&mut Renderer| {
            let path=std::path::Path::new("target").join(name);
            rt.update(|_,tx|tx.capture_frame(move |_:&mut State,r,_| {
                let p=r.unwrap();
                image::save_buffer(path.clone(),&p.rgba,p.width,p.height,image::ColorType::Rgba8).unwrap();
            }));
            rt.frame(0.016);
            renderer.render_runtime_to_offscreen(&gpu.device,&gpu.queue,&target,rt);
            rt.frame(0.016);
        };
        let has=|rt:&rune::Runtime<State>, key:String|rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some(key.as_str()));
        settle(&mut rt);
        assert!(!has(&rt,format!("entry-{progress}"))&&has(&rt,format!("entry-{answer}"))&&!has(&rt,format!("tool-group-{tool}")));
        capture(&mut rt,"Agent-Chat-pass-collapsed.png",&mut renderer);
        let toggle=format!("pass-toggle-{id}");
        let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(toggle.as_str())).unwrap().rect;
        rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);
        settle(&mut rt);
        assert!(has(&rt,format!("entry-{progress}"))&&has(&rt,format!("tool-group-{tool}")));
        assert!(!has(&rt,format!("copy-reply-{progress}")));
        assert!(!has(&rt,format!("copy-reply-{tool}")));
        assert!(!has(&rt,format!("copy-reply-{first}")));
        assert!(has(&rt,format!("copy-reply-{answer}")));
        let board=rune::clipboard::memory();
        rt.use_clipboard(&board);
        let copy=format!("copy-reply-{answer}");
        let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(copy.as_str())).unwrap().rect;
        rt.pointer_down(x+w/2.,y+h/2.);
        rt.pointer_up(x+w/2.,y+h/2.);
        settle(&mut rt);
        let expected=rt.state.history.rows.iter().find(|m|m.id==answer).unwrap();
        assert_eq!(board.text().as_deref().map(String::as_str),Some(expected.text.as_str()));

        capture(&mut rt,"Agent-Chat-final-copy-only.png",&mut renderer);
        let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(toggle.as_str())).unwrap().rect;
        rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);
        settle(&mut rt);
        assert!(!rt.state.expanded_completed_passes.contains(&id));
        assert!(!has(&rt,format!("entry-{progress}"))&&!has(&rt,format!("tool-group-{tool}"))&&has(&rt,format!("entry-{answer}")));
    }

    fn capture_activity_fixture(rt:&mut rune::Runtime<State>,name:&str){
        if let Some(dir)=std::env::var_os("AGENT_CHAT_SETTINGS_PNG_DIR"){
            let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
            painter.capture_subtree(rt,"kit-root").unwrap().with_rgba(|w,h,rgba|
                image::save_buffer(std::path::PathBuf::from(dir).join(name),rgba,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
        }
    }

    #[tokio::test(flavor="multi_thread",worker_threads=3)]
    async fn native_pass_tool_only_uses_real_managed_http_proxy_receipt(){
        use crate::store::Store;
        use serde_json::json;
        let root=std::env::current_dir().unwrap().join("target").join(format!("pass-http-{}",uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let path=root.join("fixture.txt");std::fs::write(&path,"actual read receipt").unwrap();
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let chat=store.create_pool_chat("Tool only fixture",false).unwrap();
        let canonical=crate::project_context::canonical_directory(&root).unwrap();
        store.set_project_root(&chat,Some(&canonical)).unwrap();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url=format!("http://{}/mcp",listener.local_addr().unwrap());
        let server=tokio::spawn(crate::mcp::serve(store.clone(),listener));
        let mut client=crate::mcp::TestMcpClient::connect_strict(url).await;
        let conn=client.call("managed_connect",json!({"model":"gpt-6.2-sol","wait_ms":0})).await;
        let run=conn["run_id"].as_str().unwrap();
        let assignment=store.assign_pool_runtime(run,&chat).unwrap();
        let mid=store.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Assignment(&assignment.id)),"Read fixture once",&[],None).unwrap();
        let inbox=client.call("managed_read_inbox",json!({"wait_ms":0})).await;
        let revision=inbox["messages"].as_array().unwrap().iter().find(|m|m["id"]==mid).unwrap()["revision"].as_i64().unwrap();
        client.accept_fixture(json!({"message_id":mid})).await;
        let read=client.call("managed_read_file",json!({"path":"fixture.txt"})).await;
        assert_eq!(read["output"],"actual read receipt");assert_eq!(read["finished"],true);
        let tool=read["operation_id"].as_i64().unwrap();
        let final_receipt=client.call("managed_send_message",json!({"jsx":"<Document><Text>Actual final response</Text></Document>","kind":"final","request_id":"fixture-final","reply_to":{"message_id":mid,"revision":revision},"finish_through_message_id":mid})).await;
        let history=store.history(&chat).unwrap();
        let answer=history.iter().find(|m|m.role=="agent"&&m.kind=="final").unwrap().id;
        assert!(final_receipt.is_object());
        assert_eq!(history.iter().filter(|m|m.role=="agent"&&m.kind=="intermediate").count(),0);
        let passes=store.agent_passes_for_rows(&chat,&[tool,answer]).unwrap();
        let pass=&passes[&answer];assert_eq!(passes[&tool].id,pass.id);assert_eq!(pass.first_row_id,Some(tool));assert_eq!(pass.final_message_id,Some(answer));
        client.close().await;server.abort();let _=server.await;
        let mut state=State::new(store.clone(),"isolated http".into());state.language=UiLanguage::Russian;state.active=Some(chat);state.refresh();
        let mut rt=rune::Runtime::new(state,super::super::view,(900.,720.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..28{rt.frame(0.016);}};
        let has=|rt:&rune::Runtime<State>,key:String|rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some(key.as_str()));
        let group=format!("tool-group-{tool}");let marker=format!("pass-empty-activity-{}",pass.id);let toggle=format!("pass-toggle-{}",pass.id);
        settle(&mut rt);assert!(!has(&rt,group.clone())&&has(&rt,format!("entry-{answer}")));
        capture_activity_fixture(&mut rt,"pass-tool-only-closed.png");
        let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(toggle.as_str())).unwrap().rect;
        rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(&mut rt);
        assert!(has(&rt,group)&&!has(&rt,marker)&&has(&rt,format!("entry-{answer}")));
        capture_activity_fixture(&mut rt,"pass-tool-only-open.png");
        std::fs::remove_file(path).unwrap();std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn native_pass_terminal_only_uses_real_final_or_neutral_receipt(){
        use crate::store::Store;
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        for terminal_text in [false,true] {
            let chat=store.create_pool_chat(if terminal_text{"Final only"}else{"No final text"},false).unwrap();
            let run=uuid::Uuid::new_v4().to_string();
            store.queue_pool_launch(&run,Some(&chat),None,"gpt-6.2-sol","worker",20).unwrap();
            let handoff=store.pool_handoff(&run).unwrap();
            let invitation=handoff["invitation"].as_str().unwrap();
            store.ack_pool_launch(&run,invitation,true).unwrap();
            let worker=store.connect_pool_runtime_fixture(&run,invitation).unwrap();
            let a=worker.assignment.as_ref().unwrap();
            let auth=&worker.runtime_token;
            let mid=store.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Assignment(&a.id)),"Fixture task",&[],None).unwrap();
            store.managed_inbox(&run,auth,&a.id).unwrap();
            store.ack_managed_message(&run,auth,&a.id,mid).unwrap();
            let (pass,answer)=if terminal_text {
                let (answer,_)=store.send_pool_composed_bound(&run,auth,&a.id,"The only final text.","terminal-only","final",None,Some(mid)).unwrap();
                (store.agent_passes_for_rows(&chat,&[answer]).unwrap()[&answer].clone(),Some(answer))
            } else {
                store.finish_pool_task(&run,auth,&a.id,mid).unwrap();
                (store.agent_passes_without_members(&chat,&[mid]).unwrap()[&mid].clone(),None)
            };
            let mut state=State::new(store.clone(),"http://127.0.0.1:0/mcp".into());
            state.language=UiLanguage::Russian;
            state.active=Some(chat.clone());
            state.refresh();
            let mut rt=rune::Runtime::new(state,super::super::view,(600.,780.),rune::Env::new(true,1.));
            for _ in 0..28{rt.frame(0.016);}
            let has=|rt:&rune::Runtime<State>,key:String|rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some(key.as_str()));
            assert!(has(&rt,format!("pass-header-{}",pass.id)));
            assert!(has(&rt,format!("entry-{mid}")));
            assert!(!has(&rt,format!("pass-toggle-{}",pass.id)),"no recorded activity means no disclosure");
            assert!(has(&rt,format!("pass-duration-{}",pass.id)));
            let author=rt.elements().iter().find(|e|!e.exiting&&e.key.as_deref()==Some(&format!("pass-author-{}",pass.id))).unwrap().text.clone();
            assert_eq!(author.as_deref(),Some("GPT-6.2 Sol"));
            if terminal_text{capture_activity_fixture(&mut rt,"pass-final-only-no-disclosure.png");}
            if let Some(answer)=answer{
                assert!(has(&rt,format!("entry-{answer}")));
                assert!(!has(&rt,format!("pass-footer-{}",pass.id)));
            }else{
                assert!(has(&rt,format!("pass-footer-{}",pass.id)));
                assert_eq!(store.history(&chat).unwrap().len(),1,"a neutral receipt is not a fabricated message");
            }

        }
    }

}
