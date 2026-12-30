//! Short-lived route cache for validated Streamable HTTP MCP sessions.
//! Session IDs are opaque transport capabilities, never agent identities.
use crate::{approval, store::Store};
use rmcp::{RoleServer,service::RequestContext};
use serde_json::{Value,json};
use std::{collections::HashMap,sync::{Arc,Mutex}};

#[derive(Clone,Default)]
pub(super) struct Routes(Arc<Mutex<HashMap<[u8;32],Entry>>>);
type Key=[u8;32];

#[derive(Clone)]
pub(super) struct Binding {
    run:String,
    token:String,
    assignment:Option<String>,
    generation:u64,
    expires:u64,
}
enum Entry { Connecting, Bound(Binding) }

pub(super) fn key(ctx:&RequestContext<RoleServer>)->Option<Key>{
    // RMCP has already dispatched this request through its validated session.
    // This is the actual HTTP request header, not model arguments or metadata.
    let p=ctx.extensions.get::<http::request::Parts>()?;
    header_key(&p.headers)
}

pub(super) fn header_key(headers:&http::HeaderMap)->Option<Key>{
    let mut headers=headers.get_all("mcp-session-id").iter();
    let value=headers.next()?.as_bytes();
    if headers.next().is_some()||value.is_empty()||value.len()>256 {return None;}
    Some(approval::hash(value))
}

/// A host adapter may retain the prior validated MCP session ID privately
/// across transport initialization. Never accept this as model arguments.
pub(super) fn continuity_key(ctx:&RequestContext<RoleServer>)->crate::store::Result<Option<Key>>{
    let Some(p)=ctx.extensions.get::<http::request::Parts>()else{return Ok(None)};
    let mut values=p.headers.get_all("x-agent-chat-previous-mcp-session").iter();
    let Some(value)=values.next()else{return Ok(None)};
    let bytes=value.as_bytes();if values.next().is_some()||bytes.is_empty()||bytes.len()>256{return Err("Invalid private previous MCP session header".into());}
    Ok(Some(approval::hash(bytes)))
}

pub(super) struct Attempt { routes:Routes,key:Key,committed:bool }
impl Drop for Attempt {
    fn drop(&mut self){
        if !self.committed{
            let mut map=self.routes.0.lock().unwrap();
            if matches!(map.get(&self.key),Some(Entry::Connecting)){map.remove(&self.key);}
        }
    }
}

impl Routes {
    pub(super) fn begin(&self,store:&Store,key:Key)->crate::store::Result<Attempt>{
        let mut map=self.0.lock().unwrap();
        let now=approval::now();
        map.retain(|_,entry|!matches!(entry,Entry::Bound(b) if b.expires<=now));
        if map.len()>=crate::pool::SLOT_COUNT as usize {
            map.retain(|_,entry|!matches!(entry,Entry::Bound(b) if !store.mcp_runtime_present(&b.run,&b.token)));
        }
        if matches!(map.get(&key),Some(Entry::Bound(b)) if !store.mcp_runtime_present(&b.run,&b.token)){map.remove(&key);}
        if map.contains_key(&key){return Err("This MCP session is already connected or connecting".into());}
        if map.len()>=2*crate::pool::SLOT_COUNT as usize {return Err("Too many active MCP bindings".into());}
        map.insert(key,Entry::Connecting);
        Ok(Attempt{routes:self.clone(),key,committed:false})
    }
    pub(super) fn retire(&self,store:&Store,key:Key){
        let entry=self.0.lock().unwrap().remove(&key);
        if let Some(Entry::Bound(b))=entry{let _=store.retire_mcp_transport(&b.run,&b.token);}
        let _=store.discard_recovery_transport(key);
    }
    pub(super) fn get(&self,key:Key)->crate::store::Result<Binding>{
        let map=self.0.lock().unwrap();
        match map.get(&key){
            Some(Entry::Bound(b)) if b.expires>approval::now()=>Ok(b.clone()),
            _=>Err("This MCP session is not connected; call managed_connect".into()),
        }
    }
    pub(super) fn update(&self,key:Key,b:&Binding,name:&str,v:&Value){
        let mut map=self.0.lock().unwrap();
        let Some(Entry::Bound(current))=map.get_mut(&key) else{return};
        if current.token!=b.token||current.generation!=b.generation{return;}
        if name=="managed_disconnect" {
            map.remove(&key);
        }else if name=="managed_read_inbox" && b.assignment.is_none() && let Some(id)=v["assignment_id"].as_str(){
            current.assignment=Some(id.into());
            current.generation+=1;
        }else if name=="managed_start_work" && let Some(id)=v["assignment_id"].as_str(){
            if current.assignment.as_deref()!=Some(id){current.assignment=Some(id.into());current.generation+=1;}
        }else if name=="managed_send_message" && v["assignment_released"]==true {
            current.assignment=None;
            current.generation+=1;
        }
    }
    pub(super) fn clear_assignment(&self,key:Key,b:&Binding){
        let mut map=self.0.lock().unwrap();
        if let Some(Entry::Bound(current))=map.get_mut(&key)
            && current.token==b.token && current.generation==b.generation {
            current.assignment=None;
            current.generation+=1;
        }
    }
}

impl Binding {
    pub(super) fn assignment(&self)->Option<&str>{self.assignment.as_deref()}

    pub(super) fn confirm_contact(&self,store:&Store)->crate::store::Result<()> {
        store.confirm_bound_worker_contact(&self.run,&self.token)
    }

    pub(super) fn previous_reply_route(&self,store:&Store,args:&Value)->crate::store::Result<Option<String>>{
        let Some(request)=args["request_id"].as_str() else{return Ok(None)};
        Ok(store.bound_reply_assignment(&self.run,&self.token,request)?
            .filter(|id|self.assignment.as_ref()!=Some(id)))
    }

    pub(super) fn inject(&self,args:&mut Value,take_assignment:bool,required:bool)->crate::store::Result<()>{
        let fields=args.as_object_mut().ok_or("Expected arguments object")?;
        if required&&self.assignment.is_none(){return Err("No delivered assignment; call managed_read_inbox".into());}
        fields.insert("run_id".into(),json!(self.run));
        fields.insert("runtime_token".into(),json!(self.token));
        if take_assignment && let Some(id)=&self.assignment {fields.insert("assignment_id".into(),json!(id));}
        Ok(())
    }
}

impl Attempt {
    pub(super) fn commit(mut self,store:&Store,v:&Value)->crate::store::Result<()>{
        let binding=Binding{
            run:v["run_id"].as_str().ok_or("Missing runtime binding")?.into(),
            token:v["runtime_token"].as_str().ok_or("Missing private runtime credential")?.into(),
            assignment:v["assignment_id"].as_str().map(str::to_owned),
            generation:0,
            expires:v["lease_expires_at"].as_u64().ok_or("Missing runtime expiry")?,
        };
        if let Err(error)=store.retain_worker_transport(&binding.run,&binding.token,self.key){let _=store.retire_mcp_transport(&binding.run,&binding.token);return Err(error);}
        let mut map=self.routes.0.lock().unwrap();
        if !matches!(map.get(&self.key),Some(Entry::Connecting)){
            drop(map);let _=store.retire_mcp_transport(&binding.run,&binding.token);
            return Err("The MCP session closed before its route was committed".into());
        }
        map.insert(self.key,Entry::Bound(binding));
        self.committed=true;
        Ok(())
    }
}
