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
    agent:String,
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
    let mut headers=p.headers.get_all("mcp-session-id").iter();
    let value=headers.next()?.as_bytes();
    if headers.next().is_some()||value.is_empty()||value.len()>256 {return None;}
    Some(approval::hash(value))
}

pub(super) struct Attempt { routes:Routes,key:Key,committed:bool }
impl Drop for Attempt {
    fn drop(&mut self){
        if !self.committed{
            self.routes.0.lock().unwrap().remove(&self.key);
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
        if map.contains_key(&key){return Err("This MCP session is already connected or connecting".into());}
        if map.len()>=2*crate::pool::SLOT_COUNT as usize {return Err("Too many active MCP bindings".into());}
        map.insert(key,Entry::Connecting);
        Ok(Attempt{routes:self.clone(),key,committed:false})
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
    pub(super) fn reentry(&mut self,store:&Store,agent:&str,credential:&str,expected_host_ref:Option<&str>)->crate::store::Result<Option<Value>>{
        // Holding the transport registry here serializes rekeys. Store
        // independently verifies identity and current runtime in one transaction.
        let mut map=self.routes.0.lock().unwrap();
        let Some((prior,b))=map.iter().find_map(|(k,e)|match e{
            Entry::Bound(b) if b.agent==agent=>Some((*k,b.clone())),
            _=>None,
        }) else{return Ok(None)};
        let Some(current)=store.rekey_mcp_runtime(agent,credential,&b.run,&b.token,expected_host_ref)? else{
            map.remove(&prior);
            return Ok(None);
        };
        let mut result=serde_json::to_value(current).map_err(|e|e.to_string())?;
        result["agent_ref"]=json!(agent);
        result["assignment_id"]=result["assignment"]["id"].clone();
        result["device_id"]=json!(store.device_id());
        result["app_instance_id"]=json!(store.instance_id());
        // The same exact inbox admission path as fresh connect follows rekey.
        map.remove(&prior);
        Ok(Some(result))
    }
    pub(super) fn commit(mut self,v:&mut Value)->crate::store::Result<()>{
        let binding=Binding{
            agent:v["agent_ref"].as_str().ok_or("Missing identity binding")?.into(),
            run:v["run_id"].as_str().ok_or("Missing runtime binding")?.into(),
            token:v["runtime_token"].as_str().ok_or("Missing private runtime credential")?.into(),
            assignment:v["assignment_id"].as_str().map(str::to_owned),
            generation:0,
            expires:v["lease_expires_at"].as_u64().ok_or("Missing runtime expiry")?,
        };
        self.routes.0.lock().unwrap().insert(self.key,Entry::Bound(binding));
        self.committed=true;
        v.as_object_mut().unwrap().remove("runtime_token");
        Ok(())
    }
}
