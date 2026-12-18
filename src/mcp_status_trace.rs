//! Opt-in observations at Agent Chat boundaries, not remote network timing.
use bytes::Bytes;
use http_body::{Body,Frame,SizeHint};
use serde::Serialize;
use std::{pin::Pin,sync::{Arc,Mutex,atomic::{AtomicUsize,Ordering}},task::{Context,Poll},time::{Instant,SystemTime,UNIX_EPOCH}};
use uuid::{Uuid,Version};

pub(super) const HEADER:&str="x-agent-chat-status-trace";
const PREFIX:&str="agent_chat_status_trace";
type WriteLine=dyn Fn(&str)+Send+Sync;
#[derive(Clone)]
pub(super) struct Switch(Arc<Output>);
struct Output { remaining:AtomicUsize, write:Box<WriteLine> }
impl Switch {
    pub(super) fn environment()->Option<Self>{
        if std::env::var("AGENT_CHAT_STATUS_TRACE").as_deref()!=Ok("1"){return None;}
        let (send,recv)=std::sync::mpsc::sync_channel::<String>(64);
        std::thread::Builder::new().name("agent-chat-status-trace".into()).spawn(move||{
            use std::io::Write;
            while let Ok(line)=recv.recv(){let _=writeln!(std::io::stderr().lock(),"{line}");}
        }).ok()?;
        Some(Self::new(move|line|{let _=send.try_send(line.to_owned());}))
    }
    pub(super) fn new(write:impl Fn(&str)+Send+Sync+'static)->Self{
        Self(Arc::new(Output{remaining:AtomicUsize::new(256),write:Box::new(write)}))
    }
    fn emit(&self,v:&Fields){
        if self.0.remaining.try_update(Ordering::Relaxed,Ordering::Relaxed,|n|n.checked_sub(1)).is_ok(){
            if let Ok(line)=serde_json::to_string(v){(self.0.write)(&format!("{PREFIX} {line}"));}
        }
    }
}
pub(super) fn parse_id(s:&str)->Option<Uuid>{
    if s.len()!=36{return None;}
    let id=Uuid::parse_str(s).ok()?;
    (id.get_version()==Some(Version::Random)&&id.hyphenated().to_string()==s).then_some(id)
}
fn traceparent_state(headers:&http::HeaderMap)->&'static str{
    let mut values=headers.get_all("traceparent").iter();
    let Some(value)=values.next() else{return "missing"};
    if values.next().is_some(){return "duplicate";}
    let b=value.as_bytes();
    let hex=|s:&[u8]|s.iter().all(|v|matches!(v,b'0'..=b'9'|b'a'..=b'f'));
    if b.len()<55 || b[2]!=b'-' || b[35]!=b'-' || b[52]!=b'-'
        || !hex(&b[..2]) || &b[..2]==b"ff" || !hex(&b[3..35]) || !hex(&b[36..52])
        || !hex(&b[53..55]) || b[3..35].iter().all(|v|*v==b'0') || b[36..52].iter().all(|v|*v==b'0')
        || (b.len()>55 && (&b[..2]==b"00" || b[55]!=b'-')) {return "invalid";}
    if (b[54] as char).to_digit(16).unwrap_or_default()&1==1 {"sampled"} else {"unsampled"}
}
pub(super) struct Connection {
    accepted:Instant,
    requests:AtomicUsize,
}
impl Connection {
    pub(super) fn accepted()->Self{Self{accepted:Instant::now(),requests:AtomicUsize::new(0)}}
    pub(super) fn request(&self)->(u64,usize){
        (self.accepted.elapsed().as_micros().min(u64::MAX as u128) as u64,self.requests.fetch_add(1,Ordering::Relaxed)+1)
    }
}
fn wall_ms()->u64{
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis().min(u64::MAX as u128) as u64
}
#[derive(Serialize,Default)]
struct Fields {
    record_kind:&'static str,
    local_ref:Uuid,
    correlation:Option<Uuid>,
    correlation_state:&'static str,
    tool:&'static str,
    operation_id:Option<i64>,
    process_phase:Option<&'static str>,
    process_phase_us:Option<u64>,
    ingress_unix_ms:u64,
    traceparent_state:&'static str,
    connection_age_us:u64,
    connection_request_index:usize,
    request_first_chunk_us:Option<u64>,
    request_bytes:u64,
    request_body_end_us:Option<u64>,
    tool_enter_us:Option<u64>,
    tool_dispatch_begin_us:Option<u64>,
    status_store_begin_us:Option<u64>,
    status_store_end_us:Option<u64>,
    tool_dispatch_end_us:Option<u64>,
    tool_adapted_us:Option<u64>,
    tool_outcome:Option<&'static str>,
    http_headers_ready_us:Option<u64>,
    http_status:Option<u16>,
    response_first_chunk_ready_us:Option<u64>,
    response_body_end_us:Option<u64>,
    response_bytes:u64,
    end_us:u64,
    end_unix_ms:u64,
    transport_outcome:&'static str,
}
struct State { fields:Fields, selected:bool, ended:bool }
struct Inner { start:Instant, sink:Switch, state:Mutex<State> }
#[derive(Clone)]
pub(crate) struct Trace(Arc<Inner>);
impl Trace {
    pub(super) fn new(sink:Switch,request:&http::HeaderMap,(connection_age_us,connection_request_index):(u64,usize))->Self{
        let start=Instant::now();
        let ingress_unix_ms=wall_ms();
        let header=request.get(HEADER);
        let correlation=header.and_then(|h|h.to_str().ok()).and_then(parse_id)
            .filter(|_|request.get_all(HEADER).iter().count()==1);
        let correlation_state=if correlation.is_some(){"header"}else if header.is_some(){"invalid_header"}else{"missing"};
        let trace=Self(Arc::new(Inner{start,sink,state:Mutex::new(State{
            selected:correlation.is_some(),ended:false,fields:Fields{
                local_ref:Uuid::new_v4(),correlation,correlation_state,tool:"unclassified_http",
                ingress_unix_ms,traceparent_state:traceparent_state(request),connection_age_us,connection_request_index,
                record_kind:"ingress",..Default::default()
            }
        })}));
        if correlation.is_some(){trace.0.sink.emit(&trace.0.state.lock().unwrap().fields);}
        trace
    }
    fn us(&self)->u64{self.0.start.elapsed().as_micros().min(u64::MAX as u128) as u64}
    fn update(&self,apply:impl FnOnce(&mut Fields,u64)){
        let mut state=self.0.state.lock().unwrap();
        if !state.ended{apply(&mut state.fields,self.us());}
    }
    pub(super) fn from_context(ctx:&rmcp::service::RequestContext<rmcp::RoleServer>)->Option<Self>{
        ctx.extensions.get::<http::request::Parts>()?.extensions.get::<Self>().cloned()
    }
    pub(super) fn recognize(&self,tool:&'static str,argument:Option<Uuid>){
        let mut s=self.0.state.lock().unwrap();
        if s.ended{return;}
        s.selected=true;
        let f=&mut s.fields;
        f.tool=tool;
        f.tool_enter_us=Some(self.us());
        match (f.correlation,argument){
            (Some(a),Some(b)) if a!=b=>{f.correlation=None;f.correlation_state="conflict";}
            (None,Some(a))=>{f.correlation=Some(a);f.correlation_state="argument";}
            _=>{}
        }
        f.record_kind="tool_enter";
        self.0.sink.emit(f);
    }
    pub(super) fn meta(&self)->serde_json::Value{
        let s=self.0.state.lock().unwrap();
        serde_json::json!({"local_ref":s.fields.local_ref,"trace_id":s.fields.correlation,"correlation_state":s.fields.correlation_state})
    }
    pub(super) fn dispatch_start(&self){self.update(|f,t|f.tool_dispatch_begin_us=Some(t));}
    pub(super) fn store_start(&self){self.update(|f,t|f.status_store_begin_us=Some(t));}
    pub(super) fn store_end(&self){self.update(|f,t|f.status_store_end_us=Some(t));}
    pub(super) fn dispatch_end(&self,ok:bool){self.update(|f,t|{f.tool_dispatch_end_us=Some(t);f.tool_outcome=Some(if ok{"ok"}else{"error"});});}
    pub(crate) fn link_operation(&self,id:i64){
        self.update(|fields,_|fields.operation_id=Some(id));
    }
    pub(crate) fn process_event(&self,id:i64,phase:&'static str){
        let s=self.0.state.lock().unwrap();
        let mut fields=Fields{
            local_ref:s.fields.local_ref,correlation:s.fields.correlation,correlation_state:s.fields.correlation_state,
            tool:s.fields.tool,ingress_unix_ms:s.fields.ingress_unix_ms,..Default::default()
        };
        fields.record_kind="operation";
        fields.operation_id=Some(id);
        fields.process_phase=Some(phase);
        fields.process_phase_us=Some(self.us());
        // HTTP observation and operation lifetime are independent.
        self.0.sink.emit(&fields);
    }
    pub(super) fn adapted(&self){self.update(|f,t|f.tool_adapted_us=Some(t));}
    pub(super) fn headers(&self,status:u16){self.update(|f,t|{f.http_headers_ready_us=Some(t);f.http_status=Some(status);});}
    fn data(&self,response:bool,n:usize){self.update(|f,t|if response{
        f.response_first_chunk_ready_us.get_or_insert(t);
        f.response_bytes=f.response_bytes.saturating_add(n as u64);
    }else{f.request_first_chunk_us.get_or_insert(t);f.request_bytes=f.request_bytes.saturating_add(n as u64);});}
    fn eos(&self,response:bool){self.update(|f,t|if response{
        f.response_body_end_us.get_or_insert(t);
    }else{f.request_body_end_us.get_or_insert(t);});}
    fn finish(&self,outcome:&'static str){
        let mut s=self.0.state.lock().unwrap();
        if s.ended{return;}
        s.ended=true;
        if s.selected {
            s.fields.record_kind="end";
            s.fields.end_us=self.us();
            s.fields.end_unix_ms=wall_ms();
            s.fields.transport_outcome=outcome;
            self.0.sink.emit(&s.fields);
        }
    }
}
pub(super) struct BeforeHeaders(pub(super) Option<Trace>);
impl Drop for BeforeHeaders {
    fn drop(&mut self){if let Some(trace)=&self.0{trace.finish("http_future_dropped_before_headers");}}
}

pub(super) struct ObserveBody<B:Body<Data=Bytes>>{
    inner:B, trace:Option<Trace>, response:bool, complete:bool,
}
impl<B:Body<Data=Bytes>> ObserveBody<B>{
    pub(super) fn new(inner:B,trace:Option<Trace>,response:bool)->Self{
        let complete=inner.is_end_stream();
        if complete{if let Some(t)=&trace {t.eos(response);}}
        Self{inner,trace,response,complete}
    }
}
impl<B:Body<Data=Bytes>+Unpin> Body for ObserveBody<B> {
    type Data=Bytes;
    type Error=B::Error;
    fn poll_frame(mut self:Pin<&mut Self>,cx:&mut Context<'_>)->Poll<Option<Result<Frame<Bytes>,B::Error>>>{
        let result=Pin::new(&mut self.inner).poll_frame(cx);
        if let Some(trace)=&self.trace {
            if let Poll::Ready(Some(Ok(frame)))=&result{if let Some(bytes)=frame.data_ref(){trace.data(self.response,bytes.len());}}
            if matches!(result,Poll::Ready(None))|| matches!(result,Poll::Ready(Some(Ok(_))))&&self.inner.is_end_stream(){
                trace.eos(self.response);
                self.complete=true;
            }
        }
        result
    }
    fn size_hint(&self)->SizeHint{self.inner.size_hint()}
    fn is_end_stream(&self)->bool{self.inner.is_end_stream()}
}
impl<B:Body<Data=Bytes>> Drop for ObserveBody<B>{
    fn drop(&mut self){if self.response{if let Some(t)=&self.trace{
        t.finish(if self.complete{"response_body_completed_locally"}else{"response_body_dropped_before_end"});
    }}}
}

#[cfg(test)]
mod tests{
    use super::*;
    use http_body_util::Full;
    #[test]
    fn traceparent_only_reports_sampling(){
        let mut h=http::HeaderMap::new();
        assert_eq!(traceparent_state(&h),"missing");
        for (flags,state) in [("00","unsampled"),("01","sampled"),("02","unsampled"),("ab","sampled"),("xx","invalid"),("00-extra","invalid")] {
            let value=format!("00-0123456789abcdef0123456789abcdef-0123456789abcdef-{flags}");
            h.insert("traceparent",http::HeaderValue::from_str(&value).unwrap());
            assert_eq!(traceparent_state(&h),state);
        }
        h.insert("traceparent",http::HeaderValue::from_static("00-00000000000000000000000000000000-0123456789abcdef-01"));
        assert_eq!(traceparent_state(&h),"invalid");
        h.append("traceparent",http::HeaderValue::from_static("bad"));
        assert_eq!(traceparent_state(&h),"duplicate");
    }
    #[test]
    fn trace_conflict_and_incomplete_body_never_claim_delivery(){
        let lines=Arc::new(Mutex::new(Vec::new()));
        let target=lines.clone();
        let sink=Switch::new(move|line|target.lock().unwrap().push(line.to_owned()));
        let a=Uuid::new_v4();
        let b=Uuid::new_v4();
        let mut h=http::HeaderMap::new();
        h.insert(HEADER,http::HeaderValue::from_str(&a.to_string()).unwrap());
        let conn=Connection::accepted();
        let interrupted=Trace::new(sink.clone(),&h,conn.request());
        interrupted.recognize("managed_status",Some(b));
        drop(BeforeHeaders(Some(interrupted)));
        let unseen=Trace::new(sink.clone(),&h,conn.request());
        unseen.headers(200);
        drop(ObserveBody::new(Full::new(Bytes::from_static(b"body that is not handed to HTTP")),Some(unseen),true));
        h.insert(HEADER,http::HeaderValue::from_static("secret-invalid-correlation"));
        let invalid=Trace::new(sink.clone(),&h,conn.request());
        invalid.recognize("unknown_tool",None);
        drop(BeforeHeaders(Some(invalid)));
        let lines=lines.lock().unwrap();
        let all=lines.iter().filter(|l|l.contains("\"record_kind\":\"end\"")).collect::<Vec<_>>();
        assert_eq!(all.len(),3);
        assert!(all[2].contains("\"connection_request_index\":3"));
        assert!(all[0].contains("conflict")&&all[0].contains("http_future_dropped_before_headers"));
        assert!(!all[0].contains(&a.to_string())&&!all[0].contains(&b.to_string()));
        assert!(all[1].contains("response_body_dropped_before_end")&&!all[1].contains("body that is not handed"));
        assert!(all[2].contains("invalid_header")&&!all[2].contains("secret-invalid-correlation"));
    }
}
