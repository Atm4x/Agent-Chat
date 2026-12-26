//! Presentation-only grouping of the durable app-owned tool records.
//! No execution, authorization or mutation of the recorded operations lives here.
use crate::{local_tool::{Call, Operation}, store::Message};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKind { Search, Git, File, Build, Terminal, Code, Lsp }

/// History supplies this projection only when raw output was deliberately omitted.
#[derive(Debug,serde::Deserialize)]
struct ToolProjection { has_stdout:u8,has_stderr:u8,stdout_head:String,stderr_head:String }
#[derive(serde::Deserialize)]
struct DisplayCall {
    #[serde(flatten)] call:Call,
    #[serde(default,rename="_tool_projection")] projection:Option<ToolProjection>,
}

#[derive(Debug)]
pub struct ToolEntry {
    pub id: i64,
    row_key: String,
    pub call: Option<Call>,
    projection:Option<ToolProjection>,
    pub origin: Option<crate::pool::Origin>,
}
impl ToolEntry {
    pub fn from_message(message: &Message) -> Self {
        let (call,projection)=serde_json::from_str::<DisplayCall>(&message.text).ok()
            .map_or((None,None),|v|(Some(v.call),v.projection));
        Self { id:message.id,row_key:format!("tool-entry-{}",message.id),call,projection,origin:message.origin.clone() }
    }
    pub(crate) fn summary_only(&self) -> bool { self.projection.is_some() }
    pub(crate) fn has_stdout(&self)->bool { self.projection.as_ref().map_or_else(||self.call.as_ref().is_some_and(|c|!c.stdout.is_empty()),|p|p.has_stdout!=0) }
    pub(crate) fn has_stderr(&self)->bool { self.projection.as_ref().map_or_else(||self.call.as_ref().is_some_and(|c|!c.stderr.is_empty()),|p|p.has_stderr!=0) }
    pub(crate) fn stdout_head(&self)->&str { self.projection.as_ref().map_or_else(||self.call.as_ref().map_or("",|c|c.stdout.as_str()),|p|&p.stdout_head) }
    pub(crate) fn stderr_head(&self)->&str { self.projection.as_ref().map_or_else(||self.call.as_ref().map_or("",|c|c.stderr.as_str()),|p|&p.stderr_head) }
    pub(crate) fn failure_code(&self)->Option<&'static str> { self.call.as_ref()?.failure_code_with(self.stderr_head()) }
    pub fn row_key(&self)->&str { &self.row_key }
    pub fn parent(&self)->Option<i64>{self.call.as_ref()?.trace.as_ref().map(|t|t.parent_message_id)}
    pub fn is_cell(&self)->bool{self.call.as_ref().is_some_and(|c|matches!(c.operation,Operation::CodeMode{..}))}
    pub fn status(&self) -> &str { self.call.as_ref().map_or("invalid", |c| c.status.as_str()) }
    pub fn running(&self) -> bool { self.status() == "running" }
    pub fn pending(&self) -> bool { matches!(self.status(),"pending"|"queued") }
    pub fn title(&self) -> String {
        use crate::coding::Tool;
        match self.call.as_ref().map(|c|&c.operation) {
            Some(Operation::CodeMode{..})=>"Code Mode".into(),
            Some(Operation::Coding{tool})=>match tool {
                Tool::ExecCommand{..}=>"exec_command".into(),
                Tool::ReadFile{..}=>"read_file".into(),
                Tool::ReadFiles{..}=>"read_file".into(),
                Tool::Dap{action,..}=>format!("DAP · {}",action.label()),
                Tool::Lsp{server,..}=>format!("LSP \u{00b7} {}",server.name()),
                Tool::Search{..}=>"search_files".into(),
                Tool::ListDir{..}=>"list_dir".into(),
                Tool::ApplyPatch{..}=>"apply_patch".into(),
                Tool::ViewImage{..}=>"view_image".into(),
                Tool::Mcp{request}=>request.label(),
            },
            Some(Operation::Terminal{..})=>"Terminal".into(),
            Some(Operation::GitStatus)=>"git status".into(),
            Some(Operation::GitFetchOrigin)=>"git fetch".into(),
            Some(Operation::ApplyPatch{..})=>"apply_patch".into(),
            Some(Operation::RestoreCheckpoint{..})=>"restore_checkpoint".into(),
            Some(Operation::ReadFile{..}|Operation::ReadFiles{..})=>"read_file".into(),
            Some(Operation::DeleteFile{..})=>"delete_file".into(),
            None=>"Invalid tool record".into(),
        }
    }
    /// A cosmetic hint only: never used for permission decisions or execution.
    pub fn kind(&self) -> ToolKind {
        match self.call.as_ref().map(|c| &c.operation) {
            Some(Operation::CodeMode{..})=>ToolKind::Code,
            Some(Operation::Coding{tool:crate::coding::Tool::Lsp{..}})=>ToolKind::Lsp,
            Some(Operation::GitStatus | Operation::GitFetchOrigin) => ToolKind::Git,
            Some(Operation::DeleteFile { .. } | Operation::ApplyPatch { .. } | Operation::RestoreCheckpoint { .. } | Operation::ReadFile { .. } | Operation::ReadFiles { .. }) => ToolKind::File,
            Some(Operation::Coding{tool:crate::coding::Tool::ExecCommand{cmd:command,..}})|Some(Operation::Terminal { command, .. }) => {
                let word = command.split_whitespace().next().unwrap_or_default();
                let executable = word.rsplit(['/', '\\']).next().unwrap_or(word).to_ascii_lowercase();
                match executable.trim_end_matches(".exe") {
                    "rg" | "grep" | "find" | "findstr" | "select-string" => ToolKind::Search,
                    "git" => ToolKind::Git,
                    "cat" | "ls" | "dir" | "type" | "get-content" | "get-childitem" | "cp" | "mv" | "rm" | "mkdir" | "remove-item" | "copy-item" | "move-item" => ToolKind::File,
                    "cargo" | "rustc" | "dotnet" | "msbuild" | "make" | "cmake" | "ninja" | "pytest" => ToolKind::Build,
                    _ => ToolKind::Terminal,
                }
            }
            Some(Operation::Coding{..})=>ToolKind::File,
            None => ToolKind::Terminal,
        }
    }
}

#[derive(Debug,Default)]
pub struct ToolGroup {
    pub calls: Vec<ToolEntry>,
    running: std::collections::BTreeSet<usize>,
    pending: std::collections::BTreeSet<usize>,
    issues: usize,
    #[cfg(feature="desktop")]
    desktop:Option<crate::store::ToolGroupProjection>,
}
impl ToolGroup {
    pub fn id(&self) -> i64 { self.calls[0].id }
    pub fn pending_count(&self) -> usize { #[cfg(feature="desktop")] if let Some(g)=&self.desktop{return g.pending;} self.pending.len() }
    pub fn running_count(&self) -> usize { #[cfg(feature="desktop")] if let Some(g)=&self.desktop{return g.running;} self.running.len() }
    pub fn issue_count(&self) -> usize { #[cfg(feature="desktop")] if let Some(g)=&self.desktop{return g.issues;} self.issues }
    pub(crate) fn total_count(&self)->usize {#[cfg(feature="desktop")] if let Some(g)=&self.desktop{return g.total;}self.calls.len()}
    pub(crate) fn review_count(&self)->usize{#[cfg(feature="desktop")] if let Some(g)=&self.desktop{return g.review;}self.calls.iter().filter(|e|e.status()=="pending"&&e.origin.as_ref().is_some_and(|o|o.source=="managed_proxy")).count()}
    pub(crate) fn child_count(&self)->usize{#[cfg(feature="desktop")] if let Some(g)=&self.desktop{return g.children.len();}self.calls.len()}
    pub(crate) fn child(&self,index:usize)->&ToolEntry{#[cfg(feature="desktop")] if let Some(g)=&self.desktop{return &self.calls[self.calls.binary_search_by_key(&g.children[index],|e|e.id).expect("selected child is materialized")];}&self.calls[index]}
    pub(crate) fn child_index(&self,mid:i64)->Option<usize>{#[cfg(feature="desktop")] if let Some(g)=&self.desktop{return g.children.binary_search(&mid).ok();}self.calls.binary_search_by_key(&mid,|e|e.id).ok()}
    #[cfg(feature="desktop")]
    pub(crate) fn apply_projection(&mut self,projection:Option<crate::store::ToolGroupProjection>){self.desktop=projection;}

    fn issue(call:&ToolEntry)->bool { matches!(call.status(),"failed"|"denied"|"invalid"|"unknown") }
    fn add_status(&mut self,index:usize) {
        let call=&self.calls[index];
        if call.running(){self.running.insert(index);}
        else if call.pending(){self.pending.insert(index);}
        else if Self::issue(call){self.issues+=1;}
    }
    fn push(&mut self,call:ToolEntry) {
        let index=self.calls.len();self.calls.push(call);self.add_status(index);
    }
    fn replace(&mut self,index:usize,call:ToolEntry) {
        if Self::issue(&self.calls[index]){self.issues-=1;}
        self.running.remove(&index);self.pending.remove(&index);
        self.calls[index]=call;self.add_status(index);
    }
    /// Prefer the newest executing call, then a request awaiting review, then the last call.
    pub fn headline(&self) -> &ToolEntry {
        #[cfg(feature="desktop")] if let Some(g)=&self.desktop{return &self.calls[self.calls.binary_search_by_key(&g.headline,|e|e.id).expect("group headline is materialized")];}
        self.running.last().or_else(||self.pending.last()).map(|i|&self.calls[*i])
            .unwrap_or_else(||self.calls.last().expect("nonempty group"))
    }
}

#[derive(Debug)]
pub enum Entry { Message(usize), Tools(ToolGroup) }

fn assignment(origin:Option<&crate::pool::Origin>)->Option<&str>{origin.map(|o|o.assignment_id.as_str())}

fn append_entry(entries: &mut Vec<Entry>, index: usize, message: &Message) {
    if message.role == "tool" {
        let call = ToolEntry::from_message(message);
        match entries.last_mut() {
            Some(Entry::Tools(group)) if assignment(group.calls.last().and_then(|c|c.origin.as_ref()))==assignment(call.origin.as_ref()) => group.push(call),
            _ => {let mut group=ToolGroup::default();group.push(call);entries.push(Entry::Tools(group));},
        }
    } else {
        entries.push(Entry::Message(index));
    }
}

/// Keep the existing lazy tool groups, but never let a shared assignment
/// merge consecutive records from two distinct ledger passes.
pub(crate) fn split_pass_groups(entries:&mut Vec<Entry>, passes:&std::collections::HashMap<i64,crate::store::AgentPass>) {
    if passes.is_empty(){return;}
    let pass=|mid|passes.get(&mid).map(|p|p.id);
    if !entries.iter().any(|entry|matches!(entry,Entry::Tools(g) if g.calls.windows(2).any(|w|pass(w[0].id)!=pass(w[1].id)))){return;}
    for entry in std::mem::take(entries){
        let Entry::Tools(group)=entry else{entries.push(entry);continue;};
        if !group.calls.windows(2).any(|w|pass(w[0].id)!=pass(w[1].id)){entries.push(Entry::Tools(group));continue;}
        let mut current=ToolGroup::default();
        for call in group.calls{
            if current.calls.last().is_some_and(|last|pass(last.id)!=pass(call.id)){
                entries.push(Entry::Tools(std::mem::take(&mut current)));
            }
            current.push(call);
        }
        entries.push(Entry::Tools(current));
    }
}

pub fn group(messages: &[Message]) -> Vec<Entry> {
    let mut entries = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        append_entry(&mut entries,index,message);
    }
    entries
}

impl Entry {
    pub(crate) fn id(&self,messages:&[Message])->i64 {
        match self {Self::Message(index)=>messages[*index].id,Self::Tools(group)=>group.id()}
    }
    pub(crate) fn view_key(&self,messages:&[Message])->String {
        match self {Self::Message(index)=>format!("entry-{}",messages[*index].id),Self::Tools(group)=>format!("tool-group-{}",group.id())}
    }
}

/// Only ordinary message rows can own a read observation or a DSL popup.
pub(crate) fn contains_message(entries:&[Entry],messages:&[Message],id:i64)->bool {
    entries.binary_search_by_key(&id,|entry|entry.id(messages)).is_ok_and(|i|matches!(entries[i],Entry::Message(_)))
}

/// Resolve a group by its durable first-call ID rather than its current index.
pub(crate) fn find_group<'a>(entries:&'a [Entry],messages:&[Message],id:i64)->Option<&'a ToolGroup> {
    let index=entries.binary_search_by_key(&id,|entry|entry.id(messages)).ok()?;
    match &entries[index]{Entry::Tools(group)=>Some(group),_=>None}
}

pub(crate) fn find_tool<'a>(entries:&'a [Entry],messages:&[Message],mid:i64)->Option<&'a ToolEntry> {
    let pos=entries.partition_point(|entry|entry.id(messages)<=mid);
    let Entry::Tools(group)=entries.get(pos.checked_sub(1)?)? else{return None};
    group.calls.binary_search_by_key(&mid,|entry|entry.id).ok().map(|idx|&group.calls[idx])
}

/// An overlapping projection preserves group identity and the order of every
/// retained call. Only new runs, new suffix calls and changed records need decoding.
pub(crate) fn rebase_group(entries:&mut Vec<Entry>,messages:&[Message],modified:&[usize]) {
    let mut old=std::mem::take(entries).into_iter().filter_map(|entry|match entry{Entry::Tools(g)=>Some(g),_=>None}).peekable();
    let mut index=0;
    while index<messages.len() {
        if messages[index].role!="tool" {entries.push(Entry::Message(index));index+=1;continue;}
        let first=index;let id=messages[first].id;let scope=assignment(messages[first].origin.as_ref());
        while index<messages.len()&&messages[index].role=="tool"&&assignment(messages[index].origin.as_ref())==scope {index+=1;}
        let run=&messages[first..index];
        while old.peek().is_some_and(|group|group.id()<id){old.next();}
        let retained=old.peek().is_some_and(|group|group.id()==id);
        let mut group=if retained {old.next().unwrap()}else{ToolGroup::default()};
        if group.calls.len()>run.len()||!group.calls.iter().zip(run).all(|(call,message)|call.id==message.id) {
            group=ToolGroup::default();
        }
        let prefix=group.calls.len();
        let changed_start=modified.partition_point(|i|*i<first);
        let changed_end=modified.partition_point(|i|*i<first+prefix);
        for &i in &modified[changed_start..changed_end]{group.replace(i-first,ToolEntry::from_message(&messages[i]));}
        for message in &run[prefix..]{group.push(ToolEntry::from_message(message));}
        entries.push(Entry::Tools(group));
    }
}

/// The history projection guarantees a stable prefix and unchanged roles for
/// an incremental update. Only modified tool records need JSON decoding.
pub(crate) fn update_group(entries: &mut Vec<Entry>, messages: &[Message], previous_len: usize, modified: &[usize]) {
    for &index in modified {
        let message=&messages[index];
        if message.role!="tool" {continue;}
        let pos=entries.partition_point(|entry|entry.id(messages)<=message.id);
        if let Some(Entry::Tools(group))=pos.checked_sub(1).and_then(|i|entries.get_mut(i))
            && let Ok(i)=group.calls.binary_search_by_key(&message.id,|c|c.id) {
            group.replace(i,ToolEntry::from_message(message));
        } else {
            *entries=group(messages);
            return;
        }
    }
    for (index,message) in messages.iter().enumerate().skip(previous_len) {
        append_entry(entries,index,message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn msg(id: i64, role: &str, status: &str) -> Message {
        let call = Call { operation: Operation::GitStatus, root: "/test".into(), status: status.into(), expires_at: 0, stdout: "".into(), stderr: "".into(), exit_code: None, elapsed_ms: None, output: None, cancel_requested:false, trace:None,diagnostics:vec![] };
        Message { reply_to:None,id, role: role.into(), text: if role == "tool" { serde_json::to_string(&call).unwrap() } else { "message".into() }, read: false, delivered:false, signature_check:None, kind: "final".into(), sent_at_local:None, image: None, attachments:vec![], question_answer:None,origin:None,document:None }
    }
    #[test]
    fn exact_cell_links_group_interleaved_calls_without_guessing() {
        let row=|id:i64,cell:bool,parent:Option<i64>|{
            let mut m=msg(id,"tool","succeeded");
            let mut c:Call=serde_json::from_str(&m.text).unwrap();
            if cell {c.operation=Operation::CodeMode{cell_id:format!("cell-{id}"),code_bytes:100};}
            c.trace=parent.map(|parent_message_id|crate::local_tool::ToolTrace{parent_message_id,invocation:1});
            m.text=serde_json::to_string(&c).unwrap();
            m
        };
        let messages=vec![row(10,true,None),row(11,true,None),row(12,false,Some(11)),
            row(13,false,Some(10)),row(14,false,Some(9))];
        let entries=group(&messages);
        let Entry::Tools(g)=&entries[0]else{panic!("expected a tool group")};
        let ids=g.calls.iter().map(|call|call.id).collect::<Vec<_>>();
        assert_eq!(ids,vec![10,11,12,13,14]);
        assert_eq!(g.calls[2].parent(),Some(11));
        assert_eq!(g.calls[3].parent(),Some(10));
        assert_eq!(g.calls[4].parent(),Some(9),"out-of-page parents retain their real ID");
    }
    #[test]
    fn rebase_retains_group_calls_and_resolves_after_prepend() {
        let mut messages=vec![msg(100,"agent",""),msg(101,"tool","running"),msg(102,"tool","succeeded")];
        let mut entries=group(&messages);
        let retained=find_group(&entries,&messages,101).unwrap().calls[1].row_key.as_ptr();
        messages.insert(0,msg(98,"agent",""));messages.insert(1,msg(99,"tool","queued"));
        messages[3]=msg(101,"tool","failed");messages.push(msg(103,"tool","pending"));
        rebase_group(&mut entries,&messages,&[3]);
        assert_eq!(format!("{entries:?}"),format!("{:?}",group(&messages)));
        let g=find_group(&entries,&messages,101).unwrap();
        assert_eq!(g.calls[1].row_key.as_ptr(),retained);
        assert_eq!((g.issue_count(),g.pending_count(),g.running_count(),g.headline().id),(1,1,0,103));
        assert!(find_group(&entries,&messages,100).is_none());
        messages.drain(..2);rebase_group(&mut entries,&messages,&[]);
        assert_eq!(format!("{entries:?}"),format!("{:?}",group(&messages)));
        assert_eq!(find_group(&entries,&messages,101).unwrap().calls[1].row_key.as_ptr(),retained);
        assert!(find_group(&entries,&messages,99).is_none());
    }

    #[test]
    fn hundred_calls_are_one_group_and_message_boundaries_split() {
        let mut messages = vec![msg(1,"user","")];
        for id in 2..102 { messages.push(msg(id,"tool","succeeded")); }
        messages.push(msg(102,"agent",""));
        messages.push(msg(103,"tool","running"));
        let entries = group(&messages);
        assert_eq!(entries.len(),4);
        let Entry::Tools(g) = &entries[1] else { panic!() };
        assert_eq!(g.calls.len(),100); assert_eq!(g.id(),2); assert_eq!(g.headline().id,101);
        let Entry::Tools(g) = &entries[3] else { panic!() };
        assert_eq!(g.id(),103); assert_eq!(g.running_count(),1);
    }
    #[test]
    fn group_key_stays_stable_and_headline_prioritizes_active_work() {
        let mut messages = vec![msg(5,"tool","succeeded"),msg(6,"tool","running"),msg(7,"tool","pending")];
        let entries = group(&messages); let Entry::Tools(g)=&entries[0] else {panic!()};
        assert_eq!((g.id(),g.headline().id,g.pending_count(),g.running_count()),(5,6,1,1));
        messages[1]=msg(6,"tool","failed"); messages.push(msg(8,"tool","succeeded"));
        let entries=group(&messages);let Entry::Tools(g)=&entries[0] else {panic!()};
        assert_eq!((g.id(),g.headline().id,g.issue_count()),(5,7,1));
        messages[2]=msg(7,"tool","succeeded");
        let entries=group(&messages);let Entry::Tools(g)=&entries[0] else {panic!()};
        assert_eq!(g.headline().id,8);
    }
    #[test]
    fn intermediate_message_splits_group_and_late_result_stays_in_original_group() {
        let mut checkpoint=msg(3,"agent","");
        checkpoint.kind="intermediate".into();
        let mut messages=vec![msg(1,"tool","running"),msg(2,"tool","succeeded"),checkpoint,msg(4,"tool","running")];
        let entries=group(&messages);
        assert_eq!(entries.len(),3);
        assert!(matches!(entries[1],Entry::Message(2)));
        let Entry::Tools(first)=&entries[0] else {panic!()};
        let Entry::Tools(second)=&entries[2] else {panic!()};
        assert_eq!((first.id(),first.calls.len(),second.id(),second.calls.len()),(1,2,4,1));
        messages[0]=msg(1,"tool","succeeded");
        messages.push(msg(5,"tool","pending"));
        let entries=group(&messages);
        let Entry::Tools(first)=&entries[0] else {panic!()};
        let Entry::Tools(second)=&entries[2] else {panic!()};
        assert_eq!((first.id(),first.running_count(),first.calls.len()),(1,0,2));
        assert_eq!((second.id(),second.running_count(),second.calls.len()),(4,1,2));
    }
    #[test]
    fn malformed_records_remain_visible_and_agent_text_does_not_become_a_tool() {
        let mut fake=msg(1,"agent",""); fake.text=msg(2,"tool","succeeded").text;
        let mut bad=msg(2,"tool","succeeded"); bad.text="broken".into();
        let entries=group(&[fake,bad]);
        assert!(matches!(entries[0], Entry::Message(0)));
        let Entry::Tools(g)=&entries[1] else {panic!()};
        assert_eq!(g.issue_count(),1); assert_eq!(g.headline().status(),"invalid");
    }
    #[test]
    fn command_title_is_one_line_and_icon_is_cosmetic() {
        let mut entry=ToolEntry::from_message(&msg(1,"tool","running"));
        entry.call.as_mut().unwrap().operation=Operation::Terminal { backend: crate::terminal::Backend::Sh, command: "rg -n 'main' src\nprintf done".into(), timeout_seconds: 10 };
        assert_eq!(entry.kind(),ToolKind::Search); assert_eq!(entry.title(),"Terminal");
        assert!(matches!(&entry.call.unwrap().operation,Operation::Terminal{command,..} if command.contains('\n')));
    }
}
