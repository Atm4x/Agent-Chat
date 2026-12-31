use crate::ui::action_style::{ChromeControl,HoverSkin};
use super::tr;
use super::{State, history_button};
use crate::{local_tool::{Call,Operation}, coding::Tool, presentation::{c,label as l,ACCENT,BG,INK,MUTED},tool_timeline::{ToolEntry,ToolGroup,ToolKind}};
use rune::{El,Shape,LineCap,TextStyle,ScrollSpec,canvas,col,row};

fn glyph(kind: ToolKind, ink: &str) -> El {
    let color=c(ink);
    let shape=match kind {
        ToolKind::Search=>Shape::new().stroke(vec![[8.,2.],[12.,3.],[14.,7.],[13.,11.],[10.,13.],[6.,13.],[3.,10.],[2.,6.],[4.,3.],[8.,2.]],1.5,color).line([12.,12.],[19.,19.],1.7,LineCap::Round,color),
        ToolKind::Git=>Shape::new().stroke(vec![[4.,3.],[4.,16.]],1.6,color).stroke(vec![[4.,11.],[8.,11.],[13.,6.],[13.,3.]],1.6,color).stroke(vec![[2.,2.],[6.,2.],[6.,5.],[2.,5.],[2.,2.]],1.2,color).stroke(vec![[11.,1.],[15.,1.],[15.,4.],[11.,4.],[11.,1.]],1.2,color).stroke(vec![[2.,15.],[6.,15.],[6.,18.],[2.,18.],[2.,15.]],1.2,color),
        ToolKind::File=>Shape::new().stroke(vec![[3.,5.],[8.,5.],[10.,8.],[18.,8.],[18.,17.],[3.,17.],[3.,5.]],1.5,color),
        ToolKind::Build=>Shape::new().stroke(vec![[3.,7.],[10.,3.],[17.,7.],[17.,15.],[10.,19.],[3.,15.],[3.,7.]],1.5,color).stroke(vec![[3.,7.],[10.,11.],[17.,7.]],1.4,color).line([10.,11.],[10.,19.],1.4,LineCap::Round,color),
        // LSP semantic navigation: three linked symbol nodes, distinct from
        // a folder or a shell. Same optical weight as the other outline icons.
        ToolKind::Lsp=>Shape::new().stroke(vec![[5.,10.],[10.,5.],[16.,5.]],1.5,color).stroke(vec![[5.,10.],[10.,15.],[16.,15.]],1.5,color)
            .stroke(vec![[3.,8.],[7.,8.],[7.,12.],[3.,12.],[3.,8.]],1.3,color)
            .stroke(vec![[14.,3.],[18.,3.],[18.,7.],[14.,7.],[14.,3.]],1.3,color)
            .stroke(vec![[14.,13.],[18.,13.],[18.,17.],[14.,17.],[14.,13.]],1.3,color),
        ToolKind::Code=>Shape::new().stroke(vec![[6.,4.],[2.,10.],[6.,16.]],1.5,color).stroke(vec![[14.,4.],[18.,10.],[14.,16.]],1.5,color).line([8.,17.],[12.,3.],1.5,LineCap::Round,color),
        ToolKind::Terminal=>Shape::new().stroke(vec![[3.,5.],[8.,10.],[3.,15.]],1.6,color).line([11.,15.],[18.,15.],1.6,LineCap::Round,color),
    };
    canvas(shape.view_box(21.,21.)).size(TOOL_GLYPH_SIZE,TOOL_GLYPH_SIZE).shrink()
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
    }else if let Some(Operation::Coding{tool:Tool::Lsp{queries,..}})=entry.call.as_ref().map(|c|&c.operation){
        let kinds=queries.iter().map(|q|q.kind.as_str()).collect::<Vec<_>>().join(", ");
        format!("{title}  {kinds}")
    }else{title}
}
const TOOL_GLYPH_SIZE:f32=16.;
const TOOL_HEAD_PAD:f32=6.;
const TOOL_GLYPH_CENTER:f32=TOOL_HEAD_PAD+TOOL_GLYPH_SIZE/2.;
const TOOL_RAIL_INK:&str="#45484c";

/// A single, non-interactive vertical guide centered under the actual
/// header glyph. Absolutely positioned so it adds neither inset nor height.
fn nested_rail(child:El,key:String)->El {
    col().w_full().min_w(0.)
        .child(child)
        .child(col().key(key).w(1.).pin(Some(TOOL_GLYPH_CENTER-0.5),Some(0.),None,Some(0.))
            .fill(c(TOOL_RAIL_INK)).a11y_hidden())
}
fn compact_line(entry:&ToolEntry,expanded:bool,meta:El,glyph_key:String)->El {
    let mut line=row().w_full().min_w(0.).h(28.).min_h(28.).max_h(28.).px(TOOL_HEAD_PAD).gap(7.).items_center().radius(5.)
        .chrome_hover(HoverSkin::Soft).chrome_button().focusable(true);
    if entry.running() {line=line.fill(c("#1c2734"));}
    line.child(glyph(entry.kind(),status_ink(entry.status())).key(glyph_key))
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
fn group_header(group:&ToolGroup,s:&State)->El {
    let gid=group.id();let expanded=s.expanded_tool_groups.contains(&gid);
    let total=group.total_count();
    let singleton=total==1;
    let running=group.running_count();
    let review=group.review_count();
    let pending=group.pending_count().saturating_sub(review);let issues=group.issue_count();
    let quantity=|count:usize,singular:&str,few:&str,plural:&str| {
        let noun=if tr("call")=="call" { if count==1{singular}else{plural} }
            else if (11..=14).contains(&(count%100)){plural}
            else { match count%10{1=>singular,2..=4=>few,_=>plural} };
        format!("{count} {}",tr(noun))
    };
    let headline=group.headline();
    let mut aggregate=quantity(total,"call","calls-few","calls");
    for (count,label) in [(running,"Running"),(pending,"Queued"),(review,"Awaiting review")] {
        if count>0 {aggregate.push_str(&format!(" · {}: {count}",tr(label)));}
    }
    if issues>0 {aggregate.push_str(&format!(" · {}",quantity(issues,"issue","issues-few","issues")));}
    let caption=if singleton {status_label(headline)} else {aggregate.clone()};
    let meta=row().items_center().gap(4.).min_w(0.).max_w(188.)
        .child(l(caption,11.,450.,status_ink(headline.status())).truncate().grow(1.).min_w(0.).w(117.).help(aggregate))
        .child(clock(headline,gid,true,s));
    let line=compact_line(headline,expanded,meta,format!("tool-group-glyph-{gid}"))
        .key(format!("tool-group-header-{gid}"))
        .label(tr(match (expanded,singleton){(true,true)=>"Collapse output",(false,true)=>"Expand output",
            (true,false)=>"Collapse tool calls",(false,false)=>"Expand tool calls"}))
        .help(tr("Agent Chat tool calls. Expand to see their results."))
        .on_press(move|s:&mut State,tx:&mut rune::Tx|{
            // An explicit fold is an inspection gesture, not a request to
            // scroll to the transcript tail after the body makes it taller.
            tx.release_stick_bottom(s.history_key());
            tx.keep_on_screen(format!("tool-group-header-{gid}"));
            s.history_motion.discard_intent();
            if s.expanded_tool_groups.remove(&gid) {
                s.tool_viewport.retain(|surface|surface.group!=gid||surface.headline);
                // Legacy groups keep remembered disclosure just as before.
                // Weighted managed groups evict all hidden details by design.
                if singleton{s.expanded_tools.remove(&gid);s.tool_output_pages.remove(&gid);}
                else if s.history.inner_pages.values().any(|p|p.groups.contains_key(&gid)){s.expanded_tools.retain(|_,g|*g!=gid);s.tool_output_pages.retain(|mid,_|s.expanded_tools.contains_key(mid));}
            } else {
                s.expanded_tool_groups.insert(gid);
                if singleton {s.expanded_tools.insert(gid,gid);}
            }
            // Explicit disclosure seeks the stable group identity, never an
            // arbitrary first call of a retained slice. Start at its first
            // children instead of silently showing only the newest calls.
            if let Some(p)=s.pass_by_row.get(&gid){s.inner_requests.insert(p.id,crate::store::InnerRequest::Around(gid));}
            s.history_structure_version=s.history_structure_version.wrapping_add(1);
            s.detail_version=s.detail_version.wrapping_add(1);
            s.refresh();
        });
    line
}
pub(super) fn flat_header(group:&ToolGroup,s:&State)->El {
    row().key(format!("tool-group-{}",group.id())).w_full().gap(9.).items_start().child(col().size(28.,1.).shrink()).child(col().grow(1.).min_w(0.).max_w(840.).child(group_header(group,s)))
}
pub(super) fn flat_call(group:&ToolGroup,index:usize,s:&State)->El {
    let entry=group.child(index);
    let singleton=group.total_count()==1;
    let body=if singleton {expanded_details(entry,s)}else{call_body(entry,group.id(),s)};
    let body=col().w_full().min_w(0.).pl(12.)
        .child(super::global_search::emphasize(s,entry.id,body).key("call-body"));
    let key=if singleton{format!("tool-detail-rail-{}",entry.id)}else{format!("tool-group-rail-{}-{}",group.id(),entry.id)};
    row().key(entry.row_key().to_owned()).w_full().gap(9.).items_start()
        .child(col().size(28.,1.).shrink())
        .child(col().grow(1.).min_w(0.).max_w(840.).child(nested_rail(body,key)))
}
fn call_body(entry:&ToolEntry,gid:i64,s:&State)->El {
    let mid=entry.id;let expanded=s.expanded_tools.get(&mid)==Some(&gid);
    let status=status_label(entry);
    let meta=row().items_center().gap(4.).min_w(0.).max_w(167.)
        .child(l(status.clone(),11.,450.,status_ink(entry.status())).truncate().grow(1.).min_w(0.).w(102.).help(status))
        .child(clock(entry,gid,false,s));
    let line=compact_line(entry,expanded,meta,format!("tool-line-glyph-{mid}"))
        .key(format!("tool-line-{mid}"))
        .label(tr(if expanded{"Collapse output"}else{"Expand output"}))
        .on_press(move|s:&mut State,tx:&mut rune::Tx|{
            tx.release_stick_bottom(s.history_key());
            tx.keep_on_screen(format!("tool-line-{mid}"));
            s.history_motion.discard_intent();
            if s.expanded_tools.remove(&mid).is_none(){s.expanded_tools.insert(mid,gid);}else{s.tool_output_pages.remove(&mid);}
            s.detail_version=s.detail_version.wrapping_add(1);
            s.refresh();
        });
    let body=col().w_full().min_w(0.).gap(2.).child(line);
    let body=if entry.parent().is_some(){body.pl(9.)}else{body};
    if expanded{body.child(nested_rail(expanded_details(entry,s),format!("tool-detail-rail-{mid}")))}else{body}
}

fn code_block(value:&str,cap:f32)->El {
    // Natural height before the cap, not a per-stream fixed textarea. Long
    // input/output remains independently scrollable and selectable.
    let rows=value.trim_end_matches('\n').split('\n').map(|line|line.chars().count().max(1).div_ceil(65)).sum::<usize>().max(1);
    let height=(rows as f32*17.+14.).clamp(31.,cap);
    col().w_full().min_w(0.).h(height).radius(6.).fill(c(BG)).scroll(ScrollSpec{stick_bottom:false})
        .child(col().w_full().min_w(0.).padding(7.).child(rune::text(value).font(TextStyle::new(12.,400.).mono().lh(17.)).color(c(INK)).wrap_anywhere().selectable(true)))
}
fn code_height_estimate(value:&str,cap:f32)->f32 {
    if value.trim().is_empty(){return 0.;}
    let limit=value.len().min(4096);
    let end=value.floor_char_boundary(limit);
    let slice=&value[..end];
    let rows=slice.trim_end_matches('\n').split('\n').map(|line|line.chars().count().max(1).div_ceil(65)).sum::<usize>().max(1);
    let height=(rows as f32*17.+14.).clamp(31.,cap);
    if end<value.len(){cap}else{height}
}
/// Conservative lower-bound estimate for an expanded tool row. Rune keeps
/// exact measured heights once a row mounts; this only guides offscreen
/// prefetch so opening a call does not leave a viewport-sized gap.
pub(super) fn expanded_height_estimate(entry:&ToolEntry)->f32 {
    let Some(call)=entry.call.as_ref() else{return 32.;};
    let external=external(call);
    let mut height=24.; // result summary row
    if !external {
        let input=match &call.operation {
            Operation::Coding{tool:Tool::ExecCommand{cmd,..}}|Operation::Terminal{command:cmd,..}=>Some(cmd.as_str()),
            _=>None,
        };
        height+=if let Some(input)=input {
            let mut end=input.len().min(MAX_INPUT_RENDER);while !input.is_char_boundary(end){end-=1;}
            20.+code_height_estimate(&input[..end],112.)+if end<input.len(){17.}else{0.}
        } else if entry.is_cell(){20.+31.} else {28.};
        height+=3.;
        let diagnostics=(call.diagnostics.len() as f32*20.).min(172.);
        if diagnostics>0.{height+=diagnostics+3.;}
        for (stream,text,cap,toolbar) in [(0,call.stdout.as_str(),158.,false),
            (1,call.stderr.as_str(),108.,true)] {
            let estimated=code_height_estimate(text,cap);
            if estimated>0. {
                height+=estimated+3.+if toolbar{20.}else{0.};
            } else if entry.summary_only()&&(if stream==0{entry.has_stdout()}else{entry.has_stderr()}) {
                height+=31.+3.+if toolbar{20.}else{0.};
            }
        }
    }
    height
}
const MAX_INPUT_RENDER:usize=16*1024;
fn input_preview(value:&str)->(&str,bool){
    let mut end=value.len().min(MAX_INPUT_RENDER);while !value.is_char_boundary(end){end-=1;}
    (&value[..end],end<value.len())
}
fn input_source(entry:&ToolEntry,s:&State)->Option<(&'static str,&'static str,String)> {
    let call=entry.call.as_ref()?;
    if let Some(cmd)=command_source(call){return Some(("Command","Copy command",cmd.to_owned()));}
    if entry.is_cell(){
        let source=s.active.as_deref().and_then(|chat|s.store.owner_code_mode_source(chat,entry.id).ok().flatten())?;
        return Some(("Code","Copy code",source));
    }
    if external(call){return None;} // Existing external payload boundary.
    let value=match &call.operation {
        Operation::Coding{tool}=>serde_json::to_string_pretty(tool).ok()?,
        op=>serde_json::to_string_pretty(op).ok()?,
    };
    Some(("Input","Copy input",value))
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
    let raw_visible=entry.call.as_ref().is_some_and(|call|(command_source(call).is_some()||entry.is_cell())&&(!call.stdout.trim().is_empty()||!call.stderr.trim().is_empty()));
    result=result.child(l(tr("Output"),11.5,550.,MUTED).shrink());
    if raw_visible {result=result.child(row().grow(1.).min_w(0.));}
    else {result=result.child(l(result_text(entry),11.5,450.,status_ink(entry.status())).truncate().grow(1.).min_w(0.).key(format!("tool-outcome-{mid}")));}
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
        if can_copy && let Some(chat)=s.active.clone(){
            result=result.child(history_button(tr("Copy output")).key(format!("tool-copy-{mid}"))
                .help(tr("Copy captured output; mixed streams and binary data keep their encoding."))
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
    if let Some((label,copy_label,source))=input_source(entry,s) {
        let key=if command_source(call).is_some(){format!("tool-command-{mid}")}else{format!("tool-input-{mid}")};
        let copy_key=if command_source(call).is_some(){format!("tool-copy-command-{mid}")}else{format!("tool-copy-input-{mid}")};
        let (shown,shortened)=input_preview(&source);let input=code_block(shown,112.).key(key);
        inner=inner.child(row().w_full().min_w(0.).items_center().gap(5.)
            .child(l(tr(label),11.5,550.,MUTED).truncate().grow(1.).min_w(0.))
            .child(history_button(tr(copy_label)).key(copy_key).on_press(move|_:&mut State,tx:&mut rune::Tx|tx.copy(source.clone()))))
            .child(input);
        if shortened{inner=inner.child(l(tr("Input preview shortened. Copy for the exact full text."),10.5,450.,MUTED).wrap());}
    }else if entry.is_cell(){
        inner=inner.child(l(tr("Source was not retained for this earlier call"),11.,450.,MUTED).wrap());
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
        let missing=page.as_ref().is_some_and(|p|p.start>offset);
        if shown.trim().is_empty()&&!missing{continue;}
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
        // Output already has its summary/copy row. A plain stdout stream
        // needs no second label unless paging metadata or another stream exists.
        if stream=="stderr"||show_raw.is_some()||entry.has_stderr()||missing{inner=inner.child(toolbar);}
        if missing {inner=inner.child(l(tr("Some output was not retained"),11.,450.,MUTED));}
        let height=if stream=="stdout"{158.}else{108.};
        if !plain.is_empty(){inner=inner.child(code_block(&plain,height).key(format!("tool-{stream}-{mid}")));}
    }
    inner
}


#[cfg(test)]
mod anchoring_tests {
    use super::*;
    use crate::{local_tool::{Call,Operation},store::Store};

    #[test]
    fn native_expanded_tool_details_use_exact_input_and_no_empty_streams(){
        fn fixture(s:&State,_:&mut rune::Cx<State>)->El{
            let mut out=col().key("tool-card-fixture").w_full().min_w(0.).padding(12.).gap(3.).fill(c("#202329"));
            for entry in &s.tool_timeline{if let crate::tool_timeline::Entry::Tools(g)=entry{
                out=out.child(flat_header(g,s));
                if s.expanded_tool_groups.contains(&g.id()){for i in 0..g.child_count(){out=out.child(flat_call(g,i,s));}}
            }}out
        }
        fn settle(rt:&mut rune::Runtime<State>){for _ in 0..24{rt.frame(0.016);}}
        fn click(rt:&mut rune::Runtime<State>,key:&str){let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap_or_else(||panic!("missing {key}")).rect;rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);}
        fn rect(rt:&rune::Runtime<State>,key:&str)->[f32;4]{
            rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap_or_else(||panic!("missing {key}")).rect
        }
        fn assert_rail(rt:&rune::Runtime<State>,icon:&str,rail:&str){
            let icon=rect(rt,icon);let rail=rect(rt,rail);
            assert!((icon[0]+icon[2]/2.-rail[0]-rail[2]/2.).abs()<=0.6,"rail must be centered under glyph: icon={icon:?}, rail={rail:?}");
            assert!(rail[2]<=1.1&&rail[3]>8.,"one-pixel vertical guide: {rail:?}");
            assert!(rail[1]>=icon[1]+icon[3]-0.5,"guide must never cover icon: {icon:?}, {rail:?}");
        }
        fn capture(rt:&mut rune::Runtime<State>,name:&str){if let Some(dir)=std::env::var_os("AGENT_CHAT_TOOL_UI_PNG_DIR"){
            let mut painter=rune::render::cpu_boot::CpuPainter::new(2);
            painter.capture_subtree(rt,"tool-card-fixture").unwrap().with_rgba(|w,h,rgba|image::save_buffer(std::path::PathBuf::from(dir).join(name),rgba,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
        }}
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        store.connect("a","Synthetic tool visual",None).unwrap();store.connect("b","Synthetic failed tool",None).unwrap();store.connect("c","Synthetic LSP",None).unwrap();store.connect("d","Synthetic nested tools",None).unwrap();
        let shell=|err:&str|Call{operation:Operation::Terminal{backend:crate::terminal::Backend::PowerShell,command:"Write-Output 'Hello from fixture'".into(),timeout_seconds:60},root:"fixture".into(),status:if err.is_empty(){"succeeded"}else{"failed"}.into(),expires_at:0,stdout:"Hello from fixture".into(),stderr:err.into(),exit_code:Some(if err.is_empty(){0}else{1}),elapsed_ms:Some(48),output:None,cancel_requested:false,trace:None,diagnostics:vec![]};
        let ok=store.fixture_history_tool_run("a",&serde_json::to_string(&shell("")).unwrap(),1)[0];
        let bad=store.fixture_history_tool_run("b",&serde_json::to_string(&shell("Fixture compilation error")).unwrap(),1)[0];
        let group=store.fixture_history_tool_run("d",&serde_json::to_string(&shell("")).unwrap(),2);
        let lsp=Call{operation:Operation::Coding{tool:Tool::Lsp{server:crate::coding::lsp::Server::RustAnalyzer,project:Some("C:/fixture/project".into()),queries:vec![crate::coding::lsp::Query{kind:"definition".into(),path:Some("src/lib.rs".into()),line:Some(1),column_utf16:Some(8),query:None,path_prefix:None,limit:None,cursor:None}],timeout_seconds:60}},root:"fixture".into(),status:"succeeded".into(),expires_at:0,stdout:"{\"items\":[{\"path\":\"src/lib.rs\"}]}".into(),stderr:String::new(),exit_code:None,elapsed_ms:Some(35),output:None,cancel_requested:false,trace:None,diagnostics:vec![]};
        let nav=store.fixture_history_tool_run("c",&serde_json::to_string(&lsp).unwrap(),1)[0];
        let mut rt=rune::Runtime::new(State::new(store.clone(),"isolated".into()),fixture,(540.,620.),rune::Env::new(true,1.));settle(&mut rt);
        let clip=rune::clipboard::memory();rt.use_clipboard(&clip);
        // Real singleton group expansion through its production header.
        rt.update(|s,_|{s.select("a".into());s.refresh();});settle(&mut rt);
        assert!(rt.find(&format!("tool-detail-rail-{ok}")).is_none());
        click(&mut rt,&format!("tool-group-header-{ok}"));
        assert_rail(&rt,&format!("tool-group-glyph-{ok}"),&format!("tool-detail-rail-{ok}"));
        assert!(rt.find(&format!("tool-command-{ok}")).is_some());assert!(rt.find(&format!("tool-stdout-{ok}")).is_some());assert!(rt.find(&format!("tool-stderr-{ok}")).is_none());
        let output_key=format!("tool-stdout-{ok}");let h=rt.elements().into_iter().find(|e|e.key.as_deref()==Some(output_key.as_str())).unwrap().rect[3];assert!(h<60.,"short output should not reserve 158px: {h}");
        click(&mut rt,&format!("tool-copy-command-{ok}"));assert_eq!(clip.text().as_ref().map(|t|t.as_str()),Some("Write-Output 'Hello from fixture'"));capture(&mut rt,"tool-success.png");
        rt.update(|s,_|{s.select("b".into());s.refresh();});settle(&mut rt);click(&mut rt,&format!("tool-group-header-{bad}"));assert!(rt.find(&format!("tool-stderr-{bad}")).is_some());capture(&mut rt,"tool-error.png");
        rt.update(|s,_|{s.select("c".into());s.refresh();});settle(&mut rt);click(&mut rt,&format!("tool-group-header-{nav}"));assert!(rt.find(&format!("tool-input-{nav}")).is_some());
        assert!(rt.elements().iter().any(|e|e.text.as_deref().is_some_and(|t|t.contains("LSP")&&t.contains("rust-analyzer"))));capture(&mut rt,"tool-lsp.png");
        rt.update(|s,_|{s.select("d".into());s.refresh();});settle(&mut rt);
        let gid=group[0];let other=group[1];
        assert!(rt.find(&format!("tool-group-rail-{gid}-{gid}")).is_none());
        click(&mut rt,&format!("tool-group-header-{gid}"));
        assert_rail(&rt,&format!("tool-group-glyph-{gid}"),&format!("tool-group-rail-{gid}-{gid}"));
        assert_rail(&rt,&format!("tool-group-glyph-{gid}"),&format!("tool-group-rail-{gid}-{other}"));
        assert!(rt.find(&format!("tool-detail-rail-{gid}")).is_none());
        assert!(rt.find(&format!("tool-detail-rail-{other}")).is_none());
        let before=rect(&rt,&format!("tool-line-{gid}"));
        click(&mut rt,&format!("tool-line-{gid}"));
        assert_rail(&rt,&format!("tool-line-glyph-{gid}"),&format!("tool-detail-rail-{gid}"));
        assert!(rt.find(&format!("tool-detail-rail-{other}")).is_none());
        let after=rect(&rt,&format!("tool-line-{gid}"));
        assert_eq!(before,after,"expanding details adds no header inset or height");
        capture(&mut rt,"tool-nested.png");
        rt.set_viewport((365.,620.),1.);settle(&mut rt);
        assert_rail(&rt,&format!("tool-line-glyph-{gid}"),&format!("tool-detail-rail-{gid}"));
        capture(&mut rt,"tool-nested-narrow.png");
        click(&mut rt,&format!("tool-line-{gid}"));
        assert!(rt.find(&format!("tool-detail-rail-{gid}")).is_none());
        click(&mut rt,&format!("tool-group-header-{gid}"));
        assert!(rt.find(&format!("tool-group-rail-{gid}-{gid}")).is_none());
        rt.set_viewport((540.,620.),1.);settle(&mut rt);
        // A real managed Code Mode observation retains only the original caller code.
        let chat=store.create_pool_chat("Synthetic Code Mode input",false).unwrap();store.authorize_synthetic_owner_for_acceptance();
        // The four historical visual fixtures above occupy physical legacy seats.
        // This unrelated Code Mode fixture needs any vacant Worker seat, not slot 01.
        let (_,runtime)=store.connect_fresh_worker("fixture",None,None,None).unwrap();assert_eq!(runtime.slot,5);
        let assignment=store.assign_pool_runtime(&runtime.run_id,&chat).unwrap();
        let root=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();store.set_project_root(&chat,Some(&root)).unwrap();
        let owner=store.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Assignment(&assignment.id)),"Synthetic task",&[],None).unwrap();
        store.managed_inbox(&runtime.run_id,&runtime.runtime_token,&assignment.id).unwrap();store.ack_managed_message(&runtime.run_id,&runtime.runtime_token,&assignment.id,owner).unwrap();
        let scope=store.code_scope(&runtime.run_id,&runtime.runtime_token,&assignment.id).unwrap();let js="const result = await tools.list_dir({path: '.'});\nreturn result;";
        let cell=store.begin_code_observation(&runtime.run_id,&runtime.runtime_token,&assignment.id,"native-source",js,&scope).unwrap();store.publish_code_observation(cell,"native-source","Fixture result".into(),72,Some(("completed",None))).unwrap();
        rt.update(|s,_|{s.select(chat.clone());s.refresh();});settle(&mut rt);
        click(&mut rt,&format!("tool-group-header-{cell}"));assert!(rt.find(&format!("tool-input-{cell}")).is_some());assert!(rt.find(&format!("tool-stderr-{cell}")).is_none());
        click(&mut rt,&format!("tool-copy-input-{cell}"));assert_eq!(clip.text().as_ref().map(|t|t.as_str()),Some(js));capture(&mut rt,"tool-code-mode.png");
    }

    #[test]
    fn native_mixed_process_capture_renders_readable_text_and_copies_raw_plus_projection(){
        fn fixture(s:&State,_:&mut rune::Cx<State>)->El{
            let mut out=col().key("mixed-fixture").w_full().min_w(0.).padding(10.).fill(c("#202329"));
            for entry in &s.tool_timeline{if let crate::tool_timeline::Entry::Tools(g)=entry{out=out.child(flat_header(g,s));if s.expanded_tool_groups.contains(&g.id()){for i in 0..g.child_count(){out=out.child(flat_call(g,i,s));}}}}out
        }
        fn settle(rt:&mut rune::Runtime<State>){for _ in 0..24{rt.frame(0.016);}}
        fn click(rt:&mut rune::Runtime<State>,key:&str){let [x,y,w,h]=rt.elements().into_iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap_or_else(||panic!("missing {key}")).rect;rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);settle(rt);}
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();let auth=store.connect("mixed","Mixed capture fixture",None).unwrap();
        let (mid,expected,raw)=store.fixture_mixed_process_output("mixed",&auth.session_token);
        let page=store.owner_tool_output_page("mixed",mid,"stderr",0).unwrap().unwrap();assert_eq!(page.text,expected);assert!(!page.binary);assert_eq!(page.next,raw.len() as u64);
        let mut rt=rune::Runtime::new(State::new(store.clone(),"isolated".into()),fixture,(900.,650.),rune::Env::new(true,1.));let board=rune::clipboard::memory();rt.use_clipboard(&board);rt.update(|s,_|{s.select("mixed".into());s.refresh();});settle(&mut rt);click(&mut rt,&format!("tool-group-header-{mid}"));
        let text=rt.elements().into_iter().find(|e|e.text.as_deref()==Some(expected.as_str())).expect("expanded stderr must contain projected text");
        assert!(!rt.elements().iter().any(|e|e.text.as_deref().is_some_and(|t|t.contains("base64"))));
        rt.update(|_,tx|tx.select_text(text.path,0..expected.len()));rt.frame(0.016);rt.key(rune::KeyEvent{key:rune::Key::Command('c'),mods:rune::Mods{cmd:true,..Default::default()}});rt.frame(0.016);
        assert_eq!(board.text().as_ref().map(|t|t.as_str()),Some(expected.as_str()));
        click(&mut rt,&format!("tool-copy-{mid}"));let copied:serde_json::Value=serde_json::from_str(board.text().as_ref().unwrap()).unwrap();use base64::Engine;
        assert_eq!(copied["exit_code"],101);assert_eq!(copied["stderr"]["encoding"],"base64");assert_eq!(copied["stderr"]["text_projection"]["text"],expected);assert_eq!(base64::engine::general_purpose::STANDARD.decode(copied["stderr"]["data"].as_str().unwrap()).unwrap(),raw);
        if let Some(dir)=std::env::var_os("AGENT_CHAT_TOOL_UI_PNG_DIR"){let mut painter=rune::render::cpu_boot::CpuPainter::new(2);let dir=std::path::PathBuf::from(dir);painter.capture_subtree(&mut rt,"mixed-fixture").unwrap().with_rgba(|w,h,rgba|image::save_buffer(dir.join("tool-mixed-output.png"),rgba,w,h,image::ColorType::Rgba8).unwrap()).unwrap();rt.update(|_,tx|tx.scroll_to_instant(format!("tool-stderr-{mid}"),0.,1.0e6));settle(&mut rt);painter.capture_subtree(&mut rt,"mixed-fixture").unwrap().with_rgba(|w,h,rgba|image::save_buffer(dir.join("tool-mixed-output-end.png"),rgba,w,h,image::ColorType::Rgba8).unwrap()).unwrap();}
    }

    #[test]
    fn native_tool_code_wraps_unbroken_output_with_exact_copy(){
        fn view(s:&String,_:&mut rune::Cx<String>)->El{
            col().key("tool-wrap-fixture").w_full().h_full().child(code_block(s,158.).key("tool-wrap"))
        }
        let source=format!("\t{}\nend", "\u{0416}\u{754c}x".repeat(150));
        for width in [400.,1120.] {
            let mut rt=rune::Runtime::new(source.clone(),view,(width,320.),rune::Env::new(true,1.));
            for _ in 0..24{rt.frame(0.016);}
            let elems=rt.elements();
            let scroll=elems.iter().find(|e|e.key.as_deref()==Some("tool-wrap")).unwrap();
            let text=elems.iter().find(|e|e.text.as_deref()==Some(source.as_str())).unwrap();
            assert!(rt.scroll_max_f64(&scroll.path).unwrap().0<=0.01);
            assert!(text.rect[0]+text.rect[2]<=scroll.rect[0]+scroll.rect[2]+0.5);
            assert!(text.rect[3]>34.,"long token must wrap: {:?}",text.rect);
            let board=rune::clipboard::memory();rt.use_clipboard(&board);
            let path=text.path.clone();
            rt.update(|_,tx|tx.select_text(path,0..source.len()));
            rt.frame(0.016);
            rt.key(rune::KeyEvent{key:rune::Key::Command('c'),mods:rune::Mods{cmd:true,..Default::default()}});
            rt.frame(0.016);
            assert_eq!(board.text().as_deref().map(String::as_str),Some(source.as_str()));
        }
    }

    #[test]
    fn native_tool_folds_hold_clicked_pixel_when_history_was_following_tail() {
        let settle=|rt:&mut rune::Runtime<State>| {for _ in 0..28 {rt.frame(0.016);}};
        let rect=|rt:&rune::Runtime<State>, key:&str| {
            rt.elements().into_iter()
                .find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap_or_else(||panic!("missing {key}")).rect
        };
        let click=|rt:&mut rune::Runtime<State>, key:&str| {
            let [x,y,w,h]=rect(rt,key);
            let viewport=rect(rt,&rt.state.history_key());
            assert!(y+h/2.>viewport[1]&&y+h/2.<viewport[1]+viewport[3],"not a visible click: {key}: {y} in {viewport:?}");
            rt.pointer_down(x+w/2.,y+h/2.);
            rt.pointer_up(x+w/2.,y+h/2.);
        };
        {
            let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
            let a=store.connect("anchor","Anchor fixture",None).unwrap();
            for i in 0..16 {
                store.send_agent("anchor",&a.session_token,&format!("Earlier line {i}"),&format!("earlier-{i}")).unwrap();
            }
            let call=Call {
                operation:Operation::GitStatus,root:"/fixture".into(),status:"succeeded".into(),expires_at:0,
                stdout:(0..150).map(|i|format!("Fixture output {i}\n")).collect(),stderr:String::new(),
                exit_code:Some(0), elapsed_ms:Some(10), output:None,cancel_requested:false,trace:None,diagnostics:vec![],
            };
            let ids=store.fixture_history_tool_run("anchor",&serde_json::to_string(&call).unwrap(),2);
            store.send_agent("anchor",&a.session_token,"Tail message","tail").unwrap();
            let mut s=State::new(store.clone(),"anchor-fixture".into());
            s.focused=false;
            let mut rt=rune::Runtime::new(s,super::super::view,(1000.,650.),rune::Env::new(true,1.));
            settle(&mut rt);
            let viewport=rt.state.history_key();
            rt.update(|_,tx|tx.scroll_to_bottom_instant(viewport.clone()));settle(&mut rt);
            assert_eq!(rt.scroll_pinned(&viewport),Some(true));
            let group=format!("tool-group-header-{}",ids[0]);
            let line=format!("tool-line-{}",ids[0]);
            let y=rect(&rt,&group)[1];
            let at_start=rt.scroll_offset_f64(&viewport).unwrap().1;
            let limit=rt.scroll_max_f64(&viewport).unwrap().1;
            click(&mut rt,&group);
            for _ in 0..28{
                rt.frame(0.016);
                assert!((rect(&rt,&group)[1]-y).abs()<=0.75,"group jumped on opening");
            }
            assert!(rt.scroll_max_f64(&viewport).unwrap().1>limit+20.);
            let after_offset=rt.scroll_offset_f64(&viewport).unwrap().1;
            let after_max=rt.scroll_max_f64(&viewport).unwrap().1;
            assert!(after_max-after_offset>15.,"opening should detach from the tail: {after_offset} / {after_max}");
            println!("header y={y:.2}; scroll offset/max {at_start:.2}/{limit:.2} -> {after_offset:.2}/{after_max:.2}");
            let line_y=rect(&rt,&line)[1];
            let limit=rt.scroll_max_f64(&viewport).unwrap().1;
            click(&mut rt,&line);
            for _ in 0..28{
                rt.frame(0.016);
                assert!((rect(&rt,&line)[1]-line_y).abs()<=0.75,"tool jumped on opening");
            }
            assert!(rt.scroll_max_f64(&viewport).unwrap().1>limit+80.);
            assert!(rt.scroll_max_f64(&format!("tool-stdout-{}",ids[0])).unwrap().1>0.);
            click(&mut rt,&line);settle(&mut rt);
            assert!((rect(&rt,&line)[1]-line_y).abs()<=0.75,"tool jumped on closing");
            click(&mut rt,&group);settle(&mut rt);
            assert!((rect(&rt,&group)[1]-y).abs()<=0.75,"group jumped on closing");
            // Following genuine appends still works after returning to the tail.
            rt.update(|_,tx|tx.scroll_to_bottom_instant(viewport.clone()));settle(&mut rt);
            assert_eq!(rt.scroll_pinned(&viewport),Some(true));
            store.send_agent("anchor",&a.session_token,"A real new row","new-tail").unwrap();
            rt.update(|s,_|{s.refresh();});settle(&mut rt);
            let max=rt.scroll_max_f64(&viewport).unwrap().1;
            assert!(max>at_start+15.);
            assert!((rt.scroll_offset_f64(&viewport).unwrap().1-max).abs()<=0.75);
        }
    }
}
