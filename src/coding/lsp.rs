use serde::{Deserialize, Serialize};
use serde_json::{Value,json};
use std::path::{Path,PathBuf};

#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Query {
    pub kind:String,
    #[serde(default)] pub path:Option<String>,
    #[serde(default)] pub line:Option<u32>,
    #[serde(default)] pub column_utf16:Option<u32>,
    #[serde(default)] pub query:Option<String>,
    #[serde(default)] pub path_prefix:Option<String>,
    #[serde(default)] pub limit:Option<u32>,
    #[serde(default)] pub cursor:Option<String>,
}
pub(crate) fn validate(server:Server,q:&[Query])->Result<(),String>{
    if q.is_empty()||q.len()>8{return Err("LSP navigation accepts 1вЂ“8 queries".into());}
    for x in q{
        if x.kind!="references"&&(x.path_prefix.is_some()||x.limit.is_some()||x.cursor.is_some()){
            return Err("path_prefix, limit and cursor are only valid for references".into());
        }
        if let Some(prefix)=&x.path_prefix{
            if prefix.len()>512{return Err("Reference path_prefix exceeds 512 bytes".into());}
            crate::managed_path::relative_source(prefix)?;
        }
        if x.limit.is_some_and(|n|!(1..=64).contains(&n))||x.cursor.as_ref().is_some_and(|v|v.is_empty()||v.len()>256){
            return Err("Reference limit must be 1..64; cursor must be next_cursor from a previous page".into());
        }
        match x.kind.as_str(){
            "workspace_symbols" if x.path.is_none()&&x.line.is_none()&&x.column_utf16.is_none()
                &&x.query.as_ref().is_some_and(|s|!s.trim().is_empty()&&s.len()<=128)=>{},
            "definition"|"references"|"implementation"|"hover"|"incoming_calls"|"outgoing_calls" if x.line.is_some()&&x.column_utf16.is_some()&&x.query.is_none()=>{
                let p=x.path.as_deref().ok_or("Missing source path")?;
                crate::managed_path::relative_source(p)?;
                if server.language(p).is_none(){return Err("Source extension is unsupported by this LSP server".into());}
            }
            "diagnostics" if x.line.is_none()&&x.column_utf16.is_none()&&x.query.is_none()=>{
                let p=x.path.as_deref().ok_or("Missing source path")?;
                crate::managed_path::relative_source(p)?;
                if server.language(p).is_none(){return Err("Source extension is unsupported by this LSP server".into());}
            }
            _=>return Err("Invalid LSP query; use zero-based UTF-16 line/column for position queries".into()),
        }
    }
    Ok(())
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="kebab-case")]
pub(crate) enum Server { #[default] RustAnalyzer, Clangd }
impl Server {
    pub(crate) fn name(self)->&'static str{match self{Self::RustAnalyzer=>"rust-analyzer",Self::Clangd=>"clangd"}}
    fn language(self,path:&str)->Option<&'static str>{
        let ext=Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
        match (self,ext.as_str()){
            (Self::RustAnalyzer,"rs")=>Some("rust"),
            (Self::Clangd,"c")=>Some("c"),
            (Self::Clangd,"cc"|"cpp"|"cxx"|"h"|"hh"|"hpp"|"hxx")=>Some("cpp"),
            _=>None,
        }
    }
    #[cfg(windows)]
    fn candidate(self)->Option<PathBuf>{
        let p=match self{
            Self::RustAnalyzer=>{
                let root=std::env::var_os("RUSTUP_HOME").map(PathBuf::from)
                    .or_else(||std::env::var_os("USERPROFILE").map(|x|PathBuf::from(x).join(".rustup")))?;
                root.join("toolchains").join(if cfg!(target_arch="aarch64"){"stable-aarch64-pc-windows-msvc"}else{"stable-x86_64-pc-windows-msvc"}).join("bin/rust-analyzer.exe")
            }
            Self::Clangd=>PathBuf::from(std::env::var_os("ProgramFiles")?).join("LLVM/bin/clangd.exe"),
        };
        p.is_absolute().then_some(p).filter(|p|p.is_file())
    }
}
/// Discover the actual supported adapters, without pretending a process or
/// any particular project has already been initialized. Launch on demand.
pub(crate) fn capabilities()->Value{
    json!({"tool":"managed_lsp","server_choices":["rust-analyzer","clangd"],"project_argument":"explicit_or_selected_chat_project","initialization":"lazy_on_request","profile_required":"full","requires_current_verified_owner_instruction":true,"max_idle_sessions":4,"idle_ttl_ms":60000,"max_session_age_ms":300000,"max_batch_source_bytes":67108864,"max_outgoing_frame_bytes":67108864,"max_incoming_frame_bytes":4194304})
}
#[cfg(windows)]
mod native {
use super::*;
use std::{collections::{BTreeMap,BTreeSet},io::{BufRead,BufReader,Read,Write},sync::{Mutex,mpsc,atomic::{AtomicBool,Ordering}},time::{Duration,Instant}};
const FRAME:usize=4*1024*1024; // analyzer incoming response memory budget
const OUT_FRAME:usize=64*1024*1024; // full-text LSP notification wire limit
const DOCS_BYTES:usize=64*1024*1024; // aggregate resident input source bytes per batch
const EXCLUDED:[&str;7]=["target","vendor","vendor-rune","rune_candidates",".git","evidence","node_modules"];
const MAX_ROW:usize=8192;

fn file_url(path:&Path)->Result<String,String>{
    let s=path.to_str().ok_or("Non-Unicode path")?;
    let p=Path::new(s.strip_prefix(r"\\?\").unwrap_or(s));
    url::Url::from_file_path(p).map(|u|u.to_string()).map_err(|_|"Invalid local file URI".into())
}
fn rel_path(root:&Path,uri:&str)->Option<String>{
    let url=url::Url::parse(uri).ok()?;
    if url.scheme()!="file"||url.host_str().is_some()||url.query().is_some()||url.fragment().is_some(){return None;}
    let p=url.to_file_path().ok()?;
    let canonical=crate::project_context::canonical_existing(&p).ok()?;
    if !p.to_str()?.eq_ignore_ascii_case(canonical.to_str()?){return None;}
    let r=canonical.strip_prefix(root).ok()?.to_str()?.replace('\\',"/");
    if r.split('/').next().is_some_and(|part|EXCLUDED.iter().any(|e|part.eq_ignore_ascii_case(e))){return None;}
    let checked=crate::managed_path::target_file(root,&r).ok()?;
    // Refuse a URI that resolves through a different alias, including reparse points.
    if checked!=canonical{return None;}
    Some(r)
}
fn location(root:&Path,v:&Value)->Option<Value>{
    let u=v.get("uri").or_else(||v.get("targetUri"))?.as_str()?;
    let r=v.get("range").or_else(||v.get("targetSelectionRange"))?;
    Some(json!({"path":rel_path(root,u)?,"range":range(r)?}))
}
fn range(v:&Value)->Option<Value>{
   let p=|v:&Value|Some(json!({"line":v.get("line")?.as_u64()?.min(u32::MAX as u64),"column_utf16":v.get("character")?.as_u64()?.min(u32::MAX as u64)}));
   Some(json!({"start":p(&v["start"])?,"end":p(&v["end"])?}))
}
fn text(v:&Value)->Option<String>{
    let s=v.as_str().or_else(||v.get("value").and_then(Value::as_str))?;
    // Do not return embedded file URI or absolute Windows path from analyzer docs.
    if s.contains("file:")||s.as_bytes().windows(3).any(|w|w[0].is_ascii_alphabetic()&&w[1]==b':'&&matches!(w[2],b'/'|b'\\'))||s.contains("\\\\"){return None;}
    Some(s.chars().take(4000).collect())
}
fn sanitized(root:&Path,kind:&str,v:&Value)->Value{
    let mut skipped=0;let mut rows=Vec::new();
    if kind=="hover"{
       let c=&v["contents"];let items=if let Some(a)=c.as_array(){a.iter().collect::<Vec<_>>()}else{vec![c]};
       for item in items {if let Some(s)=text(item){rows.push(json!({"text":s}));}else if !item.is_null(){skipped+=1;}}
    }else{
       let items=if kind=="diagnostics"{v.get("items").and_then(Value::as_array).map(|a|a.iter().collect::<Vec<_>>()).unwrap_or_default()}
       else if let Some(a)=v.as_array(){a.iter().collect()}else if v.is_null(){vec![]}else{vec![v]};
       for item in items{
           if rows.len()>=100{skipped+=1;continue;}
           let row=if kind=="workspace_symbols"{
               (||Some(json!({"name":text(&item["name"])?,"kind":item["kind"].as_u64()?,"location":location(root,&item["location"])?})))()
           }else if kind=="diagnostics"{
               (||Some(json!({"range":range(&item["range"])?,"severity":item["severity"].as_u64(),"message":text(&item["message"])?})))()
           }else if matches!(kind,"incoming_calls"|"outgoing_calls"){
               let node=&item[if kind=="incoming_calls"{"from"}else{"to"}];
               (||Some(json!({"name":text(&node["name"])?,"kind":node["kind"].as_u64()?,"location":location(root,node)?,
                   "from_ranges":item["fromRanges"].as_array()?.iter().take(100).filter_map(range).collect::<Vec<_>>()})))()
           }else{location(root,item)};
           if let Some(row)=row{rows.push(row)}else{skipped+=1;}
       }
    }
    while serde_json::to_vec(&rows).map_or(true,|x|x.len()>MAX_ROW){if rows.pop().is_none(){break;}skipped+=1;}
    json!({"status":"ok","items":rows,"omitted":skipped,"complete":skipped==0})
}
// A continuation is not a cached grant. Every page reruns the same authorized
// LSP query, checks every returned URI, and authenticates a stable ordering of
// the current available result. No server-wide mutable cursor cache.
const REFERENCE_SCAN_MAX:usize=8192;
const REFERENCE_PATH_MAX:usize=4096;
static REFERENCE_CURSOR_KEY:std::sync::LazyLock<Result<ring::hmac::Key,String>>=std::sync::LazyLock::new(||{
    use ring::rand::{SecureRandom,SystemRandom};
    let mut secret=[0u8;32];SystemRandom::new().fill(&mut secret).map_err(|_|"Reference cursor signing unavailable".to_owned())?;
    Ok(ring::hmac::Key::new(ring::hmac::HMAC_SHA256,&secret))
});
#[derive(Serialize,PartialEq,Eq,PartialOrd,Ord)]
struct RefRow{path:String,start_line:u64,start_column:u64,end_line:u64,end_column:u64}
impl RefRow{
    fn json(&self)->Value{json!({"path":self.path,"range":{"start":{"line":self.start_line,"column_utf16":self.start_column},"end":{"line":self.end_line,"column_utf16":self.end_column}}})}
}
fn reference_page(root:&Path,server:Server,lease_key:&str,graph:Option<&str>,q:&Query,source:&str,v:&Value,
    mut check:impl FnMut()->Result<(),String>)->Result<Value,String>{
    let empty=Vec::new();
    let Some(items)=v.as_array().or_else(||v.is_null().then_some(&empty)) else{
        return Ok(json!({"status":"unavailable","reason":"Unexpected analyzer references result","complete":false}));
    };
    let unscanned=items.len().saturating_sub(REFERENCE_SCAN_MAX);
    let mut resolved=BTreeMap::<String,Option<String>>::new();
    let mut rows=BTreeSet::<RefRow>::new();
    let mut omitted=0usize;let mut filtered=0usize;let mut duplicates=0usize;let mut oversized=0usize;
    for (i,item) in items.iter().take(REFERENCE_SCAN_MAX).enumerate(){
        if i%64==0{check()?;}
        let Some(uri)=item.get("uri").or_else(||item.get("targetUri")).and_then(Value::as_str) else{omitted+=1;continue};
        let path=resolved.entry(uri.to_owned()).or_insert_with(||rel_path(root,uri));
        let Some(path)=path.as_ref() else{omitted+=1;continue};
        if let Some(prefix)=q.path_prefix.as_deref(){
            if path!=prefix&&!path.strip_prefix(prefix).is_some_and(|tail|tail.starts_with('/')){filtered+=1;continue;}
        }
        let Some(r)=item.get("range").or_else(||item.get("targetSelectionRange")) else {omitted+=1;continue};
        let at=|point:&Value,key:&str|point.get(key)?.as_u64().filter(|v|*v<=u32::MAX as u64);
        let Some((sl,sc,el,ec))=(||Some((at(&r["start"],"line")?,at(&r["start"],"character")?,at(&r["end"],"line")?,at(&r["end"],"character")?)))() else {omitted+=1;continue};
        if (el,ec)<(sl,sc){omitted+=1;continue;}
        let row=RefRow{path:path.clone(),start_line:sl,start_column:sc,end_line:el,end_column:ec};
        if path.len()>REFERENCE_PATH_MAX||serde_json::to_vec(&row.json()).map_or(true,|v|v.len()+2>MAX_ROW){oversized+=1;continue;}
        if !rows.insert(row){duplicates+=1;}
    }
    check()?;
    // Digest the whole checked/filtered result, not only the current page.
    let rows:Vec<_>=rows.into_iter().collect();
    let limit=q.limit.unwrap_or(64) as usize;
    let key=REFERENCE_CURSOR_KEY.as_ref().map_err(Clone::clone)?;
    let source_hash=crate::approval::b64(&crate::approval::hash(source.as_bytes()));
    let material=serde_json::to_vec(&(("agent-chat/lsp-reference-page/v1",lease_key,server,graph,&q.path,q.line,q.column_utf16,&q.path_prefix,limit,source_hash),(items.len(),unscanned,omitted,filtered,duplicates,oversized),&rows))
        .map_err(|_|"Reference cursor serialization failed")?;
    let snapshot=crate::approval::hash(&material);
    let cursor_data=|offset:usize|{let mut body=snapshot.to_vec();body.extend_from_slice(&(offset as u64).to_le_bytes());body};
    let mut offset=0usize;
    if let Some(cursor)=&q.cursor{
        let valid=(||{
            let (n,tag)=cursor.split_once('.')?;
            let n=n.parse::<usize>().ok()?;
            if n==0||n>=rows.len(){return None;}
            let tag=crate::approval::decode(tag).ok()?;
            ring::hmac::verify(key,&cursor_data(n),&tag).ok()?;
            Some(n)
        })();
        let Some(n)=valid else{return Ok(json!({"status":"stale_cursor","reason":"Reference continuation changed, expired, or belongs to another query; restart without cursor","items":[],"next_cursor":null,"complete":false,"page_complete":false}));};
        offset=n;
    }
    let mut page=Vec::new();let mut bytes=2usize;
    for row in rows.iter().skip(offset).take(limit){
        let item=row.json();let n=serde_json::to_vec(&item).map_err(|_|"Reference page serialization failed")?.len()+usize::from(!page.is_empty());
        if bytes+n>MAX_ROW{break;}
        bytes+=n;page.push(item);
    }
    let next=offset+page.len();
    let remaining=rows.len().saturating_sub(next);
    let next_cursor=(remaining>0).then(||format!("{next}.{}",crate::approval::b64(ring::hmac::sign(key,&cursor_data(next)).as_ref())));
    let page_complete=remaining==0;
    let available_complete=unscanned==0&&omitted==0&&oversized==0;
    Ok(json!({"status":"ok","items":page,"omitted":omitted+oversized+unscanned+remaining,
        "analyzer_returned":items.len(),"matched_visible":rows.len(),"page_offset":offset,"returned":page.len(),
        "remaining_visible":remaining,"filtered_out":filtered,"duplicate_locations":duplicates,"omitted_outside_or_invalid":omitted,
        "omitted_oversized":oversized,"unscanned":unscanned,"next_cursor":next_cursor,"page_complete":page_complete,
        "available_complete":available_complete,"complete":page_complete&&available_complete&&server==Server::RustAnalyzer,
        "path_prefix":q.path_prefix,"snapshot_basis":"rerun_available_result_and_query_document; not immutable workspace snapshot"}))
}
fn diagnostic_scope(mut r:Value)->Value{
    r["diagnostics_scope"]=json!("analyzer_native_only");
    r["compiler_check"]=json!(false);
    r["native_items_complete"]=r["complete"].clone();
    r["complete"]=json!(false);
    if r["status"]=="ok"&&r["items"].as_array().is_some_and(|v|v.is_empty()){
        r["status"]=json!("partial");
        r["reason"]=json!("No analyzer-native items; compiler checks not run");
    }
    r
}
fn read_frame(r:&mut impl BufRead)->Result<Value,String>{
    let mut len=None; let mut total=0;
    loop{
        let mut line=Vec::new();let n=(&mut *r).take(1025).read_until(b'\n',&mut line).map_err(|_|"Analyzer pipe read failed")?;
        if n==0||n>1024{return Err("Invalid analyzer frame header".into());}
        total+=n;if total>4096{return Err("Analyzer header too large".into());}
        if line==b"\r\n"||line==b"\n"{break;}
        let s=std::str::from_utf8(&line).map_err(|_|"Invalid analyzer header")?;
        if let Some(v)=s.strip_prefix("Content-Length:"){if len.is_some(){return Err("Duplicate analyzer frame size".into());}len=v.trim().parse::<usize>().ok();}
    }
    let len=len.filter(|x|*x>0&&*x<=FRAME).ok_or("Analyzer frame outside budget")?;
    let mut b=vec![0;len];r.read_exact(&mut b).map_err(|_|"Analyzer frame incomplete")?;
    serde_json::from_slice(&b).map_err(|_|"Invalid analyzer JSON".into())
}
fn read_doc(root:&Path,p:&str)->Result<(String,String),String>{
    let path=crate::managed_path::target_file(root,p)?;
    let uri=file_url(&path)?;
    let mut b=Vec::new();crate::managed_path::checked_open(&path)?.take(DOCS_BYTES as u64+1).read_to_end(&mut b).map_err(|_|"LSP source read failed")?;
    if b.len()>DOCS_BYTES{return Err("LSP source exceeds aggregate 64 MiB resident document budget".into());}
    Ok((uri,String::from_utf8(b).map_err(|_|"LSP source must be UTF-8")?))
}
fn valid_position(s:&str,line:u32,col:u32)->bool{
    let Some(l)=s.split('\n').nth(line as usize) else{return false;};
    let mut n=0;for c in l.trim_end_matches('\r').chars(){if n==col{return true;}n+=c.len_utf16() as u32;}
    n==col
}
struct Session {
    tx:mpsc::SyncSender<Vec<u8>>,rx:mpsc::Receiver<Result<Value,String>>,
    child:crate::windows_pty::Child,server:Server,settings:Value,ready:bool,pull:bool,health:String,
    graph_loaded:bool,autoreload_disabled:bool,config_generation:u64,
    published:BTreeMap<String,Value>,root:PathBuf,diagnostics_uris:BTreeSet<String>,
    docs:BTreeMap<String,(String,String,u64)>,next_id:u64,
    created:Instant,id:String,fingerprint:Option<String>,version:Option<String>,features:Value,
}
struct Rpc<'a,F:FnMut()->Result<(),String>>{
    session:&'a mut Session,admit:&'a mut F,cancel:&'a AtomicBool,
    deadline:Instant,last_check:Instant,closed:&'a AtomicBool,
}
impl<F:FnMut()->Result<(),String>> std::ops::Deref for Rpc<'_,F>{
    type Target=Session;fn deref(&self)->&Session{self.session}
}
impl<F:FnMut()->Result<(),String>> std::ops::DerefMut for Rpc<'_,F>{
    fn deref_mut(&mut self)->&mut Session{self.session}
}
impl<F:FnMut()->Result<(),String>> Rpc<'_,F>{
    fn check(&mut self)->Result<(),String>{
        if self.cancel.load(Ordering::Acquire)||self.closed.load(Ordering::Acquire){return Err("CANCELLED_ANALYZER".into());}
        if Instant::now()>=self.deadline{return Err("LSP deadline exceeded; no semantic result".into());}
        if self.last_check.elapsed()>=Duration::from_millis(250){(self.admit)()?;self.last_check=Instant::now();}
        Ok(())
    }
    fn send(&mut self,v:Value)->Result<(),String>{
        self.check()?;
        // Actual serialized outgoing frame, not the local file size, defines the transport budget.
        struct Bounded(Vec<u8>);
        impl Write for Bounded{fn write(&mut self,b:&[u8])->std::io::Result<usize>{if self.0.len().saturating_add(b.len())>OUT_FRAME{return Err(std::io::Error::other("Analyzer outgoing frame exceeds 64 MiB transport budget"));}self.0.extend_from_slice(b);Ok(b.len())}fn flush(&mut self)->std::io::Result<()>{Ok(())}}
        let mut data=Bounded(Vec::new());serde_json::to_writer(&mut data,&v).map_err(|e|e.to_string())?;
        self.tx.try_send(data.0).map_err(|_|"Analyzer writer unavailable or backpressured".into())
    }
    fn observe(&mut self)->Result<Option<Value>,String>{
        self.check()?;
        let v=match self.rx.recv_timeout(Duration::from_millis(100)){Ok(v)=>v?,Err(mpsc::RecvTimeoutError::Timeout)=>return Ok(None),Err(_)=>return Err("Analyzer exited before result".into())};
        if let Some(method)=v["method"].as_str(){
            if let Some(id)=v.get("id"){
                let confirms_config=method=="workspace/configuration"&&v["params"]["items"].as_array().is_some_and(|items|items.iter().any(|item|item["section"].as_str()==Some("rust-analyzer")))&&self.settings["cargo"]["autoreload"]==false;
                let response=match method{
                    "workspace/configuration"=>{
                        let parts=v["params"]["items"].as_array().ok_or("Invalid analyzer configuration request")?;
                        if parts.len()>32{return Err("Analyzer configuration request exceeds limit".into());}
                        let result:Vec<Value>=parts.iter().map(|item|{
                            let mut v=&self.settings;
                            let part=item["section"].as_str().unwrap_or("").trim_start_matches("rust-analyzer").trim_start_matches('.');
                            if !part.is_empty(){for k in part.split('.') {v=&v[k];}}
                            v.clone()
                        }).collect();json!({"jsonrpc":"2.0","id":id,"result":result})
                    }
                    "workspace/workspaceFolders"=>json!({"jsonrpc":"2.0","id":id,"result":[{"uri":file_url(&self.root)?,"name":"workspace"}]}),
                    "window/workDoneProgress/create"|"client/registerCapability"|"client/unregisterCapability"=>json!({"jsonrpc":"2.0","id":id,"result":null}),
                    "workspace/applyEdit"=>json!({"jsonrpc":"2.0","id":id,"result":{"applied":false,"failureReason":"Navigation never applies edits"}}),
                    _=>json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Unsupported client request"}}),
                };self.send(response)?;
                if confirms_config{self.config_generation+=1;}
            }else if method=="experimental/serverStatus" {
                let quiescent=v["params"]["quiescent"]==true;
                let health=v["params"]["health"].as_str().unwrap_or("unknown");
                let expected_warning=self.graph_loaded&&self.settings["cargo"]["autoreload"]==false&&health=="warning"&&v["params"]["message"].as_str().is_some_and(|m|m.trim()=="Auto-reloading is disabled and the workspace has changed, a manual workspace reload is required.");
                if quiescent&&health!="ok"&&!expected_warning{return Err(format!("LSP index unavailable (health: {})",if health=="error"{"error"}else if health=="warning"{"warning"}else{"unknown"}));}
                self.ready=quiescent&&(health=="ok"||expected_warning);
                if quiescent&&health=="ok"{self.graph_loaded=true;}
                self.health=if expected_warning{"warning_autoreload_disabled"}else if health=="ok"{"ok"}else{"loading"}.to_owned();
            }else if method=="textDocument/publishDiagnostics"{
                if let Some(uri)=v["params"]["uri"].as_str(){
                    if self.diagnostics_uris.contains(uri){
                        let version=v["params"]["version"].as_u64();
                        if version.is_some_and(|n|self.docs.values().any(|(u,_,current)|u==uri&&*current==n)){
                            let mut result=sanitized(&self.root,"diagnostics",&json!({"items":v["params"]["diagnostics"]}));
                            result["publication_version"]=json!(version);
                            if version.is_none(){result["complete"]=json!(false);}
                            self.published.insert(uri.to_owned(),result);
                        }
                    }
                }
            }
            return Ok(None);
        }
        Ok(Some(v))
    }
    fn request(&mut self,_id:u64,method:&str,params:Value)->Result<Value,String>{
        for attempt in 0..2{
            self.next_id+=1;let id=self.next_id;
            self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))?;
            let reply=loop{if let Some(v)=self.observe()?{if v["id"]==id{break v;}}};
            if method!="initialize"&&attempt==0&&reply["error"]["code"]==-32801{
                // Read-only semantic request; allow one content-modified retry
                // under the same exact admission/deadline. Input bytes are rechecked.
                (self.admit)()?;continue;
            }
            return Ok(reply);
        }
        unreachable!()
    }
}
#[cfg(test)]
#[test]
fn lsp_utf16_and_bounded_result_filter(){
    assert!(valid_position("a😀b\r\n",0,3));
    assert!(!valid_position("a😀b\r\n",0,2));
    assert!(valid_position("a😀b\r\n",0,4));
    assert!(!valid_position("a😀b\r\n",0,5));
    let root=crate::project_context::canonical_directory(&std::env::current_dir().unwrap()).unwrap();
    let local=file_url(&root.join("Cargo.toml")).unwrap();
    assert_eq!(rel_path(&root,&local).as_deref(),Some("Cargo.toml"));
    let outside=file_url(&root.parent().unwrap().join("not-in-workspace")).unwrap();
    assert!(rel_path(&root,&outside).is_none());
    assert!(text(&json!("file:///C:/private/file.rs")).is_none());
    assert!(text(&json!("ordinary Rust source")).is_some());
    assert!(Server::RustAnalyzer.language("a.rs").is_some());
    assert!(Server::Clangd.language("a.c").is_some());
    assert!(Server::Clangd.language("b.hpp").is_some());
    assert!(Server::Clangd.language("b.rs").is_none());
}
#[cfg(test)]
#[test]
fn lsp_reference_cursor_reorder_lease_and_page_bounds(){
    let root=crate::project_context::canonical_directory(&std::env::current_dir().unwrap()).unwrap();
    let uri=file_url(&root.join("src/coding/lsp.rs")).unwrap();
    let rows=(0..166).map(|i|json!({"uri":uri,"range":{"start":{"line":i,"character":0},"end":{"line":i,"character":1}}})).collect::<Vec<_>>();
    let mut q:Query=serde_json::from_value(json!({"kind":"references","path":"src/coding/lsp.rs","line":0,"column_utf16":0,"limit":8})).unwrap();
    let first=reference_page(&root,Server::RustAnalyzer,"lease-a",Some("graph"),&q,"synthetic",&json!(rows),||Ok(())).unwrap();
    assert_eq!(first["matched_visible"],166);assert_eq!(first["page_offset"],0);
    assert_eq!(first["returned"],8);assert_eq!(first["complete"],false);
    assert!(serde_json::to_vec(&first["items"]).unwrap().len()<=MAX_ROW);
    q.cursor=first["next_cursor"].as_str().map(str::to_owned);
    let reversed=rows.into_iter().rev().collect::<Vec<_>>();
    let second=reference_page(&root,Server::RustAnalyzer,"lease-a",Some("graph"),&q,"synthetic",&json!(reversed),||Ok(())).unwrap();
    assert_eq!(second["page_offset"],8);
    assert_eq!(second["items"][0]["range"]["start"]["line"],8);
    let foreign=reference_page(&root,Server::RustAnalyzer,"lease-b",Some("graph"),&q,"synthetic",&json!(reversed),||Ok(())).unwrap();
    assert_eq!(foreign["status"],"stale_cursor");assert_eq!(foreign["items"],json!([]));
    let token=q.cursor.as_ref().unwrap();
    q.cursor=Some(format!("9.{}",token.split_once('.').unwrap().1));
    let tampered=reference_page(&root,Server::RustAnalyzer,"lease-a",Some("graph"),&q,"synthetic",&json!(reversed),||Ok(())).unwrap();
    assert_eq!(tampered["status"],"stale_cursor");
}
fn fingerprint(server:Server,root:&Path)->Option<String>{
    use ring::digest::{Context,SHA256};
    let begin=Instant::now();let mut queue=vec![(root.to_path_buf(),String::new())];
    let mut files=Vec::new();let mut entries=0usize;
    while let Some((dir,prefix))=queue.pop(){
        for e in std::fs::read_dir(dir).ok()?{
            let e=e.ok()?;entries+=1;
            if entries>50000||begin.elapsed()>Duration::from_secs(1){return None;}
            let name=e.file_name().into_string().ok()?;
            if EXCLUDED.iter().any(|x|name.eq_ignore_ascii_case(x)){continue;}
            let rel=if prefix.is_empty(){name.clone()}else{format!("{prefix}/{name}")};
            if crate::managed_path::relative_source(&rel).is_err(){continue;}
            let graph_file=match server {
                Server::RustAnalyzer=>matches!(name.as_str(),"Cargo.toml"|"Cargo.lock"|"rust-toolchain.toml"|"rust-toolchain")||rel.ends_with(".cargo/config")||rel.ends_with(".cargo/config.toml"),
                Server::Clangd=>matches!(name.as_str(),"compile_commands.json"|"compile_flags.txt"|".clangd"),
            };
            // Directory enumeration already provides the entry type on Windows.
            // Ordinary source files cannot change the Cargo graph fingerprint;
            // avoid querying metadata on each of them. Every traversed directory
            // and every candidate graph file still gets the exact link/reparse
            // check and checked file open below.
            let ty=e.file_type().ok()?;
            if !ty.is_dir()&&!graph_file{continue;}
            let meta=std::fs::symlink_metadata(e.path()).ok()?;
            if crate::managed_path::is_link(&meta){continue;}
            if meta.is_dir(){queue.push((e.path(),rel));}
            else if meta.is_file()&&graph_file{
                if files.len()>=512{return None;}
                files.push(rel);
            }
        }
    }
    files.sort();let mut hash=Context::new(&SHA256);
    for rel in files{
        if begin.elapsed()>Duration::from_secs(1){return None;}
        let path=crate::managed_path::target_file(root,&rel).ok()?;
        let mut f=crate::managed_path::checked_open(&path).ok()?;let meta=f.metadata().ok()?;
        let stamp=crate::file_io::stamp(&meta).ok()?;let mut total=0u64;let mut buf=[0;crate::file_io::BUFFER];
        hash.update(&(rel.len() as u64).to_le_bytes());hash.update(rel.as_bytes());
        hash.update(&meta.len().to_le_bytes());
        loop{if begin.elapsed()>Duration::from_secs(1){return None;}let n=f.read(&mut buf).ok()?;if n==0{break;}total+=n as u64;if total>meta.len(){return None;}hash.update(&buf[..n]);}
        if total!=meta.len()||crate::file_io::stamp(&f.metadata().ok()?).ok()?!=stamp{return None;}

    }
    Some(crate::approval::b64(hash.finish().as_ref()))
}
impl Session {
    fn spawn(server:Server,root:&Path,fingerprint:Option<String>,cancel:&AtomicBool,admit:&mut impl FnMut()->Result<(),String>)->Result<Self,String>{
        let exe=server.candidate().ok_or_else(||format!("Installed {} unavailable; no download attempted",server.name()))?;
        let mut cmd=std::process::Command::new(exe);cmd.current_dir(root);
        let settings=match server{
            Server::RustAnalyzer=>{
                let manifest=crate::managed_path::target_file(root,"Cargo.toml").map_err(|_|"Rust analyzer project must contain Cargo.toml")?;
                json!({"linkedProjects":[manifest],"cachePriming":{"enable":false},"files":{"exclude":EXCLUDED,"watcher":"server"},"cargo":{"offline":true,"autoreload":true,"allTargets":false,"buildScripts":{"enable":false},"extraEnv":{"CARGO_NET_OFFLINE":"true"},"extraArgs":["--offline"]},"procMacro":{"enable":false},"checkOnSave":false,"check":{"enable":false},"diagnostics":{"enable":true}})
            },
            Server::Clangd=>{
                // No project-driven configuration, external compiler queries or
                // background indexing when idle. Standard LSP over stdio.
                cmd.args(["--background-index=false","--clang-tidy=false","--enable-config=false","--log=error"]);
                json!({})
            },
        };
        let admission=||{if cancel.load(Ordering::Acquire){return Err("CANCELLED_BEFORE_START".into());}admit()};
        let (child,mut input,output,mut stderr)=match server{
            Server::RustAnalyzer=>crate::windows_pty::spawn_rust_analyzer_pipes(&cmd,admission)?,
            Server::Clangd=>crate::windows_pty::spawn_pipes(&cmd,admission)?,
        };
        let (tx,reader)=mpsc::sync_channel::<Vec<u8>>(24);let (writer,rx)=mpsc::sync_channel::<Result<Value,String>>(4);
        std::thread::spawn(move||{while let Ok(data)=reader.recv(){if write!(input,"Content-Length: {}\r\n\r\n",data.len()).and_then(|_|input.write_all(&data)).and_then(|_|input.flush()).is_err(){break;}}});
        std::thread::spawn(move||{let mut r=BufReader::new(output);loop{let v=read_frame(&mut r);let end=v.is_err();if writer.send(v).is_err()||end{break;}}});
        std::thread::spawn(move||{let _=std::io::copy(&mut stderr,&mut std::io::sink());});
        Ok(Self{tx,rx,child,server,settings,ready:false,pull:false,health:"loading".into(),graph_loaded:false,autoreload_disabled:server==Server::Clangd,config_generation:0,published:BTreeMap::new(),root:root.to_path_buf(),
            diagnostics_uris:BTreeSet::new(),docs:BTreeMap::new(),next_id:0,created:Instant::now(),id:uuid::Uuid::new_v4().to_string(),fingerprint,version:None,features:json!({})})
    }
}
struct Resident{key:String,mid:i64,lease:String,parked:Instant,session:Session}
#[derive(Default)]
pub(crate) struct Pool{idle:Mutex<Vec<Resident>>,closed:AtomicBool,#[cfg(test)] confirmed_stops:std::sync::atomic::AtomicUsize}
pub(crate) const IDLE_TTL:Duration=Duration::from_secs(60);
const MAX_AGE:Duration=Duration::from_secs(300);
pub(crate) type Lease=(String,String,i64);
impl Pool{
    fn stop_entry(&self,entry:Resident){
        let (confirmed,_)=entry.session.child.stop();
        #[cfg(test)] if confirmed{self.confirmed_stops.fetch_add(1,Ordering::Relaxed);}
        #[cfg(not(test))] let _=confirmed;
        // Last owned Job handle closes even if the bounded stop confirmation fails.
        drop(entry);
    }
    pub(crate) fn evict_idle(&self){let idle=std::mem::take(&mut *self.idle.lock().unwrap());for entry in idle{self.stop_entry(entry);}}
    pub(crate) fn shutdown(&self){self.closed.store(true,Ordering::Release);self.evict_idle();}
    pub(crate) fn lease_alive(&self,lease:&str)->bool{
        self.idle.lock().unwrap().iter().any(|x|x.lease==lease&&x.parked.elapsed()<IDLE_TTL&&x.session.created.elapsed()<MAX_AGE&&x.session.child.try_wait()==Ok(None))
    }
    pub(crate) fn expire(&self,lease:&str){
        let entry={let mut idle=self.idle.lock().unwrap();idle.iter().position(|x|x.lease==lease).map(|i|idle.swap_remove(i))};if let Some(entry)=entry{self.stop_entry(entry);}
    }
    #[cfg(test)] pub(crate) fn idle_count(&self)->usize{self.idle.lock().unwrap().len()}
    #[cfg(test)] pub(crate) fn confirmed_stops(&self)->usize{self.confirmed_stops.load(Ordering::Relaxed)}
    pub(crate) fn run(&self,key:&str,mid:i64,root:&Path,server:Server,queries:&[Query],timeout:u64,cancel:&AtomicBool,admit:&mut impl FnMut()->Result<(),String>,prior_valid:impl Fn(i64,&str)->bool)->Result<(String,Option<Lease>),String>{
        validate(server,queries)?;admit()?;crate::managed_path::check_root(root)?;
        if self.closed.load(Ordering::Acquire){return Err("Agent Chat closing; no analyzer started".into());}
        let started=Instant::now();let deadline=started+Duration::from_secs(timeout);
        let mut docs=BTreeMap::new();let mut invalid=BTreeMap::<usize,Value>::new();
        for (index,q) in queries.iter().enumerate(){if let Some(p)=&q.path{
            if p.split('/').next().is_some_and(|part|EXCLUDED.iter().any(|e|part.eq_ignore_ascii_case(e))){return Err("Query source is excluded from analyzer scope".into());}
            if !docs.contains_key(p){let doc=read_doc(root,p)?;if docs.values().map(|(_,s):&(String,String)|s.len()).sum::<usize>().saturating_add(doc.1.len())>DOCS_BYTES{return Err("LSP batch exceeds aggregate 64 MiB resident document budget".into());}docs.insert(p.clone(),doc);}
            if let (Some(line),Some(col))=(q.line,q.column_utf16){if !valid_position(&docs[p].1,line,col){
                let source=&docs[p].1;let available=source.split('\n').nth(line as usize);let max=available.map(|l|l.trim_end_matches('\r').encode_utf16().count());
                invalid.insert(index,json!({"kind":q.kind,"status":"invalid_position","complete":false,"items":[],"query_index":index,"path":p,"line":line,"column_utf16":col,"max_line":source.split('\n').count().saturating_sub(1),"max_column_utf16":max,"reason":if available.is_none(){"line_out_of_range"}else if max.is_some_and(|n|col as usize>n){"column_out_of_range"}else{"splits_utf16_surrogate_pair"}}));
            }}
        }}
        if invalid.len()==queries.len(){return Err(format!("LSP_INVALID_POSITIONS: {}",json!({"batch_status":"invalid","complete":false,"results":invalid.values().collect::<Vec<_>>()})));}
        docs.retain(|p,_|queries.iter().enumerate().any(|(i,q)|!invalid.contains_key(&i)&&q.path.as_ref()==Some(p)));
        let fingerprint_started=Instant::now();let manifest_fingerprint=fingerprint(server,root);
        let fingerprint_before_ms=fingerprint_started.elapsed().as_secs_f64()*1000.;
        admit()?;
        let prior={let mut idle=self.idle.lock().unwrap();idle.iter().position(|x|x.key==key&&x.session.server==server&&x.session.root==root).map(|i|idle.swap_remove(i))};
        let reusable=if let Some(x)=prior{
            if x.parked.elapsed()<IDLE_TTL&&x.session.created.elapsed()<MAX_AGE&&manifest_fingerprint.is_some()&&x.session.fingerprint==manifest_fingerprint&&prior_valid(x.mid,key)&&x.session.child.try_wait()==Ok(None){Some(x)}
            else{self.stop_entry(x);None}
        }else{None};
        let cold=reusable.is_none();
        let mut session=if let Some(x)=reusable{x.session}else{Session::spawn(server,root,manifest_fingerprint.clone(),cancel,admit)?};
        let result=run_batch(&mut session,key,docs,queries,&invalid,started,deadline,cold,cancel,admit,&self.closed);
        if result.is_err()||cancel.load(Ordering::Acquire)||self.closed.load(Ordering::Acquire){
            let (stopped,_)=session.child.stop();if !stopped{return Err("Analyzer process tree stop could not be confirmed; effects may be unknown".into());}
            if cancel.load(Ordering::Acquire)||result.as_ref().err().is_some_and(|e|e=="CANCELLED_BEFORE_START"||e=="CANCELLED_ANALYZER"){return Err("CANCELLED_ANALYZER".into());}
            return result.map(|s|(s,None));
        }
        let output=result?;
        let mut output:Value=serde_json::from_str(&output).map_err(|_|"Invalid analyzer batch result")?;
        if let Err(e)=admit(){
            let (confirmed,_)=session.child.stop();
            if !confirmed{return Err("Analyzer process tree stop could not be confirmed; effects may be unknown".into());}
            return Err(if e=="CANCELLED_BEFORE_START"{"CANCELLED_ANALYZER".into()}else{e});
        }
        // Never keep a session whose Cargo graph inputs changed during this batch.
        let fingerprint_started=Instant::now();let current=fingerprint(server,root);
        output["graph_fingerprint_before_ms"]=json!(fingerprint_before_ms);
        output["graph_fingerprint_after_ms"]=json!(fingerprint_started.elapsed().as_secs_f64()*1000.);
        if current.is_some()&&manifest_fingerprint.is_some()&&current!=manifest_fingerprint{
            if !session.child.stop().0{return Err("Analyzer process tree stop could not be confirmed; effects may be unknown".into());}
            return Err("LSP project configuration changed during analysis; retry the navigation request".into());
        }
        if let Err(e)=admit(){
            if !session.child.stop().0{return Err("Analyzer process tree stop could not be confirmed; effects may be unknown".into());}
            return Err(if e=="CANCELLED_BEFORE_START"{"CANCELLED_ANALYZER".into()}else{e});
        }
        output["graph_fingerprint_verified"]=json!(current.is_some()&&current==manifest_fingerprint);
        output["operation_elapsed_ms"]=json!(started.elapsed().as_secs_f64()*1000.);
        if session.health=="warning_autoreload_disabled"&&(current.is_none()||manifest_fingerprint.is_none()){
            if !session.child.stop().0{return Err("Analyzer process tree stop could not be confirmed; effects may be unknown".into());}
            return Err("Analyzer graph reload warning cannot be fenced: bounded project configuration fingerprint unavailable".into());
        }
        if current.is_none()||manifest_fingerprint.is_none()||session.created.elapsed()>=MAX_AGE||!session.ready||!session.autoreload_disabled{
            if !session.child.stop().0{return Err("Analyzer process tree stop could not be confirmed; effects may be unknown".into());}
            output["cache_retained"]=json!(false);
            output["cache_reason"]=json!(if current.is_none()||manifest_fingerprint.is_none(){"manifest_fingerprint_unavailable"}else if !session.autoreload_disabled{"autoreload_disable_unconfirmed"}else{"session_age_or_health"});
            if current.is_none()||manifest_fingerprint.is_none(){output["freshness"]=json!("Input documents rechecked; bounded project configuration fingerprint unavailable, no warm reuse or graph freshness guarantee.");}
            return Ok((output.to_string(),None));
        }
        let lease=uuid::Uuid::new_v4().to_string();
        let entry=Resident{key:key.to_owned(),mid,lease:lease.clone(),parked:Instant::now(),session};
        let old={let mut idle=self.idle.lock().unwrap();if self.closed.load(Ordering::Acquire){
                drop(idle);
                if !entry.session.child.stop().0{return Err("Analyzer process tree stop could not be confirmed; effects may be unknown".into());}
                return Err("Agent Chat closing; analyzer lease discarded".into());
            }
            let prior=if let Some(i)=idle.iter().position(|x|x.key==key){Some(idle.swap_remove(i))}else if idle.len()>=4{let i=idle.iter().enumerate().min_by_key(|(_,x)|x.parked).unwrap().0;Some(idle.swap_remove(i))}else{None};idle.push(entry);prior};if let Some(old)=old{self.stop_entry(old);}
        output["cache_retained"]=json!(true);
        Ok((output.to_string(),Some((lease,key.to_owned(),mid))))
    }
}
fn run_batch(session:&mut Session,lease_key:&str,docs:BTreeMap<String,(String,String)>,queries:&[Query],invalid:&BTreeMap<usize,Value>,started:Instant,deadline:Instant,cold:bool,cancel:&AtomicBool,admit:&mut impl FnMut()->Result<(),String>,closed:&AtomicBool)->Result<String,String>{
    let root=session.root.clone();let root=root.as_path();
    session.published.clear();
    session.diagnostics_uris=queries.iter().filter(|q|q.kind=="diagnostics").filter_map(|q|q.path.as_ref().map(|p|docs[p].0.clone())).collect();
    let mut rpc=Rpc{session,admit,cancel,deadline,last_check:Instant::now(),closed};
    if cold{
       let uri=file_url(root)?; let settings=rpc.settings.clone();
       let init=rpc.request(1,"initialize",json!({"processId":null,"rootUri":uri,"workspaceFolders":[{"uri":uri,"name":"workspace"}],
         "initializationOptions":settings,"capabilities":{"general":{"positionEncodings":["utf-16"]},"workspace":{"workspaceFolders":true,"configuration":true},
         "window":{"workDoneProgress":true},"experimental":{"serverStatusNotification":true},"textDocument":{"diagnostic":{},"publishDiagnostics":{"versionSupport":true}}}}))?;
       if init.get("error").is_some(){return Err("LSP initialization failed".into());}
       if init["result"]["capabilities"]["positionEncoding"].as_str().is_some_and(|s|s!="utf-16"){return Err("Analyzer does not support UTF-16 positions".into());}
       rpc.pull=init["result"]["capabilities"]["diagnosticProvider"].is_object();
       let caps=&init["result"]["capabilities"];
       rpc.features=json!(["definitionProvider","referencesProvider","implementationProvider","hoverProvider","callHierarchyProvider","workspaceSymbolProvider","diagnosticProvider"].into_iter().map(|name|(name,caps[name]==true||caps[name].is_object())).collect::<BTreeMap<_,_>>());
       rpc.version=init["result"]["serverInfo"]["version"].as_str().and_then(|v|v.split_whitespace().next()).filter(|v|!v.is_empty()&&v.len()<=64&&v.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'.'|b'-'|b'+'))).map(str::to_owned);
       rpc.send(json!({"jsonrpc":"2.0","method":"initialized","params":{}}))?;
       // Standard LSP initialize is sufficient to issue requests. clangd queues
       // per-document queries until AST is ready, not a Rust-specific status event.
       if rpc.server==Server::Clangd{rpc.ready=true;rpc.health="initialized".into();}
    }
    let closing=rpc.docs.keys().filter(|p|!docs.contains_key(*p)).cloned().collect::<Vec<_>>();
    for p in closing{let (uri,_,_)=rpc.docs.remove(&p).unwrap();rpc.send(json!({"jsonrpc":"2.0","method":"textDocument/didClose","params":{"textDocument":{"uri":uri}}}))?;}
    for (path,(uri,source)) in &docs{
        let existing=rpc.docs.get(path).map(|(_,old,version)|(old!=source,*version));
        match existing{
            Some((true,prior))=>{
                let version=prior+1;rpc.docs.insert(path.clone(),(uri.clone(),source.clone(),version));
                rpc.send(json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":version},"contentChanges":[{"text":source}]}}))?;
            }
            Some((false,_))=>{},
            None=>{
                rpc.docs.insert(path.clone(),(uri.clone(),source.clone(),1));
                let language=rpc.server.language(path).ok_or("Unsupported document language")?;
                rpc.send(json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":language,"version":1,"text":source}}}))?;
            }
        }
    }
    while !rpc.ready{rpc.observe()?;}
    let ready_ms=started.elapsed().as_millis() as u64;let mut results=Vec::new();
       for (i,q) in queries.iter().enumerate(){
           (rpc.admit)()?;
           if let Some(error)=invalid.get(&i){results.push(error.clone());continue;}
           let u=q.path.as_ref().map(|p|docs[p].0.clone());
           let p=json!({"textDocument":{"uri":u},"position":{"line":q.line,"character":q.column_utf16}});
           if matches!(q.kind.as_str(),"incoming_calls"|"outgoing_calls"){
               let prepared=rpc.request(2+i as u64*3,"textDocument/prepareCallHierarchy",p)?;
               let mut r=if prepared.get("error").is_some(){json!({"status":"unavailable","reason":"Analyzer could not prepare call hierarchy","complete":false})}
               else if let Some(nodes)=prepared["result"].as_array(){
                   if nodes.len()>1{json!({"status":"ambiguous","reason":"Multiple hierarchy items; use a precise symbol position","complete":false})}
                   else if let Some(node)=nodes.first(){
                       if location(root,node).is_none(){json!({"status":"unavailable","reason":"Prepared symbol is outside the visible workspace","complete":false})}
                       else {
                           let method=if q.kind=="incoming_calls"{"callHierarchy/incomingCalls"}else{"callHierarchy/outgoingCalls"};
                           let v=rpc.request(3+i as u64*3,method,json!({"item":node}))?;
                           if v.get("error").is_some(){json!({"status":"unavailable","reason":"Analyzer could not complete hierarchy","complete":false})}
                           else{sanitized(root,&q.kind,&v["result"])}
                       }
                   }else{json!({"status":"ok","items":[],"omitted":0,"complete":true})}
               }else{json!({"status":"ok","items":[],"omitted":0,"complete":true})};
               r["kind"]=json!(q.kind);results.push(r);continue;
           }
           if q.kind=="hover"{
               // A Full analyzer can see dependency documentation outside
               // the typed workspace. Never serve hover text unless every
               // definition candidate is a visible workspace location.
               let def=rpc.request(2+i as u64*3,"textDocument/definition",p.clone())?;
               let result=&def["result"];
               let visible=if let Some(nodes)=result.as_array(){!nodes.is_empty()&&nodes.iter().all(|n|location(root,n).is_some())}
                    else{location(root,result).is_some()};
               if def.get("error").is_some()||!visible{
                    results.push(json!({"kind":"hover","status":"unavailable","reason":"No definition wholly inside the visible workspace","complete":false}));continue;
               }
               let v=rpc.request(3+i as u64*3,"textDocument/hover",p)?;
               let mut r=if v.get("error").is_some(){json!({"status":"unavailable","reason":"Analyzer could not complete hover","complete":false})}else{sanitized(root,"hover",&v["result"])};
               r["kind"]=json!("hover");results.push(r);continue;
           }
           let (method,params)=match q.kind.as_str(){
               "definition"=>("textDocument/definition",p),
               "implementation"=>("textDocument/implementation",p),
               "references"=>{let mut p=p;p["context"]=json!({"includeDeclaration":true});("textDocument/references",p)}
               "workspace_symbols"=>("workspace/symbol",json!({"query":q.query})),
               "diagnostics" if rpc.pull=>("textDocument/diagnostic",json!({"textDocument":{"uri":u}})),
               "diagnostics"=>{
                   let mut r=rpc.published.get(u.as_ref().unwrap()).cloned().unwrap_or_else(||json!({"status":"unavailable","reason":"No diagnostics publication for this document version","complete":false}));
                   r["kind"]=json!(q.kind);results.push(diagnostic_scope(r));continue;
               },
               _=>unreachable!(),
           };
           let mut v=rpc.request(2+i as u64*3,method,params.clone())?;
           if q.kind=="diagnostics"&&v["result"]["kind"]=="full"&&v["result"]["items"].as_array().is_some_and(|a|a.is_empty()){
               // Native diagnostics may debounce didOpen/didChange independently
               // of workspace index readiness. One bounded observation/retry;
               // a second empty result remains partial, never compiler-clean.
               let until=Instant::now()+Duration::from_millis(300);
               while Instant::now()<until{rpc.observe()?;}
               v=rpc.request(3+i as u64*3,method,params)?;
           }
           let mut r=if v.get("error").is_some(){json!({"status":"unavailable","reason":"Analyzer declined or could not complete query","complete":false})}
               else if q.kind=="diagnostics" && v["result"]["kind"]!="full"{json!({"status":"unavailable","reason":"No complete diagnostic snapshot","complete":false})}
               else if q.kind=="references"{
                   let graph=rpc.session.fingerprint.clone();let server=rpc.server;
                   reference_page(root,server,lease_key,graph.as_deref(),q,&docs[q.path.as_ref().unwrap()].1,&v["result"],||{
                       if cancel.load(Ordering::Acquire)||closed.load(Ordering::Acquire){return Err("CANCELLED_ANALYZER".into());}
                       if Instant::now()>=deadline{return Err("Analyzer references page exceeded deadline".into());}
                       (rpc.admit)()
                   })?
               }else{sanitized(root,&q.kind,&v["result"])};
           r["kind"]=json!(q.kind);results.push(if q.kind=="diagnostics"{diagnostic_scope(r)}else{r});
       }

    while !rpc.ready{rpc.observe()?;}
    if cold&&rpc.server==Server::RustAnalyzer{
        // Bootstrap with autoreload enabled while the exact signed operation
        // is active. Only after a healthy graph and actual semantic requests
        // do we disable background Cargo reload for the idle lease.
        rpc.settings["cargo"]["autoreload"]=json!(false);
        let before=rpc.config_generation;
        let settings=rpc.settings.clone();
        rpc.send(json!({"jsonrpc":"2.0","method":"workspace/didChangeConfiguration","params":{"settings":settings}}))?;
        let until=Instant::now()+Duration::from_secs(2);
        while rpc.config_generation==before && Instant::now()<until{rpc.observe()?;}
        if rpc.config_generation>before{
            let document=rpc.docs.values().next().map(|(uri,_,_)|json!({"uri":uri}));
            let status=rpc.request(100,"rust-analyzer/analyzerStatus",json!({"textDocument":document}))?;
            // This internal diagnostic may contain paths and other project
            // data. Inspect only the exact configuration marker, never store
            // or return the raw text.
            rpc.autoreload_disabled=status["result"].as_str().is_some_and(|s|{
                let mut fields=s.lines().map(str::trim).filter(|line|line.starts_with("cargo_autoreload:"));
                fields.next()==Some("cargo_autoreload: false,")&&fields.next().is_none()
            });
        }
    }
    while !rpc.ready{rpc.observe()?;}
    for (p,(_,old)) in &docs{if read_doc(root,p)?.1!=*old{return Err("LSP source changed during analysis; retry with new positions".into());}}
    (rpc.admit)()?;
    let versions=rpc.docs.iter().map(|(p,(_,_,v))|(p.clone(),*v)).collect::<BTreeMap<_,_>>();
    if rpc.server==Server::Clangd{
        for r in &mut results{if matches!(r["kind"].as_str(),Some("references"|"workspace_symbols"|"incoming_calls"|"outgoing_calls"|"implementation")){
            r["complete"]=json!(false);r["scope"]=json!("opened_documents_and_available_local_AST; background_index_disabled");
        }}
    }
    Ok(json!({"server":rpc.server.name(),"language":if rpc.server==Server::RustAnalyzer{"rust"}else{"c_cpp"},"position_encoding":"utf-16","workspace_relative":true,"source":rpc.server.name(),"index_ready":if rpc.server==Server::RustAnalyzer{json!(true)}else{Value::Null},"index_state":if rpc.server==Server::RustAnalyzer{"workspace_ready"}else{"document_AST_background_index_disabled"},"server_capabilities":rpc.features,"cold_start":cold,
         "analyzer_instance":rpc.id,"analyzer_version":rpc.version,"index_health":rpc.health,"autoreload_disabled_confirmed":if rpc.server==Server::RustAnalyzer{json!(rpc.autoreload_disabled)}else{Value::Null},"document_versions":versions,"analysis_excludes":EXCLUDED,"index_ready_ms":ready_ms,"elapsed_ms":started.elapsed().as_millis() as u64,"batch_status":if invalid.is_empty(){"completed"}else{"partial"},"invalid_queries":invalid.len(),"results":results,
         "freshness":if rpc.server==Server::RustAnalyzer{"Input documents rechecked; server watches workspace source, concurrent changes elsewhere may require reindexing."}else{"Input documents rechecked; clangd background index disabled; project-wide completeness not guaranteed."}}).to_string())
}
}
#[cfg(windows)] pub(crate) use native::Pool;
#[cfg(not(windows))]
#[derive(Default)] pub(crate) struct Pool;
#[cfg(not(windows))] pub(crate) type Lease=(String,String,i64);
#[cfg(not(windows))] impl Pool{
    pub(crate) fn evict_idle(&self){}
    pub(crate) fn shutdown(&self){}
    pub(crate) fn lease_alive(&self,_:&str)->bool{false}
    pub(crate) fn expire(&self,_:&str){}
    pub(crate) fn run(&self,_:&str,_:i64,_:&Path,_:Server,_:&[Query],_:u64,_:&std::sync::atomic::AtomicBool,_:&mut impl FnMut()->Result<(),String>,_:impl Fn(i64,&str)->bool)->Result<(String,Option<Lease>),String>{Err("LSP requires the Windows Full managed process backend".into())}
}
