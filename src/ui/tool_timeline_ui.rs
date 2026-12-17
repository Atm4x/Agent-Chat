use super::tr;
use super::{State, history_button};
use crate::{presentation::{c,label as l,ACCENT,BG,EDGE,INK,MUTED,PANEL,SURFACE},tool_timeline::{ToolEntry,ToolGroup,ToolKind}};
use rune::{El,Shape,LineCap,TextStyle,ScrollSpec,canvas,col,row,spacer};

fn glyph(kind: ToolKind, ink: &str) -> El {
    let color=c(ink);
    let shape=match kind {
        ToolKind::Search=>Shape::new().stroke(vec![[8.,2.],[12.,3.],[14.,7.],[13.,11.],[10.,13.],[6.,13.],[3.,10.],[2.,6.],[4.,3.],[8.,2.]],1.5,color).line([12.,12.],[19.,19.],1.7,LineCap::Round,color),
        ToolKind::Git=>Shape::new().stroke(vec![[4.,3.],[4.,16.]],1.6,color).stroke(vec![[4.,11.],[8.,11.],[13.,6.],[13.,3.]],1.6,color).stroke(vec![[2.,2.],[6.,2.],[6.,5.],[2.,5.],[2.,2.]],1.2,color).stroke(vec![[11.,1.],[15.,1.],[15.,4.],[11.,4.],[11.,1.]],1.2,color).stroke(vec![[2.,15.],[6.,15.],[6.,18.],[2.,18.],[2.,15.]],1.2,color),
        ToolKind::File=>Shape::new().stroke(vec![[3.,5.],[8.,5.],[10.,8.],[18.,8.],[18.,17.],[3.,17.],[3.,5.]],1.5,color),
        ToolKind::Build=>Shape::new().stroke(vec![[3.,7.],[10.,3.],[17.,7.],[17.,15.],[10.,19.],[3.,15.],[3.,7.]],1.5,color).stroke(vec![[3.,7.],[10.,11.],[17.,7.]],1.4,color).line([10.,11.],[10.,19.],1.4,LineCap::Round,color),
        ToolKind::Terminal=>Shape::new().stroke(vec![[3.,5.],[8.,10.],[3.,15.]],1.6,color).line([11.,15.],[18.,15.],1.6,LineCap::Round,color),
    };
    canvas(shape.view_box(21.,21.)).size(16.,16.).shrink()
}
fn chevron(expanded:bool)->El {
    let points=if expanded{vec![[4.,6.],[9.,11.],[14.,6.]]}else{vec![[6.,4.],[11.,9.],[6.,14.]]};
    canvas(Shape::new().stroke(points,1.5,c(MUTED)).view_box(18.,18.)).size(14.,14.).shrink()
}
fn status_ink(status:&str)->&'static str {
    match status {"running"=>ACCENT,"pending"|"queued"=>"#c2a678","failed"|"invalid"=>"#f28a92","denied"|"expired"|"unknown"=>"#c2a678",_=>MUTED}
}
fn status_label(entry:&ToolEntry)->String {
    match entry.status() {
        "running"=>if entry.call.as_ref().is_some_and(|c|c.cancel_requested){"Stopping".into()}else{"Running".into()},"pending" if entry.origin.as_ref().is_some_and(|o|o.source=="managed_proxy")=>tr("Awaiting review").into(),"pending"|"queued"=>"Queued".into(),"succeeded"=>entry.call.as_ref().and_then(|c|c.elapsed_ms).map(|ms|if ms<1000{format!("{ms} ms")}else{format!("{:.1}s",ms as f64/1000.)}).unwrap_or_else(||"Done".into()),
        "failed"=>"Failed".into(),"denied"=>"Declined".into(),"expired"=>"Expired".into(),"unknown"=>"Unknown".into(),"cancelled"=>"Cancelled".into(),_=>"Invalid".into(),
    }
}
fn activity_highlight(mut line:El,active:bool,s:&State)->El {
    if active && s.visible {
        let t=(s.tool_animation_epoch.elapsed().as_secs_f32()/1.7).fract();
        let p=t*1.5-0.25;
        let mut stops=vec![(0.,rune::Color::TRANSPARENT),(1.,rune::Color::TRANSPARENT)];
        for (x,color) in [(p-0.24,rune::Color::TRANSPARENT),(p,c("#1c2734")),(p+0.24,rune::Color::TRANSPARENT)] {
            if (0.0..1.0).contains(&x) {stops.push((x,color));}
        }
        stops.sort_by(|a,b|a.0.total_cmp(&b.0));
        line=line.linear_gradient(std::f32::consts::FRAC_PI_2,stops);
    }
    line
}
fn compact_line(entry:&ToolEntry,expanded:bool,s:&State,meta:El)->El {
    let line=row().w_full().min_w(0.).h(28.).px(6.).gap(7.).items_center().radius(5.)
        .hover(c(PANEL)).role("button").focusable(true)
        .child(glyph(entry.kind(),status_ink(entry.status())))
        .child(l(entry.title(),12.5,450.,if entry.running(){INK}else{"#b9c3cf"}).truncate().grow(1.).min_w(0.))
        .child(meta)
        .child(chevron(expanded));
    activity_highlight(line,entry.running(),s)
}
pub(super) const VIRTUAL_TOOL_THRESHOLD:usize=64;

fn group_at(s:&State,gid:i64)->&ToolGroup {
    crate::tool_timeline::find_group(&s.tool_timeline,&s.history.rows,gid).expect("virtual tool group is scoped to the current timeline")
}

fn group_header(group:&ToolGroup,s:&State)->El {
    let gid=group.id();let expanded=s.expanded_tool_groups.contains(&gid);
    let running=group.running_count();
    let review=group.calls.iter().filter(|e|e.status()=="pending"&&e.origin.as_ref().is_some_and(|o|o.source=="managed_proxy")).count();
    let pending=group.pending_count().saturating_sub(review);let issues=group.issue_count();
    let mut meta=row().items_center().gap(8.).shrink().child(l(format!("{} {}",group.calls.len(),if group.calls.len()==1{"call"}else{"calls"}),11.,450.,MUTED));
    if let Some(o)=group.headline().origin.as_ref(){meta=meta.child(l(crate::pool::model_label(&o.model),10.5,600.,ACCENT));}
    if running>0 {meta=meta.child(l(if running==1{"Running".into()}else{format!("{running} running")},11.,500.,ACCENT));}
    if pending>0 {meta=meta.child(l(format!("{pending} queued"),11.,550.,"#c2a678"));}
    if review>0 {meta=meta.child(l(format!("{}: {review}",tr("Awaiting review")),11.,550.,"#c2a678"));}

    if issues>0 {meta=meta.child(l(format!("{issues} issues"),11.,500.,"#c2a678"));}
    compact_line(group.headline(),expanded,s,meta)
        .key(format!("tool-group-header-{gid}"))
        .label(if expanded{"Collapse tool calls"}else{"Expand tool calls"})
        .help("Recorded local tool calls. Expand to see the individual commands.")
        .on_press(move|s:&mut State|{s.history_motion.discard_intent();if !s.expanded_tool_groups.remove(&gid){s.expanded_tool_groups.insert(gid);}s.refresh();})
}
pub(super) fn flat_header(group:&ToolGroup,s:&State)->El {
    row().key(format!("tool-group-{}",group.id())).w_full().gap(9.).items_start().child(col().size(28.,1.).shrink()).child(col().grow(1.).min_w(0.).max_w(840.).child(group_header(group,s)))
}
pub(super) fn flat_call(group:&ToolGroup,index:usize,s:&State)->El {
    let entry=&group.calls[index];
    row().key(entry.row_key().to_owned()).w_full().gap(9.).items_start().child(col().size(28.,1.).shrink()).child(col().grow(1.).min_w(0.).max_w(840.).pl(12.).border_sides([0.,0.,0.,1.],c(EDGE)).child(call_body(entry,group.id(),s).key("call-body")))
}
pub(super) fn group_view(group:&ToolGroup,s:&State)->El {
    let gid=group.id();let expanded=s.expanded_tool_groups.contains(&gid);
    let header=group_header(group,s);
    let mut body=col().grow(1.).min_w(0.).max_w(840.).gap(2.).child(header);
    if expanded {
        let rows=col().key(format!("tool-rows-{gid}")).w_full().gap(1.).pl(12.).border_sides([0.,0.,0.,1.],c(EDGE));
        let rows=if group.calls.len()>=VIRTUAL_TOOL_THRESHOLD {
            // Use the existing conversation viewport, not a second scroller.
            // Rune measures expanded rows at their real height and retains keys.
            rows.growth(rune::GrowthSpec::default())
                .virtual_rows(group.calls.len(),29.,move|s:&State,i|std::borrow::Cow::Borrowed(group_at(s,gid).calls[i].row_key()),move|s:&State,i|call_view(&group_at(s,gid).calls[i],gid,s))
                .virtual_rows_version(s.timeline_epoch).virtual_rows_append_only()
        } else {rows.children(group.calls.iter().map(|entry|call_view(entry,gid,s)))};
        body=body.child(rows);
    }
    row().key(format!("tool-group-{gid}")).w_full().gap(9.).items_start().child(col().size(28.,1.).shrink()).child(body)
}
fn call_view(entry:&ToolEntry,gid:i64,s:&State)->El {
    call_body(entry,gid,s).key(entry.row_key().to_owned())
}
fn call_body(entry:&ToolEntry,gid:i64,s:&State)->El {
    let mid=entry.id;let expanded=s.expanded_tools.get(&mid)==Some(&gid);
    let line=compact_line(entry,expanded,s,l(status_label(entry),11.,450.,status_ink(entry.status())).shrink())
        .key(format!("tool-line-{mid}"))
        .label(if expanded{"Collapse command and output"}else{"Expand command and output"})
        .on_press(move|s:&mut State|{s.history_motion.discard_intent();if s.expanded_tools.remove(&mid).is_none(){s.expanded_tools.insert(mid,gid);}s.refresh();});
    let mut body=col().w_full().gap(2.).child(line);
    if expanded {body=body.child(details(entry,s));}
    body
}
fn code_block(value:&str,cap:f32,live:bool)->El {
    let height=(value.split('\n').count().max((value.chars().count()+79)/80).max(1) as f32*17.+18.).clamp(31.,cap);
    col().w_full().h(height).radius(5.).fill(c(BG)).scroll(ScrollSpec{stick_bottom:live})
        .child(col().w_full().padding(6.).child(rune::text(value).font(TextStyle::new(12.,400.).mono().lh(17.)).color(c(INK)).wrap().selectable(true)))
}
fn details(entry:&ToolEntry,s:&State)->El {
    let Some(call)=&entry.call else{return l("Invalid stored tool record",12.,400.,"#f28a92");};
    let mid=entry.id;let command=entry.command();let copy_command=command.clone();
    let online=s.active.as_ref().is_some_and(|id|s.agents.iter().any(|a|&a.id==id&&a.online));
    let pending=entry.status()=="queued"&&call.expires_at>crate::approval::now()&&online;
    let mut body=col().w_full().gap(6.).padding(8.).radius(6.).fill(c(SURFACE)).border(1.,c(EDGE))
        .children(entry.origin.as_ref().map(|o|l(format!("{} · {} · managed proxy · session {} · assignment {}",crate::pool::model_label(&o.model),crate::pool::role_label(&o.role),o.run_id.chars().take(8).collect::<String>(),o.assignment_id.chars().take(8).collect::<String>()),11.,550.,ACCENT).wrap()))
        .child(row().items_center().gap(6.).child(l(if matches!(call.operation,crate::local_tool::Operation::ApplyPatch{..}) {tr("Patch diff")} else {"Command"},11.,550.,MUTED)).child(spacer()).child(col().px(5.).py(2.).radius(4.).hover(c(PANEL)).child(l("Copy",11.,500.,MUTED)).on_press(move|_:&mut State,tx: &mut rune::Tx|tx.copy(copy_command.clone()))))
        .child(code_block(&command,180.,false).key(format!("tool-command-{mid}")))
        .child(l(format!("Directory: {}",call.root),11.,400.,MUTED).selectable(true));
    if let crate::local_tool::Operation::Terminal{backend,timeout_seconds,..}=&call.operation {
        body=body.child(l(format!("{} · timeout {} s",backend.label(),timeout_seconds),11.,400.,MUTED));
        if pending {body=body.child(l("Full local account permissions. Project is the starting directory, not a sandbox.",11.,500.,"#c2a678"));}
    }
    if let Some(agent)=&s.active {
        let restore_source=match &call.operation {crate::local_tool::Operation::RestoreCheckpoint{checkpoint_id} if pending=>Some(*checkpoint_id),_=>None};
        if matches!(call.operation,crate::local_tool::Operation::ApplyPatch{..}|crate::local_tool::Operation::DeleteFile{..}|crate::local_tool::Operation::RestoreCheckpoint{..}) {
            if let Ok(effects)=s.store.local_checkpoint_summary(agent,restore_source.unwrap_or(mid)) && !effects.is_empty(){
                let mut summary=col().w_full().gap(4.).child(l(format!("{} #{}",if restore_source.is_some(){"Restore plan from checkpoint"}else{"Managed checkpoint"},restore_source.unwrap_or(mid)),11.,550.,ACCENT));
                for (path,state,before,after) in effects {
                    if restore_source.is_some() && state!="applied"{continue;}
                    let (before,after)=if restore_source.is_some(){(after,before)}else{(before,after)};
                    let action=match (before,after){(false,true)=>"Create",(true,false)=>"Delete",_=>"Replace"};
                    summary=summary.child(l(format!("{action} · {path} · {}",if restore_source.is_some(){"requested"}else{&state}),11.,400.,if state=="attempting"{"#c2a678"}else{MUTED}).selectable(true));
                }
                body=body.child(summary);
            }
        }
    }
    if pending {
        body=body.child(l("Waiting for worker capacity.",12.,500.,INK))
            .child(history_button("Cancel queued").on_press(move|s:&mut State|{if let Err(e)=s.store.cancel_local_tool_owner(mid){s.error=e;}s.refresh();}));
    } else {
        if entry.running()&&call.operation.supports_running_cancel()&&!call.cancel_requested {body=body.child(row().items_center().child(spacer()).child(history_button("Stop").on_press(move|s:&mut State|{if let Err(e)=s.store.cancel_local_tool_owner(mid){s.error=e;}s.refresh();})));}
        let mut status=status_label(entry);if let Some(code)=call.exit_code{status.push_str(&format!(" · exit {code}"));}
        let result=format!("{status}\n\nstdout\n{}\n\nstderr\n{}",call.stdout,call.stderr);
        body=body.child(row().items_center().gap(5.).child(l(status,11.,500.,status_ink(entry.status()))).child(spacer()).child(col().px(5.).py(2.).radius(4.).hover(c(PANEL)).child(l("Copy preview",11.,500.,MUTED)).on_press(move|_:&mut State,tx: &mut rune::Tx|tx.copy(result.clone()))));
        if !call.stdout.is_empty(){body=body.child(l("stdout",11.,500.,MUTED)).child(code_block(&call.stdout,220.,entry.running()).key(format!("tool-stdout-{mid}")));}
        if !call.stderr.is_empty(){body=body.child(l("stderr",11.,500.,"#c2a678")).child(code_block(&call.stderr,160.,entry.running()).key(format!("tool-stderr-{mid}")));}
        if let Some(output)=&call.output {
            for (name,summary) in [("stdout",&output.stdout),("stderr",&output.stderr)] {
                if summary.observed_bytes==0 && summary.complete {continue;}
                let size=if summary.complete{format!("{} bytes · complete",summary.stored_bytes)}else{format!("{} / {} observed bytes · {}",summary.stored_bytes,summary.observed_bytes,summary.limitation.as_deref().unwrap_or("incomplete"))};
                let mut line=row().w_full().items_center().gap(6.).child(l(format!("{name} · {size}"),10.5,450.,MUTED).grow(1.).min_w(0.).truncate());
                if summary.sha256.is_some() && let Some(agent)=s.active.clone() {
                    let label=if summary.utf8_text{"Copy captured text"}else{"Copy captured base64"};
                    line=line.child(col().px(5.).py(2.).radius(4.).hover(c(PANEL)).child(l(label,11.,500.,MUTED)).on_press(move|s:&mut State,tx: &mut rune::Tx|match s.store.local_copy_output(&agent,mid,name){Ok(data)=>tx.copy(data),Err(e)=>s.error=e}));
                }
                body=body.child(line);
            }
        }
        if call.stdout.is_empty()&&call.stderr.is_empty(){body=body.child(l(if entry.running(){"Waiting for output…"}else{"No output"},11.,400.,MUTED));}
    }
    col().w_full().pl(23.).pb(4.).child(body)
}
