//! Desktop-only hierarchical materialization: durable outer owner/turn keys,
//! bounded inner member keys, one shared message decoder and history ledger.
use super::*;
use crate::store::agent_pass_store::HISTORICAL_STEERING;
use std::collections::{BTreeMap,HashMap,HashSet};

// A window is a visual working set, not a row count. The renderer measures
// precise heights when mounted; estimates provide a bounded prefetch envelope.
pub(crate) const INNER_WINDOW_PX:u32=3200;
const INNER_OVERLAP_PX:u32=600;
// Paging needs a viewport plus neighboring layout context; the seek budget
// remains smaller. Retain half of the weighted window, not raw row counts.
const INNER_NAV_OVERLAP_PX:u32=INNER_WINDOW_PX/2;
pub(crate) const TOOL_ROW_PX:u32=30;
pub(crate) fn prose_weight(bytes:u64,lines:u64)->u32 {80u32.saturating_add((bytes.div_ceil(75).max(lines).clamp(1,120) as u32).saturating_mul(26))}
// Closed outgoing messages have bounded 420-grapheme / six-line previews.
// This estimated height respects disclosure instead of charging the hidden suffix.
pub(crate) fn visible_prose_weight(bytes:u64,lines:u64,folded_candidate:bool)->u32{
    if folded_candidate&&(bytes>420||lines>6){prose_weight(bytes.min(840),lines.min(6))+24}else{prose_weight(bytes,lines)}
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub(crate) enum InnerRequest { From(i64), Through(i64), Around(i64) }
#[derive(Clone,Debug,Default,Eq,PartialEq)]
pub(crate) struct ToolGroupProjection {
    pub first:i64,pub last:i64,pub headline:i64,pub total:usize,pub running:usize,pub pending:usize,pub review:usize,pub issues:usize,
    // Only selected children, in original identity order. The three compact
    // representative rows (first/headline/last) don't become visible children.
    pub children:Vec<i64>,
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub(crate) struct VisualUnit {pub id:i64,pub px:u32,group:Option<i64>}
#[derive(Clone,Debug,Default,Eq,PartialEq)]
pub(crate) struct InnerPage { pub ids:Vec<i64>,pub units:Vec<VisualUnit>,pub has_older:bool,pub has_newer:bool,pub groups:BTreeMap<i64,ToolGroupProjection> }
impl InnerPage {
    pub(crate) fn weight(&self)->u32{self.units.iter().fold(0u32,|n,v|n.saturating_add(v.px))}
    pub(crate) fn overlap(&self,older:bool)->Vec<i64>{
        let n=self.units.len();if n==0{return vec![];}let limit=n.saturating_sub(1).max(1);let mut px=0u32;let mut result=Vec::new();
        let iter:Box<dyn Iterator<Item=&VisualUnit>>=if older{Box::new(self.units.iter())}else{Box::new(self.units.iter().rev())};
        for u in iter.take(limit){if !result.is_empty()&&px>=INNER_NAV_OVERLAP_PX{break;}result.push(u.id);px=px.saturating_add(u.px);}
        if !older{result.reverse();}result
    }
    pub(crate) fn advance(&self,older:bool)->Option<InnerRequest>{
        let overlap=self.overlap(older);let single=self.units.len()==1;
        if older&&self.has_older{let id=*overlap.last()?;Some(InnerRequest::Through(if single{id.saturating_sub(1)}else{id}))}
        else if !older&&self.has_newer{let id=*overlap.first()?;let last=self.groups.get(&id).filter(|g|g.children.is_empty()).map_or(id,|g|g.last);Some(InnerRequest::From(if single{last.saturating_add(1)}else{id}))}else{None}
    }
}
#[derive(Clone,Debug,Default,Eq,PartialEq)]
pub(crate) struct DesktopMaterialization { pub selected:usize,pub decoded:usize,pub decoded_text_bytes:usize,pub inner:usize }
#[derive(Clone,Debug,Default,Eq,PartialEq)]
pub(crate) struct DesktopPassSpec {
    pub expanded:HashSet<i64>,pub collapsed:HashSet<i64>,pub requests:HashMap<i64,InnerRequest>,pub expanded_groups:HashSet<i64>,pub expanded_details:HashSet<i64>,pub expanded_users:HashSet<i64>,pub generation:u64,
}

// The historical steering predicate is shared with the durable pass metadata
// reader. A current authorization ACK is deliberately not a display boundary.
fn is_outer()->String { format!("(NOT EXISTS(SELECT 1 FROM agent_pass_members b WHERE b.message_id=m.id) OR EXISTS(SELECT 1 FROM agent_passes p WHERE p.chat=m.agent AND p.first_owner_message_id IS NULL AND p.first_row_id=m.id)) AND NOT (m.role='user' AND EXISTS(SELECT 1 FROM pool_historical_owner_routes o JOIN inbox_entries e ON e.message_id=m.id JOIN agent_passes p ON p.assignment=o.assignment_id WHERE o.message_id=m.id AND {HISTORICAL_STEERING}))") }
fn exact_pass_owner(db:&Connection,chat:&str,mid:i64)->Result<Option<(i64,i64,bool)>>{
    let direct=db.query_row("SELECT p.id,coalesce(p.first_owner_message_id,p.first_row_id),p.ended_ms IS NOT NULL FROM agent_pass_members b JOIN agent_passes p ON p.id=b.pass_id WHERE b.message_id=?2 AND p.chat=?1",params![chat,mid],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(err)?;
    if direct.is_some(){return Ok(direct);}
    db.query_row(&format!("SELECT p.id,coalesce(p.first_owner_message_id,p.first_row_id),p.ended_ms IS NOT NULL FROM messages m JOIN pool_historical_owner_routes o ON o.message_id=m.id JOIN inbox_entries e ON e.message_id=m.id JOIN agent_passes p ON p.assignment=o.assignment_id WHERE m.agent=?1 AND m.id=?2 AND {HISTORICAL_STEERING}"),params![chat,mid],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(err)
}
impl Store {
    pub(crate) fn desktop_pass_for_inner(&self,chat:&str,mid:i64)->Result<Option<(i64,i64,bool)>>{
        let db=self.0.lock().unwrap();let hit=exact_pass_owner(&db,chat,mid)?;
        if let Some((pass,_,_))=hit&&db.query_row("SELECT EXISTS(SELECT 1 FROM agent_passes WHERE id=?1 AND final_message_id=?2)",params![pass,mid],|r|r.get::<_,bool>(0)).map_err(err)?{return Ok(None);}
        Ok(hit)
    }
}

// Do not treat typed receipts or question-answer bubbles as ordinary foldable prose.
const FOLDABLE_USER:&str="m.role='user' AND NOT EXISTS(SELECT 1 FROM message_composer c WHERE c.message_id=m.id AND c.question_answer IS NOT NULL) AND coalesce((SELECT i.kind FROM inbox_entries i WHERE i.message_id=m.id AND i.kind IN ('workspace_change','permission_decision')),(SELECT k.kind FROM message_kinds k WHERE k.message_id=m.id),'') NOT IN ('workspace_change','permission_decision')";

fn outer_bounds(db:&Connection,chat:&str,request:HistoryRequest,spec:&DesktopPassSpec)->Result<HistoryBounds>{
    let outer=is_outer();
    let raw_pair=|lo:i64,hi:i64|->Result<Option<(i64,i64)>>{let pair=db.query_row("SELECT min(id),max(id) FROM messages WHERE agent=?1 AND id BETWEEN ?2 AND ?3",params![chat,lo,hi],|r|Ok((r.get::<_,Option<i64>>(0)?,r.get::<_,Option<i64>>(1)?))).map_err(err)?;Ok(pair.0.zip(pair.1))};
    let pair=if let HistoryRequest::Fixed{first,last}=request{raw_pair(first,last)?}else{
        let anchor=match request{
            HistoryRequest::Latest=>i64::MAX,
            HistoryRequest::Before(mid)=>mid.saturating_sub(1),
            HistoryRequest::After(mid)=>mid.saturating_add(1),
            HistoryRequest::Around(mid)|HistoryRequest::Window(mid)=>{
                if !db.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE agent=?1 AND id=?2)",params![chat,mid],|r|r.get::<_,bool>(0)).map_err(err)?{return Err("Message not found in this conversation".into());}
                exact_pass_owner(db,chat,mid)?.map_or(mid,|(_,owner,_)|owner)
            }, _=>unreachable!(),
        };
        // A collapsed turn's weight is its owner, one pass header and its
        // visible final. Hidden member bodies never consume outer capacity.
        const OUTER_PX:u32=6400;
        let walk=|anchor:i64,newer:bool,budget:u32|->Result<(Option<i64>,Option<i64>)>{
            let cmp=if newer{">="}else{"<="};let dir=if newer{"ASC"}else{"DESC"};
            let sql=format!("SELECT m.id,coalesce(l.byte_count,0),coalesce(f.byte_count,0),p.id IS NOT NULL,coalesce(l.line_count,1),coalesce(f.line_count,0),({FOLDABLE_USER}) FROM messages m LEFT JOIN agent_passes p ON p.chat=m.agent AND coalesce(p.first_owner_message_id,p.first_row_id)=m.id LEFT JOIN history_visual_metrics l ON l.message_id=m.id LEFT JOIN history_visual_metrics f ON f.message_id=p.final_message_id WHERE m.agent=?1 AND m.id {cmp} ?2 AND (m.role<>'tool' OR EXISTS(SELECT 1 FROM agent_passes p WHERE p.chat=m.agent AND p.first_owner_message_id IS NULL AND p.first_row_id=m.id)) AND {outer} ORDER BY m.id {dir}");
            let mut q=db.prepare(&sql).map_err(err)?;let mut rows=q.query(params![chat,anchor]).map_err(err)?;let(mut last,mut next,mut px)=(None,None,0u32);
            while let Some(r)=rows.next().map_err(err)?{let id:i64=r.get(0).map_err(err)?;let bytes=r.get::<_,i64>(1).map_err(err)?.max(0) as u64;let final_bytes=r.get::<_,i64>(2).map_err(err)?.max(0) as u64;let pass:bool=r.get(3).map_err(err)?;let lines=r.get::<_,i64>(4).map_err(err)?.max(0) as u64;let final_lines=r.get::<_,i64>(5).map_err(err)?.max(0) as u64;let foldable:bool=r.get(6).map_err(err)?;
                let weight=visible_prose_weight(bytes,lines,foldable&&!spec.expanded_users.contains(&id)).saturating_add(if pass{28+if final_lines>0{prose_weight(final_bytes,final_lines)}else{0}}else{0});
                if last.is_some()&&px.saturating_add(weight)>budget{next=Some(id);break;}px=px.saturating_add(weight);last=Some(id);
            }Ok((last,next))
        };
        let (lo,hi)=if matches!(request,HistoryRequest::After(_)){
            let (_,next)=walk(anchor,true,OUTER_PX)?;(anchor,next.map_or(i64::MAX,|m|m-1))
        }else{
            let (last,next)=walk(anchor,false,OUTER_PX)?;let lo=if next.is_some(){last.unwrap_or(0)}else{0};
            let hi=match request{
                HistoryRequest::Latest=>i64::MAX,HistoryRequest::Before(_)=>anchor,
                HistoryRequest::Around(_)|HistoryRequest::Window(_)=>{
                    if matches!(request,HistoryRequest::Window(_)){let (_,next)=walk(anchor.saturating_add(1),true,OUTER_PX)?;next.map_or(i64::MAX,|m|m-1)}
                    else{db.query_row(&format!("SELECT m.id FROM messages m WHERE m.agent=?1 AND m.id>?2 AND (m.role<>'tool' OR EXISTS(SELECT 1 FROM agent_passes p WHERE p.chat=m.agent AND p.first_owner_message_id IS NULL AND p.first_row_id=m.id)) AND {outer} ORDER BY m.id LIMIT 1"),params![chat,anchor],|r|r.get::<_,i64>(0)).optional().map_err(err)?.map_or(i64::MAX,|m|m-1)}
                },_=>unreachable!()
            };(lo,hi)
        };raw_pair(lo,hi)?
    };
    let Some((first,last))=pair else{return Ok(HistoryBounds::default());};
    let (has_older,has_newer)=db.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE agent=?1 AND id<?2),EXISTS(SELECT 1 FROM messages WHERE agent=?1 AND id>?3)",params![chat,first,last],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;
    Ok(HistoryBounds{first,last,has_older,has_newer})
}

fn members_sql()->String{format!("SELECT b.message_id AS id FROM agent_pass_members b JOIN agent_passes p ON p.id=b.pass_id WHERE p.id=?1 AND p.chat=?2 AND b.message_id<=?3 AND b.message_id IS NOT p.final_message_id UNION ALL SELECT m.id FROM agent_passes p JOIN pool_historical_owner_routes o ON o.assignment_id=p.assignment JOIN messages m ON m.id=o.message_id JOIN inbox_entries e ON e.message_id=m.id WHERE p.id=?1 AND p.chat=?2 AND m.id<=?3 AND {HISTORICAL_STEERING}")}
#[derive(Debug)]
struct MemberMeta {id:i64,tool:bool,bytes:u64,lines:u64,foldable:bool,assignment:Option<String>,status:String,source:Option<String>}
fn member_metadata(db:&Connection,chat:&str,pass:i64,last:i64)->Result<Vec<MemberMeta>>{
    // Ordinary message weight comes from derived line/byte metrics, not
    // hidden text. Tool status uses the narrow receipt ledger; fallback is
    // only for legacy/synthetic records lacking a receipt.
    let sql=format!("SELECT m.id,m.role='tool',coalesce(l.byte_count,0),o.assignment_id,CASE WHEN m.role='tool' THEN coalesce(pc.status,json_extract(v.preview,'$.status'),'invalid') ELSE '' END,o.source,coalesce(l.line_count,0),({FOLDABLE_USER}) FROM ({}) j JOIN messages m ON m.id=j.id LEFT JOIN history_visual_metrics l ON l.message_id=m.id LEFT JOIN pool_historical_owner_routes o ON o.message_id=m.id LEFT JOIN proxy_calls pc ON pc.message_id=m.id LEFT JOIN history_tool_previews v ON v.message_id=m.id ORDER BY m.id",members_sql());
    let mut q=db.prepare(&sql).map_err(err)?;q.query_map(params![pass,chat,last],|r|Ok(MemberMeta{id:r.get(0)?,tool:r.get(1)?,bytes:r.get::<_,i64>(2)?.max(0) as u64,lines:r.get::<_,i64>(6)?.max(0) as u64,foldable:r.get(7)?,assignment:r.get(3)?,status:r.get(4)?,source:r.get(5)?})).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)
}
fn tool_end(rows:&[MemberMeta],i:usize)->usize{let mut end=i+1;while end<rows.len()&&rows[end].tool&&rows[end].assignment==rows[i].assignment{end+=1;}end}
fn group_meta(rows:&[MemberMeta])->ToolGroupProjection{
    let first=rows[0].id;let last=rows.last().unwrap().id;let mut g=ToolGroupProjection{first,last,headline:last,total:rows.len(),..Default::default()};
    let mut running=None;let mut pending=None;
    for r in rows {match r.status.as_str(){"running"=>{g.running+=1;running=Some(r.id)},"pending"|"queued"=>{g.pending+=1;pending=Some(r.id);if r.status=="pending"&&r.source.as_deref()==Some("managed_proxy"){g.review+=1;}},"failed"|"denied"|"invalid"|"unknown"=>g.issues+=1,_=>()}}
    g.headline=running.or(pending).unwrap_or(last);g
}
impl Store {
    pub(crate) fn desktop_tool_group_for_inner(&self,chat:&str,pass:i64,mid:i64)->Result<Option<i64>>{
        let db=self.0.lock().unwrap();if !db.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE agent=?1 AND id=?2 AND role='tool')",params![chat,mid],|r|r.get::<_,bool>(0)).map_err(err)?{return Ok(None);}let rows=member_metadata(&db,chat,pass,i64::MAX)?;let mut i=0;
        while i<rows.len(){if !rows[i].tool{i+=1;continue;}let end=tool_end(&rows,i);if rows[i..end].binary_search_by_key(&mid,|r|r.id).is_ok(){return Ok(Some(rows[i].id));}i=end;}Ok(None)
    }
}
fn inner_page(db:&Connection,chat:&str,pass:i64,last:i64,request:Option<InnerRequest>,ended:bool,spec:&DesktopPassSpec)->Result<InnerPage>{
    let rows=member_metadata(db,chat,pass,last)?;let mut all=Vec::new();let mut metadata=BTreeMap::new();let mut i=0;
    while i<rows.len(){
        let r=&rows[i];if !r.tool{all.push(VisualUnit{id:r.id,px:visible_prose_weight(r.bytes,r.lines,r.foldable&&!spec.expanded_users.contains(&r.id)),group:None});i+=1;continue;}
        let end=tool_end(&rows,i);let g=group_meta(&rows[i..end]);let gid=g.first;
        if spec.expanded_groups.contains(&gid){
            for (n,r) in rows[i..end].iter().enumerate(){let px=if spec.expanded_details.contains(&r.id){300}else{TOOL_ROW_PX};all.push(VisualUnit{id:r.id,px:px+if n==0{TOOL_ROW_PX}else{0},group:Some(gid)});}
        }else{all.push(VisualUnit{id:gid,px:TOOL_ROW_PX,group:Some(gid)});}
        metadata.insert(gid,g);i=end;
    }
    if all.is_empty(){return Ok(InnerPage::default());}
    // A request naming a child of a collapsed group is logically a request
    // for the group. Search explicitly expands the exact group before seeking.
    let remap=|mid:i64|metadata.range(..=mid).next_back().filter(|(_,g)|mid<=g.last&&!spec.expanded_groups.contains(&g.first)).map_or(mid,|(&k,_)|k);
    let start_at=|mid|all.partition_point(|u|u.id<remap(mid));let end_at=|mid|all.partition_point(|u|u.id<=remap(mid));
    let forward=|start:usize,budget:u32|{let mut end=start;let mut px=0u32;while end<all.len(){let w=all[end].px;if end>start&&px.saturating_add(w)>budget{break;}px=px.saturating_add(w);end+=1;}end};
    let backward=|end:usize,budget:u32|{let mut start=end;let mut px=0u32;while start>0{let w=all[start-1].px;if start<end&&px.saturating_add(w)>budget{break;}px=px.saturating_add(w);start-=1;}start};
    let (begin,end)=match request{
        Some(InnerRequest::From(mid))=>{let a=start_at(mid).min(all.len()-1);(a,forward(a,INNER_WINDOW_PX))},
        Some(InnerRequest::Through(mid))=>{let b=end_at(mid).max(1);(backward(b,INNER_WINDOW_PX),b)},
        Some(InnerRequest::Around(mid))=>{let a=start_at(mid).min(all.len()-1);let mut b=backward(a,INNER_OVERLAP_PX);let mut preceding=all[b..a].iter().fold(0u32,|x,u|x.saturating_add(u.px));if preceding>INNER_OVERLAP_PX||preceding.saturating_add(all[a].px)>INNER_WINDOW_PX{b=a;preceding=0;}(b,forward(a,INNER_WINDOW_PX.saturating_sub(preceding)))},
        None if ended=>(0,forward(0,INNER_WINDOW_PX)),
        None=>(backward(all.len(),INNER_WINDOW_PX),all.len()),
    };
    let units=all[begin..end].to_vec();let mut groups=BTreeMap::<i64,ToolGroupProjection>::new();let mut ids=Vec::new();
    for unit in &units{
        if let Some(gid)=unit.group {
            let g=groups.entry(gid).or_insert_with(||metadata[&gid].clone());
            if spec.expanded_groups.contains(&gid){g.children.push(unit.id);ids.push(unit.id);}
        }else{ids.push(unit.id);}
    }
    for g in groups.values(){ids.extend([g.first,g.headline,g.last]);}ids.sort_unstable();ids.dedup();
    Ok(InnerPage{ids,units,has_older:begin>0,has_newer:end<all.len(),groups})
}
fn plan(db:&Connection,chat:&str,b:HistoryBounds,spec:&DesktopPassSpec)->Result<(Vec<i64>,HashMap<i64,InnerPage>)>{
    if b.first==0{return Ok((vec![],HashMap::new()));}
    let mut ids={let mut q=db.prepare(&format!("SELECT m.id FROM messages m WHERE m.agent=?1 AND m.id BETWEEN ?2 AND ?3 AND {} ORDER BY m.id",is_outer())).map_err(err)?;q.query_map(params![chat,b.first,b.last],|r|r.get::<_,i64>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?};
    let passes={let mut q=db.prepare("SELECT id,ended_ms IS NOT NULL,final_message_id FROM agent_passes WHERE chat=?1 AND coalesce(first_owner_message_id,first_row_id) BETWEEN ?2 AND ?3 ORDER BY coalesce(first_owner_message_id,first_row_id)").map_err(err)?;q.query_map(params![chat,b.first,b.last],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,bool>(1)?,r.get::<_,Option<i64>>(2)?))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?};
    let mut inner=HashMap::new();
    for (pass,ended,final_id) in passes{
        if let Some(mid)=final_id.filter(|m|*m<=b.last){ids.push(mid);}
        let opened=if ended{spec.expanded.contains(&pass)}else{!spec.collapsed.contains(&pass)};
        if opened{let p=inner_page(db,chat,pass,b.last,spec.requests.get(&pass).copied(),ended,spec)?;ids.extend(p.ids.iter().copied());inner.insert(pass,p);}
    }
    ids.sort_unstable();ids.dedup();Ok((ids,inner))
}
fn read_selected(db:&Connection,chat:&str,b:HistoryBounds,details:&ToolDetails,ids:&[i64])->Result<Vec<Message>>{
    if ids.is_empty(){return Ok(vec![]);}
    let sql=format!("{ROW_QUERY} AND m.id IN (SELECT value FROM json_each(?5)) ORDER BY m.id");
    let mut q=db.prepare(&sql).map_err(err)?;
    q.query_map(params![chat,b.first,b.last,json(details)?,json(&ids)?],Store::message).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)
}

impl HistoryProjection {
    pub(crate) fn refresh_desktop(&mut self,store:&Store,chat:&str,request:HistoryRequest,details:ToolDetails,observed:Option<i64>,policy:LiveWindowPolicy,mut spec:DesktopPassSpec,slide:Option<HistorySlide>)->Result<HistoryChange>{
        let db=store.0.lock().unwrap();
        let has_passes=db.query_row("SELECT EXISTS(SELECT 1 FROM agent_passes WHERE chat=?1)",[chat],|r|r.get::<_,bool>(0)).map_err(err)?;
        if !has_passes{drop(db);self.desktop_spec=None;self.inner_pages.clear();self.desktop_materialization=DesktopMaterialization::default();return if let Some(slide)=slide{self.slide_view(store,chat,slide,details)}else{self.refresh_view(store,chat,request,details,observed,policy)};}
        Store::expire_proxy(&db)?;let db=db.unchecked_transaction().map_err(err)?;
        let mut version:HistoryVersion=db.query_row("SELECT v.epoch,v.revision,v.reset_revision,a.seen FROM history_versions v JOIN agents a ON a.id=v.agent WHERE a.id=?1",[chat],|r|Ok(HistoryVersion{epoch:r.get(0)?,revision:r.get(1)?,reset_revision:r.get(2)?,seen:r.get(3)?})).map_err(err)?;
        let reusable=self.cursor.as_ref().filter(|c|c.agent==chat&&c.version.epoch==version.epoch&&c.version.reset_revision==version.reset_revision);
        if let Some(s)=slide{if reusable.is_none()||!s.valid_source(self){return Ok(HistoryChange::Unchanged);}}
        let request=slide.map_or(request,|s|s.request());
        let prior=reusable.filter(|c|c.request==request);
        let preserve=request==HistoryRequest::Latest&&policy==LiveWindowPolicy::Preserve;
        // Preserve the inner reading window as well as the outer timeline.
        // The default active-pass request follows its newest visual units;
        // another tool or prose arrival can otherwise evict visible rows even
        // while the user is reading an earlier pixel of that same live page.
        // A deliberate fold, search or wheel navigation supplies an explicit
        // request and always wins; true bottom-follow keeps the default tail.
        if preserve && prior.is_some() && slide.is_none() {
            for (&pass,page) in &self.inner_pages {
                if let Some(first)=page.units.first(){
                    spec.requests.entry(pass).or_insert(InnerRequest::From(first.id));
                }
            }
        }
        let resume_tail=request==HistoryRequest::Latest&&!preserve&&self.bounds.has_newer;
        let same=prior.is_some_and(|c|c.version.revision==version.revision)&&self.desktop_spec.is_some();
        let mut b=if same&&!resume_tail{self.bounds}else{outer_bounds(&db,chat,request,&spec)?};
        if preserve&&self.bounds.first>0&&b.first>self.bounds.first&&prior.is_some(){b=outer_bounds(&db,chat,HistoryRequest::Fixed{first:self.bounds.first,last:self.bounds.last},&spec)?;}
        if slide.is_some_and(|s|!s.admits(b)){return Ok(HistoryChange::Unchanged);}
        if let Some(mid)=observed.filter(|mid|request==HistoryRequest::Latest&&*mid>version.seen&&prior.is_some()&&self.rows.binary_search_by_key(mid,|m|m.id).is_ok_and(|i|self.rows[i].role=="agent")){
            db.execute("UPDATE agents SET seen=?2 WHERE id=?1 AND seen<?2",params![chat,mid]).map_err(err)?;version.seen=mid;
        }
        if same&&b==self.bounds&&self.desktop_spec.as_ref()==Some(&spec)&&prior.is_some_and(|c|c.version==version&&c.details==details){db.commit().map_err(err)?;return Ok(HistoryChange::Unchanged);}
        let (ids,pages)=plan(&db,chat,b,&spec)?;
        let group_contains=|mid:i64|pages.values().flat_map(|p|p.groups.values()).find(|g|mid>=g.first&&mid<=g.last);
        let details=ToolDetails::new(details.expanded.into_iter().filter(|mid|group_contains(*mid).is_none_or(|g|g.children.binary_search(mid).is_ok())).collect(),details.live);
        // Keep the exact materialized IDs, not every raw record in the numeric
        // interval. Only newly visible or actually changed bodies are decoded.
        let prior_ids=self.rows.iter().map(|m|m.id).collect::<Vec<_>>();
        let changed=if let Some(c)=reusable{
            let mut needs=details.changed(&c.details);
            let mut q=db.prepare("SELECT message_id FROM history_changed_rows WHERE agent=?1 AND revision>?2 AND message_id BETWEEN ?3 AND ?4").map_err(err)?;
            needs.extend(q.query_map(params![chat,c.version.revision,b.first,b.last],|r|r.get::<_,i64>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?);needs.sort_unstable();needs.dedup();needs
        }else{vec![]};
        let fetch=ids.iter().copied().filter(|id|reusable.is_none()||prior_ids.binary_search(id).is_err()||changed.binary_search(id).is_ok()).collect::<Vec<_>>();
        let incoming=read_selected(&db,chat,b,&details,&fetch)?;
        let materialization=DesktopMaterialization{selected:ids.len(),decoded:incoming.len(),decoded_text_bytes:incoming.iter().map(|m|m.text.len()).sum(),inner:pages.values().map(|p|p.ids.len()).sum()};
        if incoming.len()!=fetch.len(){return Err("History materialization changed before commit".into());}
        let unread=db.query_row("SELECT count(*) FROM messages WHERE agent=?1 AND role='agent' AND id>?2",params![chat,version.seen],|r|r.get(0)).map_err(err)?;
        let prefix=reusable.is_some()&&ids.starts_with(&prior_ids);let previous_len=prior_ids.len();let retained_possible=reusable.is_some();
        let metadata_changed=self.desktop_spec.as_ref()!=Some(&spec)||self.inner_pages!=pages||b!=self.bounds||self.unread!=unread;
        db.commit().map_err(err)?;
        let mut old:BTreeMap<i64,Message>=if retained_possible{std::mem::take(&mut self.rows).into_iter().map(|m|(m.id,m)).collect()}else{BTreeMap::new()};
        let mut new:BTreeMap<i64,Message>=incoming.into_iter().map(|m|(m.id,m)).collect();let mut modified=Vec::new();let mut retained=0;
        let mut rows=Vec::with_capacity(ids.len());
        for id in ids{let mut m=if let Some(m)=new.remove(&id){if let Some(prev)=old.remove(&id){if prev!=m{modified.push(rows.len());}else{retained+=1;}}m}else{retained+=1;old.remove(&id).ok_or("Missing retained history row")?};if m.role!="user"{m.read=m.id<=version.seen;}rows.push(m);}
        let unchanged=prefix&&rows.len()==previous_len&&modified.is_empty()&&!metadata_changed&&reusable.is_some_and(|c|c.version==version&&c.details==details);
        self.rows=rows;self.bounds=b;self.unread=unread;self.inner_pages=pages;self.desktop_spec=Some(spec);self.desktop_materialization=materialization;
        let request=if request!=HistoryRequest::Latest&&b.first>0{HistoryRequest::Fixed{first:b.first,last:b.last}}else{request};self.cursor=Some(HistoryCursor{agent:chat.into(),request,details,version});
        Ok(if unchanged{HistoryChange::Unchanged}else if !retained_possible{HistoryChange::Replaced}else if prefix{HistoryChange::Delta{previous_len,modified,loaded:fetch.len()}}else{HistoryChange::Rebased{modified,loaded:fetch.len(),retained}})
    }
}

#[cfg(test)]
impl Store {
    // Synthetic UI fixture only: retain real pass membership and receipt
    // projection while assigning representative operation kinds without
    // executing 130 fake commands against a workspace.
    pub(crate) fn fixture_visible_history_call(&self,mid:i64,operation:crate::local_tool::Operation,elapsed:u64,status:&str)->Result<()> {
        let db=self.0.lock().unwrap();let raw:String=db.query_row("SELECT text FROM messages WHERE id=?1 AND role='tool'",[mid],|r|r.get(0)).map_err(err)?;
        let mut call:crate::local_tool::Call=from_json(&raw)?;call.operation=operation;call.elapsed_ms=Some(elapsed);call.status=status.into();Self::set_proxy(&db,mid,&call)
    }
}
