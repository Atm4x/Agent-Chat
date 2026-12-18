use crate::environment::VarRead;
use crate::dsl::Expr;
#[cfg(any(test, feature="test-support"))] use crate::dsl::Vars;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

fn short(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.len() <= max && !s.chars().any(char::is_control)
}

/// Portable Git-style relative paths. No filesystem access is performed here.
pub fn relative_path(path: &str) -> bool {
    short(path, 512) && !path.contains(['\\', ':', '<', '>', '|', '?', '*', '"'])
        && path.split('/').count() <= 12
        && path.split('/').all(|p| !p.is_empty() && p != "." && p != ".." && !p.ends_with([' ', '.']))
}

fn root_valid(root: &Option<String>) -> bool {
    root.as_ref().is_none_or(|r| {
        crate::navigation::code_target(r).is_some()
            && !r.split(['/', '\\']).any(|p| p == "." || p == "..")
    })
}

pub fn reveal_target(root: &Option<String>, path: &str) -> Option<String> {
    if !relative_path(path) || !root_valid(root) { return None; }
    let Some(root)=root.as_ref() else {return crate::navigation::relative_target(path);};
    let absolute = format!("{}/{}", root.trim_end_matches(['/', '\\']), path);
    crate::navigation::code_target(&absolute)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileStatus { #[default] Unchanged, Added, Modified, Deleted, Renamed }
impl FileStatus {
    pub fn marker(self) -> &'static str { match self { Self::Unchanged => "", Self::Added => "A", Self::Modified => "M", Self::Deleted => "D", Self::Renamed => "R" } }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileEntry {
    pub path: String,
    #[serde(default)] pub status: FileStatus,
    #[serde(default)] pub directory: bool,
    #[serde(default)] pub detail: String,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TreeSpec {
    pub title: String,
    #[serde(default)] pub root: Option<String>,
    pub entries: Vec<FileEntry>,
}
#[derive(Clone, Debug, Default)]
pub struct TreeNode {
    pub entry: Option<FileEntry>,
    pub children: BTreeMap<String, TreeNode>,
}
impl TreeNode { pub fn directory(&self) -> bool { self.entry.as_ref().is_none_or(|e| e.directory) } }
impl TreeSpec {
    pub fn compile(&self) -> Result<TreeNode, String> {
        if !short(&self.title, 160) || !root_valid(&self.root) || !(1..=128).contains(&self.entries.len()) { return Err("Invalid file tree title, root or entry count".into()); }
        let mut root = TreeNode::default();
        for entry in &self.entries {
            if !relative_path(&entry.path) || entry.detail.len() > 256 || entry.detail.chars().any(char::is_control) { return Err(format!("Invalid tree entry: {}", entry.path)); }
            let mut node = &mut root;
            for segment in entry.path.split('/') {
                if !node.directory() { return Err(format!("File used as a directory: {}", entry.path)); }
                node = node.children.entry(segment.to_owned()).or_default();
            }
            if node.entry.is_some() || !entry.directory && !node.children.is_empty() { return Err(format!("Duplicate or conflicting path: {}", entry.path)); }
            node.entry = Some(entry.clone());
        }
        fn count(n: &TreeNode) -> usize { 1 + n.children.values().map(count).sum::<usize>() }
        if count(&root) > 257 { return Err("File tree expanded node limit (256)".into()); }
        Ok(root)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all="snake_case")]
pub enum ReviewSide { Old, New }
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewNote { pub side: ReviewSide, pub line: u32, pub text: String }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all="snake_case")]
pub enum ChangeKind { #[default] Modified, Added, Deleted, Renamed, Copied }
impl ChangeKind {
    pub fn label(self) -> &'static str { match self { Self::Modified=>"Modified",Self::Added=>"Added",Self::Deleted=>"Deleted",Self::Renamed=>"Renamed",Self::Copied=>"Copied" } }
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DiffMetadata {
    pub status: ChangeKind,
    #[serde(default,skip_serializing_if="is_false")] pub binary: bool,
    #[serde(default,skip_serializing_if="Option::is_none")] pub old_mode: Option<String>,
    #[serde(default,skip_serializing_if="Option::is_none")] pub new_mode: Option<String>,
    #[serde(default,skip_serializing_if="Option::is_none")] pub similarity: Option<u8>,
}
fn is_false(v:&bool)->bool{!*v}
fn valid_mode(s:&str)->bool{matches!(s,"100644"|"100755"|"120000"|"160000")}
impl DiffMetadata {
    fn validate(&self, file:&DiffFile)->Result<(),String>{
        if self.old_mode.as_deref().is_some_and(|s|!valid_mode(s)) || self.new_mode.as_deref().is_some_and(|s|!valid_mode(s)) || self.similarity.is_some_and(|n|n>100){return Err("Invalid Git file metadata".into());}
        let moved=matches!(self.status,ChangeKind::Renamed|ChangeKind::Copied);
        if moved != file.old_path.is_some() || file.old_path.as_ref()==Some(&file.path) || (self.similarity.is_some()&&!moved){return Err("Inconsistent Git path/status metadata".into());}
        if self.status==ChangeKind::Added&&self.old_mode.is_some() || self.status==ChangeKind::Deleted&&self.new_mode.is_some(){return Err("Inconsistent Git file mode".into());}
        if self.binary&&!file.patch.is_empty(){return Err("Binary summary cannot contain text hunks".into());}
        if file.patch.is_empty()&&!self.binary && !moved && !matches!(self.status,ChangeKind::Added|ChangeKind::Deleted) && !(self.old_mode.is_some()&&self.new_mode.is_some()&&self.old_mode!=self.new_mode){return Err("Empty diff without a metadata change".into());}
        if file.patch.is_empty()&&moved&&!self.binary&&self.similarity!=Some(100){return Err("Metadata-only rename/copy must have 100% similarity".into());}
        Ok(())
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DiffFile {
    pub path: String,
    #[serde(default)] pub old_path: Option<String>,
    pub patch: String,
    #[serde(default,skip_serializing_if="Option::is_none")] pub metadata: Option<DiffMetadata>,
    #[serde(default, skip_serializing_if="Vec::is_empty")] pub notes: Vec<ReviewNote>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DiffSpec {
    pub title: String,
    #[serde(default)] pub root: Option<String>,
    pub files: Vec<DiffFile>,
    #[serde(default, skip_serializing_if="Option::is_none")] pub source_url: Option<String>,
}
pub fn valid_snapshot_id(s:&str)->bool {s.len()==64&&s.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'a'..=b'f'))}
pub const INLINE_PATCH_BYTES: usize = 60_000;
pub const SNAPSHOT_PATCH_BYTES: usize = 2 * 1024 * 1024;
pub const SNAPSHOT_MAX_FILES: usize = 256;
pub const SNAPSHOT_MAX_LINES: usize = 200_000;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportNote { pub path: String, pub side: ReviewSide, pub line: u32, pub text: String }
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileSummary { pub path: String, pub old_path:Option<String>, pub metadata:Option<DiffMetadata>, pub additions: usize, pub deletions: usize, pub hunks: usize, pub notes: usize }
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewManifest { pub title:String, pub root:Option<String>, pub source_url:Option<String>, pub files:Vec<FileSummary> }
impl DiffSpec {
    pub fn manifest(&self) -> Result<ReviewManifest,String> {
        let files=self.files.iter().map(|f| { let p=f.parse()?; Ok(FileSummary{path:f.path.clone(),old_path:f.old_path.clone(),metadata:f.metadata.clone(),additions:p.additions,deletions:p.deletions,hunks:p.hunks.len(),notes:f.notes.len()}) }).collect::<Result<Vec<_>,String>>()?;
        Ok(ReviewManifest{title:self.title.clone(),root:self.root.clone(),source_url:self.source_url.clone(),files})
    }
    pub fn attach_notes(&mut self, notes: Vec<ImportNote>) -> Result<(),String> {
        if notes.len()>256 { return Err("Too many imported review notes (256)".into()); }
        for n in notes { let f=self.files.iter_mut().find(|f|f.path==n.path).ok_or_else(||format!("Review note references missing file: {}",n.path))?; f.notes.push(ReviewNote{side:n.side,line:n.line,text:n.text}); }
        self.validate_snapshot()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind { Context, Added, Removed, Note }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine<'a> { pub old: Option<u32>, pub new: Option<u32>, pub kind: LineKind, pub text: &'a str }
#[derive(Clone, Debug)]
pub struct Hunk<'a> { pub header: &'a str, pub lines: Vec<DiffLine<'a>> }
#[derive(Clone, Debug, Default)]
pub struct Patch<'a> { pub hunks: Vec<Hunk<'a>>, pub additions: usize, pub deletions: usize }

fn range(s: &str, prefix: char) -> Result<(u32, u32), String> {
    let s = s.strip_prefix(prefix).ok_or("Missing hunk range prefix")?;
    let (a,b) = s.split_once(',').unwrap_or((s,"1"));
    let parse = |s: &str| -> Result<u32, String> {
        if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) { return Err("Invalid hunk range".into()); }
        s.parse::<u32>().ok().filter(|n| *n <= 1_000_000_000).ok_or("Hunk range outside limit".into())
    };
    let (start, count) = (parse(a)?, parse(b)?);
    if start == 0 && count != 0 { return Err("Invalid hunk range".into()); }
    Ok((start, count))
}
pub fn hunk_header(header: &str) -> Result<((u32,u32),(u32,u32)),String> {
    let body = header.strip_prefix("@@ ").ok_or("Expected unified hunk header")?;
    let (ranges, suffix) = body.split_once(" @@").ok_or("Expected closing @@")?;
    if !suffix.is_empty() && !suffix.starts_with(' ') { return Err("Invalid hunk heading suffix".into()); }
    let (old,new) = ranges.split_once(' ').ok_or("Expected two hunk ranges")?;
    Ok((range(old,'-')?, range(new,'+')?))
}
impl DiffFile {
    /// Parse only text hunks, not Git metadata, executable content or binary patches.
    pub fn parse(&self) -> Result<Patch<'_>, String> {
        if !relative_path(&self.path) || self.old_path.as_ref().is_some_and(|p| !relative_path(p)) || self.patch.len() > SNAPSHOT_PATCH_BYTES { return Err("Invalid diff file path or patch size".into()); }
        if let Some(meta)=&self.metadata { meta.validate(self)?; }
        if self.patch.is_empty(){
            if self.metadata.is_none() || !self.notes.is_empty(){return Err("Metadata-only changes cannot carry line notes".into());}
            return Ok(Patch::default());
        }
        let mut patch = Patch::default();
        let (mut old,mut new,mut old_left,mut new_left) = (0,0,0,0);
        let (mut previous_old_end,mut previous_new_end) = (0,0);
        let mut last_body = false;
        for line in self.patch.lines() {
            if line.len() > 2048 || line.chars().any(|c| c.is_control() && c != '\t') { return Err("Diff line too long or invalid control character".into()); }
            if line.starts_with("@@ ") {
                if old_left != 0 || new_left != 0 { return Err("Hunk line counts do not match header".into()); }
                let ((o,oc),(n,nc)) = hunk_header(line)?;
                if oc == 0 && nc == 0 { return Err("Empty hunk".into()); }
                if !patch.hunks.is_empty() && (o < previous_old_end || n < previous_new_end) { return Err("Overlapping or unordered hunks".into()); }
                previous_old_end = o + oc;
                previous_new_end = n + nc;
                (old,new,old_left,new_left) = (o,n,oc,nc);
                patch.hunks.push(Hunk{header:line,lines:Vec::new()});last_body=false;continue;
            }
            let h = patch.hunks.last_mut().ok_or("Patch must start with @@ hunk header (no Git file headers)")?;
            let (kind, o,n,text) = match line.as_bytes().first() {
                Some(b' ') if old_left>0 && new_left>0 => { let result=(LineKind::Context,Some(old),Some(new),&line[1..]);old+=1;new+=1;old_left-=1;new_left-=1;result },
                Some(b'-') if old_left>0 => { let result=(LineKind::Removed,Some(old),None,&line[1..]);old+=1;old_left-=1;patch.deletions+=1;result },
                Some(b'+') if new_left>0 => { let result=(LineKind::Added,None,Some(new),&line[1..]);new+=1;new_left-=1;patch.additions+=1;result },
                Some(b'\\') if line=="\\ No newline at end of file" && last_body => (LineKind::Note,None,None,line),
                _ => return Err("Invalid diff line or hunk count".into()),
            };
            last_body = kind != LineKind::Note;
            h.lines.push(DiffLine {old:o,new:n,kind,text});
        }
        if old_left!=0 || new_left!=0 || patch.hunks.is_empty() || patch.additions+patch.deletions==0 { return Err("Incomplete or unchanged patch".into()); }
        if let Some(meta)=&self.metadata {
            if meta.status==ChangeKind::Added&&patch.hunks.iter().flat_map(|h|&h.lines).any(|l|l.old.is_some()) || meta.status==ChangeKind::Deleted&&patch.hunks.iter().flat_map(|h|&h.lines).any(|l|l.new.is_some()){return Err("Hunk contradicts file status".into());}
        }
        if self.notes.len()>32 {return Err("Too many review notes".into());}
        for note in &self.notes {
            if note.text.trim().is_empty() || note.text.len()>1024 || note.text.chars().any(|c|c.is_control() && c!='\n' && c!='\t') {return Err("Invalid review note text".into());}
            if !patch.hunks.iter().flat_map(|h|&h.lines).any(|l|match note.side{ReviewSide::Old=>l.old,ReviewSide::New=>l.new}==Some(note.line)) {return Err(format!("Review note references missing {:?} line {}",note.side,note.line));}
        }
        Ok(patch)
    }
}

/// Align contiguous deletion/insertion runs, preserving both original line sequences.
/// Context is shared; a missing counterpart is an explicit blank cell, never invented code.
#[cfg(any(test, feature="test-support"))]
#[derive(Clone, Copy, Debug)]
pub struct SplitRow<'a> { pub old: Option<&'a DiffLine<'a>>, pub new: Option<&'a DiffLine<'a>> }
#[cfg(any(test, feature="test-support"))]
pub fn split_rows<'a>(h: &'a Hunk<'a>)->Vec<SplitRow<'a>> {
    split_rows_with(h, |old,new| vec![(old.len(),new.len())])
}
#[cfg(any(test, feature="test-support"))]
pub fn split_rows_with<'a>(h: &'a Hunk<'a>,align:impl Fn(&[&str],&[&str])->Vec<(usize,usize)>)->Vec<SplitRow<'a>> {
    let mut out=Vec::new();let mut i=0;
    while i<h.lines.len(){
        let line=&h.lines[i];
        if matches!(line.kind,LineKind::Context|LineKind::Note){out.push(SplitRow{old:Some(line),new:Some(line)});i+=1;continue;}
        let mut old=Vec::new();let mut new=Vec::new();
        while i<h.lines.len() && matches!(h.lines[i].kind,LineKind::Added|LineKind::Removed){let l=&h.lines[i];if l.kind==LineKind::Removed{old.push(l);}else{new.push(l);}i+=1;}
        let blocks=align(&old.iter().map(|l|l.text).collect::<Vec<_>>(),&new.iter().map(|l|l.text).collect::<Vec<_>>());
        let (mut o,mut n)=(0,0);
        for (d,a) in blocks {
            for j in 0..d.max(a){out.push(SplitRow{old:(j<d).then(||old[o+j]),new:(j<a).then(||new[n+j])});}
            o+=d;n+=a;
        }
    }out
}

/// Import text hunks and explicit Git metadata. Binary payloads are not decoded.
#[cfg(any(test, feature="test-support"))]
pub fn import_git_patch(title:&str,root:Option<String>,raw:&str)->Result<DiffSpec,String>{
    if raw.len()>INLINE_PATCH_BYTES{return Err("Inline Git patch too large".into());}
    let spec=import_snapshot_patch(title,root,raw)?;spec.validate()?;Ok(spec)
}
pub fn import_snapshot_patch(title:&str,root:Option<String>,raw:&str)->Result<DiffSpec,String>{
    if raw.is_empty() || raw.len()>SNAPSHOT_PATCH_BYTES || raw.contains("[output truncated]"){return Err("Git patch empty, too large or truncated".into());}
    struct Pending{old:String,new:String,old_header:Option<Option<String>>,new_header:Option<Option<String>>,patch:String,metadata:DiffMetadata,from:Option<String>,to:Option<String>}
    fn name(line:&str,prefix:&str)->Result<Option<String>,String>{
        let value=line.split_once('\t').map_or(line,|(x,_)|x);
        if value=="/dev/null"{return Ok(None);}
        let path=value.strip_prefix(prefix).ok_or("Expected a/ or b/ Git path; quoted paths unsupported")?;
        if !relative_path(path){return Err("Unsupported Git path".into());}Ok(Some(path.into()))
    }
    fn start(header:&str)->Result<Pending,String>{
        let header=header.strip_prefix("a/").ok_or("Unsupported Git file header")?;
        let mut parts=header.split(" b/");let old=parts.next().unwrap_or_default();let new=parts.next().ok_or("Missing b/ path")?;
        if parts.next().is_some()||!relative_path(old)||!relative_path(new){return Err("Ambiguous or unsupported Git file header".into());}
        Ok(Pending{old:old.into(),new:new.into(),old_header:None,new_header:None,patch:String::new(),metadata:DiffMetadata::default(),from:None,to:None})
    }
    fn set<T>(slot:&mut Option<T>,value:T)->Result<(),String>{if slot.is_some(){return Err("Duplicate Git metadata".into());}*slot=Some(value);Ok(())}
    fn finish(mut p:Pending,files:&mut Vec<DiffFile>)->Result<(),String>{
        let moved=matches!(p.metadata.status,ChangeKind::Renamed|ChangeKind::Copied);
        if moved {
            if p.from.as_ref()!=Some(&p.old)||p.to.as_ref()!=Some(&p.new)||p.old==p.new{return Err("Inconsistent rename/copy paths".into());}
        }else if p.old!=p.new||p.from.is_some()||p.to.is_some(){return Err("Unexplained changed path".into());}
        let expected_old=if p.metadata.status==ChangeKind::Added{None}else{Some(p.old.clone())};
        let expected_new=if p.metadata.status==ChangeKind::Deleted{None}else{Some(p.new.clone())};
        if p.old_header.is_some()!=p.new_header.is_some() || p.old_header.as_ref().is_some_and(|v|v!=&expected_old) || p.new_header.as_ref().is_some_and(|v|v!=&expected_new) || (!p.patch.is_empty()&&p.old_header.is_none()){return Err("Missing or inconsistent Git file headers".into());}
        if !moved&&p.metadata.similarity.is_some(){p.metadata.similarity=None;}
        let file=DiffFile{path:p.new,old_path:moved.then_some(p.old),patch:p.patch,metadata:Some(p.metadata),notes:vec![]};if files.len()>=SNAPSHOT_MAX_FILES{return Err("Diff file limit (256)".into());}files.push(file);Ok(())
    }
    let mut files=Vec::new();let mut pending:Option<Pending>=None;
    for line in raw.lines(){
        if let Some(header)=line.strip_prefix("diff --git "){if let Some(p)=pending.take(){finish(p,&mut files)?;}pending=Some(start(header)?);continue;}
        let p=pending.as_mut().ok_or("Expected full Git unified diff beginning with diff --git")?;
        if !p.patch.is_empty()||line.starts_with("@@ "){
            p.patch.push_str(line);p.patch.push('\n');
        }else if let Some(v)=line.strip_prefix("--- "){if p.new_header.is_some(){return Err("Unexpected old file header".into());}set(&mut p.old_header,name(v,"a/")?)?;}
        else if let Some(v)=line.strip_prefix("+++ "){if p.old_header.is_none(){return Err("Unexpected new file header".into());}set(&mut p.new_header,name(v,"b/")?)?;}
        else if let Some(v)=line.strip_prefix("new file mode "){if p.metadata.status!=ChangeKind::Modified{return Err("Conflicting status".into());}p.metadata.status=ChangeKind::Added;set(&mut p.metadata.new_mode,v.into())?;}
        else if let Some(v)=line.strip_prefix("deleted file mode "){if p.metadata.status!=ChangeKind::Modified{return Err("Conflicting status".into());}p.metadata.status=ChangeKind::Deleted;set(&mut p.metadata.old_mode,v.into())?;}
        else if let Some(v)=line.strip_prefix("old mode "){set(&mut p.metadata.old_mode,v.into())?;}
        else if let Some(v)=line.strip_prefix("new mode "){set(&mut p.metadata.new_mode,v.into())?;}
        else if let Some(v)=line.strip_prefix("rename from ").or_else(||line.strip_prefix("copy from ")){if p.metadata.status!=ChangeKind::Modified{return Err("Conflicting status".into());}p.metadata.status=if line.starts_with("rename"){ChangeKind::Renamed}else{ChangeKind::Copied};set(&mut p.from,v.into())?;}
        else if let Some(v)=line.strip_prefix("rename to ").or_else(||line.strip_prefix("copy to ")){if p.metadata.status!=if line.starts_with("rename"){ChangeKind::Renamed}else{ChangeKind::Copied}{return Err("Conflicting rename/copy metadata".into());}set(&mut p.to,v.into())?;}
        else if let Some(v)=line.strip_prefix("similarity index "){let n=v.strip_suffix('%').and_then(|v|v.parse::<u8>().ok()).filter(|n|*n<=100).ok_or("Invalid similarity")?;set(&mut p.metadata.similarity,n)?;}
        else if line.starts_with("Binary files "){
            let old=if p.metadata.status==ChangeKind::Added{"/dev/null".to_owned()}else{format!("a/{}",p.old)};
            let new=if p.metadata.status==ChangeKind::Deleted{"/dev/null".to_owned()}else{format!("b/{}",p.new)};
            if p.metadata.binary||line!=format!("Binary files {old} and {new} differ"){return Err("Inconsistent binary file summary".into());}p.metadata.binary=true;
        }
        else if !(line.starts_with("index ")||line.starts_with("dissimilarity index ")){return Err(format!("Unsupported Git diff metadata: {}",line.chars().take(80).collect::<String>()));}
    }
    if let Some(p)=pending{finish(p,&mut files)?;}
    let spec=DiffSpec{title:title.into(),root,files,source_url:None};spec.validate_snapshot()?;Ok(spec)
}

impl DiffSpec {
    pub fn validate(&self) -> Result<(), String> {
        if self.files.len()>12 || self.files.iter().map(|f|f.patch.len()).sum::<usize>()>INLINE_PATCH_BYTES {return Err("Inline diff exceeds budget; use prepare_diff_review storage=snapshot".into());}
        self.validate_snapshot()
    }
    pub fn validate_snapshot(&self) -> Result<(), String> {
        if !short(&self.title,160) || !root_valid(&self.root) || !(1..=SNAPSHOT_MAX_FILES).contains(&self.files.len()) { return Err("Invalid diff title, root or file count".into()); }
        if let Some(url)=&self.source_url {crate::github_diff_ref::parse_url(url)?;}
        let mut paths=BTreeSet::new();let mut total=0;let mut lines=0;
        for file in &self.files {
            if !paths.insert(&file.path) { return Err(format!("Duplicate diff file: {}",file.path)); }
            total+=file.patch.len();
            if total>SNAPSHOT_PATCH_BYTES { return Err("Diff snapshot patch byte limit (2 MiB)".into()); }
            let patch=file.parse().map_err(|e|format!("{}: {e}",file.path))?;
            lines+=patch.hunks.iter().map(|h|h.lines.len()+1).sum::<usize>();
            if lines>SNAPSHOT_MAX_LINES{return Err("Diff snapshot row limit (200000)".into());}
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Better { Lower, Higher, #[default] Neutral }
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BenchmarkRow {
    pub label: String,
    pub baseline: Expr,
    pub candidate: Expr,
    #[serde(default)] pub unit: String,
    #[serde(default)] pub better: Better,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BenchmarkSpec {
    pub title: String,
    #[serde(default="baseline_label")] pub baseline_label: String,
    #[serde(default="candidate_label")] pub candidate_label: String,
    pub rows: Vec<BenchmarkRow>,
}
fn baseline_label()->String{"Baseline".into()} fn candidate_label()->String{"Candidate".into()}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict { Improved, Regressed, Neutral }
#[derive(Clone, Copy, Debug)]
pub struct Comparison { pub baseline:f64,pub candidate:f64,pub percent:Option<f64>,pub verdict:Verdict }
impl BenchmarkRow {
    pub fn evaluate(&self,vars:&dyn VarRead)->Result<Comparison,String>{
        let number=|e:&Expr| -> Result<f64,String> {e.eval(vars)?.num().filter(|n| n.is_finite()&&*n>=0.&&*n<=1e15).ok_or_else(||"Benchmark values must be finite nonnegative numbers ≤ 1e15".into())};
        let b=number(&self.baseline)?;let c=number(&self.candidate)?;
        let percent=if b>0. {let p=(c-b)/b*100.;p.is_finite().then_some(p)}else{None};
        let verdict=match self.better {Better::Lower if c<b=>Verdict::Improved,Better::Higher if c>b=>Verdict::Improved,Better::Lower if c>b=>Verdict::Regressed,Better::Higher if c<b=>Verdict::Regressed,_=>Verdict::Neutral};
        Ok(Comparison{baseline:b,candidate:c,percent,verdict})
    }
}
impl BenchmarkSpec {
    pub fn validate(&self)->Result<(),String>{
        if !short(&self.title,160)||!short(&self.baseline_label,64)||!short(&self.candidate_label,64)||!(1..=24).contains(&self.rows.len()){return Err("Invalid benchmark header or row count".into());}
        for row in &self.rows {
            if !short(&row.label,160)||row.unit.len()>32||row.unit.chars().any(char::is_control){return Err("Invalid benchmark row label or unit".into());}
            for e in [&row.baseline,&row.candidate] {e.validate_arity()?;if let Expr::Lit(v)=e{if !v.num().is_some_and(|n|n.is_finite()&&n>=0.&&n<=1e15){return Err("Invalid literal benchmark value".into());}}}
        }Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsl::parse;
    #[test] fn tree_constructs_implicit_dirs_and_rejects_collisions(){
        let good=r#"{"type":"file_tree","spec":{"title":"Project","entries":[{"path":"src/main.rs"},{"path":"src/lib.rs","status":"modified"},{"path":"src","directory":true}]}}"#;
        let crate::dsl::Node::FileTree{spec}=parse(good).unwrap() else{panic!()};let tree=spec.compile().unwrap();assert_eq!(tree.children["src"].children.len(),2);
        for path in ["../escape","/absolute","src//a","src/./a","C:/a","a:stream","src\\a","foo."]{assert!(!relative_path(path),"{path}");}
        assert!(parse(&good.replace(",\"directory\":true", "")).is_err());
        assert!(parse(&good.replace("src/lib.rs", "src/main.rs")).is_err());
        assert!(reveal_target(&Some("D:/Project".into()),"src/main.rs").is_some());assert!(reveal_target(&Some("D:/Project".into()),"../secret").is_none());
    }
    #[test] fn diff_counts_and_numbering(){
        let file=DiffFile{path:"src/a.rs".into(),old_path:None,patch:"@@ -7,2 +9,3 @@\n keep\n-old\n+new\n+extra\n\\ No newline at end of file\n".into(),metadata:None,notes:vec![]};
        let p=file.parse().unwrap();assert_eq!((p.additions,p.deletions),(2,1));let l=&p.hunks[0].lines;assert_eq!((l[0].old,l[0].new),(Some(7),Some(9)));assert_eq!((l[1].old,l[1].new),(Some(8),None));assert_eq!((l[3].old,l[3].new),(None,Some(11)));assert_eq!(l[4].kind,LineKind::Note);
        for bad in ["@@ -1,2 +1 @@\n-a\n+b\n","@@ -0 +1 @@\n-a\n+b\n","@@ -1 +1 @@\n-a\n+b\n+c\n","@@ -1 +1 @@\n\\ No newline at end of file\n-a\n+b\n","diff --git a/a b/a\n"] {let f=DiffFile{patch:bad.into(),..file.clone()};assert!(f.parse().is_err(),"{bad}");}
        let insertion=DiffFile{patch:"@@ -0,0 +1,2 @@\n+a\n+b\n".into(),..file};assert_eq!(insertion.parse().unwrap().additions,2);
    }
    #[test] fn imports_git_files_and_rejects_bad_snapshots(){
        let raw=concat!("diff --git a/src/a.rs b/src/a.rs\nindex 1111111..2222222 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,2 +1,3 @@\n-old\n+new\n+extra\n keep\n", "diff --git a/src/b.rs b/src/b.rs\nnew file mode 100644\n--- /dev/null\n+++ b/src/b.rs\n@@ -0,0 +1 @@\n+hello\n");
        let mut spec=import_git_patch("Review",None,raw).unwrap();
        assert_eq!(spec.files.len(),2);assert_eq!(spec.files[1].path,"src/b.rs");
        spec.files[0].notes.push(ReviewNote{side:ReviewSide::Old,line:1,text:"Old behavior".into()});
        spec.files[0].notes.push(ReviewNote{side:ReviewSide::New,line:2,text:"New behavior".into()});
        spec.validate().unwrap();
        let patch=spec.files[0].parse().unwrap();let pairs=split_rows(&patch.hunks[0]);
        assert_eq!(pairs.len(),3);assert_eq!(pairs[0].old.unwrap().text,"old");assert_eq!(pairs[0].new.unwrap().text,"new");assert!(pairs[1].old.is_none());assert_eq!(pairs[1].new.unwrap().new,Some(2));assert_eq!(pairs[2].old.unwrap().old,Some(2));assert_eq!(pairs[2].new.unwrap().new,Some(3));
        spec.files[0].notes[1].line=999;assert!(spec.validate().is_err());
        for bad in [raw.replace("+1,3", "+1,4"),raw.replace("+++ b/src/a.rs", "+++ b/../escape"),format!("{raw}diff --git a/image b/image\nBinary files a/image and b/other differ\n"),format!("{raw}[output truncated]")] {assert!(import_git_patch("Review",None,&bad).is_err());}
    }
    #[test] fn metadata_only_and_binary_summaries(){
        let raw=concat!("diff --git a/old.txt b/new.txt\nsimilarity index 100%\nrename from old.txt\nrename to new.txt\n", "diff --git a/image.png b/image.png\nindex 123..456 100644\nBinary files a/image.png and b/image.png differ\n", "diff --git a/run.sh b/run.sh\nold mode 100644\nnew mode 100755\n", "diff --git a/empty b/empty\nnew file mode 100644\nindex 000..123\n");
        let spec=import_git_patch("Metadata",None,raw).unwrap();assert_eq!(spec.files.len(),4);assert_eq!(spec.files[0].old_path.as_deref(),Some("old.txt"));assert_eq!(spec.files[0].metadata.as_ref().unwrap().status,ChangeKind::Renamed);assert!(spec.files[1].metadata.as_ref().unwrap().binary);assert_eq!(spec.files[2].metadata.as_ref().unwrap().new_mode.as_deref(),Some("100755"));assert_eq!(spec.files[3].metadata.as_ref().unwrap().status,ChangeKind::Added);assert!(spec.files.iter().all(|f|f.parse().unwrap().hunks.is_empty()));
        for bad in [raw.replace("rename to new.txt","rename to other.txt"),raw.replace("similarity index 100%","similarity index 99%"),raw.replace("new mode 100755","new mode 100644"),raw.replace("Binary files a/image.png and b/image.png differ","GIT binary patch\nliteral 4\nabc")]{assert!(import_git_patch("Bad",None,&bad).is_err(),"{bad}");}
        let mut bad=spec.clone();bad.files[0].notes.push(ReviewNote{side:ReviewSide::New,line:1,text:"No hunk".into()});assert!(bad.validate().is_err());
    }
    #[test] fn large_diff_uses_byte_budget_not_row_limit(){
        let raw=format!("diff --git a/a.rs b/a.rs\nnew file mode 100644\n--- /dev/null\n+++ b/a.rs\n@@ -0,0 +1,10000 @@\n{}","+x\n".repeat(10000));
        let spec=import_git_patch("Large review",None,&raw).unwrap();
        assert_eq!(spec.files[0].parse().unwrap().additions,10000);
        let node=serde_json::json!({"type":"diff","spec":spec});
        let message=format!("```agent-ui\n{node}\n```");
        assert!(message.len()>32768&&message.len()<65536);
        assert!(crate::message_format::validate(&message).valid);
        assert!(import_git_patch("Bad",None,&raw.replace("+1,10000","+1,10001")).is_err());
        assert!(import_git_patch("Too large",None,&raw.replace("+x\n","+xxxxx\n")).is_err());
        let oversized=serde_json::json!({"type":"text","text":"x".repeat(33000)}).to_string();
        assert!(crate::dsl::parse(&oversized).is_err());
    }
    #[cfg(feature="desktop")]
    #[test] fn native_alignment_skips_inserted_prefix(){
        let f=DiffFile{path:"a.rs".into(),old_path:None,patch:"@@ -1,2 +1,3 @@\n-let alpha = 1;\n-let beta = 2;\n+// inserted\n+let alpha = 42;\n+let beta = 3;\n".into(),metadata:None,notes:vec![]};
        let patch=f.parse().unwrap();let pairs=split_rows_with(&patch.hunks[0],rune_kit::diff::align_change_blocks);
        assert_eq!(pairs.len(),3);assert!(pairs[0].old.is_none());assert_eq!(pairs[1].old.unwrap().old,Some(1));assert_eq!(pairs[1].new.unwrap().new,Some(2));assert_eq!(pairs[2].old.unwrap().old,Some(2));assert_eq!(pairs[2].new.unwrap().new,Some(3));
    }
    #[test] fn review_notes_are_bound_to_actual_side(){
        let mut f=DiffFile{path:"a.rs".into(),old_path:None,patch:"@@ -7 +9 @@\n-old\n+new\n".into(),metadata:None,notes:vec![ReviewNote{side:ReviewSide::Old,line:9,text:"Wrong side".into()}]};
        assert!(f.parse().is_err());f.notes[0].side=ReviewSide::New;assert!(f.parse().is_ok());
    }
    #[test] fn benchmark_delta_direction_and_zero(){
        let mut r:BenchmarkRow=serde_json::from_str(r#"{"label":"latency","baseline":10,"candidate":8,"better":"lower"}"#).unwrap();let v=r.evaluate(&Vars::new()).unwrap();assert_eq!(v.percent,Some(-20.));assert_eq!(v.verdict,Verdict::Improved);r.better=Better::Higher;assert_eq!(r.evaluate(&Vars::new()).unwrap().verdict,Verdict::Regressed);r.baseline=serde_json::from_str("0").unwrap();assert_eq!(r.evaluate(&Vars::new()).unwrap().percent,None);
        assert!(parse(r#"{"type":"benchmark","spec":{"title":"Bad","rows":[{"label":"x","baseline":{"var":"missing"},"candidate":1}]}}"#).is_err());
        assert!(parse(r#"{"type":"benchmark","spec":{"title":"Bad","rows":[{"label":"x","baseline":-1,"candidate":1}]}}"#).is_err());
    }
}
