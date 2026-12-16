//! A single non-blocking owner task; the desktop polls completions without joining.
use std::sync::mpsc::{self,Receiver,TryRecvError};
use crate::store::Result;
pub struct Worker<T>{pending:Option<Receiver<Result<T>>>}
impl<T:Send+'static> Worker<T>{
    pub fn new()->Self{Self{pending:None}}
    pub fn busy(&self)->bool{self.pending.is_some()}
    pub fn start(&mut self,job:impl FnOnce()->Result<T>+Send+'static)->Result<()> {
        if self.busy(){return Err("Windows Hello already in progress".into())}
        let (send,recv)=mpsc::channel();std::thread::Builder::new().name("owner-hello".into()).spawn(move||{let _=send.send(job());}).map_err(|e|e.to_string())?;self.pending=Some(recv);Ok(())
    }
    pub fn poll(&mut self)->Option<Result<T>>{
        let result=match self.pending.as_ref()?.try_recv(){Ok(r)=>r,Err(TryRecvError::Disconnected)=>Err("Windows Hello worker stopped".into()),Err(TryRecvError::Empty)=>return None};self.pending=None;Some(result)
    }
}
#[cfg(test)]
mod tests{use super::*;
    #[test]fn blocked_native_call_does_not_block_poll_and_only_one_job(){
        let (release,wait)=mpsc::channel();let mut w=Worker::new();w.start(move||{wait.recv().unwrap();Ok(42)}).unwrap();assert!(w.busy());assert!(w.poll().is_none());assert!(w.start(||Ok(5)).is_err());release.send(()).unwrap();let deadline=std::time::Instant::now()+std::time::Duration::from_secs(2);loop{if let Some(r)=w.poll(){assert_eq!(r.unwrap(),42);break}assert!(std::time::Instant::now()<deadline);std::thread::yield_now();}assert!(!w.busy());
    }
}
