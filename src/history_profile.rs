//! Opt-in, bounded diagnostics for explicit history navigation on the UI thread.
//! No message text, search terms, paths or conversation identifiers in records.
use std::{cell::RefCell, io::{BufWriter, Write}, time::{Instant, SystemTime, UNIX_EPOCH}};

const MAX_OPERATIONS: usize = 256;
const MAX_PARTS: usize = 64;
struct Recorder { output: BufWriter<std::fs::File>, remaining: usize }
struct Trace { kind: &'static str, started: Instant, wall_start_ns: u64, parts: Vec<Part>, search_worker:Option<SearchWorker> }
#[derive(serde::Serialize)]
struct SearchWorker {queue_ns:u64,reader_ns:u64,sql_ns:u64}
#[derive(serde::Serialize)]
struct Part { name: &'static str, start_ns: u64, elapsed_ns: u64 }
thread_local! {
    static RECORDER: RefCell<Option<Recorder>> = RefCell::new(std::env::var_os("AGENT_CHAT_HISTORY_PROFILE").and_then(|path| {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
            Ok(file)=>Some(Recorder{output:BufWriter::new(file),remaining:MAX_OPERATIONS}),
            Err(_)=>{eprintln!("Agent Chat: cannot open new history profile");None}
        }
    }));
    static TRACE: RefCell<Option<Trace>> = const { RefCell::new(None) };
}
fn ns(d: std::time::Duration)->u64 { d.as_nanos().min(u64::MAX as u128) as u64 }
fn wall_ns()->u64 { ns(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()) }

pub(crate) struct Operation(bool);
pub(crate) fn operation(kind: &'static str)->Operation {
    let enabled=RECORDER.with(|r|r.borrow().is_some());
    if !enabled{return Operation(false);}
    TRACE.with(|trace| {
        let mut trace=trace.borrow_mut();
        if trace.is_some(){return Operation(false);}
        *trace=Some(Trace{kind,started:Instant::now(),wall_start_ns:wall_ns(),parts:Vec::new(),search_worker:None});
        Operation(true)
    })
}
impl Drop for Operation {
    fn drop(&mut self) {
        if !self.0{return;}
        let Some(trace)=TRACE.with(|t|t.borrow_mut().take()) else{return;};
        let row=serde_json::json!({"kind":trace.kind,"wall_start_ns":trace.wall_start_ns,"wall_end_ns":wall_ns(),"elapsed_ns":ns(trace.started.elapsed()),"parts":trace.parts,"search_worker":trace.search_worker});
        RECORDER.with(|r|{
            let mut r=r.borrow_mut();
            let Some(rec)=r.as_mut() else{return;};
            let ok=serde_json::to_writer(&mut rec.output,&row).is_ok()&&rec.output.write_all(b"\n").is_ok()&&rec.output.flush().is_ok();
            rec.remaining-=1;
            if !ok||rec.remaining==0{*r=None;}
        });
    }
}
pub(crate) struct Phase(Option<(&'static str,Instant)>);
pub(crate) fn phase(name:&'static str)->Phase {
    Phase(TRACE.with(|trace|trace.borrow().is_some()).then(||(name,Instant::now())))
}
impl Drop for Phase {
    fn drop(&mut self) {
        let Some((name,started))=self.0 else{return;};
        let elapsed_ns=ns(started.elapsed());
        TRACE.with(|t| {
            if let Some(trace)=t.borrow_mut().as_mut() && trace.parts.len()<MAX_PARTS {
                trace.parts.push(Part{name,start_ns:ns(started.saturating_duration_since(trace.started)),elapsed_ns});
            }
        });
    }
}

/// The worker timings are separate from inclusive UI phases; they may overlap GUI work.
pub(crate) fn search_worker(queue:std::time::Duration,reader:std::time::Duration,sql:std::time::Duration) {
    TRACE.with(|trace|{if let Some(trace)=trace.borrow_mut().as_mut(){trace.search_worker=Some(SearchWorker{queue_ns:ns(queue),reader_ns:ns(reader),sql_ns:ns(sql)});}});
}
