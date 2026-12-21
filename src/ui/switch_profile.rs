use super::*;
use std::{fmt::Write,time::Instant};

#[test]
#[ignore = "synthetic performance replay; aggregate data only"]
fn expanded_chat_switch_profile() {
    // Mixed paragraphs and short code fences model a single large user bubble.
    let mut body=String::new();
    let fence=char::from(96).to_string().repeat(3);
    for section in 1..=43 {
        writeln!(body,"## Fixture section {section:02}\n").unwrap();
        for row in 0..8 {
            writeln!(body,"Paragraph {section:02}.{row}: This ordinary text wraps at the message column width.\n").unwrap();
        }
        writeln!(body,"{fence}text").unwrap();
        for row in 0..8 {
            writeln!(body,"example[{section:02}][{row}] = plain source lines keep their logical numbers and text. More text.").unwrap();
        }
        writeln!(body,"{fence}\n").unwrap();
    }
    assert!(body.lines().count()>=1200 && (50_000..=60_000).contains(&body.len()));
    let local:Vec<(String,String,bool)>=vec![
        ("user".into(),"Short prompt before the expanded message.".into(),false),
        ("agent".into(),"A concise neighbouring answer.".into(),false),
        ("user".into(),body,true),
        ("agent".into(),"A short reply following the expanded message.".into(),false),
        ("user".into(),"A later question.".into(),false),
        ("agent".into(),"A later answer.".into(),false),
    ];
    let repeat = std::env::var("AGENT_CHAT_SWITCH_REPEATS").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(5).clamp(2, 20);
    let variant = std::env::var("AGENT_CHAT_SWITCH_VARIANT").unwrap_or_default();
    let mut samples = [Vec::new(),Vec::new(),Vec::new(),Vec::new(),Vec::new(),Vec::new(),Vec::new(),Vec::new()];
    let ms = |time: Instant| time.elapsed().as_secs_f64()*1000.;
    let mut nodes = [0;2];
    let mut mounted = [0;2];
    let mut raster = rune::render::cpu_boot::CpuPainter::new(1);
    let mut scroll_samples = [Vec::new(),Vec::new()];
    let mut scroll_moves = [0;2];
    let mut scroll_virtual_max = 0;
    let mut phases=std::env::var_os("AGENT_CHAT_SWITCH_PHASES").is_some();
    let mut phase_samples:[Vec<[f64;5]>;4]=std::array::from_fn(|_|Vec::new());
    for _ in 0..repeat {
        let store = Store::open_with_desktop(std::path::Path::new(":memory:"), true).unwrap();
        let credential = store.connect("heavy", "Replay A", None).unwrap();
        store.connect("light", "Replay B", None).unwrap();
        store.send_user("light","Light comparison").unwrap();
        let mut id = 0;
        for (role,text,matching) in &local {
            if *matching {
                id=store.send_user("heavy",text).unwrap();
            } else if role == "agent" {
                store.send_agent("heavy",&credential.session_token,text,&uuid::Uuid::new_v4().to_string()).unwrap();
            } else if role == "user" {
                store.send_user("heavy",text).unwrap();
            }
        }
        if phases {
            match headless_phases(store.clone(),id,variant=="virtual") {
                Ok(next) => {
                    for (dst,src) in phase_samples.iter_mut().zip(next) {dst.extend(src);}
                    continue;
                }
                Err(()) if phase_samples.iter().all(Vec::is_empty) => {
                    eprintln!("headless GPU timing unavailable; falling back to CPU Runtime aggregates (not split stages)");
                    phases=false;
                }
                Err(()) => panic!("headless GPU timing backend failed after collecting phase samples"),
            }
        }
        let state=fixture_state(store,id,variant=="virtual");
        let mut rt=rune::Runtime::new(state,view,(1159.,760.),rune::Env::new(true,1.));
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        let mut sample = |rt: &mut rune::Runtime<State>, chat: &'static str, dir:usize| {
            let outer=Instant::now();
            let mut select_ms=0.;
            rt.update(|s,_tx|{
                let prep=Instant::now();
                let _operation=crate::history_profile::operation(if dir==0{"expanded_to_light"}else{"light_to_expanded"});
                s.select(chat.into());
                select_ms=ms(prep);
            });

            let start=Instant::now();
            rt.frame(0.016);
            samples[dir*4].push(select_ms);
            samples[dir*4+1].push(ms(start));
            samples[dir*4+2].push(ms(outer));
            assert_eq!(rt.state.active.as_deref(),Some(chat));
            let elements=rt.elements();
            nodes[dir]=elements.iter().filter(|e|!e.exiting).count();
            mounted[dir]=elements.iter().filter(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("entry-"))).count();
            if dir==1 {assert!(elements.iter().any(|e|!e.exiting&&e.key.as_deref()==Some(format!("user-message-toggle-{id}").as_str())));}
            let start=Instant::now();
            assert!(raster.capture_subtree(rt,"chat-shell").is_ok());
            samples[dir*4+3].push(ms(start));

        };
        sample(&mut rt,"light",0);
        sample(&mut rt,"heavy",1);
        // After the settled first frame, run actual Rune scrolling on its animation clock.
        // Timing excludes element inspection and does not force a full view commit per step.
        rt.update(|s,tx|tx.scroll_to_instant(s.history_key(),0.,0.));
        rt.frame(0.016);
        rt.frame(0.016);
        let viewport_path=format!("/message-{id}-user-window/");
        let mut y=|rt:&rune::Runtime<State>| {
            let es=rt.elements();
            let virtual_rows=es.iter().filter(|e| {
                !e.exiting&&(e.path.contains(&viewport_path)||e.path.contains("/markdown-viewport/"))
                &&e.key.as_deref().is_some_and(|k|k.strip_prefix('v').is_some_and(|n|!n.is_empty()&&n.bytes().all(|b|b.is_ascii_digit())))
            }).count();
            scroll_virtual_max=scroll_virtual_max.max(virtual_rows);
            es.iter().find(|e|!e.exiting&&e.key.as_deref()==Some("history-rows")).map(|e|e.rect[1]).expect("history list")
        };
        let exact_origin=format!("user-message-start-{id}");
        let exact_y=rt.elements().iter().find(|e|!e.exiting&&e.key.as_deref()==Some(exact_origin.as_str())).expect("exact replay anchor").rect[1];
        let start=(exact_y-y(&rt)+120.).max(0.);
        rt.update(|s,tx|tx.scroll_to_instant(s.history_key(),0.,start));
        rt.frame(0.016);
        rt.frame(0.016);
        for (dir,endpoint) in [start+1440.,start].into_iter().enumerate() {
            let from=y(&rt);
            rt.update(|s,tx|tx.scroll_to_glide(s.history_key(),0.,endpoint,rune::ScrollGlide::new().spring(rune::Spring::new(0.6,0.)).pre_jump(false)));
            rt.frame(0.016);
            let mut last=y(&rt);
            for _ in 0..15 {
                let started=Instant::now();
                rt.frame(0.016);
                let elapsed=ms(started);
                let now=y(&rt);
                if (now-last).abs()>0.05 {
                    scroll_samples[dir].push(elapsed);
                    scroll_moves[dir]+=1;
                }
                last=now;
            }
            assert!((last-from).abs()>5.,"native steady-scroll control did not move");
        }
    }
    let stats=|xs:&mut Vec<f64>| {
        xs.sort_by(f64::total_cmp);
        [xs[xs.len()/2],xs[((xs.len() as f64*0.95).ceil() as usize).min(xs.len())-1],*xs.last().unwrap()]
    };
    if phases {
        for (case, rows) in ["expanded_to_light","light_to_expanded","scroll_offset_forward","scroll_offset_reverse"].into_iter().zip(phase_samples) {
            if rows.is_empty(){eprintln!("headless case={case} unavailable: insufficient observed movement");continue;}
            for (i,key) in ["update","layout","paint","encode","gpu"].into_iter().enumerate() {
                let mut values=rows.iter().map(|r|r[i]).filter(|v|v.is_finite()).collect::<Vec<_>>();
                if !values.is_empty(){eprintln!("headless case={case} phase={key} n={} p50_p95_peak_ms={:?}",values.len(),stats(&mut values));}
            }
        }
        return;
    }
    for d in 0..2 {
        assert!(scroll_moves[d]>=10);
        eprintln!("mode={variant} scroll_dir={d} steady_frame={:?} moving_steps={} virtual_rows_peak={scroll_virtual_max}",stats(&mut scroll_samples[d]),scroll_moves[d]);
        eprintln!("mode={variant} direction={d} select={:?} first_frame={:?} initial_total={:?} capture={:?} mounted={} nodes={} n={repeat}",stats(&mut samples[4*d]),stats(&mut samples[4*d+1]),stats(&mut samples[4*d+2]),stats(&mut samples[4*d+3]),mounted[d],nodes[d]);
    }
}

fn fixture_state(store:Store,id:i64,outer_virtual:bool) -> State {
    let mut state=State::new(store,"probe".into());
    state.virtual_history=outer_virtual;
    state.select("heavy".into());
    state.expanded_user_messages.insert(id);
    state.parse_expanded_user_message(id);
    state
}

fn headless_phases(store:Store,id:i64,outer_virtual:bool)->Result<[Vec<[f64;5]>;4],()> {
    use rune::tooling::{HeadlessStepper,HeadlessStepperConfig,PassTimings};
    let spec=AppSpec::new("Switch profile",(1159.,760.),||panic!("state supplied by fixture"),view);
    let app=App::new(spec).init(move||fixture_state(store,id,outer_virtual));
    let mut stepper=HeadlessStepper::new(app,HeadlessStepperConfig::default().settle_passes(0)).map_err(|_|())?;
    let record=|p:PassTimings|[p.update_ms,p.layout_ms,p.paint_ms,p.encode_ms,p.gpu_ms.unwrap_or(f64::NAN)];
    let mut steps:[Vec<[f64;5]>;4]=std::array::from_fn(|_|Vec::new());
    stepper.step_frame().map_err(|_|())?;
    stepper.step_frame().map_err(|_|())?;
    for (i,chat) in ["light","heavy"].into_iter().enumerate() {
        stepper.runtime_mut().update(|s,_|s.select(chat.into()));
        steps[i].push(record(stepper.step_frame().map_err(|_|())?));
        assert_eq!(stepper.state().active.as_deref(),Some(chat));
    }
    stepper.runtime_mut().update(|s,tx|tx.scroll_to_instant(s.history_key(),0.,0.));
    stepper.step_frame().map_err(|_|())?;
    stepper.step_frame().map_err(|_|())?;
    let y=|stepper:&HeadlessStepper<State>|stepper.runtime().elements().into_iter()
        .find(|e|!e.exiting&&e.key.as_deref()==Some("history-rows")).map(|e|e.rect[1]).expect("history list");
    let exact_origin=format!("user-message-start-{id}");
    let exact_y=stepper.runtime().elements().iter().find(|e|!e.exiting&&e.key.as_deref()==Some(exact_origin.as_str())).expect("exact replay anchor").rect[1];
    let start=(exact_y-y(&stepper)+120.).max(0.);
    stepper.runtime_mut().update(|s,tx|tx.scroll_to_instant(s.history_key(),0.,start));
    stepper.step_frame().map_err(|_|())?;
    stepper.step_frame().map_err(|_|())?;
    // HeadlessStepper can settle a glide in one capture. Explicit stepped positions keep
    // both render modes on comparable frames; the CPU Runtime probe above measures glides.
    for i in 0..2 {
        let mut last=y(&stepper);
        for n in 1..=12 {
            let at=start+120.*(if i==0{n}else{12-n}) as f32;
            stepper.runtime_mut().update(|s,tx|tx.scroll_to_instant(s.history_key(),0.,at));
            let frame=stepper.step_frame().map_err(|_|())?;
            let now=y(&stepper);
            if (now-last).abs()>0.05 {steps[i+2].push(record(frame));}
            last=now;
        }
        if steps[i+2].len()<10 {steps[i+2].clear();}
    }
    Ok(steps)
}