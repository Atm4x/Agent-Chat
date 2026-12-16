//! Live and settled command output, owned by the existing operation and conversation.
//! No path-based access or duplicate execution lifecycle.
use super::*;
use crate::local_tool::{Call, CapturedOutput, OutputSummary, StreamSummary};
use serde_json::{Value,json};
use base64::Engine;
const CHAT_BYTES: i64 = 64 * 1024 * 1024;
const MAX_PAGE: usize = 32768;

impl Store {
    pub(super) fn init_output(db:&Connection)->Result<()> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS proxy_output(message_id INTEGER NOT NULL REFERENCES proxy_calls(message_id) ON DELETE CASCADE, stream TEXT NOT NULL CHECK(stream IN ('stdout','stderr')), bytes BLOB NOT NULL CHECK(length(bytes)<=2097152), PRIMARY KEY(message_id,stream));").map_err(err)
    }
    pub(super) fn persist_output(db:&Connection,mid:i64,output:&CapturedOutput)->Result<OutputSummary> {
        let agent:String=db.query_row("SELECT agent FROM messages WHERE id=?1",[mid],|r|r.get(0)).map_err(err)?;
        let used:i64=db.query_row("SELECT coalesce(sum(length(o.bytes)),0) FROM proxy_output o JOIN messages m ON m.id=o.message_id WHERE m.agent=?1",[&agent],|r|r.get(0)).map_err(err)?;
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
    #[cfg(feature="desktop")]
    pub(crate) fn local_copy_output(&self,agent:&str,mid:i64,stream:&str)->Result<String>{
        if !matches!(stream,"stdout"|"stderr"){return Err("Invalid output stream".into())}
        let db=self.0.lock().unwrap();
        let bytes:Vec<u8>=db.query_row("SELECT o.bytes FROM proxy_output o JOIN messages m ON m.id=o.message_id WHERE o.message_id=?1 AND m.agent=?2 AND o.stream=?3",params![mid,agent,stream],|r|r.get(0)).optional().map_err(err)?.ok_or("Recorded output is unavailable")?;
        Ok(match std::str::from_utf8(&bytes){Ok(s) if !bytes.contains(&0)=>s.to_owned(),_=>base64::engine::general_purpose::STANDARD.encode(bytes)})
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
            if call.stdout.contains("[output truncated")||call.stdout.contains("[output incomplete")||call.stdout.contains("[output read error]")||call.stdout.contains('\u{fffd}'){return Err("Legacy output is incomplete or lossy; use a patch file".into())}
            call.stdout
        };
        Ok((stdout,call.root))
    }
}

fn output_page(mid:i64,stream:&str,offset:usize,mut bytes:Vec<u8>,available:usize,capture:Value,status:&str,live:bool)->Value {
    // Prefer text, but never drop bytes at UTF-8 boundaries or in binary data.
    if let Err(e)=std::str::from_utf8(&bytes) {
        if e.error_len().is_none()&&e.valid_up_to()>0&&offset+bytes.len()<available {bytes.truncate(e.valid_up_to());}
    }
    let next=offset+bytes.len();
    let (encoding,data)=match std::str::from_utf8(&bytes){Ok(s) if !bytes.contains(&0)=>("utf8",s.to_owned()),_=>("base64",base64::engine::general_purpose::STANDARD.encode(&bytes))};
    json!({"message_id":mid,"stream":stream,"offset":offset,"next_offset":next,"has_more":next<available,"encoding":encoding,"data":data,"capture":capture,"status":status,"live":live,"finished":!live,"available_bytes":available})
}
