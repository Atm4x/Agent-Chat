//! Exact final-answer reply references. Intermediate message metadata is
//! retained in storage/protocol but deliberately absent from the transcript.
use super::{State, UiLanguage, tr, l, c, MUTED, INK};
use crate::{store::{Message,Store},ui::action_style::{ChromeControl,HoverSkin}};
use rune::{El,Shape,canvas,col,row};
use std::collections::HashMap;

const RAIL:&str="#7f9ab9";

#[derive(Default)]
pub(super) struct Projection {
    snippets:HashMap<(i64,i64),String>,
}
impl Projection {
    pub(super) fn refresh(&mut self,store:&Store,chat:Option<&str>,rows:&[Message]){
        // One exact, bounded lookup per projection change; never render or
        // query references for intermediate, append or owner steering rows.
        let targets=rows.iter().filter(|m|m.role=="agent"&&m.kind=="final")
            .filter_map(|m|m.reply_to.map(|(target,revision)|(m.id,target,revision))).collect::<Vec<_>>();
        self.snippets=chat.and_then(|chat|store.desktop_reply_previews(chat,&targets).ok())
            .unwrap_or_default().into_iter().map(|(key,text)|(key,excerpt(&text))).collect();
    }
}

fn excerpt(text:&str)->String{
    let mut out=String::new();
    let mut n=0usize;
    let mut space=false;
    for ch in text.chars(){
        if ch.is_whitespace()||ch.is_control(){space=!out.is_empty();continue;}
        if n>=100 {out.push('…');break;}
        if space {out.push(' ');n+=1;space=false;}
        if n>=100 {out.push('…');break;}
        out.push(ch);n+=1;
    }
    out
}

fn reply_icon(ink:&str,size:f32)->El{
    canvas(Shape::new()
        .stroke(vec![[8.,3.],[4.,7.],[8.,11.]],1.5,c(ink))
        .stroke(vec![[4.,7.],[12.,7.],[15.,10.],[15.,14.]],1.5,c(ink))
        .view_box(20.,18.)).size(size,size).a11y_hidden().shrink()
}

/// Only a real final reply gets one visible reference, independent of work disclosure.
pub(super) fn render(m:&Message,s:&State,chat:&str)->Option<El>{
    if m.role!="agent"||m.kind!="final"{return None;}
    let (target,revision)=m.reply_to?;
    let snippet=s.reply_references.snippets.get(&(target,revision)).map(String::as_str);
    let title=format!("{} #{}",tr("Reply to"),target);
    let description=snippet.filter(|v|!v.is_empty()).unwrap_or(match (snippet,s.language){
        (None,UiLanguage::Russian)=>"Исходное сообщение недоступно",
        (None,_)=>"Original message unavailable",
        (Some(_),UiLanguage::Russian)=>"Сообщение без текста",
        (Some(_),_)=>"Message without text",
    });
    let enabled=snippet.is_some();
    let mid=m.id;
    let accessible=format!("{title} · {description}");
    let help=format!("{title} · {} {revision} · {description}",tr("Revision"));
    let key=format!("reply-reference-{mid}");
    let ink=if enabled {RAIL}else{MUTED};
    // No normal-state fill, outline or message-wide button.
    let el=row().w_full().max_w(470.).min_w(0.).h(22.).radius(5.).items_center().gap(6.).pr(5.)
        .child(col().size(2.,16.).radius(1.).fill(c(ink)).shrink().a11y_hidden())
        .child(reply_icon(ink,14.))
        .child(l(title,11.5,550.,ink).shrink().a11y_hidden())
        .child(l(description,11.5,400.,if enabled {MUTED}else{INK}).truncate().min_w(0.).grow(1.).a11y_hidden()
            .key(format!("reply-excerpt-{mid}")));
    let el=el.key(key).label(accessible).help(help);
    let el=if enabled {
        let chat=chat.to_owned();
        el.chrome_hover(HoverSkin::Soft).chrome_button().focusable(true).press_on_return()
            .on_press(move|s:&mut State,tx:&mut rune::Tx|{
                if s.active.as_deref()!=Some(chat.as_str()){return;}
                // Do not jump to a different revision or another conversation
                // after the mounted projection was loaded.
                match s.store.desktop_reply_previews(&chat,&[(mid,target,revision)]){
                    Ok(found) if found.contains_key(&(target,revision))=>s.reveal_history_search_result(target,tx),
                    _=>s.error=match s.language{UiLanguage::Russian=>"Исходное сообщение недоступно",_=>"Original message unavailable"}.into(),
                }
            })
    }else{el};
    Some(el)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn bounded_reply_excerpt_has_no_extra_lines_or_unbounded_tail(){
        assert_eq!(excerpt("  Hello \n\t world  "),"Hello world");
        let s=excerpt(&"Ж".repeat(256));
        assert_eq!(s.chars().count(),101);
        assert!(s.ends_with('…'));
    }
    #[test]
    fn native_reply_reference_final_only_and_steering_count(){
        use crate::store::OutboundRecipient;
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let chat=store.create_pool_chat("Synthetic reply anchors",true).unwrap();
        let other=store.create_pool_chat("Unrelated fixture",false).unwrap();
        let (_,worker)=store.connect_fresh_worker("gpt-6.2-sol",None,None,None).unwrap();
        let assignment=store.assign_pool_runtime(&worker.run_id,&chat).unwrap();
        let root=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
        store.set_project_root(&chat,Some(&root)).unwrap();
        store.authorize_synthetic_owner_for_acceptance();
        let run=&worker.run_id;
        let token=&worker.runtime_token;
        let aid=&assignment.id;
        let owner=|text:&str|{
            let mid=store.send_user_to_recipient(&chat,Some(OutboundRecipient::Assignment(aid)),text,&[],None).unwrap();
            let delivered=store.managed_inbox(run,token,aid).unwrap();
            let revision=delivered.iter().find(|m|m.id==mid).unwrap().revision.unwrap_or(0);
            store.ack_managed_message(run,token,aid,mid).unwrap();
            (mid,revision)
        };
        let progress=|key:&str,text:&str,target:(i64,i64)|{
            store.send_pool_message_referenced(run,token,aid,text,key,"intermediate",None,None,Some(target),&[]).unwrap().0
        };
        let first=owner("Проверь отложенную загрузку и сохранение журнала.");
        let p1=progress("reply-progress-1","Начал проверку. Сопоставляю данные.",first);
        let scope=store.code_scope(run,token,aid).unwrap();
        let tool=store.begin_code_observation(run,token,aid,"reply-anchor-fixture","return 18;",&scope).unwrap();
        store.publish_code_observation(tool,"reply-anchor-fixture","Synthetic evidence.".into(),120,Some(("completed",None))).unwrap();
        let p2=progress("reply-progress-2","Первые проверки прошли.",first);

        let mut state=State::new(store.clone(),"synthetic fixtures".into());
        state.set_ui_language(UiLanguage::Russian);
        state.select(chat.clone());state.focused=true;
        let mut rt=rune::Runtime::new(state,super::super::view,(1000.,920.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|for _ in 0..30{rt.frame(0.016);};
        let rect=|rt:&rune::Runtime<State>,key:&str|rt.elements().iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).map(|e|e.rect);
        let anchor=|rt:&rune::Runtime<State>,id|rect(rt,&format!("reply-reference-{id}")).expect("mounted exact reply link");
        let preview=|rt:&rune::Runtime<State>,id|rect(rt,&format!("reply-excerpt-{id}"));
        let capture=|rt:&mut rune::Runtime<State>,name:&str|{
            if let Some(dir)=std::env::var_os("AGENT_CHAT_REPLY_REFERENCE_PNG_DIR"){
                let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
                painter.capture_subtree(rt,"chat-shell").unwrap().with_rgba(|w,h,rgba|
                    image::save_buffer(std::path::Path::new(&dir).join(name),rgba,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
            }
        };
        let authors=|rt:&rune::Runtime<State>|rt.elements().iter().filter(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("pass-author-")||k.starts_with("message-author-"))).count();
        let links=|rt:&rune::Runtime<State>|rt.elements().iter().filter(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("reply-reference-"))).count();
        let badge=|rt:&rune::Runtime<State>,id| {
            let count=rect(rt,&format!("pass-steering-count-{id}")).expect("clarification badge");
            let toggle=rect(rt,&format!("pass-toggle-{id}")).expect("work disclosure");
            assert!(count[2]>35.&&count[3]>=18.,"badge must be readable: {count:?}");
            assert!(count[0]>=toggle[0]&&count[0]+count[2]<=toggle[0]+toggle[2]+0.5);
            assert!((count[1]+count[3]/2.-toggle[1]-toggle[3]/2.).abs()<=1.5,"badge must align with disclosure");
        };
        let click=|rt:&mut rune::Runtime<State>,key:String|{
            let [x,y,w,h]=rect(rt,&key).expect("clickable target");
            rt.pointer_move(x+w/2.,y+h/2.);
            rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);
        };
        settle(&mut rt);
        let pass_id=rt.state.pass_by_row[&p1].id;
        assert_eq!(links(&rt),0,"the active work must have no reply anchors");
        assert_eq!(authors(&rt),1);
        assert!(rt.state.reply_references.snippets.is_empty(),"no preview reads for progress");
        assert!(rect(&rt,&format!("tool-group-{tool}")).is_some());

        let p3=progress("reply-progress-3","Append: checked boundaries.",first);
        let steering=owner("First clarification: verify restart behavior.");
        let p4=progress("reply-progress-4","Checking the clarified scenario.",steering);
        let p5=progress("reply-progress-5","The restart snapshot matched.",steering);
        let second_steering=owner("Second clarification: preserve the first scenario as well.");
        let p6=progress("reply-progress-6","Returning to the initial scenario.",first);
        rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(&mut rt);
        assert_eq!(links(&rt),0,"even distinct intermediate reply targets get no visible reference");
        assert!(rt.state.reply_references.snippets.is_empty());
        badge(&rt,pass_id);
        assert!(rect(&rt,&format!("entry-{}",steering.0)).is_some());
        assert!(rect(&rt,&format!("entry-{}",second_steering.0)).is_some());
        assert!(store.desktop_reply_previews(&other,&[(p4,steering.0,steering.1)]).unwrap().is_empty());
        assert!(store.desktop_reply_previews(&chat,&[(p4,steering.0,steering.1+1)]).unwrap().is_empty());
        assert!(store.desktop_reply_previews(&chat,&[(p4,first.0,first.1)]).unwrap().is_empty(),
            "a different source reference may not be silently substituted");
        capture(&mut rt,"reply-references-active.png");

        let (final_id,_)=store.send_pool_message_referenced(run,token,aid,"Готово: оба сценария проверены.",
            "reply-final","final",None,Some(second_steering.0),Some(first),&[]).unwrap();
        rt.update(|s,tx|{s.refresh_from_poll(tx);});settle(&mut rt);
        assert_eq!(links(&rt),1);
        assert_eq!(authors(&rt),1);
        assert!(preview(&rt,final_id).is_some(),"collapsed pass must not hide the final answer's only visible reference");
        let final_anchor=anchor(&rt,final_id);
        let author=rect(&rt,&format!("pass-author-{pass_id}")).expect("rendered completed agent name");
        assert!(final_anchor[1]+final_anchor[3]<=author[1]+0.5,"final reply must render above completed agent name: anchor={final_anchor:?} author={author:?}");
        assert!(rect(&rt,&format!("entry-{}",steering.0)).is_none());
        assert!(rect(&rt,&format!("entry-{}",second_steering.0)).is_none());
        assert_eq!(rt.state.pass_by_row[&final_id].steering_count,2);
        badge(&rt,pass_id);
        assert!(rt.state.reply_references.snippets.contains_key(&first));
        assert_eq!(rt.state.reply_references.snippets.len(),1);
        assert!(rect(&rt,&format!("entry-{p2}")).is_none());
        for (mid,target) in [(p1,first),(p2,first),(p3,first),(p4,steering),(p5,steering),(p6,first)] {
            assert!(store.history(&chat).unwrap().iter().any(|m|m.id==mid&&m.reply_to==Some(target)));
            assert!(rect(&rt,&format!("reply-reference-{mid}")).is_none());
        }
        capture(&mut rt,"reply-references-completed.png");
        let body_gap=|rt:&rune::Runtime<State>| {
            let header=rect(rt,&format!("pass-author-{pass_id}")).unwrap();
            let body=rect(rt,&format!("entry-{final_id}")).unwrap();
            body[1]-header[1]-header[3]
        };
        let with_reference=body_gap(&rt);
        eprintln!("with reference: {:?} {:?} {:?}",rect(&rt,&format!("pass-author-{pass_id}")),rect(&rt,&format!("pass-header-{pass_id}")),rect(&rt,&format!("entry-{final_id}")));
        rt.update(|s,_|{s.history.rows.iter_mut().find(|m|m.id==final_id).unwrap().reply_to=None;});
        settle(&mut rt);
        assert_eq!(links(&rt),0);assert_eq!(authors(&rt),1);
        let without_reference=body_gap(&rt);
        eprintln!("without reference: {:?} {:?} {:?}",rect(&rt,&format!("pass-author-{pass_id}")),rect(&rt,&format!("pass-header-{pass_id}")),rect(&rt,&format!("entry-{final_id}")));
        eprintln!("native header to final gap: reply={with_reference:.2}px no_reply={without_reference:.2}px");
        assert!((with_reference-without_reference).abs()<=0.75,"reply must not add spacing");
        capture(&mut rt,"reply-references-no-reference.png");
        rt.update(|s,_|{s.history.rows.iter_mut().find(|m|m.id==final_id).unwrap().reply_to=Some(first);});
        settle(&mut rt);
        assert_eq!(links(&rt),1);
        let before_open=rect(&rt,&format!("pass-author-{pass_id}")).unwrap();
        click(&mut rt,format!("pass-toggle-{pass_id}"));
        assert!(rt.state.expanded_completed_passes.contains(&pass_id));
        let after_open=rect(&rt,&format!("pass-author-{pass_id}")).unwrap();
        assert!((before_open[1]-after_open[1]).abs()<=1.,"reply pass header anchor: {before_open:?} => {after_open:?}");
        assert_eq!(links(&rt),1);
        let final_anchor=anchor(&rt,final_id);
        assert_eq!(authors(&rt),1,"expanded work must keep only the original author");
        let author=rect(&rt,&format!("pass-author-{pass_id}")).expect("shared author");
        assert!(final_anchor[1]+final_anchor[3]<=author[1]+0.5);
        badge(&rt,pass_id);
        let s1=rect(&rt,&format!("entry-{}",steering.0)).unwrap();
        let s2=rect(&rt,&format!("entry-{}",second_steering.0)).unwrap();
        assert!(s1[1]+s1[3]<=s2[1]+0.5&&s2[1]>author[1] && s2[1]<rect(&rt,&format!("entry-{final_id}")).unwrap()[1],"steering chronology belongs inside expanded work");
        for mid in [p1,p2,p3,p4,p5,p6]{assert!(rect(&rt,&format!("reply-reference-{mid}")).is_none());}
        capture(&mut rt,"reply-references-expanded.png");
        click(&mut rt,format!("reply-reference-{final_id}"));
        assert!(rt.state.history.rows.iter().any(|m|m.id==first.0));
        click(&mut rt,format!("pass-toggle-{pass_id}"));
        rt.set_viewport((450.,880.),1.);settle(&mut rt);
        let [x,_,w,_]=anchor(&rt,final_id);
        assert!(x>=0.&&x+w<=450.5);
        assert_eq!(links(&rt),1);
        badge(&rt,pass_id);
        capture(&mut rt,"reply-references-narrow.png");
        // Give the narrow expanded transcript enough height to observe both
        // the work badge and the final author's exact reference in one frame.
        rt.set_viewport((450.,1080.),1.);settle(&mut rt);
        click(&mut rt,format!("pass-toggle-{pass_id}"));
        assert_eq!(links(&rt),1);
        badge(&rt,pass_id);
        let a=anchor(&rt,final_id);
        assert_eq!(authors(&rt),1);
        let name=rect(&rt,&format!("pass-author-{pass_id}")).unwrap();
        assert!(a[1]+a[3]<=name[1]+0.5&&a[0]+a[2]<=450.5);
        capture(&mut rt,"reply-references-narrow-expanded.png");
    }

}
