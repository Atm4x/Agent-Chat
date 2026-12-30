//! Local desktop history. Cursors use durable message IDs, not offsets.
use super::*;

// Page by conversation messages, not raw tool records. A 500-call run occupies
// one visual row and should not consume an entire page of conversational context.
pub(crate) const HISTORY_PAGE_SIZE: i64 = 32;
const SEARCH_PAGE_SIZE: i64 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum HistoryRequest {
    #[default]
    Latest,
    Before(i64),
    After(i64),
    Around(i64),
    /// A bounded, overlapping window for continuous history.
    /// The anchor must be an actual record in the selected conversation.
    Window(i64),
    Fixed { first: i64, last: i64 },
}

#[cfg(feature="desktop")]
#[path="history_desktop.rs"]
mod desktop;
#[cfg(feature="desktop")]
pub(crate) use desktop::{DesktopPassSpec,DesktopMaterialization,InnerPage,InnerRequest,ToolGroupProjection,INNER_WINDOW_PX,prose_weight,visible_prose_weight};

/// Retain the mounted live page when an arrival would evict its leading rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LiveWindowPolicy {
    #[default]
    FollowTail,
    Preserve,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct HistoryBounds {
    pub first: i64,
    pub last: i64,
    pub has_older: bool,
    pub has_newer: bool,
}

/// A guarded automatic slide is anchored to the full raw span of the visible
/// logical rows, including the first and last call of any visible tool run.
/// The UI must validate its view token before constructing this observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HistoryEdge { Older, Newer }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HistorySlide {
    pub source: HistoryBounds,
    pub first_visible: i64,
    pub last_visible: i64,
    pub edge: HistoryEdge,
}

impl HistorySlide {
    fn request(self) -> HistoryRequest {
        HistoryRequest::Window(match self.edge {
            HistoryEdge::Older => self.first_visible,
            HistoryEdge::Newer => self.last_visible,
        })
    }

    fn valid_source(self, p: &HistoryProjection) -> bool {
        if self.source != p.bounds || self.first_visible > self.last_visible
            || !match self.edge { HistoryEdge::Older => p.bounds.has_older, HistoryEdge::Newer => p.bounds.has_newer }
        { return false; }
        let Ok(first) = p.rows.binary_search_by_key(&self.first_visible, |m| m.id) else { return false; };
        let Ok(last) = p.rows.binary_search_by_key(&self.last_visible, |m| m.id) else { return false; };
        let starts_group = p.rows[first].role != "tool" || first == 0 || p.rows[first-1].role != "tool";
        let ends_group = p.rows[last].role != "tool" || last+1 == p.rows.len() || p.rows[last+1].role != "tool";
        starts_group && ends_group
    }

    fn admits(self, b: HistoryBounds) -> bool {
        b.first > 0 && b.first <= self.first_visible && self.last_visible <= b.last
            && match self.edge {
                HistoryEdge::Older => b.first < self.source.first,
                HistoryEdge::Newer => b.last > self.source.last,
            }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HistoryMatch {
    pub id: i64,
    pub role: String,
    pub excerpt: String,
}

fn bounds(db: &Connection, agent: &str, request: HistoryRequest) -> Result<Option<(i64,i64)>> {
    if let HistoryRequest::Window(mid)=request {
        let Some((first,last))=bounds(db,agent,HistoryRequest::Around(mid))? else{return Ok(None);};
        let end=bounds(db,agent,HistoryRequest::After(last))?.map_or(last,|(_,end)|end);
        return Ok(Some((first,end)));
    }
    // Around includes the matching record itself. Never allow a foreign chat's ID as a jump.
    if let HistoryRequest::Around(mid)=request {
        let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE agent=?1 AND id=?2)",params![agent,mid],|r|r.get(0)).map_err(err)?;
        if !exists {return Err("Message not found in this conversation".into());}
    }
    let read_pair=|sql:&str,first:i64,last:i64|->Result<Option<(i64,i64)>> {
        let pair:(Option<i64>,Option<i64>)=db.query_row(sql,params![agent,first,last],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;
        Ok(pair.0.zip(pair.1))
    };
    if let HistoryRequest::Fixed { first,last }=request {
        return read_pair("SELECT min(id),max(id) FROM messages WHERE agent=?1 AND id BETWEEN ?2 AND ?3",first,last);
    }
    let (lo,hi)=(
        db.query_row("SELECT min(id) FROM messages WHERE agent=?1",[agent],|r|r.get::<_,Option<i64>>(0)).map_err(err)?,
        db.query_row("SELECT max(id) FROM messages WHERE agent=?1",[agent],|r|r.get::<_,Option<i64>>(0)).map_err(err)?
    );
    let Some((lo,hi))=lo.zip(hi) else {return Ok(None);};
    if let HistoryRequest::After(cursor)=request {
        let first:Option<i64>=db.query_row("SELECT min(id) FROM messages WHERE agent=?1 AND id>?2",params![agent,cursor],|r|r.get(0)).map_err(err)?;
        let Some(first)=first else{return Ok(None);};
        // Stop immediately before the (N+1)th conversational message, after its predecessor's tools.
        let boundary:Option<i64>=db.query_row("SELECT id FROM messages WHERE agent=?1 AND role<>'tool' AND id>=?2 ORDER BY id LIMIT 1 OFFSET ?3",params![agent,first,HISTORY_PAGE_SIZE],|r|r.get(0)).optional().map_err(err)?;
        let end=boundary.map_or(hi,|id|id-1);
        return read_pair("SELECT min(id),max(id) FROM messages WHERE agent=?1 AND id BETWEEN ?2 AND ?3",first,end);
    }
    let end=match request {
        HistoryRequest::Latest=>hi,
        HistoryRequest::Before(cursor)=>cursor.saturating_sub(1),
        HistoryRequest::Around(mid)=>{
            // Include the complete tool run following the matched ordinary message (if any).
            let next:Option<i64>=db.query_row("SELECT min(id) FROM messages WHERE agent=?1 AND role<>'tool' AND id>?2",params![agent,mid],|r|r.get(0)).map_err(err)?;
            next.map_or(hi,|id|id-1)
        },
        _=>unreachable!(),
    };
    if end<lo{return Ok(None);}
    // Select the Nth newest conversational message. Its following tool group is included.
    // Include leading calls if there are no earlier conversational messages.
    let boundary:Option<i64>=db.query_row("SELECT id FROM messages WHERE agent=?1 AND role<>'tool' AND id<=?2 ORDER BY id DESC LIMIT 1 OFFSET ?3",params![agent,end,HISTORY_PAGE_SIZE-1],|r|r.get(0)).optional().map_err(err)?;
    let first=match boundary {
        Some(mid) if db.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE agent=?1 AND role<>'tool' AND id<?2)",params![agent,mid],|r|r.get::<_,bool>(0)).map_err(err)?=>mid,
        _=>lo,
    };
    read_pair("SELECT min(id),max(id) FROM messages WHERE agent=?1 AND id BETWEEN ?2 AND ?3",first,end)
}

fn complete_groups(db:&Connection,agent:&str,mut first:i64,mut last:i64)->Result<(i64,i64)> {
    let first_tool:bool=db.query_row("SELECT role='tool' FROM messages WHERE agent=?1 AND id=?2",params![agent,first],|r|r.get(0)).map_err(err)?;
    let last_tool:bool=db.query_row("SELECT role='tool' FROM messages WHERE agent=?1 AND id=?2",params![agent,last],|r|r.get(0)).map_err(err)?;
    if first_tool {
        first=db.query_row("SELECT min(id) FROM messages WHERE agent=?1 AND id<=?2 AND id>coalesce((SELECT max(id) FROM messages WHERE agent=?1 AND id<?2 AND role<>'tool'),0)",params![agent,first],|r|r.get(0)).map_err(err)?;
    }
    if last_tool {
        last=db.query_row("SELECT max(id) FROM messages WHERE agent=?1 AND id>=?2 AND id<coalesce((SELECT min(id) FROM messages WHERE agent=?1 AND id>?2 AND role<>'tool'),9223372036854775807)",params![agent,last],|r|r.get(0)).map_err(err)?;
    }
    Ok((first,last))
}

fn page_bounds(db: &Connection, agent: &str, request: HistoryRequest) -> Result<HistoryBounds> {
    let Some((mut first,mut last))=bounds(db,agent,request)? else {return Ok(HistoryBounds::default());};
    // Closed passes are presented as one durable visual header (and a final
    // or footer). Cutting a page in the hidden interior can make successive
    // windows show exactly the same header and fail the visible-span guard.
    // Align fresh pages to the actual pass envelope, while retaining fixed
    // windows precisely and still virtualizing all expanded rows.
    if !matches!(request,HistoryRequest::Fixed{..}) {
        let containing=|mid:i64|->Result<Option<(i64,i64)>>{
            let p=db.query_row("SELECT coalesce(first_owner_message_id,first_row_id),max(coalesce(last_row_id,0),through_owner_message_id)
                FROM agent_passes WHERE chat=?1 AND coalesce(first_owner_message_id,first_row_id)<=?2 AND ended_ms IS NOT NULL
                ORDER BY coalesce(first_owner_message_id,first_row_id) DESC LIMIT 1",params![agent,mid],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).optional().map_err(err)?;
            Ok(p.filter(|(start,end)|*start<=mid&&mid<=*end))
        };
        if let Some((start,_))=containing(first)?{
            if start<first {
                first=start;
                // The raw page budget may have been consumed entirely by one
                // hidden pass. Supply one normal preceding page, so even a
                // short collapsed header has genuine scrollable context and
                // a visible scrollbar immediately, not only after repeated
                // exhausted wheel gestures. Preserve explicit Before/After.
                if matches!(request,HistoryRequest::Latest|HistoryRequest::Window(_)) {
                    if let Some((prior,_))=bounds(db,agent,HistoryRequest::Before(start))? {
                        first=containing(prior)?.map_or(prior,|(s,_)|s);
                    }
                }
            }
        }
        if let Some((_,end))=containing(last)?{last=end;}
    }
    let (first,last)=complete_groups(db,agent,first,last)?;
    let (has_older,has_newer)=db.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE agent=?1 AND id<?2),EXISTS(SELECT 1 FROM messages WHERE agent=?1 AND id>?3)",params![agent,first,last],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;
    Ok(HistoryBounds{first,last,has_older,has_newer})
}

// Closed tool rows project presence and bounded display snippets instead of materializing their full output.
const ROW_QUERY: &str = "SELECT m.id,m.role,CASE WHEN m.role='tool' AND (
          (m.id NOT IN (SELECT value FROM json_each(?4,'$.expanded')) AND
           (coalesce(json_extract(v.preview,'$.status'),'')<>'running' OR
            m.id NOT IN (SELECT value FROM json_each(?4,'$.live'))))
          OR coalesce(json_extract(v.preview,'$.operation.tool.name'),'')='mcp')
          THEN coalesce(v.preview,'{}') ELSE m.text END,CASE WHEN m.role='user' THEN coalesce(r.acknowledged,0) ELSE m.id<=a.seen END,coalesce((SELECT kind FROM inbox_entries WHERE message_id=m.id AND kind IN ('workspace_change','permission_decision','dot')),k.kind,'final'),(SELECT info FROM message_images WHERE message_id=m.id),r.message_id IS NOT NULL,(SELECT attachments FROM message_composer WHERE message_id=m.id),(SELECT question_answer FROM message_composer WHERE message_id=m.id),(SELECT strftime('%Y-%m-%d %H:%M',sent_at,'unixepoch','localtime') FROM message_times WHERE message_id=m.id), (SELECT json_object('run_id',run_id,'assignment_id',assignment_id,'model',model,'role',role,'source',source) FROM pool_message_origin WHERE message_id=m.id) AS pool_origin, (SELECT info FROM pool_chat_documents WHERE message_id=m.id) AS pool_document, (SELECT json_array(target_message_id,target_revision) FROM pool_reply_references WHERE message_id=m.id) AS pool_reply,
         CASE WHEN EXISTS(SELECT 1 FROM pool_recovery_messages d WHERE d.message_id=m.id AND d.superseded_by IS NOT NULL) THEN 'superseded' ELSE (SELECT CASE WHEN q.state='checking' AND NOT EXISTS(SELECT 1 FROM pool_assignments a2 WHERE a2.id=q.assignment_id AND a2.run_id=q.run_id AND a2.ended_at IS NULL) THEN 'unavailable' ELSE q.state END
            FROM managed_signature_checks q WHERE q.message_id=m.id AND q.state IS NOT NULL
              AND q.revision=coalesce((SELECT i.revision FROM inbox_entries i WHERE i.message_id=m.id),0)
            ORDER BY q.rowid DESC LIMIT 1) END AS signature_check FROM messages m JOIN agents a ON a.id=m.agent LEFT JOIN agent_receipts r ON r.message_id=m.id LEFT JOIN message_kinds k ON k.message_id=m.id LEFT JOIN history_tool_previews v ON v.message_id=m.id WHERE m.agent=?1 AND m.id BETWEEN ?2 AND ?3";

pub(crate) const MAX_LIVE_TOOL_DETAILS: usize = 2;

#[derive(Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ToolDetails {
    expanded: Vec<i64>,
    live: Vec<i64>,
}

impl ToolDetails {
    pub(crate) fn new(mut expanded:Vec<i64>,mut live:Vec<i64>)->Self {
        expanded.sort_unstable();
        expanded.dedup();
        live.sort_unstable();
        live.dedup();
        if live.len()>MAX_LIVE_TOOL_DETAILS {
            live.drain(..live.len()-MAX_LIVE_TOOL_DETAILS);
        }
        live.retain(|mid|expanded.binary_search(mid).is_err());
        Self{expanded,live}
    }

    fn changed(&self, before:&Self)->Vec<i64> {
        fn xor<'a>(a:&'a [i64],b:&'a [i64])->impl Iterator<Item=i64>+'a{
            a.iter().filter(|id|b.binary_search(id).is_err())
                .chain(b.iter().filter(|id|a.binary_search(id).is_err())).copied()
        }
        let mut ids=xor(&self.expanded,&before.expanded).chain(xor(&self.live,&before.live)).collect::<Vec<_>>();
        ids.sort_unstable();
        ids.dedup();
        ids
    }
}

struct DeltaRead<'a> {
    revision: i64,
    previous: HistoryBounds,
    changed_details: &'a [i64],
}

fn read_page(db: &Connection, agent: &str, b: HistoryBounds, details: &ToolDetails, delta: Option<DeltaRead<'_>>) -> Result<Vec<Message>> {
    #[cfg(feature="desktop")]
    let _phase=crate::history_profile::phase("read_page");
    if b.first==0 {return Ok(Vec::new());}
    let details=json(&details)?;
    let mut sql=ROW_QUERY.to_owned();
    if delta.is_some() {
        sql.push_str(" AND m.id IN (SELECT message_id FROM history_changed_rows WHERE agent=?1 AND revision>?5 AND message_id BETWEEN ?2 AND ?3 UNION SELECT id FROM messages WHERE agent=?1 AND id<?6 AND id BETWEEN ?2 AND ?3 UNION SELECT id FROM messages WHERE agent=?1 AND id>?7 AND id BETWEEN ?2 AND ?3 UNION SELECT value FROM json_each(?8))");
    }
    sql.push_str(" ORDER BY m.id");
    let mut q=db.prepare(&sql).map_err(err)?;
    let rows=if let Some(DeltaRead{revision,previous,changed_details})=delta {
        q.query_map(params![agent,b.first,b.last,details,revision,previous.first,previous.last,json(&changed_details)?],Store::message).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>()
    } else {
        q.query_map(params![agent,b.first,b.last,details],Store::message).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>()
    };
    rows.map_err(err)
}

#[derive(Debug,Clone,PartialEq,Eq)]
struct HistoryVersion { epoch: Vec<u8>, revision:i64, reset_revision:i64, seen:i64 }

#[derive(Debug)]
struct HistoryCursor { agent:String, request:HistoryRequest, details:ToolDetails, version:HistoryVersion }

#[derive(Debug,Default)]
pub(crate) struct HistoryProjection {
    pub rows:Vec<Message>,
    pub bounds:HistoryBounds,
    pub unread:i64,
    cursor:Option<HistoryCursor>,
    #[cfg(feature="desktop")]
    pub inner_pages:HashMap<i64,InnerPage>,
    #[cfg(feature="desktop")]
    pub desktop_spec:Option<DesktopPassSpec>,
    #[cfg(feature="desktop")]
    pub desktop_materialization:DesktopMaterialization,
}

#[cfg(feature="rune-native-history")]
#[derive(Debug)]
pub(crate) struct HistorySelectionWitness {
    pub mid:i64,
    agent:String,
    epoch:Vec<u8>,
    reset_revision:i64,
    revision:i64,
}

#[cfg(feature="rune-native-history")]
impl HistorySelectionWitness {
    pub(crate) fn unchanged(&self,store:&Store)->Result<bool> {
        let db=store.0.lock().unwrap();
        db.query_row("SELECT EXISTS(SELECT 1 FROM messages m JOIN history_versions v ON v.agent=m.agent LEFT JOIN history_changed_rows c ON c.message_id=m.id WHERE m.id=?1 AND m.agent=?2 AND m.role<>'tool' AND v.epoch=?3 AND v.reset_revision=?4 AND COALESCE(c.revision,0)<=?5)",params![self.mid,self.agent,self.epoch,self.reset_revision,self.revision],|r|r.get(0)).map_err(err)
    }
}

#[derive(Debug)]
pub(crate) enum HistoryChange {
    Unchanged,
    Replaced,
    Rebased { modified:Vec<usize>, loaded:usize, retained:usize },
    Delta { previous_len:usize, modified:Vec<usize>, loaded:usize },
}
impl HistoryChange {
    pub(crate) fn changed(&self)->bool { !matches!(self,Self::Unchanged) }
}

impl HistoryProjection {
    pub(crate) fn clear(&mut self) { *self=Self::default(); }

    #[cfg(feature="rune-native-history")]
    pub(crate) fn selection_witness(&self,mid:i64)->Option<HistorySelectionWitness> {
        let c=self.cursor.as_ref()?;
        let m=&self.rows[self.rows.binary_search_by_key(&mid,|m|m.id).ok()?];
        if m.role!="agent" || m.image.is_some() || !m.attachments.is_empty() || m.question_answer.is_some() {return None;}
        Some(HistorySelectionWitness{mid,agent:c.agent.clone(),epoch:c.version.epoch.clone(),reset_revision:c.version.reset_revision,revision:c.version.revision})
    }

    #[cfg(test)]
    pub(crate) fn refresh(&mut self,store:&Store,agent:&str,request:HistoryRequest,details:&[i64],observed_through:Option<i64>)->Result<HistoryChange> {
        self.refresh_with_policy(store,agent,request,details,observed_through,LiveWindowPolicy::FollowTail)
    }

    #[cfg(test)]
    pub(crate) fn refresh_with_policy(&mut self,store:&Store,agent:&str,request:HistoryRequest,details:&[i64],observed_through:Option<i64>,policy:LiveWindowPolicy)->Result<HistoryChange> {
        self.refresh_view(store,agent,request,ToolDetails::new(details.to_vec(),Vec::new()),observed_through,policy)
    }

    pub(crate) fn refresh_view(&mut self,store:&Store,agent:&str,request:HistoryRequest,details:ToolDetails,observed_through:Option<i64>,policy:LiveWindowPolicy)->Result<HistoryChange> {
        self.refresh_inner(store,agent,request,details,observed_through,policy,None)
    }

    #[cfg(test)]
    pub(crate) fn slide_window(&mut self,store:&Store,agent:&str,slide:HistorySlide,details:&[i64])->Result<HistoryChange> {
        self.slide_view(store,agent,slide,ToolDetails::new(details.to_vec(),Vec::new()))
    }

    /// Candidate selection and overlap admission share the existing projection
    /// transaction. Rejection is Unchanged, never a disjoint/full replacement;
    /// the caller must keep its old request and viewport in that case.
    pub(crate) fn slide_view(&mut self,store:&Store,agent:&str,slide:HistorySlide,details:ToolDetails)->Result<HistoryChange> {
        if !slide.valid_source(self) || !self.cursor.as_ref().is_some_and(|c|c.agent==agent) {
            return Ok(HistoryChange::Unchanged);
        }
        self.refresh_inner(store,agent,slide.request(),details,None,LiveWindowPolicy::FollowTail,Some(slide))
    }

    fn refresh_inner(&mut self,store:&Store,agent:&str,request:HistoryRequest,details:ToolDetails,observed_through:Option<i64>,policy:LiveWindowPolicy,slide:Option<HistorySlide>)->Result<HistoryChange> {
        let db=store.0.lock().unwrap();
        // Expiration is time-dependent and may itself modify the projection.
        Store::expire_proxy(&db)?;
        let db=db.unchecked_transaction().map_err(err)?;
        let mut version:HistoryVersion=db.query_row("SELECT v.epoch,v.revision,v.reset_revision,a.seen FROM history_versions v JOIN agents a ON a.id=v.agent WHERE a.id=?1",[agent],|r|Ok(HistoryVersion{epoch:r.get(0)?,revision:r.get(1)?,reset_revision:r.get(2)?,seen:r.get(3)?})).map_err(err)?;
        let reusable=self.cursor.as_ref().filter(|c|c.agent==agent&&c.version.epoch==version.epoch&&c.version.reset_revision==version.reset_revision);
        if slide.is_some() && reusable.is_none() { return Ok(HistoryChange::Unchanged); }
        let prior=self.cursor.as_ref().filter(|c|c.agent==agent&&c.request==request&&c.version.epoch==version.epoch);
        let same_revision=prior.is_some_and(|c|c.version.revision==version.revision);
        let preserve=request==HistoryRequest::Latest&&policy==LiveWindowPolicy::Preserve;
        let resume_tail=request==HistoryRequest::Latest&&!preserve&&self.bounds.has_newer;
        let mut b=if same_revision&&!resume_tail {self.bounds}else{page_bounds(&db,agent,request)?};
        if preserve&&self.bounds.first>0&&b.first>self.bounds.first
            &&prior.is_some_and(|c|c.version.reset_revision==version.reset_revision) {
            b=page_bounds(&db,agent,HistoryRequest::Fixed{first:self.bounds.first,last:self.bounds.last})?;
        }
        if slide.is_some_and(|slide|!slide.admits(b)) { return Ok(HistoryChange::Unchanged); }
        if let Some(mid)=observed_through.filter(|mid| request==HistoryRequest::Latest
            && *mid>version.seen && prior.is_some_and(|c|c.version.reset_revision==version.reset_revision)
            && self.rows.binary_search_by_key(mid,|m|m.id).is_ok_and(|i|self.rows[i].role=="agent")) {
            db.execute("UPDATE agents SET seen=?2 WHERE id=?1 AND seen<?2",params![agent,mid]).map_err(err)?;
            version.seen=mid;
        }
        if b==self.bounds&&prior.is_some_and(|c|c.version==version&&c.details==details) {db.commit().map_err(err)?;return Ok(HistoryChange::Unchanged);}
        let stable_prefix=prior.is_some_and(|c|c.version.reset_revision==version.reset_revision)&&b.first==self.bounds.first&&b.last>=self.bounds.last;
        let overlap=b.first>0&&self.bounds.first>0&&b.first<=self.bounds.last&&self.bounds.first<=b.last;
        let delta=if let Some(c)=reusable.filter(|_|stable_prefix||overlap) {
            let changed_details=details.changed(&c.details);
            let contains=|mid|self.bounds.first<=mid&&mid<=self.bounds.last;
            let incoming=if c.version.revision==version.revision&&b.first>=self.bounds.first&&b.last<=self.bounds.last&&changed_details.is_empty(){Vec::new()}else{read_page(&db,agent,b,&details,Some(DeltaRead{revision:c.version.revision,previous:self.bounds,changed_details:&changed_details}))?};
            // Unexpected middle insertions or role changes require an authoritative rebuild.
            let stable=incoming.iter().all(|m|!contains(m.id)||self.rows.binary_search_by_key(&m.id,|r|r.id).is_ok_and(|i|self.rows[i].role==m.role));
            // A tool inserted just before the old left boundary is not a middle
            // insertion, but can change the visible leading group's first-call key.
            let stable_visible_group=slide.is_none_or(|slide| {
                self.rows.first().is_none_or(|m|m.id!=slide.first_visible||m.role!="tool")
                    || incoming.iter().rev().find(|m|m.id<self.bounds.first).is_none_or(|m|m.role!="tool")
            });
            (stable&&stable_visible_group).then_some(incoming)
        } else {None};
        if slide.is_some() && delta.is_none() { return Ok(HistoryChange::Unchanged); }
        let full=if delta.is_none(){Some(read_page(&db,agent,b,&details,None)?)}else{None};
        let unread=db.query_row("SELECT count(*) FROM messages WHERE agent=?1 AND role='agent' AND id>?2",params![agent,version.seen],|r|r.get(0)).map_err(err)?;
        // Commit before updating memory, so a failed read/commit also rolls
        // back the read receipt and leaves the previous projection intact.
        db.commit().map_err(err)?;
        let change=if let Some(rows)=full {
            self.rows=rows;
            HistoryChange::Replaced
        } else if stable_prefix {
            let incoming=delta.unwrap();
            let loaded=incoming.len();
            let previous_len=self.rows.len();
            let mut modified=Vec::new();
            for row in incoming {
                if row.id>self.bounds.last {self.rows.push(row);}
                else {let i=self.rows.binary_search_by_key(&row.id,|r|r.id).unwrap();if self.rows[i]!=row {self.rows[i]=row;modified.push(i);}}
            }
            if prior.unwrap().version.seen!=version.seen {for m in &mut self.rows {if m.role!="user"{m.read=m.id<=version.seen;}}}
            HistoryChange::Delta{previous_len,modified,loaded}
        } else {
            let incoming=delta.unwrap();
            let loaded=incoming.len();
            let old=std::mem::take(&mut self.rows);
            let (rows,modified,retained)=merge_window(old,b,incoming);
            self.rows=rows;
            if reusable.unwrap().version.seen!=version.seen {for m in &mut self.rows {if m.role!="user"{m.read=m.id<=version.seen;}}}
            // Presentation indices change even when most owned rows are retained.
            HistoryChange::Rebased{modified,loaded,retained}
        };
        self.bounds=b;
        self.unread=unread;
        let request=if request!=HistoryRequest::Latest&&b.first>0{HistoryRequest::Fixed{first:b.first,last:b.last}}else{request};
        self.cursor=Some(HistoryCursor{agent:agent.into(),request,details,version});
        Ok(change)
    }
}

/// Merge an already validated delta into the retained interval, moving owned
/// payloads instead of cloning or decoding them. Both streams are sorted by ID.
fn merge_window(old:Vec<Message>,b:HistoryBounds,incoming:Vec<Message>)->(Vec<Message>,Vec<usize>,usize) {
    let start=old.partition_point(|m|m.id<b.first);
    let end=old.partition_point(|m|m.id<=b.last);
    let mut rows=Vec::with_capacity(end-start+incoming.len());
    let mut old=old.into_iter().skip(start).take(end-start).peekable();
    let mut incoming=incoming.into_iter().peekable();
    let mut modified=Vec::new();let mut retained=0;
    loop {
        match (old.peek(),incoming.peek()) {
            (Some(a),Some(n)) if a.id<n.id=>{rows.push(old.next().unwrap());retained+=1;},
            (Some(a),Some(n)) if a.id==n.id=>{
                let a=old.next().unwrap();let n=incoming.next().unwrap();
                if a==n {rows.push(a);retained+=1;}
                else {modified.push(rows.len());rows.push(n);}
            },
            (_,Some(_))=>rows.push(incoming.next().unwrap()),
            (Some(_),None)=>{let before=rows.len();rows.extend(old);retained+=rows.len()-before;break;},
            (None,None)=>break,
        }
    }
    (rows,modified,retained)
}

impl Store {
    #[cfg(all(test,feature="rune-native-history"))]
    pub(crate) fn fixture_mutate_history_message(&self,mid:i64,delete:bool) {
        let db=self.0.lock().unwrap();
        let sql=if delete{"DELETE FROM messages WHERE id=?1"}else{"UPDATE messages SET text='changed source text' WHERE id=?1"};
        assert_eq!(db.execute(sql,[mid]).unwrap(),1);
    }
    #[cfg(all(test,feature="desktop"))]
    pub(crate) fn fixture_history_tool_run(&self,agent:&str,text:&str,count:usize)->Vec<i64> {
        let db=self.0.lock().unwrap();let tx=db.unchecked_transaction().unwrap();
        let ids=(0..count).map(|i|{
            tx.execute("INSERT INTO messages(agent,role,text,request_id) VALUES(?1,'tool',?2,?3)",params![agent,text,format!("native-tool-fixture-{i}")]).unwrap();
            tx.last_insert_rowid()
        }).collect();
        tx.commit().unwrap();ids
    }
    #[cfg(feature="desktop")]
    pub(crate) fn history_page_available(&self,agent:&str,request:HistoryRequest)->Result<bool> {
        let db=self.0.lock().unwrap();
        let tx=db.unchecked_transaction().map_err(err)?;
        let available=request==HistoryRequest::Latest||bounds(&tx,agent,request)?.is_some();
        tx.commit().map_err(err)?;
        Ok(available)
    }

    pub(crate) fn history_page(&self, agent:&str, request:HistoryRequest, detail_ids:&[i64]) -> Result<(Vec<Message>,HistoryBounds)> {
        let db=self.0.lock().unwrap();
        Self::expire_proxy(&db)?;
        let b=page_bounds(&db,agent,request)?;
        Ok((read_page(&db,agent,b,&ToolDetails::new(detail_ids.to_vec(),Vec::new()),None)?,b))
    }

    /// Small desktop-only reply excerpts, including originals outside the
    /// mounted history page. No full hidden message, attachment or parse work.
    #[cfg(feature="desktop")]
    pub(crate) fn desktop_reply_previews(&self,chat:&str,targets:&[(i64,i64,i64)])->Result<HashMap<(i64,i64),String>>{
        if targets.is_empty(){return Ok(HashMap::new());}
        let db=self.0.lock().unwrap();
        let mut stmt=db.prepare("SELECT DISTINCT m.id,r.target_revision,substr(m.text,1,256)
            FROM json_each(?2) q JOIN pool_reply_references r
              ON r.message_id=json_extract(q.value,'$[0]')
                AND r.target_message_id=json_extract(q.value,'$[1]')
                AND r.target_revision=json_extract(q.value,'$[2]')
            JOIN messages reply ON reply.id=r.message_id AND reply.agent=?1 AND reply.role='agent'
            JOIN messages m ON m.id=r.target_message_id AND m.agent=?1 AND m.role='user'
            LEFT JOIN inbox_entries e ON e.message_id=m.id
            WHERE coalesce(e.revision,0)=r.target_revision").map_err(err)?;
        let rows=stmt.query_map(params![chat,json(&targets)?],|r|Ok(((r.get(0)?,r.get(1)?),r.get(2)?))).map_err(err)?;
        rows.collect::<rusqlite::Result<HashMap<_,_>>>().map_err(err)
    }

    /// Local-only literal search over messages and recorded tool input/output.
    /// SQLite lower() is ASCII-insensitive; non-ASCII text is matched literally.
    #[cfg(test)]
    pub(crate) fn search_history(&self,agent:&str,query:&str,before:Option<i64>)->Result<(Vec<HistoryMatch>,bool)> {
        search_history_on(&self.0.lock().unwrap(),agent,query,before)
    }
}

pub(super) fn validate_search(query:&str)->Result<&str> {
    let query=query.trim();
    if query.is_empty() || query.chars().count()>256 {return Err("Enter a search phrase of 1–256 characters".into());}
    Ok(query)
}

// One definition of the exact searchable document and verifier. Indexes are
// derived negative filters only; they never replace this expression or instr().
macro_rules! search_body { () => { "CASE WHEN role='tool' AND json_valid(text) THEN coalesce(json_extract(text,'$.operation.command'),CASE json_extract(text,'$.operation.kind') WHEN 'git_status' THEN 'git status --short' WHEN 'git_fetch_origin' THEN 'git fetch --no-recurse-submodules origin' WHEN 'delete_file' THEN 'Remove file' ELSE json_extract(text,'$.operation.kind') END,'')||char(10)||coalesce(json_extract(text,'$.operation.path'),'')||char(10)||coalesce(json_extract(text,'$.operation.files'),'')||char(10)||coalesce(json_extract(text,'$.root'),'')||char(10)||coalesce(json_extract(text,'$.stdout'),'')||char(10)||coalesce(json_extract(text,'$.stderr'),'') ELSE text END" }; }
macro_rules! search_tail { () => { "), matches AS (SELECT id,role,body,instr(lower(body),lower(?2)) AS position FROM searchable) SELECT id,role,CASE WHEN position>49 THEN '…' ELSE '' END||substr(body,max(1,position-48),192)||CASE WHEN length(body)>max(1,position-48)+191 THEN '…' ELSE '' END FROM matches WHERE position>0 ORDER BY id DESC LIMIT ?4" }; }
const SEARCH_SQL:&str=concat!("WITH searchable AS (SELECT id,role,",search_body!()," AS body FROM messages WHERE agent=?1 AND id<?3",search_tail!());
const CANDIDATE_SQL:&str=concat!("WITH searchable AS (SELECT messages.id AS id,role,",search_body!()," AS body FROM json_each(?5) AS candidate CROSS JOIN messages ON messages.id=candidate.value WHERE agent=?1 AND messages.id<?3",search_tail!());
pub(super) const SEARCH_INDEX_BUILD:&str=concat!("SELECT id,CAST(lower(",search_body!(),") AS BLOB) FROM messages WHERE agent=?1 ORDER BY id");
pub(super) const SEARCH_INDEX_DELTA:&str=concat!("SELECT m.id,CAST(lower(",search_body!(),") AS BLOB) FROM history_changed_rows c JOIN messages m ON m.id=c.message_id WHERE c.agent=?1 AND m.agent=?1 AND c.revision>?2 AND c.revision<=?3 ORDER BY m.id");

pub(super) fn search_history_on(db:&Connection,agent:&str,query:&str,before:Option<i64>)->Result<(Vec<HistoryMatch>,bool)> {
    let query=validate_search(query)?;
    let hits=search_matches_on(db,agent,query,before.unwrap_or(i64::MAX),SEARCH_PAGE_SIZE+1,None)?;
    Ok(search_page(hits))
}

pub(super) fn search_page(mut hits:Vec<HistoryMatch>)->(Vec<HistoryMatch>,bool) {
    let more=hits.len()>SEARCH_PAGE_SIZE as usize;
    hits.truncate(SEARCH_PAGE_SIZE as usize);
    (hits,more)
}
pub(super) const SEARCH_LOOKAHEAD:usize=SEARCH_PAGE_SIZE as usize+1;

pub(super) fn search_matches_on(db:&Connection,agent:&str,query:&str,before:i64,limit:i64,candidates:Option<&[i64]>)->Result<Vec<HistoryMatch>> {
    let mut q=db.prepare(if candidates.is_some(){CANDIDATE_SQL}else{SEARCH_SQL}).map_err(err)?;
    let decode=|r:&rusqlite::Row<'_>|{
        let excerpt:String=r.get(2)?;
        Ok(HistoryMatch{id:r.get(0)?,role:r.get(1)?,excerpt:excerpt.replace(['\n','\r','\t']," ")})
    };
    let hits=if let Some(ids)=candidates {
        let ids=serde_json::to_string(ids).map_err(|e|e.to_string())?;
        q.query_map(params![agent,query,before,limit,ids],decode).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>()
    } else {
        q.query_map(params![agent,query,before,limit],decode).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>()
    };
    hits.map_err(err)
}

#[cfg(test)]
mod tests {
    #[cfg(feature="rune-native-history")]
    #[test]
    fn history_selection_witness_rejects_mutated_deleted_and_recreated_source() {
        let s=Store::open(Path::new(":memory:")).unwrap();let a=s.connect("a","A",None).unwrap();
        let mid=s.send_agent("a",&a.session_token,"immutable text","witness-original").unwrap();
        let mut p=HistoryProjection::default();p.refresh(&s,"a",HistoryRequest::Latest,&[],None).unwrap();
        let w=p.selection_witness(mid).unwrap();assert!(w.unchanged(&s).unwrap());
        s.send_agent("a",&a.session_token,"different text","witness-next").unwrap();assert!(w.unchanged(&s).unwrap());
        s.fixture_mutate_history_message(mid,false);assert!(!w.unchanged(&s).unwrap());
        p.refresh(&s,"a",HistoryRequest::Latest,&[],None).unwrap();let w=p.selection_witness(mid).unwrap();assert!(w.unchanged(&s).unwrap());
        s.fixture_mutate_history_message(mid,true);assert!(!w.unchanged(&s).unwrap());
        s.delete_chat("a").unwrap();s.connect("a","A again",None).unwrap();assert!(!w.unchanged(&s).unwrap());
    }

    use super::*;
    use crate::local_tool::{Call,Operation};
    fn add(db:&Connection,agent:&str,role:&str,text:&str,key:usize)->i64 {
        db.execute("INSERT INTO messages(agent,role,text,request_id) VALUES(?1,?2,?3,?4)",params![agent,role,text,key.to_string()]).unwrap();
        db.last_insert_rowid()
    }
    fn tool_text(n:usize)->String {serde_json::to_string(&Call{operation:Operation::GitStatus,root:"/fixture".into(),status:"succeeded".into(),expires_at:0,stdout:format!("output search-match-{n:04}"),stderr:"test diagnostic".into(),exit_code:Some(0),elapsed_ms:Some(2),output:None,cancel_requested:false, trace:None,diagnostics:vec![]}).unwrap()}
    #[test]
    fn pages_cover_history_without_splitting_tools_or_crossing_chats() {
        let s=Store::open(Path::new(":memory:")).unwrap();s.connect("a","A",None).unwrap();s.connect("b","B",None).unwrap();
        let mut expected=Vec::new();let mut group=Vec::new();
        {let db=s.0.lock().unwrap();for i in 0..1400 {let role=if (180..700).contains(&i){"tool"}else{"agent"};let text=if role=="tool"{tool_text(i)}else{format!("message {i}")};let mid=add(&db,"a",role,&text,i);expected.push(mid);if role=="tool"{group.push(mid);}if i%17==0{add(&db,"b","agent","other",i);}}}
        let mut request=HistoryRequest::Latest;let mut pages=Vec::new();let mut found_group=false;
        loop {let (rows,p)=s.history_page("a",request,&[]).unwrap();assert!(!rows.is_empty());let ids=rows.iter().map(|m|m.id).collect::<Vec<_>>();if ids.contains(&group[0]){assert!(group.iter().all(|mid|ids.contains(mid)));found_group=true;}for r in rows.iter().filter(|r|r.role=="tool"){let c:Call=serde_json::from_str(&r.text).unwrap();assert!(c.stdout.is_empty()&&c.stderr.is_empty());}pages.push(ids);if !p.has_older{break;}request=HistoryRequest::Before(p.first);}
        assert!(found_group);assert_eq!(pages.into_iter().rev().flatten().collect::<Vec<_>>(),expected);
        let (first,p)=s.history_page("a",HistoryRequest::Around(expected[0]),&[]).unwrap();assert_eq!(first[0].id,expected[0]);
        let mut all=first.iter().map(|m|m.id).collect::<Vec<_>>();let mut p=p;while p.has_newer{let (rows,next)=s.history_page("a",HistoryRequest::After(p.last),&[]).unwrap();all.extend(rows.iter().map(|m|m.id));p=next;}assert_eq!(all,expected);
        let (rows,p)=s.history_page("a",HistoryRequest::Around(group[200]),&[group[200]]).unwrap();assert_eq!(rows.iter().filter(|m|m.role=="tool").count(),520);assert!(rows.iter().find(|m|m.id==group[200]).unwrap().text.contains("search-match-0380"));assert_eq!(s.history_page("a",HistoryRequest::Fixed{first:p.first,last:p.last},&[]).unwrap().1,p);
        assert!(s.history_page("b",HistoryRequest::Around(group[0]),&[]).is_err());
    }
    #[test]
    fn compact_tool_runs_do_not_consume_conversation_page_capacity() {
        let s=Store::open(Path::new(":memory:")).unwrap();s.connect("a","A",None).unwrap();
        {let db=s.0.lock().unwrap();for i in 0..1425 {let role=if [0,521,822,1123,1424].contains(&i){"agent"}else{"tool"};let text=if role=="tool"{tool_text(i)}else{format!("checkpoint {i}")};add(&db,"a",role,&text,i);}}
        let (rows,b)=s.history_page("a",HistoryRequest::Latest,&[]).unwrap();assert_eq!(rows.len(),1425);assert!(!b.has_older&&!b.has_newer);assert_eq!(crate::tool_timeline::group(&rows).len(),9);
    }
    #[test]
    fn literal_search_includes_hidden_tool_output_and_paginates() {
        let s=Store::open(Path::new(":memory:")).unwrap();s.connect("a","A",None).unwrap();s.connect("b","B",None).unwrap();
        {let db=s.0.lock().unwrap();for i in 0..15{add(&db,"a","tool",&tool_text(i),i);}add(&db,"a","agent","100%_literal русский",16);add(&db,"b","agent","search-match other",17);}
        let mut cursor=None;let mut ids=Vec::new();loop{let (hits,more)=s.search_history("a","SEARCH-MATCH",cursor).unwrap();assert!(hits.iter().all(|h|h.role=="tool"&&h.excerpt.contains("search-match")));ids.extend(hits.iter().map(|h|h.id));if !more{break;}cursor=hits.last().map(|h|h.id);}
        assert_eq!(ids.len(),15);assert_eq!(s.search_history("a","git status",None).unwrap().0.len(),6);assert!(ids.windows(2).all(|x|x[0]>x[1]));assert_eq!(s.search_history("a","%_literal",None).unwrap().0.len(),1);assert_eq!(s.search_history("a","русский",None).unwrap().0.len(),1);assert!(s.search_history("a"," ",None).is_err());
    }
    #[test]
    fn archived_page_does_not_shift_when_new_messages_arrive() {
        let s=Store::open(Path::new(":memory:")).unwrap();let a=s.connect("a","A",None).unwrap();
        let mid=s.send_agent("a",&a.session_token,"first","1").unwrap();let (_,p)=s.history_page("a",HistoryRequest::Around(mid),&[]).unwrap();assert!(!p.has_newer);
        let next=s.send_agent("a",&a.session_token,"second","2").unwrap();let (rows,b)=s.history_page("a",HistoryRequest::Fixed{first:p.first,last:p.last},&[]).unwrap();assert_eq!(rows.len(),1);assert!(b.has_newer);assert_eq!(s.history_page("a",HistoryRequest::After(b.last),&[]).unwrap().0[0].id,next);
    }
    fn assert_full(s:&Store,p:&HistoryProjection,agent:&str,request:HistoryRequest,details:&[i64]) {
        let (rows,bounds)=s.history_page(agent,request,details).unwrap();
        assert_eq!(p.bounds,bounds);
        assert_eq!(p.rows,rows);
    }
    fn assert_loaded(change:HistoryChange,count:usize) {
        match change { HistoryChange::Delta{loaded,..}=>assert_eq!(loaded,count),x=>panic!("expected delta, got {x:?}") }
    }
    #[test]
    fn guarded_window_slides_match_independent_logical_span_oracle() {
        let s=Store::open(Path::new(":memory:")).unwrap();
        s.connect("a","A",None).unwrap();s.connect("b","B",None).unwrap();
        let mut records=Vec::new();let mut ordinary=Vec::new();let mut logical=Vec::new();
        {
            let db=s.0.lock().unwrap();let tx=db.unchecked_transaction().unwrap();
            let mut n=0;
            for i in 0..181 {
                if i>0 {
                    let index=records.len();
                    let mid=add(&tx,"a","agent",&format!("message {i}"),i);
                    ordinary.push(index);logical.push((index,index));records.push(mid);
                }
                let tools=match i{0=>9,31|63=>520,32|64|180=>17,_=>i%4};
                if tools>0 {
                    let start=records.len();
                    for _ in 0..tools {records.push(add(&tx,"a","tool",&tool_text(n),n));n+=1;}
                    logical.push((start,records.len()-1));
                }
                add(&tx,"b","agent","foreign",i);
            }
            tx.commit().unwrap();
        }
        let expected_window=|anchor:usize|{
            let split=ordinary.partition_point(|j|*j<=anchor);
            let first=if split<=32{0}else{ordinary[split-32]};
            let end=ordinary.get(split+32).copied().unwrap_or(records.len());
            (first,end-1)
        };
        let mut p=HistoryProjection::default();let mut rng=0x5da14c8d_u64;
        let mut next=||{rng^=rng<<13;rng^=rng>>7;rng^=rng<<17;rng as usize};
        let(mut admitted,mut rejected,mut older,mut newer)=(0,0,0,0);
        for step in 0..1024 {
            if step%19==0 {
                let anchor=records[next()%records.len()];
                p.refresh(&s,"a",HistoryRequest::Window(anchor),&[],None).unwrap();
            }
            let source=p.bounds;
            let first=records.binary_search(&source.first).unwrap();
            let last=records.binary_search(&source.last).unwrap();
            let lo=logical.partition_point(|(_,end)|*end<first);
            let hi=logical.partition_point(|(start,_)|*start<=last);
            let edge=if next()%2==0{HistoryEdge::Older}else{HistoryEdge::Newer};
            let span=match step%5 {
                0=>(lo,hi-1), // deliberately oversized visible range
                1|2=>match edge{HistoryEdge::Older=>(lo,(lo+next()%6).min(hi-1)),HistoryEdge::Newer=>((hi-1).saturating_sub(next()%6).max(lo),hi-1)},
                _=>{let a=lo+next()%(hi-lo);let b=lo+next()%(hi-lo);(a.min(b),a.max(b))},
            };
            let (f,l)=(logical[span.0].0,logical[span.1].1);
            let slide=HistorySlide{source,first_visible:records[f],last_visible:records[l],edge};
            let (cf,cl)=expected_window(match edge{HistoryEdge::Older=>f,HistoryEdge::Newer=>l});
            let allow=cf<=f&&l<=cl&&match edge{HistoryEdge::Older=>first>0&&cf<first,HistoryEdge::Newer=>last+1<records.len()&&cl>last};
            let before=p.rows.iter().map(|m|(m.id,m.text.as_ptr())).collect::<Vec<_>>();
            let mut groups=crate::tool_timeline::group(&p.rows);
            let change=p.slide_window(&s,"a",slide,&[]).unwrap();
            assert_eq!(change.changed(),allow,"step {step}: {slide:?}, candidate {cf}..{cl}");
            if allow {
                admitted+=1;match edge{HistoryEdge::Older=>older+=1,HistoryEdge::Newer=>newer+=1};
                let HistoryChange::Rebased{modified,..}=change else{panic!("guarded move must rebase")};
                crate::tool_timeline::rebase_group(&mut groups,&p.rows,&modified);
                assert_eq!(format!("{groups:?}"),format!("{:?}",crate::tool_timeline::group(&p.rows)));
                assert_eq!(p.rows.iter().map(|m|m.id).collect::<Vec<_>>(),records[cf..=cl]);
                assert_eq!(p.bounds,HistoryBounds{first:records[cf],last:records[cl],has_older:cf>0,has_newer:cl+1<records.len()});
                for (id,ptr) in &before {
                    if let Ok(i)=p.rows.binary_search_by_key(id,|m|m.id){assert_eq!(p.rows[i].text.as_ptr(),*ptr);}
                }
                assert!(matches!(p.slide_window(&s,"a",slide,&[]).unwrap(),HistoryChange::Unchanged));
            }else{
                rejected+=1;assert_eq!(p.bounds,source);
                assert_eq!(p.rows.iter().map(|m|(m.id,m.text.as_ptr())).collect::<Vec<_>>(),before);
            }
            assert_eq!(p.unread,180);
        }
        assert!(older>100&&newer>100&&rejected>100,"coverage {older}/{newer}/{rejected}");
        assert_eq!(s.agents().unwrap().iter().find(|a|a.id=="a").unwrap().unread,180);
        eprintln!("guarded slides: {admitted} admitted ({older} older/{newer} newer), {rejected} rejected, 1024 oracle transitions");
    }

    #[test]
    fn guarded_slide_rejects_partial_groups_stale_scope_and_structural_changes() {
        let s=Store::open(Path::new(":memory:")).unwrap();s.connect("a","A",None).unwrap();s.connect("b","B",None).unwrap();
        let mut ids=Vec::new();let mut tools=Vec::new();let mut hole=0;
        {let db=s.0.lock().unwrap();for i in 0..120 {
            ids.push(add(&db,"a","agent","body",i));
            if i==40 {for n in 0..520{tools.push(add(&db,"a","tool",&tool_text(n),n));}}
            if i==60 {hole=add(&db,"b","agent","gap",i);}
        }}
        let mut p=HistoryProjection::default();p.refresh(&s,"a",HistoryRequest::Window(ids[60]),&[],None).unwrap();
        let slide=HistorySlide{source:p.bounds,first_visible:ids[35],last_visible:ids[60],edge:HistoryEdge::Older};
        let before=p.rows.clone();let ptr=p.rows[0].text.as_ptr();
        let unchanged=|p:&HistoryProjection|{assert_eq!(p.bounds,slide.source);assert_eq!(p.rows,before);assert_eq!(p.rows[0].text.as_ptr(),ptr);assert_eq!(p.unread,120);};
        for bad in [
            HistorySlide{first_visible:tools[1],last_visible:tools[519],..slide},
            HistorySlide{first_visible:tools[0],last_visible:tools[518],..slide},
            HistorySlide{first_visible:ids[61],..slide},
            HistorySlide{first_visible:hole,..slide},
            HistorySlide{source:HistoryBounds{first:1,..slide.source},..slide},
            HistorySlide{first_visible:ids[60],last_visible:ids[60],..slide},
        ] {assert!(matches!(p.slide_window(&s,"a",bad,&[]).unwrap(),HistoryChange::Unchanged));unchanged(&p);}
        assert!(matches!(p.slide_window(&s,"b",slide,&[]).unwrap(),HistoryChange::Unchanged));unchanged(&p);
        // A bad new edge decode cannot adopt a candidate or change the old cursor.
        {let db=s.0.lock().unwrap();db.execute("INSERT INTO message_composer(message_id,attachments) VALUES(?1,'bad json')",[ids[4]]).unwrap();}
        assert!(p.slide_window(&s,"a",slide,&[]).is_err());unchanged(&p);
        {let db=s.0.lock().unwrap();db.execute("DELETE FROM message_composer WHERE message_id=?1",[ids[4]]).unwrap();
            db.execute("DELETE FROM messages WHERE id=?1",[hole]).unwrap();
            db.execute("INSERT INTO messages(id,agent,role,text,request_id) VALUES(?1,'a','tool',?2,'middle')",params![hole,tool_text(777)]).unwrap();}
        assert!(matches!(p.slide_window(&s,"a",slide,&[]).unwrap(),HistoryChange::Unchanged));unchanged(&p);
        // Normal refresh is still allowed to perform the authoritative rebuild.
        let fixed=HistoryRequest::Fixed{first:p.bounds.first,last:p.bounds.last};
        assert!(matches!(p.refresh(&s,"a",fixed,&[],None).unwrap(),HistoryChange::Replaced));
        assert_full(&s,&p,"a",fixed,&[]);
        let old=p.rows.clone();let source=p.bounds;
        {let db=s.0.lock().unwrap();db.execute("DELETE FROM messages WHERE id=?1",[ids[45]]).unwrap();}
        assert!(matches!(p.slide_window(&s,"a",HistorySlide{source,..slide},&[]).unwrap(),HistoryChange::Unchanged));
        assert_eq!(p.rows,old);assert_eq!(p.bounds,source);
        s.delete_chat("a").unwrap();s.connect("a","A",None).unwrap();
        assert!(matches!(p.slide_window(&s,"a",HistorySlide{source,..slide},&[]).unwrap(),HistoryChange::Unchanged));
        assert_eq!(p.rows,old);assert_eq!(p.bounds,source);
    }

    #[test]
    fn guarded_slide_preserves_leading_group_identity_and_live_unread() {
        let s=Store::open(Path::new(":memory:")).unwrap();s.connect("a","A",None).unwrap();s.connect("b","B",None).unwrap();
        let mut ids=Vec::new();let mut tools=Vec::new();let hole;
        {let db=s.0.lock().unwrap();hole=add(&db,"b","agent","gap",0);
            for n in 0..5000 {tools.push(add(&db,"a","tool",&tool_text(n),n));}
            for i in 0..100 {ids.push(add(&db,"a","agent","body",i));}}
        let mut p=HistoryProjection::default();p.refresh(&s,"a",HistoryRequest::Window(ids[0]),&[],None).unwrap();
        let slide=HistorySlide{source:p.bounds,first_visible:tools[0],last_visible:ids[8],edge:HistoryEdge::Newer};
        let before=p.rows.iter().map(|m|(m.id,m.text.as_ptr())).collect::<Vec<_>>();
        {let db=s.0.lock().unwrap();db.execute("DELETE FROM messages WHERE id=?1",[hole]).unwrap();
            db.execute("INSERT INTO messages(id,agent,role,text,request_id) VALUES(?1,'a','tool',?2,'leading')",params![hole,tool_text(9999)]).unwrap();}
        assert!(matches!(p.slide_window(&s,"a",slide,&[]).unwrap(),HistoryChange::Unchanged));
        assert_eq!(p.rows.iter().map(|m|(m.id,m.text.as_ptr())).collect::<Vec<_>>(),before);
        assert_eq!(p.bounds,slide.source);
        p.refresh(&s,"a",HistoryRequest::Latest,&[],None).unwrap();
        let slide=HistorySlide{source:p.bounds,first_visible:ids[68],last_visible:ids[72],edge:HistoryEdge::Older};
        {let db=s.0.lock().unwrap();add(&db,"a","agent","arrived after observation",100);}
        assert!(matches!(p.slide_window(&s,"a",slide,&[]).unwrap(),HistoryChange::Rebased{..}));
        assert_full(&s,&p,"a",slide.request(),&[]);
        assert_eq!(p.unread,101);assert!(p.rows.iter().all(|m|!m.read));
        let fixed=HistoryRequest::Fixed{first:p.bounds.first,last:p.bounds.last};
        assert!(matches!(p.refresh(&s,"a",fixed,&[],Some(ids[72])).unwrap(),HistoryChange::Unchanged));
        assert_eq!(p.unread,101);
    }

    #[test]
    fn guarded_slide_can_adopt_a_visible_tool_run_suffix() {
        let s=Store::open(Path::new(":memory:")).unwrap();s.connect("a","A",None).unwrap();s.connect("b","B",None).unwrap();
        let mut ids=Vec::new();let mut tools=Vec::new();let mut hole=0;
        {let db=s.0.lock().unwrap();for i in 0..120 {
            ids.push(add(&db,"a","agent","body",i));
            if i==63 {
                for n in 0..520 {tools.push(add(&db,"a","tool",&tool_text(n),n));}
                hole=add(&db,"b","agent","gap",i);
            }
        }}
        let mut p=HistoryProjection::default();p.refresh(&s,"a",HistoryRequest::Window(ids[31]),&[],None).unwrap();
        assert_eq!(p.bounds.last,tools[519]);
        let slide=HistorySlide{source:p.bounds,first_visible:tools[0],last_visible:tools[519],edge:HistoryEdge::Newer};
        let mut groups=crate::tool_timeline::group(&p.rows);
        let old_group=crate::tool_timeline::find_group(&groups,&p.rows,tools[0]).unwrap();
        assert_eq!(old_group.calls.len(),520);
        {let db=s.0.lock().unwrap();db.execute("DELETE FROM messages WHERE id=?1",[hole]).unwrap();
            db.execute("INSERT INTO messages(id,agent,role,text,request_id) VALUES(?1,'a','tool',?2,'suffix')",params![hole,tool_text(777)]).unwrap();}
        let HistoryChange::Rebased{modified,..}=p.slide_window(&s,"a",slide,&[]).unwrap() else{panic!("suffix must preserve the visible group")};
        crate::tool_timeline::rebase_group(&mut groups,&p.rows,&modified);
        let g=crate::tool_timeline::find_group(&groups,&p.rows,tools[0]).unwrap();
        assert_eq!(g.calls.len(),521);assert_eq!(g.calls.last().unwrap().id,hole);
        assert_eq!(format!("{groups:?}"),format!("{:?}",crate::tool_timeline::group(&p.rows)));
        assert_full(&s,&p,"a",slide.request(),&[]);assert_eq!(p.unread,120);
    }

    #[test]
    fn anchored_window_matches_independent_group_aware_selection() {
        let s=Store::open(Path::new(":memory:")).unwrap();s.connect("a","A",None).unwrap();s.connect("b","B",None).unwrap();
        let mut records=Vec::new();let mut foreign=0;
        {
            let db=s.0.lock().unwrap();let mut n=0;
            for i in 0..181 {
                if i>0 {let mid=add(&db,"a","agent",&format!("message {i}"),i);records.push((mid,false));}
                let tools=match i{0=>11,31|63=>520,32|64|180=>17,_=>i%4};
                for _ in 0..tools {let mid=add(&db,"a","tool",&tool_text(n),n);records.push((mid,true));n+=1;}
                foreign=add(&db,"b","agent","foreign",i);
            }
        }
        let ordinary=records.iter().enumerate().filter_map(|(i,(_,tool))|(!tool).then_some(i)).collect::<Vec<_>>();
        for (i,(anchor,_)) in records.iter().enumerate() {
            let split=ordinary.partition_point(|j|*j<=i);
            let first=if split<=32{0}else{ordinary[split-32]};
            let last=ordinary.get(split+32).copied().unwrap_or(records.len());
            let expected=&records[first..last];
            let req=HistoryRequest::Window(*anchor);
            let (rows,b)=s.history_page("a",req,&[]).unwrap();
            assert_eq!(rows.iter().map(|m|m.id).collect::<Vec<_>>(),expected.iter().map(|r|r.0).collect::<Vec<_>>(),"anchor {anchor}");
            assert!(rows.iter().filter(|m|m.role!="tool").count()<=64);
            assert_eq!(b,HistoryBounds{first:expected.first().unwrap().0,last:expected.last().unwrap().0,has_older:first>0,has_newer:last<records.len()});
        }
        assert!(s.history_page("a",HistoryRequest::Window(foreign),&[]).is_err());
        assert!(s.history_page("a",HistoryRequest::Window(i64::MAX),&[]).is_err());
    }

    #[test]
    fn overlapping_windows_retain_owned_payloads_and_refresh_dependencies() {
        let s=Store::open(Path::new(":memory:")).unwrap();let a=s.connect("a","A",None).unwrap();
        let mut ids=Vec::new();let mut tools=Vec::new();
        {let db=s.0.lock().unwrap();for i in 0..150 {ids.push(add(&db,"a","agent",&format!("body {i}"),i));tools.push(add(&db,"a","tool",&tool_text(i),i));}}
        let mut p=HistoryProjection::default();let req=HistoryRequest::Window(ids[60]);
        p.refresh(&s,"a",req,&[tools[70]],None).unwrap();assert_full(&s,&p,"a",req,&[tools[70]]);
        let old=p.rows.iter().map(|m|(m.id,m.text.as_ptr())).collect::<std::collections::BTreeMap<_,_>>();
        let changed=ids[72];let timed=ids[73];
        {let db=s.0.lock().unwrap();db.execute("UPDATE messages SET text='changed payload' WHERE id=?1",[changed]).unwrap();db.execute("UPDATE message_times SET sent_at=123456 WHERE message_id=?1",[timed]).unwrap();}
        let req=HistoryRequest::Window(ids[76]);
        assert!(matches!(p.refresh(&s,"a",req,&[tools[71]],Some(ids[60])).unwrap(),HistoryChange::Rebased{loaded:36,retained:92,..}));
        assert_full(&s,&p,"a",req,&[tools[71]]);
        let retained=p.rows.iter().filter(|m|old.get(&m.id).is_some_and(|ptr|*ptr==m.text.as_ptr())).count();
        assert_eq!(retained,96-4); // 48 ordinary + 48 tools; four touched rows.
        assert_eq!(p.unread,150);assert!(p.rows.iter().all(|m|!m.read));
        assert_eq!(p.rows.iter().find(|m|m.id==changed).unwrap().text,"changed payload");
        assert!(p.rows.iter().find(|m|m.id==tools[70]).unwrap().text.contains("\"stdout\":\"\""));
        assert!(p.rows.iter().find(|m|m.id==tools[71]).unwrap().text.contains("search-match-0071"));
        let old=p.rows.iter().map(|m|(m.id,m.text.as_ptr())).collect::<std::collections::BTreeMap<_,_>>();
        let req=HistoryRequest::Window(ids[60]);
        p.refresh(&s,"a",req,&[tools[71]],None).unwrap();assert_full(&s,&p,"a",req,&[tools[71]]);
        assert_eq!(p.rows.iter().filter(|m|old.get(&m.id).is_some_and(|ptr|*ptr==m.text.as_ptr())).count(),96);
        let fixed=HistoryRequest::Fixed{first:p.bounds.first,last:p.bounds.last};
        assert!(matches!(p.refresh(&s,"a",fixed,&[tools[71]],None).unwrap(),HistoryChange::Unchanged));
        s.send_agent("a",&a.session_token,"arrival","new").unwrap();
        p.refresh(&s,"a",fixed,&[tools[71]],None).unwrap();assert_full(&s,&p,"a",fixed,&[tools[71]]);
        assert_eq!(p.unread,151);
    }

    #[test]
    fn overlapping_live_shift_rolls_back_receipt_and_keeps_old_projection_on_decode_failure() {
        let s=Store::open(Path::new(":memory:")).unwrap();let a=s.connect("a","A",None).unwrap();let req=HistoryRequest::Latest;
        let mut ids=Vec::new();for i in 0..32 {ids.push(s.send_agent("a",&a.session_token,"incoming",&format!("{i}")).unwrap());}
        let mut p=HistoryProjection::default();p.refresh(&s,"a",req,&[],None).unwrap();
        let before=p.rows.clone();let bounds=p.bounds;
        let next=s.send_agent("a",&a.session_token,"new incoming","33").unwrap();
        {let db=s.0.lock().unwrap();db.execute("INSERT INTO message_composer(message_id,attachments) VALUES(?1,'bad json')",[next]).unwrap();}
        assert!(p.refresh(&s,"a",req,&[],Some(ids[30])).is_err());assert_eq!(p.rows,before);assert_eq!(p.bounds,bounds);assert_eq!(p.unread,32);assert_eq!(s.agents().unwrap()[0].unread,33);
        {let db=s.0.lock().unwrap();db.execute("DELETE FROM message_composer WHERE message_id=?1",[next]).unwrap();}
        p.refresh(&s,"a",req,&[],Some(ids[30])).unwrap();assert_full(&s,&p,"a",req,&[]);
        assert_eq!(p.rows[0].id,ids[1]);assert_eq!(p.unread,2);assert!(!p.rows.last().unwrap().read);
    }

    #[test]
    fn overlap_rebase_matches_full_projection_across_mixed_navigation() {
        for seed in [11_u64,37,0x7f1251,0x9a12c3] {
            let s=Store::open(Path::new(":memory:")).unwrap();let names=["a","b"];for name in names{s.connect(name,name,None).unwrap();}
            let mut ids=[Vec::new(),Vec::new()];let mut serial=0;
            let mut p=HistoryProjection::default();let mut rng=seed;
            let mut groups=Vec::new();
            let mut next=||{rng^=rng<<13;rng^=rng>>7;rng^=rng<<17;rng};
            for step in 0..512 {
                let which=(next()%2) as usize;
                if next()%71==0 {s.delete_chat(names[which]).unwrap();s.connect(names[which],names[which],None).unwrap();ids[which].clear();}
                {
                    let db=s.0.lock().unwrap();
                    for _ in 0..1+next()%6 {
                        let role=if next()%3==0{"tool"}else{"agent"};let text=if role=="tool"{tool_text(serial)}else{format!("agent {serial}")};
                        ids[which].push(add(&db,names[which],role,&text,serial));serial+=1;
                    }
                    if ids[which].len()>10&&next()%5==0 {
                        let n=next() as usize%ids[which].len();let mid=ids[which][n];
                        db.execute("UPDATE messages SET text='mutated' WHERE id=?1 AND role='agent'",[mid]).unwrap();
                    }
                    if ids[which].len()>10&&next()%17==0 {
                        let n=next() as usize%ids[which].len();let mid=ids[which].remove(n);db.execute("DELETE FROM messages WHERE id=?1",[mid]).unwrap();
                    }
                }
                let who=if !ids[1-which].is_empty()&&next()%4==0{1-which}else{which};
                let id=ids[who][next() as usize%ids[who].len()];
                let req=match next()%5{0=>HistoryRequest::Latest,1=>HistoryRequest::Around(id),_=>HistoryRequest::Window(id)};
                let details=[id,ids[who][next() as usize%ids[who].len()]];
                let change=p.refresh(&s,names[who],req,&details,None).unwrap();assert_full(&s,&p,names[who],req,&details);
                match change {
                    HistoryChange::Unchanged=>{},
                    HistoryChange::Replaced=>groups=crate::tool_timeline::group(&p.rows),
                    HistoryChange::Rebased{modified,..}=>crate::tool_timeline::rebase_group(&mut groups,&p.rows,&modified),
                    HistoryChange::Delta{previous_len,modified,..}=>crate::tool_timeline::update_group(&mut groups,&p.rows,previous_len,&modified),
                }
                assert_eq!(format!("{groups:?}"),format!("{:?}",crate::tool_timeline::group(&p.rows)),"group parity seed {seed} step {step}");
                assert_eq!(p.unread,s.agents().unwrap().iter().find(|a|a.id==names[who]).unwrap().unread,"seed {seed} step {step}");
            }
        }
    }

    #[test]
    fn overlap_detects_middle_insert_even_without_reset_revision() {
        let s=Store::open(Path::new(":memory:")).unwrap();s.connect("a","A",None).unwrap();s.connect("b","B",None).unwrap();
        let mut ids=Vec::new();let mut hole=0;
        {let db=s.0.lock().unwrap();for i in 0..80 {ids.push(add(&db,"a","agent","body",i));if i==36{hole=add(&db,"b","agent","foreign",i);}}}
        let mut p=HistoryProjection::default();p.refresh(&s,"a",HistoryRequest::Window(ids[35]),&[],None).unwrap();
        {let db=s.0.lock().unwrap();db.execute("DELETE FROM messages WHERE id=?1",[hole]).unwrap();db.execute("INSERT INTO messages(id,agent,role,text,request_id) VALUES(?1,'a','tool',?2,'middle')",params![hole,tool_text(123)]).unwrap();}
        let req=HistoryRequest::Window(ids[36]);
        assert!(matches!(p.refresh(&s,"a",req,&[],None).unwrap(),HistoryChange::Replaced));assert_full(&s,&p,"a",req,&[]);
        assert!(p.rows.iter().any(|m|m.id==hole&&m.role=="tool"));
    }

    #[test]
    #[ignore = "explicit synthetic history-window profile"]
    fn profile_overlapping_history_windows() {
        use std::{hint::black_box,time::Instant};
        for count in [100,1000,5000] {
            let s=Store::open(Path::new(":memory:")).unwrap();s.connect("a","A",None).unwrap();
            let mut ids=Vec::new();let mut key=0;
            {let db=s.0.lock().unwrap();let tx=db.unchecked_transaction().unwrap();
                for i in 0..180 {
                    ids.push(add(&tx,"a","agent",&format!("{i}: {}","x".repeat(2048)),i));
                    let calls=if i==64{count}else{3};
                    for _ in 0..calls {
                        let mut call:Call=from_json(&tool_text(key)).unwrap();call.stdout.push_str(&"y".repeat(8192));
                        add(&tx,"a","tool",&json(&call).unwrap(),key);key+=1;
                    }
                }
                tx.commit().unwrap();
            }
            let mut p=HistoryProjection::default();p.refresh(&s,"a",HistoryRequest::Window(ids[60]),&[],None).unwrap();
            let mut groups=crate::tool_timeline::group(&p.rows);
            let mut full_ms=Vec::new();let mut rebase_ms=Vec::new();let mut last_counts=(0,0,0);
            for step in 0..24 {
                let request=HistoryRequest::Window(ids[if step%2==0{68}else{60}]);
                let full=|| {let start=Instant::now();let(rows,b)=s.history_page("a",request,&[]).unwrap();let groups=crate::tool_timeline::group(&rows);let ms=start.elapsed().as_secs_f64()*1000.;(rows,b,groups,ms)};
                let mut rebase=|| {let start=Instant::now();let HistoryChange::Rebased{modified,loaded,retained}=p.refresh(&s,"a",request,&[],None).unwrap() else{panic!("expected rebase")};crate::tool_timeline::rebase_group(&mut groups,&p.rows,&modified);let ms=start.elapsed().as_secs_f64()*1000.;(loaded,retained,ms)};
                let ((rows,b,reference,full_time),(loaded,retained,rebase_time))=if step%4<2{let a=full();let b=rebase();(a,b)}else{let b=rebase();let a=full();(a,b)};
                assert_eq!(rows,p.rows);assert_eq!(b,p.bounds);assert_eq!(format!("{reference:?}"),format!("{groups:?}"));
                assert_eq!(loaded,32);assert_eq!(retained,p.rows.len()-32);
                black_box(&groups);last_counts=(p.rows.len(),loaded,retained);
                if step>=4{full_ms.push(full_time);rebase_ms.push(rebase_time);}
            }
            full_ms.sort_by(f64::total_cmp);rebase_ms.sort_by(f64::total_cmp);
            let median=|v:&[f64]|(v[9]+v[10])/2.;
            println!("window_profile central_calls={count} rows={} decoded={} retained={} full_median_ms={:.6} rebase_median_ms={:.6} full_samples_ms={full_ms:?} rebase_samples_ms={rebase_ms:?}",last_counts.0,last_counts.1,last_counts.2,median(&full_ms),median(&rebase_ms));
        }
    }

    #[test]
    fn projection_loads_only_changed_calls_and_updates_group_in_place() {
        let s=Store::open(Path::new(":memory:")).unwrap();let a=s.connect("a","A",None).unwrap();let b=s.connect("b","B",None).unwrap();
        let mut ids=Vec::new();
        s.send_agent("a",&a.session_token,"Build started","start").unwrap();
        {let db=s.0.lock().unwrap();for i in 0..1000{ids.push(add(&db,"a","tool",&tool_text(i),i));}}
        let mut p=HistoryProjection::default();let req=HistoryRequest::Latest;
        assert!(matches!(p.refresh(&s,"a",req,&[],None).unwrap(),HistoryChange::Replaced));
        let mut groups=crate::tool_timeline::group(&p.rows);
        assert!(matches!(p.refresh(&s,"a",req,&[],None).unwrap(),HistoryChange::Unchanged));
        s.send_agent("b",&b.session_token,"Other chat","other").unwrap();
        assert!(matches!(p.refresh(&s,"a",req,&[],None).unwrap(),HistoryChange::Unchanged));
        let mid=ids[500];
        {let db=s.0.lock().unwrap();let mut c:Call=from_json(&tool_text(500)).unwrap();c.status="running".into();db.execute("UPDATE messages SET text=?2 WHERE id=?1",params![mid,json(&c).unwrap()]).unwrap();c.stdout.push_str(&" ".repeat(300));c.stdout.push_str("new live output");db.execute("UPDATE messages SET text=?2 WHERE id=?1",params![mid,json(&c).unwrap()]).unwrap();add(&db,"a","tool",&tool_text(1000),1000);}
        let change=p.refresh(&s,"a",req,&[],None).unwrap();
        match change {HistoryChange::Delta{previous_len,modified,loaded}=>{assert_eq!(loaded,2);assert_eq!(modified,vec![501]);crate::tool_timeline::update_group(&mut groups,&p.rows,previous_len,&modified);},x=>panic!("{x:?}")}
        assert_full(&s,&p,"a",req,&[]);
        assert_eq!(format!("{groups:?}"),format!("{:?}",crate::tool_timeline::group(&p.rows)));
        let crate::tool_timeline::Entry::Tools(g)=&groups[1] else {panic!()};assert_eq!(g.headline().id,mid);assert_eq!(g.running_count(),1);
        let change=p.refresh(&s,"a",req,&[mid],None).unwrap();
        match change {HistoryChange::Delta{previous_len,modified,loaded}=>{assert_eq!(loaded,1);crate::tool_timeline::update_group(&mut groups,&p.rows,previous_len,&modified);},x=>panic!("{x:?}")}
        assert!(p.rows[501].text.contains("new live output"));assert_full(&s,&p,"a",req,&[mid]);
        let change=p.refresh(&s,"a",req,&[],None).unwrap();assert_loaded(change,1);
        let row=serde_json::from_str::<serde_json::Value>(&p.rows[501].text).unwrap();
        assert_eq!(row["stdout"],"");
        assert_eq!(row["_tool_projection"]["has_stdout"],1);
        let head=row["_tool_projection"]["stdout_head"].as_str().unwrap();
        assert!(head.starts_with("output search-match-0500"));
        assert_eq!(head.chars().count(),240);
        assert!(!p.rows[501].text.contains("new live output"));
        assert_full(&s,&p,"a",req,&[]);
    }
    #[test]
    fn stored_tool_previews_are_narrow_and_details_and_copy_preserve_source() {
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        s.connect("a","A",None).unwrap();
        let body=format!("{}\ntested original tail\n","ordinary Cyrillic / русский текст\n".repeat(2300));
        let sample=Call{
            operation:Operation::CodeMode{cell_id:"synthetic".into(),code_bytes:81},
            root:"/fixture".into(),status:"succeeded".into(),expires_at:0,stdout:body.clone(),
            stderr:String::new(),exit_code:None,elapsed_ms:Some(702),output:None,
            cancel_requested:false,trace:None,diagnostics:vec![],
        };
        let raw=json(&sample).unwrap();
        let mut ids=Vec::new();
        {
            let db=s.0.lock().unwrap();
            let tx=db.unchecked_transaction().unwrap();
            ids.extend((0..64).map(|i|add(&tx,"a","tool",&raw,i)));
            add(&tx,"a","tool","formerly malformed tool row",400);
            tx.commit().unwrap();
        }
        let mid=ids[63];
        let (closed,_)=s.history_page("a",HistoryRequest::Latest,&[]).unwrap();
        let (open,_)=s.history_page("a",HistoryRequest::Latest,&[mid]).unwrap();
        let light=closed.iter().map(|m|m.text.len()).sum::<usize>();
        let baseline=64*raw.len();
        assert_eq!(closed.len(),65);
        assert!(light<64*1600 && light*45<baseline,"summary transfer {light}; raw {baseline}");
        assert_eq!(closed.last().unwrap().text,"{}");
        assert_eq!(open.iter().filter(|m|m.text.contains("tested original tail")).count(),1);
        assert_eq!(open.iter().find(|m|m.id==mid).unwrap().text,raw);
        assert_eq!(s.local_copy_tool_result("a",mid).unwrap(),body);
        assert!(s.local_copy_tool_result("foreign",mid).is_err());
        let db=s.0.lock().unwrap();
        assert_eq!(db.query_row("SELECT count(*) FROM history_tool_previews",[],|r|r.get::<_,i64>(0)).unwrap(),65);
        println!("64 large tool calls: raw records {baseline} bytes, closed projection {light} bytes, one open adds {} bytes",open.iter().map(|m|m.text.len()).sum::<usize>()-light);
    }

    #[test]
    fn visible_only_detail_is_dropped_on_settle_even_with_older_view_state() {
        let s=Store::open(Path::new(":memory:")).unwrap();
        s.connect("a","A",None).unwrap();
        let db=s.0.lock().unwrap();
        let mut c:Call=from_json(&tool_text(0)).unwrap();
        c.stdout="recorded line\n".repeat(900);
        c.status="running".into();
        let mid=add(&db,"a","tool",&json(&c).unwrap(),1);
        drop(db);
        let mut p=HistoryProjection::default();
        let select=|expanded|ToolDetails::new(expanded,vec![mid]);
        p.refresh_view(&s,"a",HistoryRequest::Latest,select(Vec::new()),None,LiveWindowPolicy::FollowTail).unwrap();
        assert_eq!(from_json::<Call>(&p.rows[0].text).unwrap().stdout,c.stdout);
        c.status="succeeded".into();
        s.0.lock().unwrap().execute("UPDATE messages SET text=?2 WHERE id=?1",params![mid,json(&c).unwrap()]).unwrap();
        p.refresh_view(&s,"a",HistoryRequest::Latest,select(Vec::new()),None,LiveWindowPolicy::FollowTail).unwrap();
        assert!(from_json::<Call>(&p.rows[0].text).unwrap().stdout.is_empty());
        p.refresh_view(&s,"a",HistoryRequest::Latest,select(vec![mid]),None,LiveWindowPolicy::FollowTail).unwrap();
        assert_eq!(from_json::<Call>(&p.rows[0].text).unwrap().stdout,c.stdout);
    }

    #[test]
    fn projection_receipts_attachments_questions_seen_and_reconnect() {
        let s=Store::open(Path::new(":memory:")).unwrap();let a=s.connect("a","A",None).unwrap();let t=&a.session_token;let req=HistoryRequest::Latest;
        let mut p=HistoryProjection::default();p.refresh(&s,"a",req,&[],None).unwrap();
        let mid=s.send_user_attachments("a","input",&[std::env::temp_dir().join("fixture.zip").to_str().unwrap().into()]).unwrap();
        p.refresh(&s,"a",req,&[],None).unwrap();assert_eq!(p.rows[0].attachments.len(),1);assert!(!p.rows[0].delivered);
        s.inbox_page("a",t,None,32,None,true).unwrap();assert_loaded(p.refresh(&s,"a",req,&[],None).unwrap(),1);assert!(p.rows[0].delivered&&!p.rows[0].read);
        s.ack_inbox("a",t,1).unwrap();assert_loaded(p.refresh(&s,"a",req,&[],None).unwrap(),1);assert!(p.rows[0].read);
        let q=s.ask_question("a",t,"q","Which?",vec!["A".into(),"B".into()]).unwrap();
        let answer=s.answer_question("a",&q.question_id,Some(1),"").unwrap();
        assert_loaded(p.refresh(&s,"a",req,&[],None).unwrap(),1);assert_eq!(p.rows.last().unwrap().question_answer.as_ref().unwrap().option_index,Some(1));
        s.inbox_page("a",t,None,32,None,true).unwrap();p.refresh(&s,"a",req,&[],None).unwrap();
        let report=s.send_agent_kind("a",t,"work","report","intermediate").unwrap();assert_loaded(p.refresh(&s,"a",req,&[],None).unwrap(),1);
        assert_eq!(p.rows.last().unwrap().kind,"intermediate");assert!(!p.rows.last().unwrap().read);
        assert_loaded(p.refresh(&s,"a",req,&[],Some(report)).unwrap(),0);assert!(p.rows.last().unwrap().read);assert!(!p.rows.iter().find(|r|r.id==answer).unwrap().read);
        assert_eq!(s.agents().unwrap()[0].unread,0);assert_full(&s,&p,"a",req,&[]);
        s.connect("a","A",Some(&a.resume_token)).unwrap();assert_loaded(p.refresh(&s,"a",req,&[],None).unwrap(),1);
        assert!(!p.rows.iter().find(|r|r.id==answer).unwrap().delivered);assert!(p.rows.iter().find(|r|r.id==mid).unwrap().read);assert!(p.rows.iter().find(|r|r.id==report).unwrap().read);
        assert_full(&s,&p,"a",req,&[]);
    }
    #[test]
    fn projection_fixed_archive_bounds_and_latest_window_shift() {
        let s=Store::open(Path::new(":memory:")).unwrap();let a=s.connect("a","A",None).unwrap();
        let mut first=0;let mut tail=0;let mut last_agent=0;{let db=s.0.lock().unwrap();for i in 0..35{let mid=add(&db,"a","agent",&format!("msg {i}"),i);if i==0{first=mid;}last_agent=mid;tail=add(&db,"a","tool",&tool_text(i),i);}}
        let mut archive=HistoryProjection::default();let mut live=HistoryProjection::default();
        archive.refresh(&s,"a",HistoryRequest::Around(tail),&[],None).unwrap();
        let fixed=HistoryRequest::Fixed{first:archive.bounds.first,last:archive.bounds.last};
        live.refresh(&s,"a",HistoryRequest::Latest,&[],None).unwrap();
        let initial=live.bounds.first;assert!(initial>first);
        let extra={let db=s.0.lock().unwrap();add(&db,"a","tool",&tool_text(100),100)};
        assert_loaded(archive.refresh(&s,"a",fixed,&[],Some(last_agent)).unwrap(),1);assert_eq!(archive.bounds.last,extra);assert_eq!(s.agents().unwrap()[0].unread,35);
        let fixed=HistoryRequest::Fixed{first:archive.bounds.first,last:archive.bounds.last};
        assert_full(&s,&archive,"a",fixed,&[]);
        assert_loaded(live.refresh(&s,"a",HistoryRequest::Latest,&[],None).unwrap(),1);
        let newest=s.send_agent("a",&a.session_token,"new message","new").unwrap();
        assert_loaded(archive.refresh(&s,"a",fixed,&[],Some(last_agent)).unwrap(),0);assert!(archive.bounds.has_newer);assert_eq!(archive.bounds.last,extra);assert_eq!(s.agents().unwrap()[0].unread,36);
        assert!(matches!(live.refresh(&s,"a",HistoryRequest::Latest,&[],Some(newest)).unwrap(),HistoryChange::Rebased{..}));assert!(live.bounds.first>initial);assert_eq!(s.agents().unwrap()[0].unread,36);
        assert_loaded(live.refresh(&s,"a",HistoryRequest::Latest,&[],Some(newest)).unwrap(),0);assert_eq!(s.agents().unwrap()[0].unread,0);
        assert_loaded(archive.refresh(&s,"a",fixed,&[],None).unwrap(),0);assert_full(&s,&archive,"a",fixed,&[]);
    }
    #[test]
    fn live_window_preserves_prefix_at_capacity_and_resumes_without_new_write() {
        let s=Store::open(Path::new(":memory:")).unwrap();
        let a=s.connect("a","A",None).unwrap();
        let mut ids=Vec::new();
        let send=|i:usize|s.send_agent("a",&a.session_token,&format!("message {i}"),&format!("m-{i}")).unwrap();
        for i in 0..31{ids.push(send(i));}
        let mut p=HistoryProjection::default();let req=HistoryRequest::Latest;
        p.refresh_with_policy(&s,"a",req,&[],None,LiveWindowPolicy::Preserve).unwrap();
        ids.push(send(31));
        assert_loaded(p.refresh_with_policy(&s,"a",req,&[],None,LiveWindowPolicy::Preserve).unwrap(),1);
        assert_eq!(p.rows.iter().map(|m|m.id).collect::<Vec<_>>(),ids);
        let original=p.bounds;
        for i in 32..232{send(i);}
        assert_loaded(p.refresh_with_policy(&s,"a",req,&[],Some(ids[0]),LiveWindowPolicy::Preserve).unwrap(),0);
        assert_eq!(p.rows.iter().map(|m|m.id).collect::<Vec<_>>(),ids);
        assert_eq!((p.bounds.first,p.bounds.last),(original.first,original.last));
        assert!(p.bounds.has_newer);assert_eq!(p.unread,231);
        assert!(matches!(p.refresh_with_policy(&s,"a",req,&[],None,LiveWindowPolicy::Preserve).unwrap(),HistoryChange::Unchanged));
        assert!(matches!(p.refresh_with_policy(&s,"a",req,&[],None,LiveWindowPolicy::FollowTail).unwrap(),HistoryChange::Replaced));
        assert_eq!(p.rows.len(),32);assert!(p.bounds.first>original.last);assert!(!p.bounds.has_newer);
        assert_eq!(p.unread,231);assert_full(&s,&p,"a",req,&[]);
        assert!(matches!(p.refresh(&s,"a",req,&[],None).unwrap(),HistoryChange::Unchanged));
    }

    #[test]
    fn held_live_window_updates_existing_rows_and_never_crosses_reset() {
        let s=Store::open(Path::new(":memory:")).unwrap();let a=s.connect("a","A",None).unwrap();
        let mut ids=Vec::new();
        for i in 0..32{ids.push(s.send_agent("a",&a.session_token,&format!("message {i}"),&format!("m-{i}")).unwrap());}
        let tool={let db=s.0.lock().unwrap();add(&db,"a","tool",&tool_text(1),1)};
        let mut p=HistoryProjection::default();let req=HistoryRequest::Latest;
        p.refresh(&s,"a",req,&[],None).unwrap();
        let tail=s.send_agent("a",&a.session_token,"new tail","tail").unwrap();
        p.refresh_with_policy(&s,"a",req,&[],None,LiveWindowPolicy::Preserve).unwrap();
        assert!(p.bounds.has_newer);assert_eq!(p.bounds.last,tool);
        assert_loaded(p.refresh_with_policy(&s,"a",req,&[tool],Some(ids[31]),LiveWindowPolicy::Preserve).unwrap(),1);
        assert!(p.rows.last().unwrap().text.contains("test diagnostic"));assert_eq!(p.unread,1);
        assert!(!s.message_status("a",&a.session_token,tail).unwrap());
        s.delete_chat("a").unwrap();let a=s.connect("a","A",None).unwrap();
        let replacement=s.send_agent("a",&a.session_token,"replacement","m-0").unwrap();
        assert!(matches!(p.refresh_with_policy(&s,"a",req,&[],Some(ids[31]),LiveWindowPolicy::Preserve).unwrap(),HistoryChange::Replaced));
        assert_eq!(p.rows.len(),1);assert_eq!(p.rows[0].id,replacement);assert_eq!(p.unread,1);
        assert!(!p.bounds.has_newer);
    }

    #[test]
    fn live_window_matches_independent_two_chat_model() {
        for seed in [1_u64, 17, 0x1234_5678, 0xdead_beef] {
            let s=Store::open(Path::new(":memory:")).unwrap();
            let names=["a","b"];
            let mut auth=[s.connect("a","A",None).unwrap(),s.connect("b","B",None).unwrap()];
            let mut ids=[Vec::<i64>::new(),Vec::new()];let mut seen=[0_i64;2];let mut epochs=[0_u32;2];
            let mut previous:Option<(usize,u32,Vec<i64>)>=None;
            let mut p=HistoryProjection::default();let mut state=seed;
            let mut next=||{state^=state<<13;state^=state>>7;state^=state<<17;state};
            for step in 0..1024 {
                let a=(next()&1) as usize;
                if next()%43==0 {
                    s.delete_chat(names[a]).unwrap();auth[a]=s.connect(names[a],names[a],None).unwrap();
                    ids[a].clear();seen[a]=0;epochs[a]+=1;
                }
                let count=match next()%10{0=>35,1=>0,_=>1};
                for n in 0..count {
                    ids[a].push(s.send_agent(names[a],&auth[a].session_token,"message",&format!("{step}-{n}")).unwrap());
                }
                let which=if next()%3==0{1-a}else{a};
                let preserve=next()%4!=0;
                let observed=match next()%4 {
                    0=>None,
                    1=>ids[1-which].last().copied(),
                    2=>ids[which].last().copied(),
                    _=>previous.as_ref().and_then(|(_,_,rows)|(!rows.is_empty()).then(||rows[(next() as usize)%rows.len()])),
                };
                let valid=previous.as_ref().filter(|(who,epoch,_)|*who==which&&*epoch==epochs[which]);
                if let Some(mid)=observed.filter(|mid|valid.is_some_and(|(_,_,old)|old.contains(mid))) {seen[which]=seen[which].max(mid);}
                let mut expected=ids[which][ids[which].len().saturating_sub(32)..].to_vec();
                if preserve {
                    if let Some((_,_,old))=valid {
                        if old.first().zip(expected.first()).is_some_and(|(o,n)|n>o) {expected=old.clone();}
                    }
                }
                p.refresh_with_policy(&s,names[which],HistoryRequest::Latest,&[],observed,if preserve{LiveWindowPolicy::Preserve}else{LiveWindowPolicy::FollowTail}).unwrap();
                assert_eq!(p.rows.iter().map(|m|m.id).collect::<Vec<_>>(),expected,"seed {seed} step {step}");
                assert_eq!(p.rows.iter().map(|m|m.read).collect::<Vec<_>>(),expected.iter().map(|mid|*mid<=seen[which]).collect::<Vec<_>>(),"seed {seed} step {step}");
                assert_eq!(p.bounds.first,expected.first().copied().unwrap_or(0));
                assert_eq!(p.bounds.last,expected.last().copied().unwrap_or(0));
                assert_eq!(p.bounds.has_older,expected.first().is_some_and(|id|ids[which].first().is_some_and(|first|first<id)));
                assert_eq!(p.bounds.has_newer,expected.last().is_some_and(|id|ids[which].last().is_some_and(|last|last>id)));
                assert_eq!(p.unread,ids[which].iter().filter(|id|**id>seen[which]).count() as i64);
                assert!(expected.len()<=32);
                previous=Some((which,epochs[which],expected));
            }
        }
    }

    #[test]
    fn projection_expiration_rollback_and_recreated_chat() {
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();let a=s.connect("a","A",None).unwrap();let req=HistoryRequest::Latest;
        let root=std::env::temp_dir().canonicalize().unwrap();s.set_project_root("a",Some(&root)).unwrap();
        let(mid,_)=s.fixture_local_tool("a",&a.session_token,"pending",Operation::GitStatus).unwrap();
        let mut p=HistoryProjection::default();p.refresh(&s,"a",req,&[],None).unwrap();
        {let db=s.0.lock().unwrap();let tx=db.unchecked_transaction().unwrap();tx.execute("UPDATE messages SET text='rolled back' WHERE id=?1",[mid]).unwrap();tx.rollback().unwrap();}
        assert!(matches!(p.refresh(&s,"a",req,&[],None).unwrap(),HistoryChange::Unchanged));
        {let db=s.0.lock().unwrap();db.execute("UPDATE proxy_calls SET expires=0 WHERE message_id=?1",[mid]).unwrap();}
        assert_loaded(p.refresh(&s,"a",req,&[],None).unwrap(),1);assert_eq!(from_json::<Call>(&p.rows[0].text).unwrap().status,"expired");
        s.delete_chat("a").unwrap();s.connect("a","A new",None).unwrap();
        assert!(matches!(p.refresh(&s,"a",req,&[],None).unwrap(),HistoryChange::Replaced));assert!(p.rows.is_empty());
        assert_eq!(s.0.lock().unwrap().query_row("SELECT count(*) FROM history_changed_rows",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    }
    #[test]
    fn projection_failed_decode_does_not_mark_read_or_advance_cursor() {
        let s=Store::open(Path::new(":memory:")).unwrap();let a=s.connect("a","A",None).unwrap();let req=HistoryRequest::Latest;
        let mut p=HistoryProjection::default();p.refresh(&s,"a",req,&[],None).unwrap();
        let mid=s.send_agent("a",&a.session_token,"incoming","first").unwrap();
        p.refresh(&s,"a",req,&[],None).unwrap();
        let next=s.send_agent("a",&a.session_token,"incoming 2","second").unwrap();
        {let db=s.0.lock().unwrap();db.execute("INSERT INTO message_composer(message_id,attachments) VALUES(?1,'bad json')",[next]).unwrap();}
        assert!(p.refresh(&s,"a",req,&[],Some(mid)).is_err());assert_eq!(p.rows.len(),1);assert!(!p.rows[0].read);assert_eq!(s.agents().unwrap()[0].unread,2);
        {let db=s.0.lock().unwrap();db.execute("DELETE FROM message_composer WHERE message_id=?1",[next]).unwrap();}
        assert!(p.refresh(&s,"a",req,&[],Some(mid)).is_ok());assert!(p.rows[0].read);assert!(!p.rows[1].read);assert_eq!(s.agents().unwrap()[0].unread,1);
    }

    #[test]
    fn visible_frontier_does_not_acknowledge_messages_arriving_after_the_observation() {
        let s=Store::open(Path::new(":memory:")).unwrap();let a=s.connect("a","A",None).unwrap();
        let first=s.send_agent("a",&a.session_token,"first","1").unwrap();
        let second=s.send_agent("a",&a.session_token,"second","2").unwrap();
        let mut p=HistoryProjection::default();let req=HistoryRequest::Latest;
        p.refresh(&s,"a",req,&[],Some(second)).unwrap();
        assert_eq!(p.unread,2);assert!(p.rows.iter().all(|m|!m.read));
        let third=s.send_agent("a",&a.session_token,"third","3").unwrap();
        p.refresh(&s,"a",req,&[],Some(second)).unwrap();
        assert_eq!(p.unread,1);assert_eq!(s.agents().unwrap()[0].unread,1);
        assert!(p.rows.iter().find(|m|m.id==first).unwrap().read);
        assert!(p.rows.iter().find(|m|m.id==second).unwrap().read);
        assert!(!p.rows.iter().find(|m|m.id==third).unwrap().read);
        p.refresh(&s,"a",req,&[],Some(first)).unwrap();assert_eq!(p.unread,1);
        p.refresh(&s,"a",req,&[],Some(third)).unwrap();assert_eq!(p.unread,0);
        assert_full(&s,&p,"a",req,&[]);
    }

    #[test]
    fn visible_frontier_rejects_foreign_user_tool_and_replaced_chat_ids() {
        let s=Store::open(Path::new(":memory:")).unwrap();let a=s.connect("a","A",None).unwrap();let b=s.connect("b","B",None).unwrap();
        let agent_msg=s.send_agent("a",&a.session_token,"first","1").unwrap();
        let user_msg=s.send_user("a","answer").unwrap();
        let tool_msg={let db=s.0.lock().unwrap();add(&db,"a","tool",&tool_text(1),1)};
        let foreign=s.send_agent("b",&b.session_token,"foreign","1").unwrap();
        let mut p=HistoryProjection::default();let req=HistoryRequest::Latest;
        p.refresh(&s,"a",req,&[],None).unwrap();
        for mid in [user_msg,tool_msg,foreign,i64::MAX] {
            p.refresh(&s,"a",req,&[],Some(mid)).unwrap();assert_eq!(p.unread,1);
        }
        s.delete_chat("a").unwrap();let a=s.connect("a","A",None).unwrap();
        let new_msg=s.send_agent("a",&a.session_token,"new chat","1").unwrap();
        p.refresh(&s,"a",req,&[],Some(agent_msg)).unwrap();assert_eq!(p.unread,1);
        p.refresh(&s,"a",req,&[],Some(new_msg)).unwrap();assert_eq!(p.unread,0);
        assert_eq!(s.agents().unwrap().iter().find(|a|a.id=="b").unwrap().unread,1);
    }

    #[test]
    fn projection_migrates_existing_rows_and_tracks_dependent_metadata() {
        let dir=std::env::temp_dir().join(Uuid::new_v4().to_string());std::fs::create_dir(&dir).unwrap();let path=dir.join("chat.sqlite");
        // A pre-projection database: no revision table and no dirty row index.
        let db=Connection::open(&path).unwrap();db.execute_batch("CREATE TABLE agents(id TEXT PRIMARY KEY,name TEXT NOT NULL,resume TEXT NOT NULL,session TEXT,seen INTEGER NOT NULL DEFAULT 0); CREATE TABLE messages(id INTEGER PRIMARY KEY AUTOINCREMENT,agent TEXT NOT NULL REFERENCES agents(id),role TEXT NOT NULL,text TEXT NOT NULL,request_id TEXT NOT NULL,UNIQUE(agent,role,request_id)); INSERT INTO agents VALUES('old','Old','resume',NULL,0); INSERT INTO messages(agent,role,text,request_id) VALUES('old','agent','saved message','old-msg');").unwrap();drop(db);
        let s=Store::open_with_desktop(&path,true).unwrap();let req=HistoryRequest::Latest;
        assert!(s.connect("old","Old",Some("resume")).is_err(),"reopen must not revive the fixed-chat route");
        let mut p=HistoryProjection::default();p.refresh(&s,"old",req,&[],None).unwrap();assert_eq!(p.rows[0].text,"saved message");let mid=p.rows[0].id;
        assert_eq!(s.0.lock().unwrap().query_row("SELECT count(*) FROM history_changed_rows",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        let info=crate::attachments::fixture().info;
        {let db=s.0.lock().unwrap();let image=crate::attachments::fixture();Store::insert_image(&db,mid,"/fixture.png",&image).unwrap();}
        assert_loaded(p.refresh(&s,"old",req,&[],None).unwrap(),1);assert_eq!(p.rows[0].image.as_ref(),Some(&info));
        {let db=s.0.lock().unwrap();db.execute("DELETE FROM message_images WHERE message_id=?1",[mid]).unwrap();}
        assert_loaded(p.refresh(&s,"old",req,&[],None).unwrap(),1);assert!(p.rows[0].image.is_none());
        let call_id={let db=s.0.lock().unwrap();let mid=add(&db,"old","tool",&tool_text(2),2);db.execute("INSERT INTO proxy_calls(message_id,session_id,status,expires) VALUES(?1,'fixture','succeeded',0)",[mid]).unwrap();mid};
        p.refresh(&s,"old",req,&[],None).unwrap();
        {let db=s.0.lock().unwrap();db.execute("INSERT INTO file_checkpoint_steps(operation_id,ordinal,path,state) VALUES(?1,0,'x','planned')",[call_id]).unwrap();}
        let HistoryChange::Delta{modified,loaded,..}=p.refresh(&s,"old",req,&[],None).unwrap() else{panic!()};assert_eq!(loaded,1);assert!(modified.is_empty());
        {let db=s.0.lock().unwrap();db.execute("UPDATE file_checkpoint_steps SET state='attempting' WHERE operation_id=?1",[call_id]).unwrap();}
        assert_loaded(p.refresh(&s,"old",req,&[],None).unwrap(),1);
        assert_full(&s,&p,"old",req,&[]);drop(s);
        let s=Store::open(&path).unwrap();let mut reopened=HistoryProjection::default();reopened.refresh(&s,"old",req,&[],None).unwrap();assert_eq!(reopened.rows[0].text,"saved message");assert_full(&s,&reopened,"old",req,&[]);drop(s);std::fs::remove_dir_all(dir).unwrap();
    }

}

#[cfg(test)]
#[test]
#[ignore = "synthetic large history cost measurement, not an acceptance threshold"]
fn profile_history_projection() {
    use crate::local_tool::{Call,Operation};
    use std::{hint::black_box,time::Instant};
    println!("calls,preview_bytes,history_query_us,clone_twice_us,group_parse_us,agents_query_us");
    for count in [100,1000,5000] {
        let s=Store::open(Path::new(":memory:")).unwrap();let a=s.connect("profile","Profile",None).unwrap();
        s.send_agent("profile",&a.session_token,"Build started","start").unwrap();
        let mut conn=s.0.lock().unwrap();let db=conn.transaction().unwrap();
        let sample=Call{operation:Operation::GitStatus,root:"/fixture".into(),status:"succeeded".into(),expires_at:0,stdout:"diagnostic line\n".repeat(512),stderr:String::new(),exit_code:Some(0),elapsed_ms:Some(4),output:None,cancel_requested:false, trace:None,diagnostics:vec![]};
        let raw=json(&sample).unwrap();
        for n in 0..count{db.execute("INSERT INTO messages(agent,role,text,request_id) VALUES('profile','tool',?1,?2)",params![raw,format!("profile-{n}")]).unwrap();}
        db.commit().unwrap();drop(conn);
        let (page,_)=s.history_page("profile",HistoryRequest::Latest,&[]).unwrap();assert_eq!(page.len(),count+1);
        let iterations=10;
        let elapsed=|mut f:Box<dyn FnMut()+'_>|{let start=Instant::now();for _ in 0..iterations{f();}start.elapsed().as_micros()/iterations};
        let history=elapsed(Box::new(||{black_box(s.history_page("profile",HistoryRequest::Latest,&[]).unwrap());}));
        let clone=elapsed(Box::new(||{black_box((page.clone(),page.clone()));}));
        let grouping=elapsed(Box::new(||{black_box(crate::tool_timeline::group(&page));}));
        let agents=elapsed(Box::new(||{black_box(s.agents().unwrap());}));
        println!("{count},{},{history},{clone},{grouping},{agents}",sample.stdout.len());
    }
}

#[cfg(test)]
#[test]
#[ignore = "synthetic comparison of full and incremental history projections"]
fn profile_incremental_history() {
    use crate::{local_tool::{Call,Operation},tool_timeline};
    use std::{hint::black_box,time::Instant};
    println!("calls,preview_bytes,full_idle_us,incremental_idle_us,full_active_us,incremental_active_us,detail_toggle_us,delta_rows");
    for count in [100,1000,5000] {
        let s=Store::open(Path::new(":memory:")).unwrap();let a=s.connect("profile","Profile",None).unwrap();
        s.send_agent("profile",&a.session_token,"Build started","start").unwrap();
        let mut sample=Call{operation:Operation::GitStatus,root:"/fixture".into(),status:"succeeded".into(),expires_at:0,stdout:"diagnostic line\n".repeat(512),stderr:String::new(),exit_code:Some(0),elapsed_ms:Some(4),output:None,cancel_requested:false, trace:None,diagnostics:vec![]};
        let raw=json(&sample).unwrap();let mut ids=Vec::new();
        {let mut conn=s.0.lock().unwrap();let db=conn.transaction().unwrap();for n in 0..count {
            db.execute("INSERT INTO messages(agent,role,text,request_id) VALUES('profile','tool',?1,?2)",params![raw,format!("profile-{n}")]).unwrap();
            let mid=db.last_insert_rowid();ids.push(mid);
            db.execute("INSERT INTO proxy_calls(message_id,session_id,status,expires) VALUES(?1,'fixture','succeeded',0)",[mid]).unwrap();
        }db.commit().unwrap();}
        let req=HistoryRequest::Latest;let target=ids[count/2];let mut projection=HistoryProjection::default();
        projection.refresh(&s,"profile",req,&[],None).unwrap();assert_eq!(projection.rows.len(),count+1);
        let mut entries=tool_timeline::group(&projection.rows);
        let write_change=|sample:&mut Call,n:usize| {sample.elapsed_ms=Some(100+n as u64);s.0.lock().unwrap().execute("UPDATE messages SET text=?2 WHERE id=?1",params![target,json(sample).unwrap()]).unwrap();};
        let elapsed=|mut f:Box<dyn FnMut()+'_>,iterations:usize|{let start=Instant::now();for _ in 0..iterations{f();}start.elapsed().as_nanos() as f64/iterations as f64/1000.};
        let full_idle=elapsed(Box::new(||{let previous=projection.rows.clone();let (rows,_)=s.history_page("profile",req,&[]).unwrap();let current=rows.clone();black_box(previous==current);}),20);
        let incremental_idle=elapsed(Box::new(||{assert!(matches!(projection.refresh(&s,"profile",req,&[],None).unwrap(),HistoryChange::Unchanged));}),1000);
        let mut old_rows=projection.rows.clone();
        let mut full_active=0.;let mut incremental_active=0.;let mut max_loaded=0;
        let iterations=20;
        let mut full=|| {
            let start=Instant::now();let previous=old_rows.clone();let(rows,_)=s.history_page("profile",req,&[]).unwrap();let current=rows.clone();
            if previous!=current {black_box(tool_timeline::group(&rows));}
            old_rows=rows;
            start.elapsed().as_nanos() as f64/1000.
        };
        let mut incremental=|| {
            let start=Instant::now();let change=projection.refresh(&s,"profile",req,&[],None).unwrap();
            let HistoryChange::Delta{previous_len,modified,loaded}=change else{panic!("expected delta")};assert_eq!(loaded,1);max_loaded=max_loaded.max(loaded);tool_timeline::update_group(&mut entries,&projection.rows,previous_len,&modified);
            start.elapsed().as_nanos() as f64/1000.
        };
        // Both readers see the same changed row. Alternate order to limit cache bias.
        for n in 0..iterations {
            write_change(&mut sample,n);
            if n%2==0 {full_active+=full();incremental_active+=incremental();}
            else {incremental_active+=incremental();full_active+=full();}
        }
        assert_eq!(projection.rows,old_rows);
        let mut detail_time=0.;for n in 0..iterations {let detail=if n%2==0{vec![target]}else{vec![]};let start=Instant::now();let change=projection.refresh(&s,"profile",req,&detail,None).unwrap();let HistoryChange::Delta{previous_len,modified,loaded}=change else{panic!()};assert_eq!(loaded,1);tool_timeline::update_group(&mut entries,&projection.rows,previous_len,&modified);detail_time+=start.elapsed().as_nanos() as f64/1000.;}
        println!("{count},{},{full_idle:.3},{incremental_idle:.3},{:.3},{:.3},{:.3},{max_loaded}",sample.stdout.len(),full_active/iterations as f64,incremental_active/iterations as f64,detail_time/iterations as f64);
    }
}

#[cfg(test)]
#[test]
#[ignore = "synthetic exact literal search cost; not a latency assertion"]
fn profile_history_search_cost() {
    use crate::local_tool::{Call,Operation};
    use std::{hint::black_box,time::Instant};
    println!("calls,stdout_bytes,kind,sample,elapsed_us,hits,more");
    for count in [500usize,5000,20000] {
        let s=Store::open(Path::new(":memory:")).unwrap();let a=s.connect("profile","Profile",None).unwrap();
        s.send_agent("profile",&a.session_token,"Build started","start").unwrap();
        let output:String=(0..128).map(|n|format!("fixture output line {n:04}: {}\n","x".repeat(43))).collect();
        let mut call=Call{operation:Operation::GitStatus,root:"/fixture".into(),status:"succeeded".into(),expires_at:0,stdout:String::new(),stderr:String::new(),exit_code:Some(0),elapsed_ms:Some(4),output:None,cancel_requested:false, trace:None,diagnostics:vec![]};
        let mut ids=Vec::with_capacity(count);
        {let mut conn=s.0.lock().unwrap();let db=conn.transaction().unwrap();
         {let mut q=db.prepare("INSERT INTO messages(agent,role,text,request_id) VALUES('profile','tool',?1,?2)").unwrap();
          for n in 0..count{call.stdout=format!("heavy-record-{n:05}\n{output}");q.execute(params![json(&call).unwrap(),format!("profile-{n}")]).unwrap();ids.push(db.last_insert_rowid());}}
         db.commit().unwrap();}
        let unique=format!("HEAVY-RECORD-{:05}",count-1);
        let cases=[("unique",unique.as_str(),vec![ids[count-1]],false),("missing","absent unique phrase",vec![],false),("common","fixture output line 0000",ids.iter().rev().take(6).copied().collect(),true)];
        // One warmup per case; measured cases rotate to limit fixed-order cache bias.
        for sample in 0..=5 {for j in 0..cases.len() {
            let (kind,term,expected,expected_more)=&cases[(j+sample)%cases.len()];
            let start=Instant::now();let(hits,more)=black_box(s.search_history("profile",term,None).unwrap());let elapsed=start.elapsed().as_micros();
            assert_eq!(&hits.iter().map(|h|h.id).collect::<Vec<_>>(),expected);assert_eq!(more,*expected_more);
            if sample>0{println!("{count},{},{kind},{sample},{elapsed},{},{more}",call.stdout.len(),hits.len());}
        }}
    }
}
