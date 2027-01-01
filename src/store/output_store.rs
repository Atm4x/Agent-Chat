//! Live and settled command output, owned by the existing operation and conversation.
//! No path-based access or duplicate execution lifecycle.
use super::*;
use crate::local_tool::{Call, CapturedOutput, OutputSummary, StreamSummary};
use serde_json::{Value,json};
use base64::Engine;
pub(super) const CHAT_BYTES: i64 = 512 * 1024 * 1024;
const MAX_PAGE: usize = crate::mcp::MAX_OPERATION_OUTPUT_PAGE;

#[cfg(any(feature="desktop",test))]
pub(crate) struct OwnerToolOutputPage {
    pub(crate) text:String,
    pub(crate) binary:bool,
    pub(crate) start:u64,
    pub(crate) next:u64,
    pub(crate) observed:u64,
    pub(crate) more:bool,
}

impl Store {
    pub(super) fn init_output(db:&Connection)->Result<()> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS proxy_output(message_id INTEGER NOT NULL REFERENCES proxy_calls(message_id) ON DELETE CASCADE, stream TEXT NOT NULL CHECK(stream IN ('stdout','stderr')), bytes BLOB NOT NULL CHECK(length(bytes)<=2097152), PRIMARY KEY(message_id,stream));").map_err(err)?;
        Self::init_process_observation(db)
    }
    pub(super) fn persist_output(db:&Connection,mid:i64,output:&CapturedOutput)->Result<OutputSummary> {
        let agent:String=db.query_row("SELECT agent FROM messages WHERE id=?1",[mid],|r|r.get(0)).map_err(err)?;
        let used=Self::stored_output_bytes(db,&agent)?;
        let total=output.stdout.bytes.len()+output.stderr.bytes.len();
        let fits=used.saturating_add(total as i64)<=CHAT_BYTES;
        if fits {
            for (name,stream) in [("stdout",&output.stdout),("stderr",&output.stderr)] {
                db.execute("INSERT INTO proxy_output(message_id,stream,bytes) VALUES(?1,?2,?3)",params![mid,name,&stream.bytes]).map_err(err)?;
            }
        }
        let summary=OutputSummary{stdout:output.stdout.summary(fits),stderr:output.stderr.summary(fits)};
        Self::audit(db,&agent,if fits{"output.stored"}else{"output.quota_exceeded"},Some(mid),None,"")?;
        Ok(summary)
    }
    pub(super) fn stored_output_bytes(db:&Connection,chat:&str)->Result<i64>{
        db.query_row("SELECT (SELECT coalesce(sum(length(o.bytes)),0) FROM proxy_output o
                   JOIN messages m ON m.id=o.message_id WHERE m.agent=?1)
               + (SELECT coalesce(sum(length(t.bytes)),0) FROM proxy_process_tail t
                   JOIN messages m ON m.id=t.message_id WHERE m.agent=?1)",[chat],|r|r.get(0)).map_err(err)
    }
    fn stream_summary<'a>(call:&'a Call,stream:&str)->Result<&'a StreamSummary> {
        let output=call.output.as_ref().ok_or("No settled raw command output; only the recorded preview is available")?;
        match stream {"stdout"=>Ok(&output.stdout),"stderr"=>Ok(&output.stderr),_=>Err("Invalid output stream".into())}
    }
    // Deliberately chat-owned, not transport-owned. A resumed authenticated chat
    // may inspect old immutable output, but may not replay an old operation.
    pub(crate) fn read_local_tool_output(&self,id:&str,t:&str,mid:i64,stream:&str,offset:usize,limit:usize)->Result<Value>{
        if !(1..=MAX_PAGE).contains(&limit)||!matches!(stream,"stdout"|"stderr"){return Err("Invalid output stream or page size".into())}
        let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;
        let raw:String=db.query_row("SELECT m.text FROM messages m JOIN proxy_calls p ON p.message_id=m.id WHERE m.id=?1 AND m.agent=?2",params![mid,id],|r|r.get(0)).optional().map_err(err)?.ok_or("Unknown local tool output")?;
        let call:Call=from_json(&raw)?;
        if matches!(call.status.as_str(),"pending"|"queued")&&call.expires_at<=approval::now(){return Err("Operation expired before process capture".into());}
        let live=matches!(call.status.as_str(),"pending"|"queued"|"running");
        let (bytes,available,capture)=if live {
            if !call.operation.captures_process_output(){return Err("This operation has no process output stream".into());}
            // Authentication and ownership precede lookup. Keep the ledger lock
            // through the page copy so settlement cannot switch sources mid-read.
            let runtime=self.3.active_processes.lock().unwrap().get(&mid).cloned();
            let (bytes,available,observed,limitation)=match runtime {
                Some(runtime)=>runtime.page(stream,offset,limit)?,
                None if offset==0=>(Vec::new(),0,0,Some("capture_not_started")),
                None=>return Err("Output offset exceeds available length".into()),
            };
            (bytes,available,json!({"observed_bytes":observed,"stored_bytes":available,"complete":false,"utf8_text":null,"sha256":null,"limitation":limitation}))
        }else{
            let summary=Self::stream_summary(&call,stream)?;
            if summary.sha256.is_none(){return Err(format!("Raw output unavailable: {}",summary.limitation.as_deref().unwrap_or("unknown")))}
            if offset>summary.stored_bytes{return Err("Output offset exceeds stored length".into())}
            let bytes:Vec<u8>=db.query_row("SELECT substr(bytes,?3,?4) FROM proxy_output WHERE message_id=?1 AND stream=?2",params![mid,stream,offset as i64+1,limit as i64],|r|r.get(0)).optional().map_err(err)?.ok_or("Recorded output missing")?;
            (bytes,summary.stored_bytes,serde_json::to_value(summary).map_err(|e|e.to_string())?)
        };
        Ok(output_page(mid,stream,offset,bytes,available,capture,&call.status,live))
    }

    /// A bounded page for an expanded desktop card only. The chat is part of
    /// the lookup, and external MCP payloads never enter the presentation.
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn owner_tool_output_page(&self,chat:&str,mid:i64,stream:&str,offset:u64)->Result<Option<OwnerToolOutputPage>>{
        self.require_pool_owner()?;
        if !matches!(stream,"stdout"|"stderr"){return Err("Invalid output stream".into());}
        let db=self.0.lock().unwrap();
        let data:String=db.query_row("SELECT text FROM messages WHERE agent=?1 AND id=?2 AND role='tool'",
            params![chat,mid],|r|r.get(0)).optional().map_err(err)?.ok_or("Unknown tool result in this chat")?;
        let call:Call=from_json(&data)?;
        if !call.operation.captures_process_output(){return Ok(None);}
        let live=if call.in_flight(){self.3.active_processes.lock().unwrap().get(&mid).cloned()}else{None};
        let page=super::process_observation::process_delta(&db,&call,live.as_deref(),mid,stream,offset,8192)?;
        let get=|key:&str|page[key].as_u64().unwrap_or_default();
        let projected=page["text_projection"]["text"].as_str();
        let text=projected.or_else(||page["data"].as_str()).unwrap_or_default();
        if text.is_empty(){return Ok(None);}
        Ok(Some(OwnerToolOutputPage{text:text.to_owned(),binary:projected.is_none()&&page["encoding"]=="base64",
            start:get("start_offset"),next:get("next_offset"),observed:get("observed_bytes"),more:page["has_more"]==true}))
    }
    /// Owner-only original JavaScript for the exact expanded local tool receipt.
    /// Not part of agent history, output payloads, the MCP catalog, or summaries.
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn owner_code_mode_source(&self,chat:&str,mid:i64)->Result<Option<String>>{
        self.require_pool_owner()?;
        let db=self.0.lock().unwrap();
        let raw:String=db.query_row("SELECT text FROM messages WHERE agent=?1 AND id=?2 AND role='tool'",params![chat,mid],|r|r.get(0)).optional().map_err(err)?.ok_or("Unknown tool input in this chat")?;
        let call:Call=from_json(&raw)?;
        let crate::local_tool::Operation::CodeMode{code_bytes,..}=call.operation else{return Ok(None)};
        let source:Option<String>=db.query_row("SELECT source FROM proxy_code_sources WHERE message_id=?1",[mid],|r|r.get(0)).optional().map_err(err)?;
        if source.as_ref().is_some_and(|s|s.len()!=code_bytes){return Err("Retained Code Mode input does not match the recorded size".into());}
        Ok(source)
    }
    /// One UI copy action; prefer the durable original bytes. Mixed streams
    /// and binary data use a lossless, labelled envelope instead of merging
    /// bytes or presenting a truncated display string as an exact capture.
    #[cfg(any(feature="desktop",test))]
    pub(crate) fn local_copy_tool_result(&self,agent:&str,mid:i64)->Result<String>{
        self.require_pool_owner()?;
        use crate::local_tool::Operation;
        let db=self.0.lock().unwrap();
        let data:String=db.query_row("SELECT text FROM messages WHERE agent=?1 AND id=?2 AND role='tool'",
            params![agent,mid],|r|r.get(0)).optional().map_err(err)?.ok_or("Unknown tool result in this chat")?;
        let call:Call=from_json(&data)?;
        if matches!(call.operation,Operation::Coding{tool:crate::coding::Tool::Mcp{..}}){
            return Err("External MCP payload is not available in the interface".into());
        }
        if call.status=="running"&&call.operation.captures_process_output() {
            let runtime=self.3.active_processes.lock().unwrap().get(&mid).cloned();
            if let Some(runtime)=runtime{
                let live=runtime.copy_snapshot();
                let stdout=encode_copy_with_tail(live.stdout.bytes,false,live.stdout.observed,runtime.saved_tail("stdout")?);
                let stderr=encode_copy_with_tail(live.stderr.bytes,false,live.stderr.observed,runtime.saved_tail("stderr")?);
                return serde_json::to_string_pretty(&json!({"stdout":stdout,"stderr":stderr,
                    "exit_code":null,"source":"live_capture"})).map_err(|e|e.to_string());
            }
        }
        let raw=|name:&str|db.query_row("SELECT bytes FROM proxy_output WHERE message_id=?1 AND stream=?2",
            params![mid,name],|r|r.get::<_,Vec<u8>>(0)).optional().map_err(err);
        let a=raw("stdout")?;
        let b=raw("stderr")?;
        if let (Some(a),Some(b),Some(summary))=(a,b,&call.output){
            let tail=|name:&str|db.query_row("SELECT start_offset,bytes FROM proxy_process_tail WHERE message_id=?1 AND stream=?2",
                params![mid,name],|r|Ok((r.get::<_,i64>(0)? as u64,r.get::<_,Vec<u8>>(1)?))).optional().map_err(err);
            let out_tail=tail("stdout")?;
            let err_tail=tail("stderr")?;
            let complete=|prefix:usize,s:&StreamSummary,tail:&Option<(u64,Vec<u8>)>|s.complete||
                (s.limitation.as_deref()==Some("capture_limit") && tail.as_ref().is_some_and(|(start,data)|
                    *start==prefix as u64 && *start+data.len() as u64==s.observed_bytes));
            let stdout=encode_copy_with_tail(a,complete(summary.stdout.stored_bytes,&summary.stdout,&out_tail),summary.stdout.observed_bytes,out_tail);
            let stderr=encode_copy_with_tail(b,complete(summary.stderr.stored_bytes,&summary.stderr,&err_tail),summary.stderr.observed_bytes,err_tail);
            if stdout["complete"]==true&&stderr["complete"]==true{
                if stdout["encoding"]=="utf-8"&&stderr["data"]==""{
                    let data=stdout["data"].as_str().unwrap_or("").to_owned();
                    if !data.is_empty(){return Ok(data);}
                }
                if stderr["encoding"]=="utf-8"&&stdout["data"]==""{
                    let data=stderr["data"].as_str().unwrap_or("").to_owned();
                    if !data.is_empty(){return Ok(data);}
                }
            }
            return serde_json::to_string_pretty(&json!({"stdout":stdout,"stderr":stderr,
                "exit_code":call.process_exit_code(),"source":"capture"})).map_err(|e|e.to_string());
        }
        if call.operation.captures_process_output(){
            return serde_json::to_string_pretty(&json!({"stdout":call.stdout,"stderr":call.stderr,
                "exit_code":call.process_exit_code(),"source":"preview"})).map_err(|e|e.to_string());
        }
        if call.stderr.is_empty(){return Ok(call.stdout);}
        if call.stdout.is_empty(){return Ok(call.stderr);}
        serde_json::to_string_pretty(&json!({"stdout":call.stdout,"stderr":call.stderr})).map_err(|e|e.to_string())
    }
    // Same-session successful command provenance, as before. Import exact raw
    // stdout rather than a lossy/truncated preview, without a model round trip.
    pub(crate) fn terminal_review_source(&self,id:&str,t:&str,mid:i64)->Result<(String,String)> {
        let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;
        let raw:String=db.query_row("SELECT m.text FROM messages m JOIN proxy_calls p ON p.message_id=m.id WHERE m.id=?1 AND m.agent=?2 AND p.session_id=?3",params![mid,id,approval::session_id(t)],|r|r.get(0)).optional().map_err(err)?.ok_or("Unknown local tool request")?;
        let call:Call=from_json(&raw)?;
        if call.status!="succeeded"||call.exit_code!=Some(0)||!matches!(call.operation,crate::local_tool::Operation::Terminal{..}){return Err("Expected a successful terminal call".into())}
        let stdout=if let Some(output)=&call.output {
            if !output.stdout.complete{return Err("Cannot import an incomplete terminal output; use an explicit patch file instead".into())}
            let bytes:Vec<u8>=db.query_row("SELECT bytes FROM proxy_output WHERE message_id=?1 AND stream='stdout'",[mid],|r|r.get(0)).map_err(err)?;
            String::from_utf8(bytes).map_err(|_|"Terminal patch must be UTF-8")?
        }else{
            // Legacy captures did not retain raw bytes. Preserve existing small
            // text imports but reject their explicit incompleteness markers.
            if call.stdout.contains("[output truncated")||call.stdout.contains("[output incomplete")||call.stdout.contains("[output read error]")||call.stdout.contains("[binary output;")||call.stdout.contains('\u{fffd}'){return Err("The saved output is incomplete or contains invalid text. Use a patch file.".into())}
            call.stdout
        };
        Ok((stdout,call.root))
    }
}

#[cfg(any(feature="desktop",test))]
fn encode_copy_bytes(bytes:Vec<u8>,complete:bool,observed:u64)->Value {
    let projected=crate::output_text::project(&bytes,0..bytes.len()).filter(|p|p.transcoded&&p.end==bytes.len());
    let (encoding,data)=match String::from_utf8(bytes){
        Ok(s) if crate::output_text::utf8_text(s.as_bytes()).is_some()=>("utf-8",s),
        Ok(s)=>("base64",base64::engine::general_purpose::STANDARD.encode(s.as_bytes())),
        Err(e)=>("base64",base64::engine::general_purpose::STANDARD.encode(e.as_bytes())),
    };
    let mut result=json!({"encoding":encoding,"data":data,"complete":complete,"observed_bytes":observed});
    if let Some(p)=projected{result["text_projection"]=json!({"text":p.text,"kind":"decoded_unicode"});}
    result
}
#[cfg(any(feature="desktop",test))]
fn encode_copy_with_tail(mut prefix:Vec<u8>,complete:bool,mut observed:u64,tail:Option<(u64,Vec<u8>)>)->Value{
    let tail=tail.map(|(start,bytes)|{
        observed=observed.max(start+bytes.len() as u64);
        (start,bytes)
    });
    match tail{
        Some((start,bytes)) if start==prefix.len() as u64=>{
            prefix.extend(bytes);encode_copy_bytes(prefix,complete,observed)
        },
        Some((start,bytes)) if start>prefix.len() as u64=>{
            let omitted=start-prefix.len() as u64;
            let mut out=encode_copy_bytes(prefix,false,observed);
            out["omitted_bytes"]=json!(omitted);
            out["retained_tail_start"]=json!(start);
            out["tail"]=encode_copy_bytes(bytes,false,observed);
            out
        },
        _=>encode_copy_bytes(prefix,complete,observed),
    }
}

fn output_page(mid:i64,stream:&str,offset:usize,mut bytes:Vec<u8>,available:usize,capture:Value,status:&str,live:bool)->Value {
    // Prefer text, but never drop bytes at UTF-8 boundaries or in binary data.
    if let Err(e)=std::str::from_utf8(&bytes) {
        if e.error_len().is_none()&&e.valid_up_to()>0&&offset+bytes.len()<available {bytes.truncate(e.valid_up_to());}
    }
    let next=offset+bytes.len();
    let (encoding,data)=match crate::output_text::utf8_text(&bytes){Some(s)=>("utf8",s.to_owned()),_=>("base64",base64::engine::general_purpose::STANDARD.encode(&bytes))};
    json!({"message_id":mid,"stream":stream,"offset":offset,"next_offset":next,"has_more":next<available,"encoding":encoding,"data":data,"capture":capture,"status":status,"live":live,"finished":!live,"available_bytes":available})
}
