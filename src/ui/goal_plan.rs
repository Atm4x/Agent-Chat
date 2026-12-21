use super::*;
use super::action_style;
use crate::task_plan::{Plan, Status, Step, TaskState};
use rune_kit::{headless::Popover, Placement};

const PLAN_ACCENT:&str="#ada4ef";

pub(super) fn close(s:&mut State) {
    s.plan_open=false;
    s.plan_open_row=None;
    s.plan_keyboard_row=None;
    s.plan_cancel_confirm=None;
}

pub(super) fn header_button(s:&State,chat:&str,viewport:(f32,f32),overlays:&mut Vec<El>)->El{
    let open=s.plan_open && s.plan_chat.as_deref()==Some(chat);
    let target=chat.to_owned();
    let trigger=Icon::Plan.header_button(tr("Plan"),open).key("chat-plan")
        .expanded(open).on_press(move|s:&mut State|{
            if s.active.as_deref()!=Some(&target){return;}
            if s.plan_open {close(s);} else {s.artifacts.close();s.close_controls();close(s);s.plan_open=true;}
        });
    Popover::new("chat-plan-popover").trigger(trigger).open(open).placement(Placement::BottomEnd)
        .gap(6.).label(tr("Plan")).on_close(close)
        .content_with(||panel(s,chat,viewport)).build(overlays)
}

fn panel(s:&State,chat:&str,(width,height):(f32,f32))->El {
    let plan=&s.task_plan;
    let card_width=(width-22.).clamp(195.,426.);
    let done=plan.steps.iter().filter(|x|x.status==Status::Completed).count();
    let mut list=col().key("chat-plan-checklist").w_full().pl(7.).gap(0.).max_h((height-290.).clamp(100.,390.))
        .scroll(ScrollSpec{stick_bottom:false});
    if plan.revision==0 {
        list=list.child(l(tr("No plan in this chat yet"),13.,400.,MUTED));
    }
    for (i,step) in plan.steps.iter().enumerate(){
        list=list.child(step_row(s,plan,i,step));
    }
    let count=(plan.revision>0).then(||l(format!("{done}/{}",plan.steps.len()),12.,600.,MUTED));
    let task_status=match plan.task_state {
        Some(TaskState::Finished)=>Some("Task finished"),
        Some(TaskState::AssignmentEnded)=>Some("Assignment ended"),
        Some(TaskState::NewerInstruction)=>Some("Newer instruction"),
        Some(TaskState::Cancelled)=>Some("Plan cancelled"),
        _=>None,
    };
    let can_cancel=plan.task_state==Some(TaskState::Active)&&done<plan.steps.len();
    let pending=s.plan_cancel_confirm.as_ref().is_some_and(|(id,_)|id==chat);
    let target=chat.to_owned();
    let revision=plan.revision;
    let action=(can_cancel&&!pending).then(||action_style::plan_command("Cancel plan")
        .key("chat-plan-cancel").on_press(move|s:&mut State|{
            if s.active.as_deref()==Some(target.as_str())&&s.task_plan.revision==revision{
                s.plan_cancel_confirm=Some((target.clone(),revision));
            }
        }));
    let confirm=pending.then(||{
        let (target,revision)=s.plan_cancel_confirm.clone().unwrap();
        let stale=revision!=plan.revision||!can_cancel;
        col().key("chat-plan-cancel-confirm").w_full().gap(6.)
            .child(l(tr(if stale{"The plan changed or is no longer active."}else{"Cancel this plan?"}),13.,650.,INK).wrap_anywhere())
            .children((!stale).then(||l(tr("Keeps the checklist and notes. Does not stop the agent."),12.,425.,MUTED).wrap_anywhere()))
            .child(row().w_full().gap(6.).child(spacer().grow(1.))
                .child(action_style::plan_command("Keep plan").key("chat-plan-cancel-back")
                    .on_press(|s:&mut State|s.plan_cancel_confirm=None))
                .children((!stale).then(|| action_style::danger_button("Cancel plan").key("chat-plan-cancel-accept")
                    .on_press(move|s:&mut State|{
                        if s.active.as_deref()!=Some(target.as_str())||s.plan_cancel_confirm.as_ref()!=Some(&(target.clone(),revision)){return;}
                        match s.store.cancel_local_plan(&target,revision){
                            Ok(_)=>{s.plan_cancel_confirm=None;s.error.clear();s.refresh();}
                            Err(e)=>{s.error=tr(&e).into();s.refresh();}
                        }
                    }))))
    });
    col().key("chat-plan-content").w(card_width).padding(14.).gap(8.).radius(10.).fill(c(PANEL))
        .child(row().w_full().items_center().gap(8.)
            .child(list_icon()).child(l(tr("Plan"),16.,690.,INK)).child(spacer().grow(1.)).children(count))
        .children(task_status.map(|status|l(tr(status),11.,550.,MUTED).key("chat-plan-state")))
        .child(list)
        .children(action.map(|a|row().w_full().child(spacer().grow(1.)).child(a)))
        .children(confirm)
}

fn list_icon()->El{
    let mut shape=rune::Shape::new();
    for y in [4.5,9.,13.5]{
        shape=shape.rounded_rect([2.,y-1.1,2.2,2.2],1.1,c(PLAN_ACCENT))
            .stroke(vec![[7.,y],[16.,y]],1.65,c(PLAN_ACCENT));
    }
    canvas(shape.view_box(18.,18.)).size(18.,18.).shrink()
}

const MARK:f32=20.;
const TITLE_H:f32=19.;
const DESC_H:f32=17.4;
const ROW_PAD:f32=5.;
const TEXT_SURFACE_X:f32=MARK+4.;
const TEXT_LEFT_INSET:f32=9.;
const TEXT_RIGHT_INSET:f32=12.;
const DESC_GAP:f32=1.;
const BASE_H:f32=2.*ROW_PAD+TITLE_H+DESC_GAP+DESC_H;
const MARK_CENTER:f32=ROW_PAD+(TITLE_H*0.5+TITLE_H+DESC_GAP+DESC_H*0.5)*0.5;

fn status_ink(status:Status)->rune::Color{
    c(match status{
        Status::Pending=>"#81838d",
        Status::InProgress=>PLAN_ACCENT,
        Status::Completed=>"#b6d480",
    })
}

// A filled status is always painted over the rail, and never participates
// in flex shrink. Empty, dash and check distinguish states without colour.
fn step_marker(status:Status)->El{
    let fill=if status==Status::Completed{c("#c1ea84")}else{status_ink(status)};
    let mut shape=rune::Shape::new().rounded_rect([0.5,0.5,19.,19.],9.5,fill);
    match status {
        Status::Pending=>{},
        Status::InProgress=>{shape=shape.stroke(vec![[6.,10.],[14.,10.]],1.65,c(BG));}
        Status::Completed=>{shape=shape.stroke(vec![[6.,10.],[8.65,12.7],[14.,7.3]],1.65,c(BG));}
    }
    canvas(shape.view_box(MARK,MARK)).size(MARK,MARK).shrink_by(0.)
}

fn rail_edge(from:Status,to:Status)->(f32,f32){
    let start=if from==Status::Completed {2.35}else{1.7};
    let end=if to==Status::Completed {2.0}else{1.15};
    (start,end)
}

// Each neighbour segment straddles the row boundary: outgoing uses the
// first half, incoming the second. Shared colour/width at the join makes
// one continuous taper. Rune stretches the native vector to layout height,
// so there is no scroll listener, geometry readback, or per-frame tessellation
// driven by application code.
fn rail_half(from:Status,to:Status,outgoing:bool)->El{
    let (a,b)=rail_edge(from,to);
    let mid=(a+b)*0.5;
    let palette=|state|match state{
        Status::Pending=>(status_ink(state).alpha(0.58),rune::Color::TRANSPARENT),
        Status::InProgress=>(status_ink(state).alpha(0.92),status_ink(state)),
        Status::Completed=>(c("#c1ea84").alpha(0.94),c("#c1ea84")),
    };
    let (a_ink,a_glow)=palette(from);
    let (b_ink,b_glow)=palette(to);
    let half=|a:rune::Color,b:rune::Color|{
        let pivot=match (from,to){
            (Status::Pending,Status::Completed|Status::InProgress)=>0.30,
            (Status::Completed|Status::InProgress,Status::Pending)=>0.70,
            _=>0.5,
        };
        let joint=a.mix_premul(b,pivot);
        if outgoing{(a,joint)}else{(joint,b)}
    };
    let (top,bottom)=if outgoing {(a,mid)}else{(mid,b)};
    let (top_ink,bottom_ink)=half(a_ink,b_ink);
    let (top_glow,bottom_glow)=half(a_glow,b_glow);
    let x=MARK*0.5;
    let layer=|shape:rune::Shape,extra:f32,lo:rune::Color,hi:rune::Color|{
        let p=(top+extra)*0.5;
        let q=(bottom+extra)*0.5;
        shape.fill_gradient(vec![[x-p,0.],[x+p,0.],[x+q,1.],[x-q,1.]],
            rune::ShapeGradient::linear([x,0.],[x,1.],[(0.,lo),(1.,hi)]))
    };
    // These are tapered strips along the rail, behind an opaque disc. At a
    // pending endpoint the glow alpha is zero; only its neutral core remains.
    let mut shape=rune::Shape::new();
    if from!=Status::Pending||to!=Status::Pending {
        for (extra,opacity) in [(7.,0.075),(4.5,0.12),(2.3,0.17)]{
            shape=layer(shape,extra,top_glow.alpha(top_glow.a*opacity),bottom_glow.alpha(bottom_glow.a*opacity));
        }
    }
    let shape=layer(shape,0.,top_ink,bottom_ink).view_box(MARK,1.);
    canvas(shape).w(MARK).inert()
}

fn step_row(s:&State,plan:&Plan,i:usize,step:&Step)->El{
    let status=tr(match step.status{Status::Pending=>"Pending",Status::InProgress=>"In progress",Status::Completed=>"Completed"});
    let description=step.description.as_deref().filter(|d|d.trim()!=step.step.trim());
    let key=(plan.revision,i);
    let expanded=s.plan_open_row==Some(key)&&description.is_some();
    let full_label=format!("{status}: {}",step.step);
    let title=l(&step.step,13.,590.,INK).key(format!("chat-plan-title-{i}")).truncate().min_w(0.);
    let title=row().min_w(0.).h(TITLE_H).gap(4.).items_center()
        .child(title).children(description.map(|_|action_style::disclosure_chevron(expanded).key(format!("chat-plan-chevron-{i}"))));
    let center=MARK_CENTER;
    let head=if i>0 {
        rail_half(plan.steps[i-1].status,step.status,false).h(center).key(format!("chat-plan-rail-in-{i}"))
    }else{col().h(center)};
    let tail=plan.steps.get(i+1).map(|next|rail_half(step.status,next.status,true).grow(1.)
        .min_h(0.).key(format!("chat-plan-rail-out-{i}")));
    let hover=rune::Curve::tween(0.13,rune::Easing::EASE_OUT);
    let base=col().key(format!("chat-plan-base-{i}")).w_full().h(BASE_H).min_w(0.)
        .pl(TEXT_LEFT_INSET).pr(TEXT_RIGHT_INSET).py(ROW_PAD).gap(DESC_GAP).child(title)
        .children(description.filter(|_|!expanded).map(|d|
            l(d,12.,430.,MUTED).w_full().min_w(0.).h(DESC_H).truncate().key(format!("chat-plan-description-{i}"))))
        .children(description.is_none().then(||
            l(tr("No description provided."),12.,425.,MUTED).w_full().min_w(0.).h(DESC_H).truncate()
                .key(format!("chat-plan-description-empty-{i}"))));
    // Full text starts on the normal preview baseline. Only the continuation
    // lines extend below the base slot, leaving the marker anchor unchanged.
    let keyboard=s.plan_keyboard_row==Some(key);
    let bg=if keyboard{c("#404040")}else if expanded{c("#303030")}else{rune::Color::TRANSPARENT};
    let content=col().ml(TEXT_SURFACE_X).min_w(0.).radius(11.)
        .fill(bg).hover_fill(c(if keyboard{"#434343"}else if expanded{"#3b3b3b"}else{"#353535"}))
        .hover_motion(hover,hover).child(base)
        .children(description.filter(|_|expanded).map(|d|
            col().w_full().pl(TEXT_LEFT_INSET).pr(TEXT_RIGHT_INSET).pb(ROW_PAD).mt(-DESC_H-ROW_PAD)
                .child(l(d,12.,430.,MUTED).w_full().min_w(0.).wrap_anywhere()
                    .key(format!("chat-plan-description-{i}")))));
    let hit=if description.is_some(){
        let accessible=format!("{full_label}. {}",tr(if expanded {"Hide description"} else {"Show description"}));
        action_style::inline_disclosure(content,&accessible,expanded).help(&step.step)
            .key(format!("chat-plan-description-toggle-{i}")).on_press(move|s:&mut State|{
                if s.task_plan.revision==key.0{
                    s.plan_open_row=(s.plan_open_row!=Some(key)).then_some(key);
                }
            })
    }else{content.focusable(true).no_focus_ring().label(full_label).help(&step.step)};
    col().key(format!("chat-plan-step-{i}")).w_full().min_w(0.)
        .child(col().absolute(0.,0.).w(MARK).h_full().gap(0.).inert().child(head).children(tail))
        .child(step_marker(step.status).absolute(0.,center-MARK*0.5).inert().key(format!("chat-plan-marker-{i}")))
        .child(hit.on_focus_change(move|s:&mut State,focused,tx:&mut rune::Tx|{
            if focused&&tx.focus_visible(){s.plan_keyboard_row=Some(key);}
            else if s.plan_keyboard_row==Some(key){s.plan_keyboard_row=None;}
        }))

}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn press(rt:&mut rune::Runtime<State>,key:&str) {
        let [x,y,w,h]=bounds(rt,key);
        rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);
        settle(rt);
    }
    fn settle(rt:&mut rune::Runtime<State>){for _ in 0..26{rt.frame(0.016);}}
    fn bounds(rt:&rune::Runtime<State>,key:&str)->[f32;4] {
        rt.elements().iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap_or_else(||panic!("Missing: {key}")).rect
    }
    fn has(rt:&rune::Runtime<State>,key:&str)->bool{
        rt.elements().iter().any(|e|!e.exiting&&e.key.as_deref()==Some(key))
    }
    fn capture(rt:&mut rune::Runtime<State>,suffix:&str){
        if let Some(dir)=std::env::var_os("AGENT_CHAT_PLAN_CAPTURE_DIR") {
            let path=std::path::PathBuf::from(dir).join(format!("goal-rail-glow-{suffix}.png"));
            let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
            let surface=rune_kit::headless::content_key("chat-plan-popover");
            painter.capture_subtree(rt,&surface).unwrap().with_rgba(|w,h,bytes|
                image::save_buffer(path,bytes,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
        }
    }

    #[test]
    fn native_informational_plan_rows_and_cancel_confirmation_at_two_widths() {
        for (width,suffix) in [(1000.,"wide"),(375.,"narrow")] {
            let store=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
            let chat=store.create_pool_chat("Synthetic plan",false).unwrap();
            let other=store.create_pool_chat("Other",false).unwrap();
            let run=uuid::Uuid::new_v4().to_string();
            store.queue_pool_launch(&run,Some(&chat),None,"gpt-6.2-sol","worker",20).unwrap();
            let handoff=store.pool_handoff(&run).unwrap();
            let code=handoff["invitation"].as_str().unwrap();
            store.ack_pool_launch(&run,code,true).unwrap();
            let worker=store.connect_pool_runtime_fixture(&run,code).unwrap();
            let assignment=&worker.assignment.as_ref().unwrap().id;
            let token=&worker.runtime_token;
            let msg=store.send_user_composed_to(&chat,Some(assignment),"Fixture owner task",&[],None).unwrap();
            store.managed_inbox(&run,token,assignment).unwrap();
            store.ack_managed_message(&run,token,assignment,msg).unwrap();
            let steps=vec![
                Step{step:"Собрать исходные данные".into(),description:Some("Сопоставить результаты с контрольным набором.".into()),status:Status::Completed},
                Step{step:"Проверить длинные названия задач в узкой панели и подтвердить, что их можно прочитать полностью".into(),description:Some("Убедиться, что перенос строки не сдвигает отметку и описание раскрывается здесь же, не меняя соседние пункты.".into()),status:Status::InProgress},
                Step{step:"Подготовить черновик".into(),description:None,status:Status::Pending},
                Step{step:"Проверить контрольный набор".into(),description:Some("Сверить сохранённые результаты.".into()),status:Status::Completed},
                Step{step:"Опубликовать результат".into(),description:None,status:Status::Pending},
                Step{step:"Сохранить отчёт".into(),description:None,status:Status::Pending},
            ];
            let update=|expected,key|store.update_managed_plan_for_message(&run,token,assignment,key,expected,
                Some("Проверить обновление в чате".into()),steps.clone(),Some(msg),
                Some("Изолированный тест Rune".into()),Some("Данные контрольного прогона сохранены".into())).unwrap();
            let first=update(0,"initial");
            let mut rt=rune::Runtime::new(State::new(store.clone(),"fixture".into()),super::super::view,(width,700.),rune::Env::new(true,2.));
            rt.update(|s,_|{s.language=UiLanguage::Russian;s.select(chat.clone());});
            settle(&mut rt);press(&mut rt,"chat-plan");
            let ys=[0,1,2,3,4,5].map(|i|bounds(&rt,&format!("chat-plan-step-{i}")));
            assert!(ys.iter().all(|r|(r[3]-BASE_H).abs()<0.5));
            let mid=|r:[f32;4]|r[1]+r[3]*0.5;
            let base_before=bounds(&rt,"chat-plan-base-1");
            let title_before=bounds(&rt,"chat-plan-title-1");
            let preview_before=bounds(&rt,"chat-plan-description-1");
            assert!(ys.windows(2).all(|p|(p[1][1]-p[0][1]-BASE_H).abs()<0.5));

            for i in [0,1,2,3,4,5] {
                let m=bounds(&rt,&format!("chat-plan-marker-{i}"));
                assert!((m[2]-MARK).abs()<0.5 &&(m[3]-MARK).abs()<0.5,"marker must remain square at {suffix}: {m:?}");
                let title=bounds(&rt,&format!("chat-plan-title-{i}"));
                let expected=if [0,1,3].contains(&i) {
                    let d=bounds(&rt,&format!("chat-plan-description-{i}"));
                    assert!((d[3]-DESC_H).abs()<0.6,"one visual description line: {d:?}");
                    (mid(title)+mid(d))*0.5
                } else {ys[i][1]+MARK_CENTER};
                assert!((mid(m)-expected).abs()<0.8,"marker brackets title and first visible description: {suffix}, {i}, {}, {expected}",mid(m));
                if i<5{
                    let outgoing=bounds(&rt,&format!("chat-plan-rail-out-{i}"));
                    let incoming=bounds(&rt,&format!("chat-plan-rail-in-{}",i+1));
                    assert!((outgoing[0]+outgoing[2]*0.5-m[0]-m[2]*0.5).abs()<0.5);
                    assert!((outgoing[1]+outgoing[3]-incoming[1]).abs()<0.5,"rail must not have a seam/gap");
                }
            }
            assert!(!has(&rt,"chat-plan-description-2")&&!has(&rt,"chat-plan-description-toggle-2"));
            assert!(!has(&rt,"chat-plan-halo-0")&&!has(&rt,"chat-plan-halo-1")&&!has(&rt,"chat-plan-halo-2"));
            let fallback=rt.elements().into_iter().find(|e|e.key.as_deref()==Some("chat-plan-description-empty-2")).unwrap();
            assert_eq!(fallback.text.as_deref(),Some("Описание не указано."));
            let hit=bounds(&rt,"chat-plan-description-toggle-1");
            let marker=bounds(&rt,"chat-plan-marker-1");
            let [bx,_,bw,_]=bounds(&rt,"chat-plan-base-1");
            for key in ["chat-plan-title-1","chat-plan-description-1"] {
                let [x,_,_,_]=bounds(&rt,key);
                assert!((x-bx-9.).abs()<0.5,"left inset: {suffix}, {key}");
            }
            assert!((bx+bw-preview_before[0]-preview_before[2]-12.).abs()<0.5,"preview right inset: {suffix}");
            assert!(hit[0]>marker[0]+marker[2],"text hover/hit begins right of the rail");
            assert!(!rt.elements().iter().any(|e|e.text.as_deref().is_some_and(|t|
                t.contains("Проверить обновление в чате")||t.contains("Контекст работы")||t.contains("Что проверено")||
                t.contains("Изолированный тест Rune")||t.contains("Данные контрольного прогона"))));
            assert!(!has(&rt,"chat-plan-chevron-2"));
            for i in [0,1] {
                let [tx,_,tw,_]=bounds(&rt,&format!("chat-plan-title-{i}"));
                let [cx,_,cw,_]=bounds(&rt,&format!("chat-plan-chevron-{i}"));
                assert!((cx-tx-tw-4.).abs()<1.,"chevron must follow text: {suffix}, {i}: title right={}, chevron left={cx}",tx+tw);
                assert!(cx+cw<=ys[i][0]+ys[i][2]-12.+0.5,"chevron fits: {suffix}, {i}");
            }
            let short=bounds(&rt,"chat-plan-chevron-0");
            assert!(short[0]+short[2]<ys[0][0]+ys[0][2]-30.,"short title must not be stretched");
            let button=rt.elements().into_iter().find(|e|e.key.as_deref()==Some("chat-plan-description-toggle-1")).unwrap();
            assert!(button.label.as_deref().is_some_and(|l|l.contains("можно прочитать полностью")));

            assert!(!has(&rt,"chat-plan-details")&&!has(&rt,"chat-plan-continue")&&!has(&rt,"chat-plan-next"));
            capture(&mut rt,&format!("{suffix}-closed"));
            let marker_before=bounds(&rt,"chat-plan-marker-1");
            let [x,y,w,h]=bounds(&rt,"chat-plan-step-1");
            rt.pointer_move(x+w-18.,y+h*0.5);settle(&mut rt);
            capture(&mut rt,&format!("{suffix}-hover"));
            rt.pointer_move(width-2.,690.);
            rt.update(|_,tx|tx.focus("chat-plan-description-toggle-1",true));
            settle(&mut rt);
            assert_eq!(rt.state.plan_keyboard_row,Some((first.revision,1)));
            rt.key(rune::KeyEvent::from(rune::Key::Enter));settle(&mut rt);
            let desc=bounds(&rt,"chat-plan-description-1");
            assert!((desc[0]-bx-9.).abs()<0.5 && (bx+bw-desc[0]-desc[2]-12.).abs()<0.5,
                "expanded description keeps measured insets: {suffix}");
            assert!(desc[3]>DESC_H*2.,"expanded description uses full text");
            assert_eq!(bounds(&rt,"chat-plan-base-1"),base_before);
            assert_eq!(bounds(&rt,"chat-plan-title-1"),title_before);
            assert!((desc[1]-preview_before[1]).abs()<0.6,"continued full text keeps the preview baseline");
            assert!(bounds(&rt,"chat-plan-step-2")[1]>ys[2][1]+DESC_H,"expansion must push later slots down");
            assert_eq!(bounds(&rt,"chat-plan-marker-1"),marker_before,"expanded row keeps the circle at the first two lines");
            let outgoing=bounds(&rt,"chat-plan-rail-out-1");
            let incoming=bounds(&rt,"chat-plan-rail-in-2");
            assert!((outgoing[1]+outgoing[3]-incoming[1]).abs()<0.5);
            capture(&mut rt,&format!("{suffix}-keyboard"));
            rt.update(|_,tx|tx.focus("chat-plan-cancel",false));settle(&mut rt);
            press(&mut rt,"chat-plan-description-toggle-1");
            press(&mut rt,"chat-plan-description-toggle-1");
            capture(&mut rt,&format!("{suffix}-row"));
            press(&mut rt,"chat-plan-description-toggle-1");assert!(bounds(&rt,"chat-plan-description-1")[3]<=DESC_H+0.5);
            if suffix=="narrow"{
                let mut sc=rune::Runtime::new(State::new(store.clone(),"fixture".into()),super::super::view,(width,420.),rune::Env::new(true,2.));
                sc.update(|s,_|{s.language=UiLanguage::Russian;s.select(chat.clone());});
                settle(&mut sc);press(&mut sc,"chat-plan");
                press(&mut sc,"chat-plan-description-toggle-1");
                assert!(bounds(&sc,"chat-plan-description-1")[3]>DESC_H*2.);
                let footer=bounds(&sc,"chat-plan-cancel");
                let mark=bounds(&sc,"chat-plan-marker-3");
                let r=bounds(&sc,"chat-plan-checklist");
                sc.wheel_event(rune::WheelEvent::new(0.,-180.).at(r[0]+r[2]*0.5,r[1]+r[3]*0.5).precise(false));settle(&mut sc);
                let moved=bounds(&sc,"chat-plan-marker-3");
                assert!(sc.scroll_offset_f64("chat-plan-checklist").unwrap().1>20.);
                assert_eq!(bounds(&sc,"chat-plan-cancel"),footer);
                assert!(moved[1]<mark[1]-20.);
                let out=bounds(&sc,"chat-plan-rail-out-3");
                assert!((moved[0]+moved[2]*0.5-out[0]-out[2]*0.5).abs()<0.5);
                capture(&mut sc,"narrow-scrolled");
                sc.wheel_event(rune::WheelEvent::new(0.,180.).at(r[0]+r[2]*0.5,r[1]+r[3]*0.5).precise(false));settle(&mut sc);
                let back=bounds(&sc,"chat-plan-marker-3");
                assert!(back[1]>moved[1]+20.);
                assert_eq!(bounds(&sc,"chat-plan-cancel"),footer);
                let out=bounds(&sc,"chat-plan-rail-out-1");
                let incoming=bounds(&sc,"chat-plan-rail-in-2");
                assert!((out[1]+out[3]-incoming[1]).abs()<0.5);
                assert!(bounds(&sc,"chat-plan-description-1")[3]>DESC_H*2.);
            }
            press(&mut rt,"chat-plan-cancel");
            assert!(has(&rt,"chat-plan-cancel-accept"));
            capture(&mut rt,&format!("{suffix}-confirm"));
            press(&mut rt,"chat-plan-cancel-back");
            assert!(!has(&rt,"chat-plan-cancel-accept"));
            assert_eq!(store.local_plan(&chat).unwrap().revision,first.revision);
            press(&mut rt,"chat-plan-cancel");
            let second=update(first.revision,"refresh");
            rt.update(|s,_|{s.refresh();});settle(&mut rt);
            assert!(!has(&rt,"chat-plan-cancel-accept"),"stale prompt must not confirm different revision");
            assert!(store.cancel_local_plan(&chat,first.revision).is_err());
            assert!(store.cancel_local_plan(&other,second.revision).is_err());
            press(&mut rt,"chat-plan-cancel-back");
            press(&mut rt,"chat-plan-cancel");
            press(&mut rt,"chat-plan-cancel-accept");
            let cancelled=store.managed_plan(&run,token,assignment).unwrap();
            assert_eq!(cancelled.task_state,Some(TaskState::Cancelled));
            assert_eq!(cancelled.verification_note,second.verification_note);
            assert!(!has(&rt,"chat-plan-cancel"));
            assert!(store.managed_inbox(&run,token,assignment).unwrap().is_empty(),"cancel is not a message and worker remains connected");
            rt.update(|s,_|s.select(other.clone()));settle(&mut rt);press(&mut rt,"chat-plan");
            assert!(!has(&rt,"chat-plan-step-0")&&!has(&rt,"chat-plan-cancel"));
        }
    }
}
