//! Model-facing status and replayable, non-destructive byte windows. The
//! operation ledger owns authorization; the local child owns live evidence.
use super::*;
use crate::local_tool::{Call, Operation, ProcessMark, ProcessObservation, ProcessOutputPage, ProcessRuntime};
use serde_json::{Value,json};
use base64::Engine;

#[derive(Default)]
struct Ledger {
    queued: Option<i64>,
    reserved: Option<i64>,
    spawned: Option<i64>,
    reaping: Option<i64>,
    settled: Option<i64>,
    stdout: Option<i64>,
    stderr: Option<i64>,
    reason: Option<String>,
}

pub(crate) struct ManagedProcessView {
    phase: &'static str,
    is_process:bool,
    timed_out: bool,
    reason: Option<String>,
    queued_seconds: Option<f64>,
    launching_seconds: Option<f64>,
    operation_age_seconds: Option<f64>,
    process_elapsed_seconds: Option<f64>,
    last_stdout_age_seconds: Option<f64>,
    last_stderr_age_seconds: Option<f64>,
    delta: Option<[Value;2]>,
}

fn seconds_between(end:i64,start:i64)->f64 {end.saturating_sub(start).max(0) as f64/1000.}
impl ManagedProcessView {
    pub(crate) fn available(&self)->bool {
        self.delta.as_ref().is_some_and(|pages|pages.iter().any(|page|
            page["next_offset"].as_u64()>page["offset"].as_u64()))
    }

    pub(crate) fn append(self,result:&mut Value) {
        result["execution_phase"]=json!(self.phase);
        result["queue_reason"]=json!(self.reason);
        result["queued_seconds"]=json!(self.queued_seconds);
        result["operation_age_seconds"]=json!(self.operation_age_seconds);
        if !self.is_process{return;}
        if self.timed_out { result["termination_reason"]=json!("timeout"); }
        if matches!(self.phase,"launching"|"draining") {result["status"]=json!(self.phase);}
        result["launching_seconds"]=json!(self.launching_seconds);
        result["process_elapsed_seconds"]=json!(self.process_elapsed_seconds);
        result["last_stdout_age_seconds"]=json!(self.last_stdout_age_seconds);
        result["last_stderr_age_seconds"]=json!(self.last_stderr_age_seconds);
        result["last_output_age_seconds"]=json!(match(self.last_stdout_age_seconds,self.last_stderr_age_seconds){
            (Some(a),Some(b))=>Some(a.min(b)),(a,b)=>a.or(b)
        });
        if let Some([stdout,stderr])=self.delta {
            result["next_output_cursor"]=json!({"stdout":stdout["next_offset"],"stderr":stderr["next_offset"]});
            result["has_more_output"]=json!(stdout["has_more"]==true||stderr["has_more"]==true);
            result["truncated"]=json!(stdout["capture_limited"]==true||stderr["capture_limited"]==true);
            result["output_delta"]=json!({"stdout":stdout,"stderr":stderr});
        }
    }
}

/// Return at most `limit` raw bytes, with up to the requested adjacent lines.
/// Never cross the current contiguous retained range. A long line may be capped;
/// keep the match's starting byte in the preview when possible.
fn output_context(bytes:&[u8],start:usize,end:usize,lines:usize,limit:usize)->(usize,usize,bool){
    let left=start.saturating_sub(limit);let right=end.saturating_add(limit).min(bytes.len());
    let mut lo=start;let mut hi=end;
    for _ in 0..=lines{
        match bytes[left..lo].iter().rposition(|b|*b==b'\n') {Some(i)=>lo=(left+i).max(left),None=>{lo=left;break;}}
    }
    if lo>left&&bytes[lo]==b'\n'{lo+=1;}
    for _ in 0..=lines{
        match bytes[hi..right].iter().position(|b|*b==b'\n'){Some(i)=>hi+=i+1,None=>{hi=right;break;}}
    }
    let mut cut=(lo==left&&left>0)||(hi==right&&right<bytes.len());
    if hi-lo>limit{
        cut=true;lo=lo.max(start.saturating_sub(limit/2));hi=lo.saturating_add(limit).min(hi);
    }
    (lo,hi,cut)
}

impl Store {
    /// Search retained, settled bytes. No reopening files and no joining ranges
    /// across a capture gap; offsets refer to original streams. Context previews
    /// are independently bounded and never replace the exact byte ranges.
    pub(crate) fn managed_find_recorded_output(&self,run:&str,token:&str,assignment:&str,mid:i64,query:&str,mode:&str,context:usize)->Result<Value>{
        if query.is_empty()||query.len()>256{return Err("output_find must be 1..256 UTF-8 bytes".into());}
        if context>5{return Err("output_find_context must be 0..5".into());}
        let pattern=match mode{"literal"=>regex::escape(query),"regex"=>query.to_owned(),_=>return Err("output_find_mode must be literal or regex".into())};
        let matcher=regex::bytes::RegexBuilder::new(&pattern).size_limit(1024*1024).build().map_err(|e|format!("Invalid output pattern: {e}"))?;
        let db=self.0.lock().unwrap();
        let call=Self::pool_read_result_db(&db,run,token,assignment,mid)?;
        if call.in_flight(){return Err("Output search requires a settled operation; observe its existing ID until terminal".into());}
        if !matches!(call.operation,Operation::Coding{tool:crate::coding::Tool::ExecCommand{..}}){
            return Err("output_find applies only to command output".into());
        }
        let mut matches=Vec::new();let mut capped=false;let mut loss=false;
        let mut scanned=0usize;let mut context_budget=8192usize;let mut context_limited=false;
        for stream in ["stdout","stderr"]{
            let capture=call.output.as_ref().map(|o|if stream=="stdout"{&o.stdout}else{&o.stderr});
            let prefix:Vec<u8>=db.query_row("SELECT coalesce(substr(bytes,1,?3),x'') FROM proxy_output WHERE message_id=?1 AND stream=?2",
                params![mid,stream,(crate::local_tool::MAX_STREAM_BYTES+1) as i64],|r|r.get(0)).optional().map_err(err)?.unwrap_or_default();
            let tail:Option<(u64,Vec<u8>)>=db.query_row(
                "SELECT start_offset,coalesce(substr(bytes,1,?3),x'') FROM proxy_process_tail WHERE message_id=?1 AND stream=?2",
                params![mid,stream,(crate::local_tool::LIVE_TAIL_BYTES+1) as i64],|r|Ok((r.get::<_,i64>(0)? as u64,r.get(1)?))).optional().map_err(err)?;
            let prefix_len=prefix.len() as u64;
            let mut ranges=vec![(0,prefix)];
            if let Some((start,bytes))=tail{
                if start<=prefix_len {
                    let overlap=prefix_len.saturating_sub(start) as usize;
                    if let Some(suffix)=bytes.get(overlap..){ranges[0].1.extend(suffix);}
                }else{loss=true;ranges.push((start,bytes));}
            }
            if capture.is_some_and(|c|c.observed_bytes>ranges.iter().map(|(start,bytes)|start+bytes.len() as u64).max().unwrap_or(0)){loss=true;}
            if capture.is_none()&&(!call.stdout.is_empty()||!call.stderr.is_empty()){loss=true;}
            for (start,bytes) in ranges{
                scanned+=bytes.len();
                for m in matcher.find_iter(&bytes){
                    if matches.len()>=100{capped=true;break;}
                    let mut row=json!({"stream":stream,"start_offset":start+m.start() as u64,"end_offset":start+m.end() as u64});
                    if context>0{
                        if context_budget==0{context_limited=true;row["context_omitted"]=json!(true);}
                        else{
                            let limit=context_budget.min(1024);
                            let (from,to,cut)=output_context(&bytes,m.start(),m.end(),context,limit);
                            let slice=&bytes[from..to];context_budget-=slice.len();context_limited|=cut;
                            let (encoding,data)=match crate::output_text::utf8_text(slice){Some(text)=>("utf8",text.to_owned()),None=>("base64",base64::engine::general_purpose::STANDARD.encode(slice))};
                            row["context"]=json!({"start_offset":start+from as u64,"end_offset":start+to as u64,"encoding":encoding,"data":data,"truncated":cut});
                        }
                    }
                    matches.push(row);
                }
            }
        }
        Ok(json!({"matches":matches,"unit":"byte","scanned_bytes":scanned,
            "capture_loss":loss,"match_limit_reached":capped,"complete":!loss&&!capped,
            "context_limited":context_limited,"context_bytes":8192-context_budget}))
    }

    pub(super) fn init_process_observation(db:&Connection)->Result<()> {
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS proxy_process_observation(
                message_id INTEGER PRIMARY KEY REFERENCES proxy_calls(message_id) ON DELETE CASCADE,
                queued_ms INTEGER NOT NULL, reserved_ms INTEGER, spawned_ms INTEGER, reaping_ms INTEGER,
                settled_ms INTEGER, stdout_ms INTEGER, stderr_ms INTEGER, queue_reason TEXT
             );
             CREATE TABLE IF NOT EXISTS proxy_parallel_reservations(
                 message_id INTEGER PRIMARY KEY REFERENCES proxy_calls(message_id) ON DELETE CASCADE
             );
             CREATE TABLE IF NOT EXISTS proxy_process_tail(
                 message_id INTEGER NOT NULL REFERENCES proxy_calls(message_id) ON DELETE CASCADE,
                 stream TEXT NOT NULL CHECK(stream IN ('stdout','stderr')),
                 start_offset INTEGER NOT NULL,
                 bytes BLOB NOT NULL CHECK(length(bytes)<=262144),
                 PRIMARY KEY(message_id,stream)
             );
             CREATE TRIGGER IF NOT EXISTS proxy_process_reservation AFTER UPDATE OF status ON proxy_calls
             WHEN NEW.status='running' AND OLD.status<>'running'
             BEGIN UPDATE proxy_process_observation SET reserved_ms=CAST(unixepoch('subsec')*1000 AS INTEGER),
                 queue_reason=NULL WHERE message_id=NEW.message_id;
             END;
             CREATE TRIGGER IF NOT EXISTS proxy_process_settlement AFTER UPDATE OF status ON proxy_calls
             WHEN OLD.status IN ('queued','pending','running') AND NEW.status NOT IN ('queued','pending','running')
             BEGIN UPDATE proxy_process_observation SET settled_ms=CAST(unixepoch('subsec')*1000 AS INTEGER),
                 queue_reason=NULL WHERE message_id=NEW.message_id;
             END;"
        ).map_err(err)
    }

    pub(super) fn record_process_request(db:&Connection,mid:i64)->Result<()> {
        db.execute("INSERT INTO proxy_process_observation(message_id,queued_ms) VALUES(?1,?2)",
            params![mid,crate::local_tool::unix_ms()]).map_err(err)?;
        Ok(())
    }

    pub(super) fn record_process_queue_reason(db:&Connection,mid:i64,reason:&str)->Result<()> {
        db.execute("UPDATE proxy_process_observation SET queue_reason=?2
                    WHERE message_id=?1 AND queue_reason IS NOT ?2",params![mid,reason]).map_err(err)?;
        Ok(())
    }

    // Non-shell operation: the local worker passed admission. The timestamp is
    // stored in the shared start column; it is not evidence that an external child spawned.
    pub(super) fn record_generic_worker_start(&self,mid:i64)->Result<()> {
        let db=self.0.lock().unwrap();
        let changed=db.execute("UPDATE proxy_process_observation SET spawned_ms=?2
            WHERE message_id=?1 AND spawned_ms IS NULL AND EXISTS(SELECT 1 FROM proxy_calls WHERE message_id=?1 AND status='running')",
            params![mid,crate::local_tool::unix_ms()]).map_err(err)?;
        drop(db);
        if changed>0{self.2.notify_waiters();}
        Ok(())
    }

    pub(super) fn record_parallel_reservation(db:&Connection,mid:i64)->Result<()>{
        db.execute("INSERT INTO proxy_parallel_reservations(message_id) VALUES(?1)",[mid]).map_err(err)?;
        Ok(())
    }

    pub(super) fn reserved_as_parallel(db:&Connection,mid:i64)->Result<bool>{
        db.query_row("SELECT EXISTS(SELECT 1 FROM proxy_parallel_reservations WHERE message_id=?1)",
            [mid],|r|r.get(0)).map_err(err)
    }

    pub(super) fn record_process_settlement(db:&Connection,mid:i64,observed:ProcessObservation)->Result<()> {
        let stamp=|mark:Option<ProcessMark>|mark.map(|m|m.unix_ms);
        db.execute("UPDATE proxy_process_observation SET spawned_ms=?2,reaping_ms=?3,stdout_ms=?4,stderr_ms=?5
                    WHERE message_id=?1",params![mid,stamp(observed.spawned),stamp(observed.reaping),
                    stamp(observed.stdout),stamp(observed.stderr)]).map_err(err)?;
        if observed.timed_out {db.execute("INSERT OR IGNORE INTO proxy_process_timeouts(message_id) VALUES(?1)",[mid]).map_err(err)?;}
        Ok(())
    }

    pub(super) fn persist_process_tail(db:&Connection,mid:i64,chat:&str,runtime:&ProcessRuntime)->Result<()>{
        for stream in ["stdout","stderr"]{
            let Some((offset,bytes))=runtime.saved_tail(stream)? else{continue};
            if Self::stored_output_bytes(db,chat)?.saturating_add(bytes.len() as i64)>super::output_store::CHAT_BYTES{break;}
            db.execute("INSERT INTO proxy_process_tail(message_id,stream,start_offset,bytes) VALUES(?1,?2,?3,?4)",
                params![mid,stream,offset as i64,bytes]).map_err(err)?;
        }
        Ok(())
    }

    pub(crate) fn process_changes(&self,mid:i64)->Option<Arc<tokio::sync::Notify>> {
        self.3.active_processes.lock().unwrap().get(&mid).map(|p|p.changed.clone())
    }

    pub(crate) fn managed_coding_snapshot(&self,run:&str,token:&str,assignment:&str,mid:i64,
        output_cursor:Option<[u64;2]>,limit:usize)->Result<(Call,Option<ManagedProcessView>)> {
        let db=self.0.lock().unwrap();
        let call=Self::pool_read_result_db(&db,run,token,assignment,mid)?;
        let is_process=matches!(call.operation,Operation::Coding{tool:crate::coding::Tool::ExecCommand{..}});
        if !matches!(call.operation,Operation::Coding{..}|Operation::ApplyPatch{..}) {return Ok((call,None));}
        let ledger=db.query_row("SELECT queued_ms,reserved_ms,spawned_ms,reaping_ms,settled_ms,
            stdout_ms,stderr_ms,queue_reason FROM proxy_process_observation WHERE message_id=?1",
            [mid],|r|Ok(Ledger{queued:r.get(0)?,reserved:r.get(1)?,spawned:r.get(2)?,reaping:r.get(3)?,
                settled:r.get(4)?,stdout:r.get(5)?,stderr:r.get(6)?,reason:r.get(7)?})).optional().map_err(err)?
            .unwrap_or_default();
        if !is_process {
            let now=crate::local_tool::unix_ms();
            let phase=match call.status.as_str(){
                "pending"|"queued"=>"queued",
                "running" if ledger.spawned.is_some()=>"running",
                "running"=>"reserved",
                _=>"terminal",
            };
            let view=ManagedProcessView{phase,is_process:false,timed_out:false,
                reason:(phase=="queued").then_some(ledger.reason).flatten(),
                queued_seconds:ledger.queued.map(|start|seconds_between(ledger.reserved.or(ledger.settled).unwrap_or(now),start)),
                operation_age_seconds:ledger.queued.map(|start|seconds_between(now,start)),
                launching_seconds:None,process_elapsed_seconds:None,last_stdout_age_seconds:None,last_stderr_age_seconds:None,delta:None};
            return Ok((call,Some(view)));
        }
        let live=call.in_flight();
        let runtime=if live {self.3.active_processes.lock().unwrap().get(&mid).cloned()} else {None};
        let delta=if let Some([stdout,stderr])=output_cursor {
            let page=|stream,offset,limit|process_delta(&db,&call,runtime.as_deref(),mid,stream,offset,limit);
            // Both streams get a share when noisy. Borrow unused capacity from
            // the other stream without committing either cursor on the server.
            let used=|v:&Value|v["next_offset"].as_u64().unwrap_or(0)
                .saturating_sub(v["start_offset"].as_u64().unwrap_or(0)) as usize;
            let stderr_share=if limit==1 { ((stdout^stderr)&1) as usize } else { limit/2 };
            let mut err=page("stderr",stderr,stderr_share)?;
            let out=page("stdout",stdout,limit-used(&err))?;
            if err["has_more"]==true && limit.saturating_sub(used(&out))>stderr_share {
                err=page("stderr",stderr,limit-used(&out))?;
            }
            Some([out,err])
        }else{None};
        let observed=runtime.as_ref().map(|p|p.observe()).unwrap_or_default();
        let now=crate::local_tool::unix_ms();
        let spawned_at=observed.spawned.map(|s|s.unix_ms).or(ledger.spawned);
        let phase=match call.status.as_str(){
            "queued"|"pending"=>"queued",
            "running" if observed.reaping.is_some() => "draining",
            "running" if spawned_at.is_some() => "running",
            "running" => "launching",
            _=>"terminal",
        };
        let process_elapsed_seconds=if let Some(spawned)=observed.spawned {
            Some(observed.reaping.map_or_else(||spawned.mono.elapsed(),|r|
                r.mono.saturating_duration_since(spawned.mono)).as_secs_f64())
        }else{spawned_at.zip(ledger.reaping.or(ledger.settled)).map(|(start,end)|seconds_between(end,start))};
        let staleness=|live:Option<ProcessMark>,persisted:Option<i64>|
            live.map(|m|m.mono.elapsed().as_secs_f64()).or_else(||persisted.map(|stamp|seconds_between(now,stamp)));
        let timed_out=observed.timed_out||db.query_row("SELECT EXISTS(SELECT 1 FROM proxy_process_timeouts WHERE message_id=?1)",[mid],|r|r.get::<_,bool>(0)).map_err(err)?;
        let view=ManagedProcessView{
            phase,is_process:true,timed_out,reason:(phase=="queued").then_some(ledger.reason).flatten(),
            queued_seconds:ledger.queued.map(|start|seconds_between(ledger.reserved.or(ledger.settled).unwrap_or(now),start)),
            launching_seconds:ledger.reserved.map(|start|seconds_between(spawned_at.or(ledger.settled).unwrap_or(now),start)),
            operation_age_seconds:ledger.queued.map(|start|seconds_between(now,start)),
            process_elapsed_seconds,last_stdout_age_seconds:staleness(observed.stdout,ledger.stdout),
            last_stderr_age_seconds:staleness(observed.stderr,ledger.stderr),delta,
        };
        Ok((call,Some(view)))
    }
}

pub(super) fn process_delta(db:&Connection,call:&Call,runtime:Option<&ProcessRuntime>,mid:i64,
    stream:&str,offset:u64,limit:usize)->Result<Value> {
    let page=if let Some(runtime)=runtime{
        runtime.managed_page(stream,offset,limit)?
    }else if call.in_flight() {
        if offset!=0 {return Err("Output offset exceeds available length".into())}
        ProcessOutputPage{start:0,bytes:vec![],context_start:0,context:vec![],available_prefix:0,tail_start:None,observed:0,limitation:None}
    }else{
        let capture=call.output.as_ref().map(|out|if stream=="stdout"{&out.stdout}else{&out.stderr});
        let tail:Option<i64>=db.query_row("SELECT start_offset FROM proxy_process_tail WHERE message_id=?1 AND stream=?2",
            params![mid,stream],|r|r.get(0)).optional().map_err(err)?;
        let tail_start=tail.map(|n|n as u64);
        let prefix=capture.filter(|s|s.sha256.is_some()).map_or(0,|s|s.stored_bytes as u64);
        let observed=capture.map_or(0,|s|s.observed_bytes);
        let (start,bytes,context_start,context)=if offset<prefix||tail_start.is_some_and(|tail|tail<=prefix){
            let contiguous_end=if tail_start.is_some_and(|tail|tail<=prefix){observed}else{prefix};
            if offset>contiguous_end{return Err("Output offset exceeds observed bytes".into());}
            let end=offset.saturating_add(limit as u64).min(contiguous_end);
            let context_end=end.saturating_add(crate::output_text::LOOKAHEAD as u64).min(contiguous_end);
            let mut context:Vec<u8>=if prefix==0{Vec::new()}else{db.query_row("SELECT substr(bytes,1,?3) FROM proxy_output WHERE message_id=?1 AND stream=?2",
                params![mid,stream,context_end.min(prefix) as i64],|r|r.get(0)).optional().map_err(err)?.ok_or("Recorded output missing")?};
            if context_end>prefix{let tail=tail_start.ok_or("Recorded tail missing")?;let suffix:Vec<u8>=db.query_row("SELECT substr(bytes,?3,?4) FROM proxy_process_tail WHERE message_id=?1 AND stream=?2",
                params![mid,stream,(prefix-tail) as i64+1,(context_end-prefix) as i64],|r|r.get(0)).optional().map_err(err)?.ok_or("Recorded tail missing")?;context.extend(suffix);}
            let bytes=context.get(offset as usize..end as usize).ok_or("Recorded output length mismatch")?.to_vec();
            (offset,bytes,0,context)
        }else if let Some(tail)=tail_start{
            if offset>observed{return Err("Output offset exceeds observed bytes".into());}
            let start=offset.max(tail);
            let end=start.saturating_add(limit as u64).min(observed);
            let context_end=end.saturating_add(crate::output_text::LOOKAHEAD as u64).min(observed);
            let context:Vec<u8>=db.query_row("SELECT substr(bytes,1,?3) FROM proxy_process_tail WHERE message_id=?1 AND stream=?2",
                params![mid,stream,(context_end-tail) as i64],|r|r.get(0)).optional().map_err(err)?.ok_or("Recorded tail missing")?;
            let bytes=context.get((start-tail) as usize..(end-tail) as usize).ok_or("Recorded tail length mismatch")?.to_vec();
            (start,bytes,tail,context)
        }else{
            if capture.is_some() && offset>observed{return Err("Output offset exceeds observed bytes".into());}
            (offset,vec![],offset,vec![])
        };
        let limitation=if tail_start.is_some_and(|tail|tail>prefix){Some("output_overrun".into())}
            else if tail_start==Some(prefix) && capture.is_some_and(|s|s.limitation.as_deref()==Some("capture_limit")){None}
            else if let Some(s)=capture{s.limitation.clone()}
            else if offset>0||!call.stdout.is_empty()||!call.stderr.is_empty(){Some("raw_output_unavailable".into())}
            else{None};
        ProcessOutputPage{start,bytes,context_start,context,available_prefix:prefix,tail_start,observed,limitation}
    };
    let ProcessOutputPage{start,mut bytes,context_start,context,available_prefix,tail_start,observed,limitation}=page;
    let end=if tail_start.is_some(){observed}else{available_prefix};
    let contiguous_end=if start<available_prefix && !tail_start.is_some_and(|tail|tail<=available_prefix){available_prefix}else{end};
    // Keep UTF-8 boundaries where possible. If a valid prefix can't fit or
    // the child emits binary data, bytes are still available, via base64.
    if let Err(e)=std::str::from_utf8(&bytes){
        if e.error_len().is_none()&&e.valid_up_to()>0&&start+(bytes.len() as u64)<contiguous_end{
            bytes.truncate(e.valid_up_to());
        }
    }
    // Decode against the contiguous retained prefix, never against arbitrary
    // capture/page cuts. This is a presentation sidecar, not the byte payload.
    let local_start=(start-context_start) as usize;
    let projection=crate::output_text::project(&context,local_start..local_start+bytes.len());
    if let Some(p)=&projection{if p.end>local_start&&p.end<local_start+bytes.len()&&start+(bytes.len() as u64)<contiguous_end{bytes.truncate(p.end-local_start);}}
    let next=start+bytes.len() as u64;
    let text_projection=projection.filter(|p|p.transcoded&&p.end==local_start+bytes.len()).map(|p|json!({"text":p.text,"start_offset":start,"end_offset":next,"kind":"decoded_unicode"}));
    let (encoding,data)=match crate::output_text::utf8_text(&bytes){
        Some(s)=>("utf8",s.to_owned()),
        _=>("base64",base64::engine::general_purpose::STANDARD.encode(bytes)),
    };
    let mut result=json!({"offset":offset,"start_offset":start,"dropped_bytes":start.saturating_sub(offset),
        "next_offset":next,"has_more":next<end,"encoding":encoding,
        "data":data,"available_bytes":available_prefix,"retained_tail_start":tail_start,
        "retained_bytes":available_prefix+tail_start.map_or(0,|t|observed.saturating_sub(t.max(available_prefix))),
        "archive_prefix_limit_bytes":crate::local_tool::MAX_STREAM_BYTES,"rolling_tail_limit_bytes":crate::local_tool::LIVE_TAIL_BYTES,
        "observed_bytes":observed,"capture_limited":limitation.is_some(),"limitation":limitation});
    if let Some(text)=text_projection{result["text_projection"]=text;}
    Ok(result)
}
