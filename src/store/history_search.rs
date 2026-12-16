//! One cancellable read-only WAL lane. Never share the writer's connection or lock.
use super::{Connection, Store, Result, err, history_store::{HistoryMatch, search_history_on, validate_search}};
use rusqlite::{OpenFlags, OptionalExtension};
use super::history_search_index::{SearchIndex,INDEX_BUDGET};
use std::{path::PathBuf, sync::{Arc, Mutex, Condvar, atomic::{AtomicU64, Ordering}}, thread, time::{Duration,Instant}};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SearchScope {
    epoch: Vec<u8>,
    reset_revision: i64,
}
impl SearchScope {
    fn read(db:&Connection, agent:&str)->Result<Option<Self>> {
        db.query_row("SELECT epoch,reset_revision FROM history_versions WHERE agent=?1",[agent],|r|Ok(Self{epoch:r.get(0)?,reset_revision:r.get(1)?})).optional().map_err(err)
    }
}
impl Store {
    pub(crate) fn history_search_scope(&self,agent:&str)->Result<Option<SearchScope>> {
        SearchScope::read(&self.0.lock().unwrap(),agent)
    }
    pub(crate) fn history_search_lane(&self)->Result<SearchLane> {
        let path={
            let db=self.0.lock().unwrap();
            let path=db.path().filter(|p|!p.is_empty()&&*p!=":memory:").ok_or("History search requires a file-backed conversation database")?;
            PathBuf::from(path)
        };
        SearchLane::new(path,self.notifier())
    }
}

struct Request { generation:u64, agent:String, scope:SearchScope, phrase:String, before:Option<i64>, submitted:Instant }
pub(crate) struct SearchReply {
    pub generation:u64,
    pub result:Result<(Vec<HistoryMatch>,bool)>,
    pub queue_time:Duration,
    pub reader_time:Duration,
    pub sql_time:Duration,
}
#[derive(Default)]
struct Slot { request:Option<Request>, reply:Option<SearchReply>, stopped:bool, discard_index:bool }
struct Mailbox { slot:Mutex<Slot>, ready:Condvar, generation:AtomicU64,
    #[cfg(test)] index_builds:AtomicU64,
    #[cfg(test)] index_warm_starts:AtomicU64,
    #[cfg(test)] index_warm_us:AtomicU64,
    #[cfg(test)] index_charge:AtomicU64,
    #[cfg(test)] index_warm_cancelled:AtomicU64,
    #[cfg(test)] index_queries:AtomicU64,
    #[cfg(test)] index_rejections:AtomicU64,
    #[cfg(test)] observed_progress:AtomicU64,
    #[cfg(test)] interrupted:AtomicU64,
}

pub(crate) struct SearchLane { mailbox:Arc<Mailbox>, worker:Option<thread::JoinHandle<()>> }
impl SearchLane {
    fn new(path:PathBuf,notify:Arc<tokio::sync::Notify>)->Result<Self> {
        Self::with_policy(path,notify,IndexPolicy::preview())
    }
    fn with_policy(path:PathBuf,notify:Arc<tokio::sync::Notify>,policy:IndexPolicy)->Result<Self> {
        let mailbox=Arc::new(Mailbox{slot:Mutex::new(Slot::default()),ready:Condvar::new(),generation:AtomicU64::new(0),
            #[cfg(test)] index_builds:AtomicU64::new(0),
            #[cfg(test)] index_warm_starts:AtomicU64::new(0),
            #[cfg(test)] index_warm_us:AtomicU64::new(0),
            #[cfg(test)] index_charge:AtomicU64::new(0),
            #[cfg(test)] index_warm_cancelled:AtomicU64::new(0),
            #[cfg(test)] index_queries:AtomicU64::new(0),
            #[cfg(test)] index_rejections:AtomicU64::new(0),
            #[cfg(test)] observed_progress:AtomicU64::new(0),
            #[cfg(test)] interrupted:AtomicU64::new(0),
        });
        let worker={let mailbox=mailbox.clone();thread::Builder::new().name("history-search".into()).spawn(move||run(path,mailbox,notify,policy)).map_err(|e|e.to_string())?};
        Ok(Self{mailbox,worker:Some(worker)})
    }
    pub(crate) fn submit(&self,agent:String,scope:SearchScope,phrase:String,before:Option<i64>)->Result<u64> {
        validate_search(&phrase)?;
        let mut slot=self.mailbox.slot.lock().unwrap();
        let generation=self.mailbox.generation.fetch_add(1,Ordering::AcqRel).wrapping_add(1);
        slot.reply=None;
        slot.request=Some(Request{generation,agent,scope,phrase,before,submitted:Instant::now()});
        self.mailbox.ready.notify_one();
        Ok(generation)
    }
    pub(crate) fn cancel(&self) {
        let mut slot=self.mailbox.slot.lock().unwrap();
        self.mailbox.generation.fetch_add(1,Ordering::AcqRel);
        slot.request=None;slot.reply=None;
    }
    pub(crate) fn discard(&self) {
        let mut slot=self.mailbox.slot.lock().unwrap();
        self.mailbox.generation.fetch_add(1,Ordering::AcqRel);
        slot.request=None;slot.reply=None;slot.discard_index=true;
        self.mailbox.ready.notify_one();
    }
    pub(crate) fn take(&self)->Option<SearchReply> {self.mailbox.slot.lock().unwrap().reply.take()}
    #[cfg(all(test,feature="desktop"))]
    pub(crate) fn reply_ready_for_test(&self)->bool {self.mailbox.slot.lock().unwrap().reply.is_some()}
}
impl Drop for SearchLane {
    fn drop(&mut self) {
        {let mut slot=self.mailbox.slot.lock().unwrap();slot.stopped=true;slot.request=None;slot.reply=None;self.mailbox.generation.fetch_add(1,Ordering::AcqRel);self.mailbox.ready.notify_one();}
        if let Some(worker)=self.worker.take(){let _=worker.join();}
    }
}
fn open_reader(path:&std::path::Path)->Result<Connection> {
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY|OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(err)?;
    db.busy_timeout(Duration::from_millis(100)).map_err(err)?;
    db.execute_batch("PRAGMA query_only=ON").map_err(err)?;
    let mode:String=db.query_row("PRAGMA journal_mode",[],|r|r.get(0)).map_err(err)?;
    if !mode.eq_ignore_ascii_case("wal"){return Err("History search requires WAL mode".into());}
    Ok(db)
}
#[derive(Clone,Copy)]
struct IndexPolicy { enabled:bool, expensive:Duration, observations:u8, budget:usize, warm_limit:Duration }
impl IndexPolicy {
    fn preview()->Self {Self{enabled:std::env::var_os("AGENT_CHAT_HISTORY_SEARCH_INDEX_PREVIEW").as_deref()==Some(std::ffi::OsStr::new("1")),expensive:Duration::from_millis(75),observations:3,budget:INDEX_BUDGET,warm_limit:Duration::from_secs(8)}}
}
#[derive(Default)]
struct IndexState { identity:Option<(String,SearchScope)>, expensive:u8, denied:bool, ready:Option<(i64,SearchIndex)> }
impl IndexState {
    fn select(&mut self,request:&Request) {
        if !self.identity.as_ref().is_some_and(|(agent,scope)|agent==&request.agent&&scope==&request.scope){
            *self=Self{identity:Some((request.agent.clone(),request.scope.clone())),..Self::default()};
        }
    }
    fn reject(&mut self,mailbox:&Mailbox) {
        self.ready=None;self.denied=true;
        #[cfg(test)] mailbox.index_rejections.fetch_add(1,Ordering::Release);
        #[cfg(not(test))] let _=mailbox;
    }
}
fn revision(db:&Connection,request:&Request)->Result<i64> {
    let version=db.query_row("SELECT epoch,reset_revision,revision FROM history_versions WHERE agent=?1",[&request.agent],|r|Ok((SearchScope{epoch:r.get(0)?,reset_revision:r.get(1)?},r.get(2)?))).optional().map_err(err)?;
    match version {Some((scope,rev)) if scope==request.scope=>Ok(rev),_=>Err("Conversation history changed; search again".into())}
}
fn current(mailbox:&Mailbox,generation:u64)->bool {mailbox.generation.load(Ordering::Acquire)==generation}
fn with_progress<T>(db:&mut Connection,mailbox:&Arc<Mailbox>,generation:u64,deadline:Option<Instant>,work:impl FnOnce(&mut Connection)->Result<T>)->Result<T> {
    if !current(mailbox,generation){return Err("Search superseded".into());}
    let cancelled={let mailbox=mailbox.clone();move||{
        let interrupted=!current(&mailbox,generation)||deadline.is_some_and(|d|Instant::now()>=d);
        #[cfg(test)] {mailbox.observed_progress.store(generation,Ordering::Release);if interrupted{mailbox.interrupted.fetch_add(1,Ordering::Relaxed);}}
        interrupted
    }};
    db.progress_handler(1000,Some(cancelled)).map_err(err)?;
    let result=work(db);
    db.progress_handler(0,None::<fn()->bool>).map_err(err)?;
    result
}
fn search(db:&mut Connection,request:&Request,mailbox:&Arc<Mailbox>,sql_time:&mut Duration,index:&mut IndexState,policy:IndexPolicy)->Result<(Vec<HistoryMatch>,bool)> {
    let generation=request.generation;
    index.select(request);
    // Take ownership while refreshing. Any failed read/commit discards the
    // non-authoritative cache; a partially refreshed cursor is never reused.
    let mut ready=index.ready.take();
    let cancelled=||!current(mailbox,generation);
    let result=with_progress(db,mailbox,generation,None,|db|{
        let tx=db.transaction().map_err(err)?;
        let rev=revision(&tx,request)?;
        let start=Instant::now();
        let query=validate_search(&request.phrase)?;
        // Short terms cannot use byte grams. Keep the prior committed index
        // without advancing its revision; the next eligible query refreshes it.
        if query.len()>=3 {
            if let Some((old,cache))=&mut ready {
                if rev<*old {ready=None;} else if rev!=*old {
                    match cache.refresh(&tx,&request.agent,Some((*old,rev)),policy.budget,&cancelled) {
                        Ok(true)=>*old=rev,
                        Ok(false)=>{ready=None;index.reject(mailbox);},
                        Err(e) if cancelled()||tx.is_autocommit()=>return Err(e),
                        Err(_)=>{ready=None;index.expensive=0;}
                    }
                }
            }
        }
        let hits=if let Some((_,cache))=ready.as_ref().filter(|_|query.len()>=3) {
            match cache.search(&tx,&request.agent,query,request.before,&cancelled) {
                Ok(hits)=>{
                    #[cfg(test)] mailbox.index_queries.fetch_add(1,Ordering::Relaxed);
                    Ok(hits)
                },
                Err(e) if cancelled()||tx.is_autocommit()=>Err(e),
                Err(_)=>{ready=None;index.expensive=0;search_history_on(&tx,&request.agent,query,request.before)}
            }
        }else{search_history_on(&tx,&request.agent,query,request.before)};
        *sql_time=start.elapsed();let hits=hits?;
        tx.commit().map_err(err)?;
        Ok(hits)
    });
    if result.is_ok(){index.ready=ready;}
    result
}
fn warm_index(db:&mut Connection,request:&Request,mailbox:&Arc<Mailbox>,index:&mut IndexState,policy:IndexPolicy) {
    // Publish the actual query reply before warming. A new request or close
    // cancels this work through the existing generation and SQLite hook.
    let generation=request.generation;
    let started=Instant::now();let deadline=started+policy.warm_limit;
    #[cfg(test)] mailbox.index_warm_starts.fetch_add(1,Ordering::Release);
    let cancelled=||!current(mailbox,generation)||Instant::now()>=deadline;
    let result=with_progress(db,mailbox,generation,Some(deadline),|db|{
        let tx=db.transaction().map_err(err)?;
        let rev=revision(&tx,request)?;
        let mut cache=SearchIndex::default();
        if !cache.refresh(&tx,&request.agent,None,policy.budget,&cancelled)? {return Ok(None);}
        tx.commit().map_err(err)?;
        Ok(Some((rev,cache)))
    });
    #[cfg(test)] mailbox.index_warm_us.store(started.elapsed().as_micros() as u64,Ordering::Release);
    if !current(mailbox,generation){
        #[cfg(test)] mailbox.index_warm_cancelled.fetch_add(1,Ordering::Release);
        return;
    }
    if Instant::now()>=deadline {index.reject(mailbox);return;}
    match result {
        Ok(Some(ready))=>{
            debug_assert!(ready.1.charge()<=policy.budget);
            #[cfg(test)] mailbox.index_charge.store(ready.1.charge() as u64,Ordering::Release);
            index.ready=Some(ready);
            #[cfg(test)] mailbox.index_builds.fetch_add(1,Ordering::Release);
        }
        Ok(None)=>index.reject(mailbox),
        Err(_)=>{index.expensive=0;} // failed optional warm-up cannot replace a delivered exact answer
    }
}
fn run(path:PathBuf,mailbox:Arc<Mailbox>,notify:Arc<tokio::sync::Notify>,policy:IndexPolicy) {
    // Open once: a lane is tied to this database handle, not to the current working directory.
    let mut reader:Option<Connection>=None;
    let mut index=IndexState::default();
    loop {
        let request={
            let slot=mailbox.slot.lock().unwrap();
            let mut slot=mailbox.ready.wait_while(slot,|s|!s.stopped&&!s.discard_index&&s.request.is_none()).unwrap();
            if slot.stopped{return;}
            if std::mem::take(&mut slot.discard_index){index=IndexState::default();}
            let Some(request)=slot.request.take() else{continue;};request
        };
        let queue_time=request.submitted.elapsed();let start=Instant::now();let mut sql_time=Duration::ZERO;
        let result=(|| {
            if reader.is_none(){reader=Some(open_reader(&path)?);}
            search(reader.as_mut().unwrap(),&request,&mailbox,&mut sql_time,&mut index,policy)
        })();
        let reader_time=start.elapsed();
        let should_warm=policy.enabled&&result.is_ok()&&index.ready.is_none()&&!index.denied&&request.phrase.trim().len()>=3&&sql_time>=policy.expensive;
        let mut slot=mailbox.slot.lock().unwrap();
        if !slot.stopped&&current(&mailbox,request.generation) {
            slot.reply=Some(SearchReply{generation:request.generation,result,queue_time,reader_time,sql_time});
            drop(slot);
            notify.notify_one();
            if should_warm {
                index.expensive=index.expensive.saturating_add(1);
                if index.expensive>=policy.observations {warm_index(reader.as_mut().unwrap(),&request,&mailbox,&mut index,policy);}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;
    use std::{path::Path, time::Instant};

    struct Fixture { store:Store, dir:PathBuf }
    impl Fixture {
        fn new()->Self {
            let dir=std::env::temp_dir().join(format!("ac-search-{}",uuid::Uuid::new_v4()));
            std::fs::create_dir(&dir).unwrap();
            let store=Store::open(&dir.join("chat.sqlite3")).unwrap();
            store.connect("a","A",None).unwrap();store.connect("b","B",None).unwrap();
            Self{store,dir}
        }
        fn scope(&self,agent:&str)->SearchScope { self.store.history_search_scope(agent).unwrap().unwrap() }
    }
    // Store must be closed before removal on Windows. The tests explicitly drop the lane and fixture store first.
    fn finish(f:Fixture) { let Fixture{store,dir}=f;drop(store);std::fs::remove_dir_all(dir).unwrap(); }
    fn wait(lane:&SearchLane,generation:u64)->Result<(Vec<HistoryMatch>,bool)> {wait_reply(lane,generation).result}
    fn wait_reply(lane:&SearchLane,generation:u64)->SearchReply {
        let deadline=Instant::now()+Duration::from_secs(15);
        loop {
            if let Some(reply)=lane.take(){assert_eq!(reply.generation,generation);return reply;}
            assert!(Instant::now()<deadline,"reader did not return");
            thread::sleep(Duration::from_millis(1));
        }
    }
    fn insert(db:&Connection,agent:&str,role:&str,body:&str,key:&str)->i64 {
        db.execute("INSERT INTO messages(agent,role,text,request_id) VALUES(?1,?2,?3,?4)",params![agent,role,body,key]).unwrap();db.last_insert_rowid()
    }
    #[test]
    fn history_search_lane_exact_query_parity_and_scope() {
        let f=Fixture::new();let s=&f.store;
        let body=serde_json::json!({"operation":{"kind":"git_status","path":"/fixture/%_literal"},"root":"/root","stdout":"Needle\nРусский","stderr":"diagnostic"}).to_string();
        {let db=s.0.lock().unwrap();let tx=db.unchecked_transaction().unwrap();
            for i in 0..21 {insert(&tx,"a","tool",&body,&format!("tool-{i}"));insert(&tx,"b","agent","Needle foreign",&format!("b-{i}"));}
            insert(&tx,"a","agent","needle %_literal\r\nрусский","plain");insert(&tx,"a","tool","invalid json literal needle","invalid");
            tx.commit().unwrap();}
        let lane=s.history_search_lane().unwrap();let scope=f.scope("a");
        for phrase in ["NEEDLE","%_literal","Русский","русский","git status","diagnostic","absent","invalid json"," /root "] {
            let mut cursor=None;
            loop {
                let expected=s.search_history("a",phrase,cursor).unwrap();
                let g=lane.submit("a".into(),scope.clone(),phrase.into(),cursor).unwrap();
                let actual=wait(&lane,g).unwrap();assert_eq!(actual,expected,"{phrase}");
                if !actual.1 {break;}cursor=actual.0.last().map(|h|h.id);
            }
        }
        assert!(lane.submit("a".into(),scope.clone()," ".into(),None).is_err());
        assert!(lane.submit("a".into(),scope.clone(),"x".repeat(257),None).is_err());
        let g=lane.submit("b".into(),scope,"Needle".into(),None).unwrap();assert!(wait(&lane,g).is_err());
        assert_eq!(s.agents().unwrap().iter().map(|a|a.unread).sum::<i64>(),1+21); // tool records do not count as unread agent messages
        drop(lane);finish(f);
    }
    #[test]
    fn history_search_lane_reads_committed_wal_without_writer_mutex() {
        let f=Fixture::new();let s=&f.store;
        let old={let db=s.0.lock().unwrap();insert(&db,"a","agent","committed needle","old")};
        let scope=f.scope("a");let lane=s.history_search_lane().unwrap();
        let reader=open_reader(&f.dir.join("chat.sqlite3")).unwrap();
        assert!(reader.is_readonly("main").unwrap());assert!(reader.execute("DELETE FROM messages",[]).is_err());drop(reader);
        let mut writer=s.0.lock().unwrap();let tx=writer.transaction().unwrap();
        tx.execute("UPDATE messages SET text='uncommitted replacement' WHERE id=?1",[old]).unwrap();
        let g=lane.submit("a".into(),scope.clone(),"needle".into(),None).unwrap();
        // Waiting under the main mutex is intentional in this fixture: a lane sharing Store deadlocks here.
        let hits=wait(&lane,g).unwrap().0;assert_eq!(hits.len(),1);assert_eq!(hits[0].id,old);
        tx.commit().unwrap();drop(writer);
        let g=lane.submit("a".into(),scope.clone(),"replacement".into(),None).unwrap();assert_eq!(wait(&lane,g).unwrap().0[0].id,old);
        assert_eq!(scope,f.scope("a"));
        {let db=s.0.lock().unwrap();db.execute("DELETE FROM messages WHERE id=?1",[old]).unwrap();}
        assert_ne!(scope,f.scope("a"));
        let g=lane.submit("a".into(),scope.clone(),"replacement".into(),None).unwrap();assert!(wait(&lane,g).is_err());
        s.delete_chat("a").unwrap();s.connect("a","A again",None).unwrap();assert_ne!(scope,f.scope("a"));
        let g=lane.submit("a".into(),scope,"replacement".into(),None).unwrap();assert!(wait(&lane,g).is_err());
        drop(lane);finish(f);
    }
    #[test]
    fn history_search_lane_supersession_and_close() {
        let f=Fixture::new();let s=&f.store;
        let body=serde_json::json!({"operation":{"kind":"git_status"},"root":"/fixture","stdout":"x".repeat(8192)}).to_string();
        {let db=s.0.lock().unwrap();let tx=db.unchecked_transaction().unwrap();for i in 0..6000 {insert(&tx,"a","tool",&body,&i.to_string());}
            for i in 0..7 {insert(&tx,"a","agent","fast exact",&format!("latest-{i}"));}tx.commit().unwrap();}
        let lane=s.history_search_lane().unwrap();let scope=f.scope("a");
        // Prove actual execution, then cancel from the submitting thread while the reader is scanning.
        let g=lane.submit("a".into(),scope.clone(),"never present".into(),None).unwrap();
        let deadline=Instant::now()+Duration::from_secs(10);
        while lane.mailbox.observed_progress.load(Ordering::Acquire)!=g {assert!(Instant::now()<deadline);thread::sleep(Duration::from_millis(1));}
        let t=Instant::now();let next=lane.submit("a".into(),scope.clone(),"fast exact".into(),None).unwrap();
        assert_eq!(wait(&lane,next).unwrap().0.len(),6);
        assert!(lane.mailbox.interrupted.load(Ordering::Acquire)>0,"superseded SQL was not interrupted");
        eprintln!("supersede-to-result {:?}",t.elapsed());
        for i in 0..100 {lane.submit("a".into(),scope.clone(),format!("absent-{i}"),None).unwrap();}
        lane.cancel();assert!(lane.take().is_none());
        let g=lane.submit("a".into(),scope,"fast exact".into(),None).unwrap();assert_eq!(wait(&lane,g).unwrap().0.len(),6);
        drop(lane);finish(f);
        assert!(Store::open(Path::new(":memory:")).unwrap().history_search_lane().is_err());
    }
    fn policy(budget:usize,observations:u8)->IndexPolicy {
        IndexPolicy{enabled:true,expensive:Duration::ZERO,observations,budget,warm_limit:Duration::from_secs(12)}
    }
    fn lane_for(f:&Fixture,p:IndexPolicy)->SearchLane {
        SearchLane::with_policy(f.dir.join("chat.sqlite3"),f.store.notifier(),p).unwrap()
    }
    fn wait_counter(counter:&AtomicU64,expected:u64) {
        let deadline=Instant::now()+Duration::from_secs(15);
        while counter.load(Ordering::Acquire)<expected {assert!(Instant::now()<deadline,"counter did not reach {expected}");thread::sleep(Duration::from_millis(1));}
    }
    fn query(lane:&SearchLane,agent:&str,scope:&SearchScope,phrase:&str,before:Option<i64>)->(Vec<HistoryMatch>,bool) {
        wait(lane,lane.submit(agent.into(),scope.clone(),phrase.into(),before).unwrap()).unwrap()
    }
    fn database_bytes(f:&Fixture)->(Vec<u8>,Vec<u8>) {
        (std::fs::read(f.dir.join("chat.sqlite3")).unwrap(),std::fs::read(f.dir.join("chat.sqlite3-wal")).unwrap_or_default())
    }
    #[test]
    fn history_search_index_lazy_exact_pages_and_no_writes() {
        let f=Fixture::new();let s=&f.store;
        let chunks=["Needle", "Русский", "русский", "a\0BcD", "λ🦀中", "\r\n\t", "%_literal", "foo\"bar", "very common", "ABCDE", "abc__bcd__cde"];
        let mut seed=77u64;let mut terms=chunks.iter().map(|x|x.to_string()).collect::<Vec<_>>();
        {let db=s.0.lock().unwrap();let tx=db.unchecked_transaction().unwrap();
            for i in 0..340 {
                let mut text=format!("message-{i:04} ");
                for _ in 0..5 {seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);text.push_str(chunks[(seed>>32) as usize%chunks.len()]);text.push(' ');}
                if i%7==0 {let chars=text.chars().collect::<Vec<_>>();let at=(seed>>32) as usize%chars.len();terms.push(chars[at..(at+8).min(chars.len())].iter().collect());}
                let body=if i%3==0{serde_json::json!({"operation":{"kind":"git_status","path":"/fixture/%_literal"},"root":"/root","stdout":text,"stderr":"diagnostic"}).to_string()}else{text};
                insert(&tx,"a",if i%3==0{"tool"}else{"agent"},&body,&format!("a-{i}"));
                if i%17==0{insert(&tx,"b","agent","Needle foreign",&format!("b-{i}"));}
            }
            insert(&tx,"a","tool","invalid json literal needle","bad-json");tx.commit().unwrap();}
        terms.extend(["A","bc","🦀","absent unique phrase","git status","diagnostic","invalid json","/root","a\0BcD","NEEDLE","abcdefghi"," \t"].iter().map(|x|x.to_string()));
        terms.retain(|t|!t.trim().is_empty());
        let bytes=database_bytes(&f);let scope=f.scope("a");let lane=lane_for(&f,policy(INDEX_BUDGET,3));
        for n in 0..3 {assert_eq!(query(&lane,"a",&scope,"absent unique phrase",None),(vec![],false));if n<2 {assert_eq!(lane.mailbox.index_warm_starts.load(Ordering::Acquire),0);}}
        wait_counter(&lane.mailbox.index_builds,1);
        let mut pages=0;let mut eligible=0;
        for phrase in &terms {let mut cursor=None;loop {
            let expected=s.search_history("a",phrase,cursor).unwrap();
            let actual=query(&lane,"a",&scope,phrase,cursor);
            assert_eq!(actual,expected,"{phrase:?}, cursor {cursor:?}");pages+=1;if phrase.trim().len()>=3{eligible+=1;}
            if !actual.1{break;}cursor=actual.0.last().map(|h|h.id);
        }}
        assert_eq!(lane.mailbox.index_queries.load(Ordering::Acquire),eligible);
        assert_eq!(lane.mailbox.index_builds.load(Ordering::Acquire),1);
        assert_eq!(database_bytes(&f),bytes);eprintln!("indexed page parity: {pages} pages, {eligible} actual index queries, {} terms; main and WAL byte-identical",terms.len());
        drop(lane);finish(f);
    }
    #[test]
    fn history_search_index_snapshot_delta_reset_and_discard() {
        let f=Fixture::new();let s=&f.store;
        let first={let db=s.0.lock().unwrap();insert(&db,"a","agent","committed old needle","first")};
        let scope=f.scope("a");let lane=lane_for(&f,policy(INDEX_BUDGET,1));
        assert_eq!(query(&lane,"a",&scope,"needle",None).0[0].id,first);wait_counter(&lane.mailbox.index_builds,1);
        let mut writer=s.0.lock().unwrap();let tx=writer.transaction().unwrap();
        tx.execute("UPDATE messages SET text='replacement unique phrase' WHERE id=?1",[first]).unwrap();
        let second=insert(&tx,"a","agent","replacement unique phrase","second");
        assert_eq!(query(&lane,"a",&scope,"needle",None).0[0].id,first);
        assert!(query(&lane,"a",&scope,"replacement unique phrase",None).0.is_empty());
        tx.commit().unwrap();drop(writer);
        // A short query must not consume the pending delta revision.
        assert_eq!(query(&lane,"a",&scope,"re",None),s.search_history("a","re",None).unwrap());
        let hits=query(&lane,"a",&scope,"replacement unique phrase",None).0;
        assert_eq!(hits.iter().map(|h|h.id).collect::<Vec<_>>(),[second,first]);
        assert!(query(&lane,"a",&scope,"needle",None).0.is_empty());
        {let db=s.0.lock().unwrap();db.execute("UPDATE message_times SET sent_at=123456 WHERE message_id=?1",[first]).unwrap();}
        assert_eq!(query(&lane,"a",&scope,"replacement",None),s.search_history("a","replacement",None).unwrap());
        assert_eq!(lane.mailbox.index_builds.load(Ordering::Acquire),1);
        assert!(lane.mailbox.index_queries.load(Ordering::Acquire)>=5);
        {let db=s.0.lock().unwrap();db.execute("DELETE FROM messages WHERE id=?1",[first]).unwrap();}
        assert!(wait(&lane,lane.submit("a".into(),scope.clone(),"replacement".into(),None).unwrap()).is_err());
        let new_scope=f.scope("a");assert_ne!(scope,new_scope);
        assert_eq!(query(&lane,"a",&new_scope,"replacement",None).0[0].id,second);wait_counter(&lane.mailbox.index_builds,2);
        lane.discard();let before=lane.mailbox.index_queries.load(Ordering::Acquire);
        assert_eq!(query(&lane,"a",&new_scope,"replacement",None).0[0].id,second);wait_counter(&lane.mailbox.index_builds,3);
        assert_eq!(lane.mailbox.index_queries.load(Ordering::Acquire),before);
        s.delete_chat("a").unwrap();s.connect("a","A recreated",None).unwrap();
        assert!(wait(&lane,lane.submit("a".into(),new_scope,"replacement".into(),None).unwrap()).is_err());
        let scope=f.scope("a");assert!(query(&lane,"a",&scope,"replacement",None).0.is_empty());wait_counter(&lane.mailbox.index_builds,4);
        let b_scope=f.scope("b");assert!(query(&lane,"b",&b_scope,"replacement",None).0.is_empty());wait_counter(&lane.mailbox.index_builds,5);
        drop(lane);finish(f);
    }
    #[test]
    fn history_search_index_budget_and_warm_cancellation() {
        let f=Fixture::new();let s=&f.store;
        let raw=serde_json::json!({"operation":{"kind":"git_status"},"stdout":"long output diagnostic ".repeat(512)}).to_string();
        {let db=s.0.lock().unwrap();let tx=db.unchecked_transaction().unwrap();for i in 0..6000{insert(&tx,"a","tool",&raw,&i.to_string());}
            for i in 0..7{insert(&tx,"a","agent","fast exact",&format!("latest-{i}"));}tx.commit().unwrap();}
        let scope=f.scope("a");let lane=lane_for(&f,policy(1024,1));
        assert!(query(&lane,"a",&scope,"not present",None).0.is_empty());wait_counter(&lane.mailbox.index_rejections,1);
        assert!(query(&lane,"a",&scope,"not present",None).0.is_empty());
        assert_eq!(lane.mailbox.index_warm_starts.load(Ordering::Acquire),1);
        assert_eq!(lane.mailbox.index_builds.load(Ordering::Acquire),0);drop(lane);
        let lane=lane_for(&f,policy(INDEX_BUDGET,1));
        assert!(query(&lane,"a",&scope,"not present",None).0.is_empty());wait_counter(&lane.mailbox.index_warm_starts,1);
        let started=Instant::now();let hits=query(&lane,"a",&scope,"fast exact",None).0;assert_eq!(hits.len(),6);
        wait_counter(&lane.mailbox.index_warm_cancelled,1);eprintln!("warm superseded by exact result in {:?}",started.elapsed());
        wait_counter(&lane.mailbox.index_builds,1);
        assert!(query(&lane,"a",&scope,"not present",None).0.is_empty());assert_eq!(lane.mailbox.index_queries.load(Ordering::Acquire),1);
        drop(lane);finish(f);
    }

    #[test]
    #[ignore = "real file-backed search lane benchmark; not a latency assertion"]
    fn profile_history_search_index_lane() {
        use std::hint::black_box;
        println!("index_profile,calls,shape,mode,kind,sample,worker_us,total_us,hits,more");
        for count in [5000usize,20000] {for entropy in [false,true] {
            let shape=if entropy{"entropy"}else{"repeated"};let f=Fixture::new();let s=&f.store;
            let repeated:String=(0..128).map(|n|format!("fixture output line {n:04}: {}\n","x".repeat(43))).collect();
            let alphabet=b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";let mut seed=1234567u64;
            {let mut db=s.0.lock().unwrap();let tx=db.transaction().unwrap();
                for n in 0..count {
                    let output=if entropy {(0..8192).map(|_|{seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);alphabet[(seed>>32) as usize%alphabet.len()] as char}).collect::<String>()}else{repeated.clone()};
                    let raw=serde_json::json!({"operation":{"kind":"git_status"},"root":"/fixture","stdout":format!("heavy-record-{n:05}\n{output}\nabcde separate abcxy bcdyz cdefg"),"stderr":"diagnostic"}).to_string();
                    insert(&tx,"a","tool",&raw,&n.to_string());
                }
                tx.commit().unwrap();db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
            }
            let scope=f.scope("a");let baseline=lane_for(&f,IndexPolicy{enabled:false,..policy(INDEX_BUDGET,3)});
            let index=lane_for(&f,IndexPolicy{enabled:true,expensive:Duration::from_millis(75),observations:3,budget:INDEX_BUDGET,warm_limit:Duration::from_secs(8)});
            let file_sizes=||["chat.sqlite3","chat.sqlite3-wal"].map(|name|std::fs::metadata(f.dir.join(name)).map_or(0,|m|m.len()));
            let initial=file_sizes();
            let rss=||std::fs::read_to_string("/proc/self/status").ok().and_then(|v|v.lines().find(|line|line.starts_with("VmRSS:")).and_then(|line|line.split_whitespace().nth(1)?.parse::<u64>().ok())).unwrap_or(0);
            let rss_before=rss();let mut warm_queries=Vec::new();
            for _ in 0..3 {
                let g=index.submit("a".into(),scope.clone(),"absent unique phrase".into(),None).unwrap();let r=wait_reply(&index,g);assert_eq!(r.result.unwrap(),(vec![],false));warm_queries.push(r.sql_time.as_micros());
            }
            let deadline=Instant::now()+Duration::from_secs(12);
            while index.mailbox.index_builds.load(Ordering::Acquire)==0&&index.mailbox.index_rejections.load(Ordering::Acquire)==0&&Instant::now()<deadline{thread::sleep(Duration::from_millis(1));}
            let admitted=index.mailbox.index_builds.load(Ordering::Acquire)==1;
            println!("index_warm,{count},{shape},{admitted},{},{},{},{},{:?},{:?}",index.mailbox.index_warm_us.load(Ordering::Acquire),index.mailbox.index_charge.load(Ordering::Acquire),rss_before,rss(),warm_queries,file_sizes());
            assert_eq!(file_sizes(),initial);
            if !admitted {assert_eq!(index.mailbox.index_rejections.load(Ordering::Acquire),1,"warm admission not resolved");}
            let newest=format!("HEAVY-RECORD-{:05}",count-1);
            let terms=[("unique_new",newest.as_str()),("unique_old","heavy-record-00000"),("missing","absent unique phrase"),("common","heavy-record"),("dense_false","abcdefg"),("short","!")];
            for sample in 0..=4 {for j in 0..terms.len() {
                let (kind,term)=terms[(j+sample)%terms.len()];let mut expected=None;
                let order=if sample%2==0{[(&baseline,"scan"),(&index,"candidate")]}else{[(&index,"candidate"),(&baseline,"scan")]};
                for (lane,mode) in order {
                    let t=Instant::now();let g=lane.submit("a".into(),scope.clone(),term.into(),None).unwrap();let r=wait_reply(lane,g);let elapsed=t.elapsed().as_micros();let result=black_box(r.result.unwrap());
                    if let Some(prior)=&expected {assert_eq!(prior,&result,"{shape}/{count}/{kind}");}else{expected=Some(result.clone());}
                    if sample>0{println!("index_profile,{count},{shape},{mode},{kind},{sample},{},{elapsed},{},{}",r.sql_time.as_micros(),result.0.len(),result.1);}
                }
            }}
            assert_eq!(file_sizes(),initial);
            println!("index_final,{count},{shape},{admitted},{},{},{}",index.mailbox.index_queries.load(Ordering::Acquire),index.mailbox.index_builds.load(Ordering::Acquire),index.mailbox.index_rejections.load(Ordering::Acquire));
            drop(index);drop(baseline);finish(f);
        }}
    }

}
