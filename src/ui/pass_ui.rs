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
    p.ended_ms.unwrap_or(now).saturating_sub(p.started_ms).max(0) as u64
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
    let label=tr(if running{"Working for"}else{"Worked for"});
    let arrow=if closed{vec![[5.,4.],[9.,8.],[5.,12.]]}else{vec![[4.,6.],[8.,10.],[12.,6.]]};
    let arrow=canvas(Shape::new().stroke(arrow,1.4,c(ink)).view_box(16.,16.)).size(14.,14.).shrink();
    let clock=if running{
        let live=s.pass_clocks.clock(p,s.language);
        let epoch=s.history_view_epoch;
        rune::text(live.get().to_string()).font(TextStyle::new(12.,500.).mono()).color(c(ink)).truncate()
            .key(format!("pass-clock-{id}")).min_w(0.).live_text(&live)
            .on_visible(move|s:&mut State,on,tx|{
                if s.history_view_epoch==epoch{s.pass_clocks.observe(id,on);}
                tx.live_only();
            })
    }else{
        l(elapsed(duration(p,0),s.language),12.,500.,ink).truncate().min_w(0.).key(format!("pass-clock-{id}"))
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
        assert!(exists(&rt,&format!("entry-{first}")));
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
        let transport=[27u8;32];let pending=store.request_agent_recovery(transport,Some(&identity),Some(1),None,None).unwrap();
        store.approve_agent_recovery(pending["recovery_request_id"].as_str().unwrap()).unwrap();
        let restored=store.request_agent_recovery(transport,Some(&identity),Some(1),None,None).unwrap();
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
        assert!(exists(&rt,format!("entry-{first}"))&&exists(&rt,format!("entry-{current}")));
        assert!(steering.iter().all(|mid|!exists(&rt,format!("entry-{mid}"))));
        assert!(exists(&rt,format!("pass-steering-count-{id}")));
        capture(&mut rt,"recovery-pass-after-collapsed.png",&mut gpu);
        let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(&format!("pass-toggle-{id}"))).unwrap().rect;
        rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(&mut rt);
        assert!(steering.iter().all(|mid|exists(&rt,format!("entry-{mid}"))));assert!(exists(&rt,format!("entry-{progress}")));
        assert!(exists(&rt,format!("entry-{first}"))&&exists(&rt,format!("entry-{current}")));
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
