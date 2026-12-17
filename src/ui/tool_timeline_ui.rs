use super::tr;
use super::{State, history_button};
use crate::{local_tool::{Call,Operation}, coding::Tool, presentation::{c,label as l,ACCENT,BG,EDGE,INK,MUTED,PANEL},tool_timeline::{ToolEntry,ToolGroup,ToolKind}};
use rune::{El,Shape,LineCap,TextStyle,ScrollSpec,canvas,col,row};

fn glyph(kind: ToolKind, ink: &str) -> El {
    let color=c(ink);
    let shape=match kind {
        ToolKind::Search=>Shape::new().stroke(vec![[8.,2.],[12.,3.],[14.,7.],[13.,11.],[10.,13.],[6.,13.],[3.,10.],[2.,6.],[4.,3.],[8.,2.]],1.5,color).line([12.,12.],[19.,19.],1.7,LineCap::Round,color),
        ToolKind::Git=>Shape::new().stroke(vec![[4.,3.],[4.,16.]],1.6,color).stroke(vec![[4.,11.],[8.,11.],[13.,6.],[13.,3.]],1.6,color).stroke(vec![[2.,2.],[6.,2.],[6.,5.],[2.,5.],[2.,2.]],1.2,color).stroke(vec![[11.,1.],[15.,1.],[15.,4.],[11.,4.],[11.,1.]],1.2,color).stroke(vec![[2.,15.],[6.,15.],[6.,18.],[2.,18.],[2.,15.]],1.2,color),
        ToolKind::File=>Shape::new().stroke(vec![[3.,5.],[8.,5.],[10.,8.],[18.,8.],[18.,17.],[3.,17.],[3.,5.]],1.5,color),
        ToolKind::Build=>Shape::new().stroke(vec![[3.,7.],[10.,3.],[17.,7.],[17.,15.],[10.,19.],[3.,15.],[3.,7.]],1.5,color).stroke(vec![[3.,7.],[10.,11.],[17.,7.]],1.4,color).line([10.,11.],[10.,19.],1.4,LineCap::Round,color),
        ToolKind::Code=>Shape::new().stroke(vec![[6.,4.],[2.,10.],[6.,16.]],1.5,color).stroke(vec![[14.,4.],[18.,10.],[14.,16.]],1.5,color).line([8.,17.],[12.,3.],1.5,LineCap::Round,color),
        ToolKind::Terminal=>Shape::new().stroke(vec![[3.,5.],[8.,10.],[3.,15.]],1.6,color).line([11.,15.],[18.,15.],1.6,LineCap::Round,color),
    };
    canvas(shape.view_box(21.,21.)).size(16.,16.).shrink()
}
fn chevron(expanded:bool)->El {
    let points=if expanded{vec![[4.,6.],[9.,11.],[14.,6.]]}else{vec![[6.,4.],[11.,9.],[6.,14.]]};
    canvas(Shape::new().stroke(points,1.5,c(MUTED)).view_box(18.,18.)).size(14.,14.).shrink()
}
fn status_ink(status:&str)->&'static str {
    match status {"running"=>ACCENT,"pending"|"queued"=>"#c2a678","failed"|"invalid"=>"#f28a92","denied"|"expired"|"unknown"|"interrupted"=>"#c2a678",_=>MUTED}
}
fn status_label(entry:&ToolEntry)->String {
    if entry.failure_code()==Some("steering_required"){return tr("Not run").into();}
    match entry.status() {
        "running"=>if entry.call.as_ref().is_some_and(|c|c.cancel_requested){tr("Stopping").into()}else{tr("Running").into()},"pending" if entry.origin.as_ref().is_some_and(|o|o.source=="managed_proxy")=>tr("Awaiting review").into(),"pending"|"queued"=>tr("Queued").into(),"succeeded"=>tr("Done").into(),
         "failed"=>tr("Failed").into(),"denied"=>tr("Declined").into(),"expired"=>tr("Expired").into(),"unknown"=>tr("Unknown").into(),"cancelled"=>tr("Cancelled").into(),
        "interrupted"=>tr("Interrupted").into(),_=>tr("Invalid").into(),
    }
}
fn command_source(call:&Call)->Option<&str> {
    match &call.operation {
        Operation::Coding{tool:Tool::ExecCommand{cmd,..}}=>Some(cmd),
        Operation::Terminal{command,..}=>Some(command),
        _=>None,
    }
}
fn compact_title(entry:&ToolEntry)->String {
    let title=entry.title();
    let command=entry.call.as_ref().and_then(command_source);
    let context=command.and_then(|cmd|cmd.lines().find(|line|!line.trim().is_empty()));
    if let Some(context)=context {
        format!("{title}  {}",context.trim().chars().take(240).collect::<String>())
    }else{title}
}
fn compact_line(entry:&ToolEntry,expanded:bool,meta:El)->El {
    let mut line=row().w_full().min_w(0.).h(28.).min_h(28.).max_h(28.).px(6.).gap(7.).items_center().radius(5.)
        .hover(c(PANEL)).role("button").focusable(true);
    if entry.running() {line=line.fill(c("#1c2734"));}
    line.child(glyph(entry.kind(),status_ink(entry.status())))
        .child(l(compact_title(entry),12.5,450.,if entry.running(){INK}else{"#b9c3cf"}).truncate().grow(1.).min_w(0.))
        .child(meta)
        .child(chevron(expanded))
}

fn clock(entry:&ToolEntry,gid:i64,headline:bool,s:&State)->El {
    if !entry.running() {
        let label=entry.call.as_ref().and_then(|call|call.elapsed_ms).map_or_else(String::new,|ms|
            if ms<1000{format!("{ms} ms")}else{super::tool_viewport::format_elapsed(std::time::Duration::from_millis(ms))});
        return l(label,10.5,450.,MUTED).truncate().w(59.).h(17.).shrink();
    }
    let surface=super::tool_viewport::Surface::new(gid,entry.id,headline);
    let live=s.tool_viewport.clock(entry,&s.store);
    let epoch=s.history_view_epoch;
    rune::text(live.get().to_string()).font(TextStyle::new(10.5,450.).mono())
        .color(c(MUTED)).w(59.).h(17.).shrink().live_text(&live)
        .key(format!("tool-clock-{gid}-{}-{headline}",entry.id))
        .on_visible(move|s:&mut State,on,tx|{
            if epoch==s.history_view_epoch {
                if !on || super::tool_viewport::surface_is_running(s,&surface) {
                    s.tool_viewport.observe(surface,on);
                    if on {tx.wake_after(std::time::Duration::ZERO);}
                }
            }
            tx.live_only();
        })
}
pub(super) const VIRTUAL_TOOL_THRESHOLD:usize=64;

fn group_at(s:&State,gid:i64)->&ToolGroup {
    crate::tool_timeline::find_group(&s.tool_timeline,&s.history.rows,gid).expect("virtual tool group is scoped to the current timeline")
}

fn group_header(group:&ToolGroup,s:&State)->El {
    let gid=group.id();let expanded=s.expanded_tool_groups.contains(&gid);
    let singleton=group.calls.len()==1;
    let running=group.running_count();
    let review=group.calls.iter().filter(|e|e.status()=="pending"&&e.origin.as_ref().is_some_and(|o|o.source=="managed_proxy")).count();
    let pending=group.pending_count().saturating_sub(review);let issues=group.issue_count();
    let quantity=|count:usize,singular:&str,few:&str,plural:&str| {
        let noun=if tr("call")=="call" { if count==1{singular}else{plural} }
            else if (11..=14).contains(&(count%100)){plural}
            else { match count%10{1=>singular,2..=4=>few,_=>plural} };
        format!("{count} {}",tr(noun))
    };
    let headline=group.headline();
    let mut aggregate=quantity(group.calls.len(),"call","calls-few","calls");
    for (count,label) in [(running,"Running"),(pending,"Queued"),(review,"Awaiting review")] {
        if count>0 {aggregate.push_str(&format!(" · {}: {count}",tr(label)));}
    }
    if issues>0 {aggregate.push_str(&format!(" · {}",quantity(issues,"issue","issues-few","issues")));}
    let caption=if singleton {status_label(headline)} else {aggregate.clone()};
    let meta=row().items_center().gap(4.).min_w(0.).max_w(188.)
        .child(l(caption,11.,450.,status_ink(headline.status())).truncate().grow(1.).min_w(0.).w(117.).help(aggregate))
        .child(clock(headline,gid,true,s));
    let line=compact_line(headline,expanded,meta)
        .key(format!("tool-group-header-{gid}"))
        .label(tr(match (expanded,singleton){(true,true)=>"Collapse output",(false,true)=>"Expand output",
            (true,false)=>"Collapse tool calls",(false,false)=>"Expand tool calls"}))
        .help(tr("Agent Chat tool calls. Expand to see their results."))
        .on_press(move|s:&mut State|{
            s.history_motion.discard_intent();
            if s.expanded_tool_groups.remove(&gid) {
                s.tool_viewport.retain(|surface|surface.group!=gid||surface.headline);
                if singleton {s.expanded_tools.remove(&gid);s.tool_output_pages.remove(&gid);}
            } else {
                s.expanded_tool_groups.insert(gid);
                if singleton {s.expanded_tools.insert(gid,gid);}
            }
            s.refresh();
        });
    line
}
pub(super) fn flat_header(group:&ToolGroup,s:&State)->El {
    row().key(format!("tool-group-{}",group.id())).w_full().gap(9.).items_start().child(col().size(28.,1.).shrink()).child(col().grow(1.).min_w(0.).max_w(840.).child(group_header(group,s)))
}
pub(super) fn flat_call(group:&ToolGroup,index:usize,s:&State)->El {
    let entry=&group.calls[index];
    let body=if group.calls.len()==1 {expanded_details(entry,s)}else{call_body(entry,group.id(),s)};
    row().key(entry.row_key().to_owned()).w_full().gap(9.).items_start().child(col().size(28.,1.).shrink()).child(col().grow(1.).min_w(0.).max_w(840.).pl(12.).border_sides([0.,0.,0.,1.],c(EDGE)).child(body.key("call-body")))
}
pub(super) fn group_view(group:&ToolGroup,s:&State)->El {
    let gid=group.id();let expanded=s.expanded_tool_groups.contains(&gid);
    let header=group_header(group,s);
    let mut body=col().grow(1.).min_w(0.).max_w(840.).gap(2.).child(header);
    if expanded {
        let rows=col().key(format!("tool-rows-{gid}")).w_full().gap(1.).pl(12.).border_sides([0.,0.,0.,1.],c(EDGE));
        let rows=if let [entry]=group.calls.as_slice() {
            rows.child(expanded_details(entry,s).key(entry.row_key().to_owned()))
        } else if group.calls.len()>=VIRTUAL_TOOL_THRESHOLD {
            // Use the existing conversation viewport, not a second scroller.
            // Rune measures expanded rows at their real height and retains keys.
            rows.growth(rune::GrowthSpec::default())
                .virtual_rows(group.calls.len(),29.,move|s:&State,i|std::borrow::Cow::Borrowed(group_at(s,gid).calls[i].row_key()),move|s:&State,i|call_view(&group_at(s,gid).calls[i],gid,s))
                .virtual_rows_version(s.timeline_epoch).virtual_rows_append_only()
                .on_visible_rows(move|s:&mut State,range|{
                    let group=crate::tool_timeline::find_group(&s.tool_timeline,&s.history.rows,gid);
                    s.tool_viewport.retain(|surface|surface.group!=gid||surface.headline||
                        group.and_then(|g|g.calls.binary_search_by_key(&surface.message,|entry|entry.id).ok())
                            .is_some_and(|index|range.contains(&index)));
                    false
                })
        } else {rows.children(group.display_order().into_iter().map(|i|call_view(&group.calls[i],gid,s)))};
        body=body.child(rows);
    }
    row().key(format!("tool-group-{gid}")).w_full().gap(9.).items_start().child(col().size(28.,1.).shrink()).child(body)
}
fn call_view(entry:&ToolEntry,gid:i64,s:&State)->El {
    call_body(entry,gid,s).key(entry.row_key().to_owned())
}
fn call_body(entry:&ToolEntry,gid:i64,s:&State)->El {
    let mid=entry.id;let expanded=s.expanded_tools.get(&mid)==Some(&gid);
    let status=status_label(entry);
    let meta=row().items_center().gap(4.).min_w(0.).max_w(167.)
        .child(l(status.clone(),11.,450.,status_ink(entry.status())).truncate().grow(1.).min_w(0.).w(102.).help(status))
        .child(clock(entry,gid,false,s));
    let line=compact_line(entry,expanded,meta)
        .key(format!("tool-line-{mid}"))
        .label(tr(if expanded{"Collapse output"}else{"Expand output"}))
        .on_press(move|s:&mut State|{s.history_motion.discard_intent();if s.expanded_tools.remove(&mid).is_none(){s.expanded_tools.insert(mid,gid);}else{s.tool_output_pages.remove(&mid);}s.refresh();});
    let body=col().w_full().min_w(0.).gap(2.).child(line);
    let body=if entry.parent().is_some(){body.pl(9.).border_sides([0.,0.,0.,1.],c(EDGE))}else{body};
    if expanded{body.child(expanded_details(entry,s))}else{body}
}

fn code_block(value:&str,cap:f32,live:bool,fixed:bool)->El {
    let height=(value.split('\n').count().max((value.chars().count()+79)/80).max(1) as f32*17.+18.).clamp(31.,cap);
    col().w_full().min_w(0.).h(if fixed{cap}else{height}).radius(5.).fill(c(BG)).scroll(ScrollSpec{stick_bottom:live})
        .child(col().w_full().min_w(0.).padding(6.).child(rune::text(value).font(TextStyle::new(12.,400.).mono().lh(17.)).color(c(INK)).wrap_anywhere().selectable(true)))
}
fn external(call:&Call)->bool{matches!(call.operation,Operation::Coding{tool:Tool::Mcp{..}})}
fn terminal(call:&Call)->bool{matches!(call.operation,Operation::Coding{tool:Tool::ExecCommand{terminal_size:Some(_),..}})}
fn successful_no_output(entry:&ToolEntry,call:&Call)->bool{
    call.status=="succeeded"&&!entry.has_stdout()&&!entry.has_stderr()
        &&!call.output.as_ref().is_some_and(|o|o.stdout.observed_bytes>0||o.stderr.observed_bytes>0)
}
fn result_text(entry:&ToolEntry)->String{
    let Some(call)=&entry.call else{return tr("Invalid stored tool record").into();};
    match entry.failure_code(){
        Some("directory_not_found")=>return tr("Folder not found in this workspace").into(),
        Some("steering_required")=>return tr("Not started: a new instruction arrived").into(),
        Some("interrupted") if entry.stderr_head().starts_with("STEERING_REQUIRED")=>return tr("Interrupted by a new instruction").into(),
        Some("interrupted")=>return tr("Operation interrupted").into(),
        Some("cancelled")=>return tr("Operation cancelled; previous effects are not undone").into(),
        Some("not_run")=>return tr("Operation did not start").into(),
        Some("unknown_outcome")=>return tr("Outcome unknown; do not retry automatically").into(),
        _=>{}
    }
    if external(call){return tr("External payload is not shown").into();}
    if successful_no_output(entry,call) {
        return tr(if matches!(call.operation,Operation::Coding{tool:Tool::ListDir{..}}){
            "No visible entries in this folder"
        }else{"Finished without output"}).into();
    }
    if let Some(d)=call.diagnostics.iter().find(|d|d.level=="error"||d.level=="fatal").or_else(||call.diagnostics.first()){
        return format!("{}{}: {}",d.level,d.code.as_ref().map(|code|format!(" {code}")).unwrap_or_default(),d.message);
    }
    let display=if !entry.has_stdout()||call.status=="failed"&&entry.has_stderr(){entry.stderr_head()}else{entry.stdout_head()};
    // Only the most recent on-screen running calls can supply a long
    // record. The closed-row summary never follows or copies a raw stream.
    let live_tail=entry.running()&&!entry.summary_only();
    let display=if live_tail && display.len()>4096 {
        let mut start=display.len()-4096;
        while !display.is_char_boundary(start) {start+=1;}
        &display[start..]
    } else {display};
    let text=if terminal(call){std::borrow::Cow::Owned(crate::local_tool::vt_preview(display))}else{display.into()};
    let printable=|line:&&str|!line.trim().is_empty()&&!line.starts_with("[output truncated;");
    let visible_line=if live_tail{text.lines().rev().find(printable)}else{text.lines().find(printable)};
    if let Some(line)=visible_line {return line.chars().take(200).collect();}
    if call.in_flight(){return tr(if entry.running(){"Waiting for output"}else{"Waiting to run"}).into();}
    if entry.has_stdout()||entry.has_stderr()||call.output.as_ref().is_some_and(|o|o.stdout.observed_bytes>0||o.stderr.observed_bytes>0){
        return tr("Captured output available to copy").into();
    }
    tr(if call.status=="failed"{"Tool failed"}else{"No recorded result"}).into()
}
fn result_row(entry:&ToolEntry,s:&State)->El{
    let mid=entry.id;
    let mut result=row().key(format!("tool-result-{mid}")).min_w(0.).w_full().items_center().gap(5.);
    result=result.child(l(tr("Output"),11.5,550.,MUTED).shrink()).child(l(result_text(entry),11.5,450.,status_ink(entry.status()))
        .truncate().grow(1.).min_w(0.).key(format!("tool-outcome-{mid}")));
    if let Some(call)=&entry.call{
        let cancel=(call.status=="queued"&&call.expires_at>crate::approval::now())
            ||(entry.running()&&call.operation.supports_running_cancel()&&!call.cancel_requested);
        if cancel{
            result=result.child(history_button(tr(if entry.is_cell(){"Stop cell"}else if entry.running(){"Stop operation"}else{"Cancel queued"}))
                .key(format!("tool-cancel-{mid}"))
                .help(tr(if entry.is_cell(){"Stop the script without rolling back already dispatched work."}else{"Request stop of this owned process tree; effects are not rolled back."}))
                .on_press(move|s:&mut State|{if let Err(e)=s.store.cancel_local_tool_owner(mid){s.error=e;}s.refresh();}));
        }
        let can_copy=!external(call)&&(entry.has_stdout()||entry.has_stderr()
            ||call.output.as_ref().is_some_and(|o|o.stdout.stored_bytes>0||o.stderr.stored_bytes>0));
        if let Some(chat)=s.active.clone(){
            let copy=if can_copy{history_button(tr("Copy output"))}else{
                col().px(9.).py(5.).role("button").child(l(tr("Copy output"),12.,550.,"#707783"))
            };
            result=result.child(copy.key(format!("tool-copy-{mid}")).disabled(!can_copy)
                .help(tr(if can_copy{"Copy captured output; mixed streams and binary data keep their encoding."}else{"No captured output to copy."}))
                .on_press(move|s:&mut State,tx:&mut rune::Tx|match s.store.local_copy_tool_result(&chat,mid){
                    Ok(data)=>tx.copy(data),Err(e)=>s.error=tr(&e).into()
                }));
        }
    }
    result
}
fn diagnostics(entry:&ToolEntry)->Option<El>{
    let call=entry.call.as_ref()?;
    if external(call){return None;}
    let mid=entry.id;
    if !call.diagnostics.is_empty(){
        let mut lines=col().key(format!("tool-diagnostics-{mid}")).w_full().min_w(0.).gap(3.);
        for (i,d) in call.diagnostics.iter().enumerate(){
            let color=if d.level=="error"||d.level=="fatal"{"#f28a92"}else{"#c2a678"};
            let item=l(format!("{}{}: {}",d.level,d.code.as_ref().map(|v|format!(" {v}")).unwrap_or_default(),d.message),
                11.5,500.,color).wrap().grow(1.).min_w(0.);
            let mut line=row().w_full().min_w(0.).gap(5.).items_center().child(item);
            if let (Some(file),Some(line_no),Some(column))=(&d.file,d.line,d.column){
                let root=call.root.clone();let diagnostic=d.clone();
                let workdir=match &call.operation{
                    Operation::Coding{tool:Tool::ExecCommand{workdir,..}}=>workdir.clone(),_=>None,
                };
                line=line.child(history_button(&format!("{file}:{line_no}:{column}")).max_w(185.)
                    .key(format!("tool-diagnostic-{mid}-{i}"))
                    .on_press(move|s:&mut State|super::developer_tools::show_diagnostic(s,&root,workdir.as_deref(),&diagnostic)));
            }
            lines=lines.child(line);
        }
        return Some(col().w_full().min_w(0.).pl(23.).max_h(172.).scroll(ScrollSpec{stick_bottom:false}).child(lines));
    }
    None
}

fn expanded_details(entry:&ToolEntry,s:&State)->El {
    let mid=entry.id;
    let mut inner=col().w_full().min_w(0.).pl(23.).gap(3.).key(format!("tool-details-{mid}"));
    let Some(call)=&entry.call else{return inner.child(result_row(entry,s));};
    if let Some(command)=command_source(call) {
        let copy=command.to_owned();
        inner=inner
            .child(row().w_full().min_w(0.).items_center().gap(5.)
                .child(l(tr("Input / Command"),11.5,550.,MUTED).truncate().grow(1.).min_w(0.))
                .child(history_button(tr("Copy command")).key(format!("tool-copy-command-{mid}"))
                    .on_press(move|_:&mut State,tx:&mut rune::Tx|tx.copy(copy.clone()))))
            .child(code_block(command,112.,false,true).key(format!("tool-command-{mid}")));
    }
    inner=inner.child(result_row(entry,s)).children(diagnostics(entry));
    if external(call){return inner;}
    for (index,stream,label,preview) in [(0,"stdout","Standard output",call.stdout.as_str()),
        (1,"stderr","Standard error",call.stderr.as_str())]{
        let history=s.tool_output_pages.get(&mid).map(|p|&p[index]);
        let offset=history.and_then(|p|p.last().copied()).unwrap_or(0);
        let page=s.active.as_deref().filter(|_|call.operation.captures_process_output())
            .and_then(|chat|s.store.owner_tool_output_page(chat,mid,stream,offset).ok()).flatten();
        let show_raw=page.as_ref().filter(|p|!p.text.is_empty());
        let shown=show_raw.map_or(preview,|p|p.text.as_str());
        if shown.is_empty()&&!call.operation.captures_process_output(){continue;}
        let plain=if terminal(call)&&stream=="stdout"&&show_raw.is_none_or(|p|!p.binary){
            std::borrow::Cow::Owned(crate::local_tool::vt_preview(shown))
        }else{std::borrow::Cow::Borrowed(shown)};
        let mut toolbar=row().min_w(0.).w_full().items_center().gap(5.)
            .child(l(tr(label),11.,450.,MUTED).truncate().grow(1.).min_w(0.));
        if let Some(p)=show_raw {
            let suffix=if p.binary{" · base64"}else{""};
            toolbar=toolbar.child(l(format!("{}–{} / {}{suffix}",p.start+1,p.next,p.observed),
                10.,450.,MUTED).truncate().min_w(0.));
            if offset>0 {
                toolbar=toolbar.child(history_button(tr("Previous page")).key(format!("tool-page-prev-{mid}-{stream}")).on_press(move|s:&mut State,tx:&mut rune::Tx|{
                    if let Some(p)=s.tool_output_pages.get_mut(&mid){p[index].pop();}
                    s.refresh();tx.scroll_to_instant(format!("tool-{stream}-{mid}"),0.,0.);
                }));
            }
            if p.more {
                let next=p.next;
                toolbar=toolbar.child(history_button(tr("Next page")).key(format!("tool-page-next-{mid}-{stream}")).on_press(move|s:&mut State,tx:&mut rune::Tx|{
                    s.tool_output_pages.entry(mid).or_default()[index].push(next);
                    s.refresh();tx.scroll_to_instant(format!("tool-{stream}-{mid}"),0.,0.);
                }));
            }
        }
        let missing=page.as_ref().is_some_and(|p|p.start>offset);
        inner=inner.child(toolbar);
        if missing {inner=inner.child(l(tr("Some output was not retained"),11.,450.,MUTED));}
        let shell=command_source(call).is_some();
        let height=if stream=="stdout"{158.}else{108.};
        if !plain.is_empty()||shell {
            inner=inner.child(code_block(&plain,height,false,shell).key(format!("tool-{stream}-{mid}")));
        }
    }
    inner
}
