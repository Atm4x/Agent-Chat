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

    pub(crate) fn append(self,result:&mut Value,legacy:bool) {
        result["execution_phase"]=json!(self.phase);
        if matches!(self.phase,"launching"|"draining") {result["status"]=json!(self.phase);}
        result["queue_reason"]=json!(self.reason);
        result["queued_seconds"]=json!(self.queued_seconds);
        result["launching_seconds"]=json!(self.launching_seconds);
        result["operation_age_seconds"]=json!(self.operation_age_seconds);
        result["process_elapsed_seconds"]=json!(self.process_elapsed_seconds);
        result["last_stdout_age_seconds"]=json!(self.last_stdout_age_seconds);
        result["last_stderr_age_seconds"]=json!(self.last_stderr_age_seconds);
        result["last_output_age_seconds"]=json!(match(self.last_stdout_age_seconds,self.last_stderr_age_seconds){
            (Some(a),Some(b))=>Some(a.min(b)),(a,b)=>a.or(b)
        });
        if let Some([stdout,stderr])=self.delta {
            if legacy {
            let shown=|page:&Value|if page["encoding"]=="utf8" {page["data"].as_str().unwrap_or("").to_owned()}else{String::new()};
            let out=shown(&stdout);let err=shown(&stderr);
            let output=if err.is_empty(){out.clone()}else if out.is_empty(){err.clone()}else{format!("{out}\n{err}")};
            result["stdout"]=json!(out);result["stderr"]=json!(err);result["output"]=json!(output);
            }
            result["next_output_cursor"]=json!({"stdout":stdout["next_offset"],"stderr":stderr["next_offset"]});
            result["has_more_output"]=json!(stdout["has_more"]==true||stderr["has_more"]==true);
            result["truncated"]=json!(stdout["capture_limited"]==true||stderr["capture_limited"]==true);
            result["output_delta"]=json!({"stdout":stdout,"stderr":stderr});
        }
    }
}

impl Store {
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
        output_cursor:Option<[u64;2]>,limit:usize,legacy:bool)->Result<(Call,Option<ManagedProcessView>)> {
        let db=self.0.lock().unwrap();
        let call=Self::pool_read_result_db(&db,run,token,assignment,mid)?;
        if !matches!(call.operation,Operation::Coding{tool:crate::coding::Tool::ExecCommand{..}}){
            return Ok((call,None));
        }
        let ledger=db.query_row("SELECT queued_ms,reserved_ms,spawned_ms,reaping_ms,settled_ms,
            stdout_ms,stderr_ms,queue_reason FROM proxy_process_observation WHERE message_id=?1",
            [mid],|r|Ok(Ledger{queued:r.get(0)?,reserved:r.get(1)?,spawned:r.get(2)?,reaping:r.get(3)?,
                settled:r.get(4)?,stdout:r.get(5)?,stderr:r.get(6)?,reason:r.get(7)?})).optional().map_err(err)?
            .unwrap_or_default();
        let live=call.in_flight();
        let runtime=if live {self.3.active_processes.lock().unwrap().get(&mid).cloned()} else {None};
        let delta=if let Some([stdout,stderr])=output_cursor {
            let page=|stream,offset,limit|process_delta(&db,&call,runtime.as_deref(),mid,stream,offset,limit);
            if legacy {
                Some([page("stdout",stdout,limit)?,page("stderr",stderr,limit)?])
            } else {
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
            }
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
        let view=ManagedProcessView{
            phase,reason:(phase=="queued").then_some(ledger.reason).flatten(),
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
        ProcessOutputPage{start:0,bytes:vec![],available_prefix:0,tail_start:None,observed:0,limitation:None}
    }else{
        let capture=call.output.as_ref().map(|out|if stream=="stdout"{&out.stdout}else{&out.stderr});
        let tail:Option<i64>=db.query_row("SELECT start_offset FROM proxy_process_tail WHERE message_id=?1 AND stream=?2",
            params![mid,stream],|r|r.get(0)).optional().map_err(err)?;
        let tail_start=tail.map(|n|n as u64);
        let prefix=capture.filter(|s|s.sha256.is_some()).map_or(0,|s|s.stored_bytes as u64);
        let observed=capture.map_or(0,|s|s.observed_bytes);
        let (start,bytes)=if offset<prefix{
            let bytes=db.query_row("SELECT substr(bytes,?3,?4) FROM proxy_output WHERE message_id=?1 AND stream=?2",
                params![mid,stream,offset as i64+1,limit as i64],|r|r.get(0)).optional().map_err(err)?
                .ok_or("Recorded output missing")?;
            (offset,bytes)
        }else if let Some(tail)=tail_start{
            if offset>observed{return Err("Output offset exceeds observed bytes".into());}
            let start=offset.max(tail);
            let bytes=db.query_row("SELECT substr(bytes,?3,?4) FROM proxy_process_tail WHERE message_id=?1 AND stream=?2",
                params![mid,stream,(start-tail) as i64+1,limit as i64],|r|r.get(0)).optional().map_err(err)?
                .ok_or("Recorded tail missing")?;
            (start,bytes)
        }else{
            if capture.is_some() && offset>observed{return Err("Output offset exceeds observed bytes".into());}
            (offset,vec![])
        };
        let limitation=if tail_start.is_some_and(|tail|tail>prefix){Some("output_overrun".into())}
            else if tail_start==Some(prefix) && capture.is_some_and(|s|s.limitation.as_deref()==Some("capture_limit")){None}
            else if let Some(s)=capture{s.limitation.clone()}
            else if offset>0||!call.stdout.is_empty()||!call.stderr.is_empty(){Some("raw_output_unavailable".into())}
            else{None};
        ProcessOutputPage{start,bytes,available_prefix:prefix,tail_start,observed,limitation}
    };
    let ProcessOutputPage{start,mut bytes,available_prefix,tail_start,observed,limitation}=page;
    let end=if tail_start.is_some(){observed}else{available_prefix};
    let contiguous_end=if start<available_prefix && tail_start!=Some(available_prefix){available_prefix}else{end};
    // Keep UTF-8 boundaries where possible. If a valid prefix can't fit or
    // the child emits binary data, bytes are still available, via base64.
    if let Err(e)=std::str::from_utf8(&bytes){
        if e.error_len().is_none()&&e.valid_up_to()>0&&start+(bytes.len() as u64)<contiguous_end{
            bytes.truncate(e.valid_up_to());
        }
    }
    let next=start+bytes.len() as u64;
    let (encoding,data)=match std::str::from_utf8(&bytes){
        Ok(s) if !bytes.contains(&0)=>("utf8",s.to_owned()),
        _=>("base64",base64::engine::general_purpose::STANDARD.encode(bytes)),
    };
    Ok(json!({"offset":offset,"start_offset":start,"dropped_bytes":start.saturating_sub(offset),
        "next_offset":next,"has_more":next<end,"encoding":encoding,
        "data":data,"available_bytes":available_prefix,"retained_tail_start":tail_start,
        "observed_bytes":observed,"capture_limited":limitation.is_some(),"limitation":limitation}))
}
