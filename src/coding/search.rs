use std::{fs, io::{BufRead,BufReader,Read}, path::Path, collections::BTreeSet, sync::LazyLock, time::{Duration,Instant}};
use serde::{Deserialize,Serialize};
use serde_json::{Value,json};
use regex::{Regex,RegexBuilder};
use ring::{digest,hmac,rand::{SystemRandom,SecureRandom}};

const MAX_ENTRIES:usize=80_000;
const MAX_DEPTH:usize=64;
const MAX_FILE:u64=16*1024*1024;
const PAGE_BYTES:u64=32*1024*1024;
const MAX_LINE:usize=1024*1024;
const RESPONSE_BYTES:usize=28*1024;
const TIME_LIMIT:Duration=Duration::from_secs(8);
const CURSOR_TTL:u64=900;

#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub(crate) struct Options {
    pub pattern_mode:String,
    pub mode:String,
    pub case_sensitive:bool,
    pub include:Vec<String>,
    pub exclude:Vec<String>,
    pub before:usize,
    pub after:usize,
    pub include_ignored:bool,
    pub cursor:Option<String>,
}
impl Default for Options{
    fn default()->Self{Self{pattern_mode:"literal".into(),mode:"matches".into(),case_sensitive:false,
        include:vec![],exclude:vec![],before:0,after:0,include_ignored:false,cursor:None}}
}
#[derive(Clone)]
struct Entry{path:String,dir:bool,len:u64,stamp:String}
#[derive(Default)]
struct Manifest{entries:Vec<Entry>,visited:usize,ignored:usize,protected:usize,links:usize,reasons:BTreeSet<String>}
struct Rule{regex:Regex,negative:bool,directory:bool,base:String}
fn glob(pattern:&str,anchored:bool)->Result<Regex,String>{
    if pattern.is_empty()||pattern.len()>512{return Err("Invalid glob length".into());}
    let mut s=if anchored{"^".to_owned()}else{"(?:^|/)".to_owned()};
    let mut chars=pattern.chars().peekable();
    while let Some(c)=chars.next(){
        match c{
            '*' if chars.peek()==Some(&'*')=>{
                chars.next();
                if chars.peek()==Some(&'/'){chars.next();s.push_str("(?:.*/)?");}else{s.push_str(".*");}
            },
            '*'=>s.push_str("[^/]*"),
            '?'=>s.push_str("[^/]"),
            '['=>{let mut items=String::new();let mut closed=false;
                for ch in chars.by_ref(){if ch==']'{closed=true;break;}items.push(ch);}
                if !closed||items.is_empty()||items.contains('/')||items.contains('\\'){return Err("Invalid glob character class".into());}
                if items.starts_with('!'){items.replace_range(..1,"^");}
                s.push('[');s.push_str(&items);s.push(']');
            },
            c=>s.push_str(&regex::escape(&c.to_string())),
        }
    }
    s.push('$');
    RegexBuilder::new(&s).size_limit(1024*1024).build().map_err(|e|format!("Invalid glob: {e}"))
}
fn rules(root:&Path,rel:&str,admit:&mut impl FnMut()->Result<(),String>,m:&mut Manifest)->Result<Vec<Rule>,String>{
    let p=if rel=="."{".gitignore".into()}else{format!("{rel}/.gitignore")};
    // If absent there is no local rule file. Other failures remain visible as an incomplete traversal.
    let candidate=root.join(&p);
    match fs::symlink_metadata(&candidate){
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(vec![]),
        Err(_)=>{m.reasons.insert("ignore_read_error".into());return Ok(vec![]);}
        Ok(_)=>{}
    }
    admit()?;
    let raw=(||{
        let p=crate::managed_path::target_file(root,&p)?;
        let f=crate::managed_path::checked_open(&p)?;
        let mut b=Vec::new();f.take(65_537).read_to_end(&mut b).map_err(|e|e.to_string())?;
        if b.len()>65_536{return Err("ignore file too large".to_owned());}
        String::from_utf8(b).map_err(|e|e.to_string())
    })();
    let Ok(raw)=raw else{m.reasons.insert("ignore_read_error".into());return Ok(vec![])};
    let mut out=Vec::new();
    for line in raw.lines(){
        let line=line.trim_end();
        if line.is_empty()||line.starts_with('#'){continue;}
        // Escaped trailing spaces, escaped metacharacters and global git excludes
        // are deliberately not silently claimed as complete gitignore semantics.
        if line.contains('\\')||out.len()>=256{m.reasons.insert("unsupported_ignore_rule".into());continue;}
        let (negative,line)=if let Some(s)=line.strip_prefix('!'){(true,s)}else{(false,line)};
        let directory=line.ends_with('/');
        let pat=line.trim_end_matches('/');
        let anchored=pat.starts_with('/')||pat.contains('/');
        match glob(pat.trim_start_matches('/'),anchored){
            Ok(regex)=>out.push(Rule{regex,negative,directory,base:rel.to_owned()}),
            Err(_)=>{m.reasons.insert("unsupported_ignore_rule".into());}
        }
    }
    Ok(out)
}
fn ignored(rules:&[Rule],path:&str,dir:bool)->bool{
    let mut value=false;
    for rule in rules{
        let relative=if rule.base=="."{Some(path)}else{path.strip_prefix(&rule.base).and_then(|s|s.strip_prefix('/'))};
        if (!rule.directory||dir)&&relative.is_some_and(|s|rule.regex.is_match(s)){value=!rule.negative;}
    }
    value
}
fn stamp(meta:&fs::Metadata)->String{
    let modified=meta.modified().ok().and_then(|t|t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|t|t.as_nanos()).unwrap_or_default();
    format!("{}:{modified}",meta.len())
}
fn walk(root:&Path,rel:&str,depth:usize,opts:&Options,active:&mut Vec<Rule>,m:&mut Manifest,
        deadline:Instant,admit:&mut impl FnMut()->Result<(),String>)->Result<(),String>{
    if depth>MAX_DEPTH{m.reasons.insert("depth_limit".into());return Ok(());}
    if m.visited>=MAX_ENTRIES||Instant::now()>=deadline{
        m.reasons.insert("manifest_budget".into());return Ok(());
    }
    admit()?;
    let verified=crate::managed_path::target_dir(root,rel)?;
    let base=active.len();
    if !opts.include_ignored{active.extend(rules(root,rel,admit,m)?);}
    let mut found=Vec::new();
    for item in fs::read_dir(&verified).map_err(crate::managed_path::directory_io_error)?{
        if m.visited>=MAX_ENTRIES||Instant::now()>=deadline{m.reasons.insert("manifest_budget".into());break;}
        m.visited+=1;
        let Ok(item)=item else{m.reasons.insert("directory_entry_error".into());continue};
        let Ok(name)=item.file_name().into_string() else{m.reasons.insert("non_utf8_path".into());continue};
        if crate::managed_path::relative_source(&name).is_err(){m.protected+=1;continue;}
        let full=if rel=="."{name}else{format!("{rel}/{name}")};
        if crate::managed_path::relative_source(&full).is_err(){m.protected+=1;continue;}
        let Ok(meta)=fs::symlink_metadata(item.path()) else{m.reasons.insert("metadata_error".into());continue};
        if crate::managed_path::is_link(&meta){m.links+=1;continue;}
        if !meta.is_dir()&&!meta.is_file(){m.protected+=1;continue;}
        if ignored(active,&full,meta.is_dir()){m.ignored+=1;continue;}
        found.push(Entry{path:full,dir:meta.is_dir(),len:meta.len(),stamp:stamp(&meta)});
    }
    if crate::managed_path::target_dir(root,rel)?!=verified{return Err("Workspace directory changed during search".into());}
    found.sort_by(|a,b|a.path.cmp(&b.path));
    for entry in found{
        let sub=entry.dir.then(||entry.path.clone());
        m.entries.push(entry);
        if let Some(sub)=sub{
            match walk(root,&sub,depth+1,opts,active,m,deadline,admit){
                Ok(())=>{},
                Err(e)=>{active.truncate(base);return Err(e);}
            }
        }
        if m.reasons.contains("manifest_budget"){break;}
    }
    active.truncate(base);
    Ok(())
}
#[derive(Serialize,Deserialize)]
struct Cursor{key:String,manifest:String,file:usize,line:usize,expires:u64,reasons:BTreeSet<String>}
static KEY:LazyLock<Result<hmac::Key,String>>=LazyLock::new(||{
    let mut bytes=[0u8;32];SystemRandom::new().fill(&mut bytes).map_err(|_|"Cursor signing unavailable".to_owned())?;
    Ok(hmac::Key::new(hmac::HMAC_SHA256,&bytes))
});
fn decode_cursor(token:&str,key:&str,manifest:&str)->Result<Cursor,String>{
    if token.len()>1024{return Err("Invalid search cursor".into());}
    let (body,tag)=token.split_once('.').ok_or("Invalid search cursor")?;
    let tag=crate::approval::decode(tag)?;
    hmac::verify(KEY.as_ref().map_err(Clone::clone)?,body.as_bytes(),&tag).map_err(|_|"Invalid search cursor".to_owned())?;
    let c:Cursor=serde_json::from_slice(&crate::approval::decode(body)?).map_err(|_|"Invalid search cursor")?;
    if c.expires<crate::approval::now()||c.key!=key{return Err("Search cursor expired or belongs to another request/assignment".into());}
    if c.manifest!=manifest{return Err("Search continuation is stale: workspace changed; restart search".into());}
    Ok(c)
}
fn encode_cursor(key:&str,manifest:&str,file:usize,line:usize,reasons:&BTreeSet<String>)->Result<String,String>{
    let c=Cursor{key:key.into(),manifest:manifest.into(),file,line,expires:crate::approval::now()+CURSOR_TTL,reasons:reasons.clone()};
    let body=crate::approval::b64(&serde_json::to_vec(&c).map_err(|e|e.to_string())?);
    let tag=hmac::sign(KEY.as_ref().map_err(Clone::clone)?,body.as_bytes());
    Ok(format!("{body}.{}",crate::approval::b64(tag.as_ref())))
}
fn fragment(s:&str,start:usize)->String{
    let mut from=start.saturating_sub(100);while !s.is_char_boundary(from){from-=1;}
    s[from..].chars().take(240).collect()
}
fn line_preview(s:&str)->String{s.chars().take(160).collect()}
fn read_lines(root:&Path,entry:&Entry,admit:&mut impl FnMut()->Result<(),String>)->Result<Option<Vec<String>>,String>{
    let target=crate::managed_path::target_file(root,&entry.path)?;
    admit()?;
    let file=crate::managed_path::checked_open(&target)?;
    let meta=file.metadata().map_err(|e|e.to_string())?;
    if stamp(&meta)!=entry.stamp{return Err("Search continuation stale: file changed".into());}
    if meta.len()>MAX_FILE{return Err("file_size_limit".into());}
    let mut reader=BufReader::new(file);
    let mut lines=Vec::new();let mut read=0u64;let mut raw=Vec::new();
    loop{
        raw.clear();
        // Keep per-line allocation bounded, even if a file changes after metadata check.
        let n=reader.by_ref().take(MAX_LINE as u64+1).read_until(b'\n',&mut raw).map_err(|e|e.to_string())?;
        if n==0{break;}
        read+=n as u64;
        if n>MAX_LINE||read>MAX_FILE{return Err("line_or_file_size_limit".into());}
        if raw.contains(&0){return Ok(None);}
        let Ok(text)=std::str::from_utf8(&raw) else{return Ok(None)};
        let text=text.strip_suffix('\n').unwrap_or(text);
        if lines.len()>=250_000{return Err("line_or_file_size_limit".into());}
        lines.push(text.strip_suffix('\r').unwrap_or(text).to_owned());
        if lines.len()%512==0{admit()?;}
    }
    if stamp(&reader.get_ref().metadata().map_err(|e|e.to_string())?)!=entry.stamp{
        return Err("Search continuation stale: file changed".into());
    }
    admit()?;
    Ok(Some(lines))
}

pub(super) fn run(root:&Path,path:&str,needle:&str,scope:&str,limit:usize,opts:&Options,assignment_key:&str,
                  admit:&mut impl FnMut()->Result<(),String>)->Result<String,String>{
    if needle.trim().is_empty()||needle.len()>1024||needle.chars().any(char::is_control)||!(1..=100).contains(&limit)
        || !matches!(scope,"path"|"text")||!matches!(opts.mode.as_str(),"matches"|"files"|"count"|"statistics")
        ||!matches!(opts.pattern_mode.as_str(),"literal"|"regex")||opts.before>5||opts.after>5
        ||opts.include.len()>16||opts.exclude.len()>16{
        return Err("Invalid search parameters".into());
    }
    let pattern=if opts.pattern_mode=="literal"{regex::escape(needle)}else{needle.into()};
    let matcher=RegexBuilder::new(&pattern).case_insensitive(!opts.case_sensitive).size_limit(2*1024*1024)
        .build().map_err(|e|format!("Invalid search expression: {e}"))?;
    let compile_globs=|paths:&[String]|paths.iter().map(|p|glob(p,!p.starts_with("**/")&&p.contains('/'))).collect::<Result<Vec<_>,_>>();
    let include=compile_globs(&opts.include)?;let exclude=compile_globs(&opts.exclude)?;
    let deadline=Instant::now()+TIME_LIMIT;
    let mut m=Manifest::default();
    let mut active=Vec::new();
    walk(root,path,0,opts,&mut active,&mut m,deadline,admit)?;
    m.entries.sort_by(|a,b|a.path.cmp(&b.path));
    if m.reasons.contains("manifest_budget") {return Ok(json!({"matches":[],"complete":false,"stop_reasons":m.reasons,
        "search_scope":{"root":".","path":path,"path_kind":"approved_workspace_relative"},"searched_roots":[path],"entries_scanned":m.visited,"next_cursor":null}).to_string());}
    let mut digest=digest::Context::new(&digest::SHA256);
    for e in &m.entries{digest.update(e.path.as_bytes());digest.update(&[0,e.dir as u8]);digest.update(e.stamp.as_bytes());digest.update(&[0]);}
    let manifest=crate::approval::b64(digest.finish().as_ref());
    let mut params=opts.clone();params.cursor=None;
    let key=crate::approval::b64(&crate::approval::hash(&serde_json::to_vec(&json!([root,assignment_key,path,needle,scope,params])).map_err(|e|e.to_string())?));
    let(mut file,mut line)=(0,0);
    if let Some(token)=&opts.cursor{
        let c=decode_cursor(token,&key,&manifest)?;file=c.file;line=c.line;m.reasons.extend(c.reasons);
        if file>=m.entries.len(){return Err("Invalid search cursor".into());}
    }
    let mut results=Vec::new();let mut wire=0usize;let mut bytes=0u64;let mut skipped=0;let mut binary=0;let mut count=0usize;
    while file<m.entries.len(){
        if Instant::now()>=deadline&&bytes>0{break;}
        let e=&m.entries[file];
        if (!include.is_empty()&&!include.iter().any(|r|r.is_match(&e.path)))||exclude.iter().any(|r|r.is_match(&e.path)){
            file+=1;line=0;continue;
        }
        let mut entries=Vec::new();
        if scope=="path"{
            if matcher.is_match(&e.path){entries.push((0,json!({"path":e.path,"kind":if e.dir{"directory"}else{"file"}}),1));}
        }else if !e.dir{
            if e.len>MAX_FILE{skipped+=1;m.reasons.insert("file_size_limit".into());file+=1;line=0;continue;}
            if bytes+e.len>PAGE_BYTES&&bytes>0{break;}
            bytes+=e.len;
            match read_lines(root,e,admit){
                Ok(Some(lines))=>{
                    if opts.mode=="files"||opts.mode=="count"||opts.mode=="statistics" {
                        let found=lines.iter().filter(|s|matcher.is_match(s)).count();
                        if found>0{entries.push((0,json!({"path":e.path,"count":found}),found));}
                    }else{
                        for (i,s) in lines.iter().enumerate().skip(line){
                            if let Some(hit)=matcher.find(s){
                                let before=lines[i.saturating_sub(opts.before)..i].iter().map(|s|line_preview(s)).collect::<Vec<_>>();
                                let after=lines[i+1..(i+1+opts.after).min(lines.len())].iter().map(|s|line_preview(s)).collect::<Vec<_>>();
                                entries.push((i,json!({"path":e.path,"line":i+1,"byte_column":hit.start()+1,
                                    "text":fragment(s,hit.start()),"context_before":before,"context_after":after}),1));
                                if entries.len()>=limit+1{break;}
                            }
                        }
                    }
                },
                Ok(None)=>{binary+=1;},
                Err(e) if e.starts_with("Search continuation stale")=>return Err(e),
                Err(e) if e=="line_or_file_size_limit"||e=="file_size_limit"=>{skipped+=1;m.reasons.insert("line_or_file_size_limit".into());},
                Err(e)=>{admit()?;let _=e;skipped+=1;m.reasons.insert("file_read_error".into());},
            }
        }
        let mut paused=false;
        for (i,row,hits) in entries{
            let size=row.to_string().len()+1;
            if results.len()>=limit||wire+size>RESPONSE_BYTES{
                line=i;paused=true;break;
            }
            wire+=size;count+=hits;results.push(row);
        }
        if paused{break;}
        file+=1;line=0;
        if results.len()>=limit{break;}
    }
    admit()?;
    let next=if file<m.entries.len(){Some(encode_cursor(&key,&manifest,file,line,&m.reasons)?)}else{None};
    if next.is_some(){m.reasons.insert("page_budget".into());}
    Ok(json!({"matches":results,"complete":next.is_none()&&m.reasons.is_empty(),"entries_scanned":m.visited,
        "bytes_scanned_page":bytes,"matched_lines_page":count,"ignored_entries":m.ignored,"protected_entries":m.protected,
        "links_excluded":m.links,"binary_or_non_utf8_excluded_page":binary,"oversized_or_non_text_skipped":skipped+binary,
        "stop_reasons":m.reasons,"next_cursor":next,"column_unit":"one_based_utf8_bytes",
        "search_scope":{"root":".","path":path,"path_kind":"approved_workspace_relative"},"searched_roots":[path]}).to_string())
}
