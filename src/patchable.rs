//! Explicit, bounded edits of a known terminal operation's retained input.
//! No automatic retries, missing values, route changes, or duplicated raw input.
use crate::{local_tool::Operation,coding::Tool,store::{Result,Store}};
use serde::{Deserialize,Serialize};
use serde_json::{Value,json};

pub(crate) const SUPPORTED:&[&str]=&["managed_exec_command","managed_call_mcp_tool","managed_exec"];
#[derive(Clone,Debug,PartialEq,Eq)]
pub(crate) struct Link{pub source:i64,pub digest:[u8;32],pub source_digest:[u8;32]}
#[derive(Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec{operation_id:i64,changes:Vec<Change>}
#[derive(Debug,Serialize,Deserialize)]
#[serde(untagged)]
enum Change{Text(Text),Value(Replace)}
#[derive(Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Text{path:String,find:String,replace:String}
#[derive(Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Replace{path:String,value:Value}

pub(crate) fn original_required(name:&str)->&'static [&'static str]{match name{
    "managed_exec_command"=>&["cmd"],"managed_call_mcp_tool"=>&["server","tool"],"managed_exec"=>&["code"],_=>&[]
}}
pub(crate) fn source_fields(name:&str)->&'static [&'static str]{match name{
    "managed_exec_command"=>&["cmd","workdir","shell","login","tty","pipe_input","cols","rows","timeout_ms"],
    "managed_call_mcp_tool"=>&["server","tool","environment_id","arguments"],"managed_exec"=>&["code"],_=>&[]
}}
pub(crate) fn schema()->Value{json!({"type":"object","additionalProperties":false,"required":["operation_id","changes"],"properties":{
    "operation_id":{"type":"integer","minimum":1},"changes":{"type":"array","minItems":1,"maxItems":16,"items":{
        "type":"object","additionalProperties":false,"required":["path"],"properties":{
            "path":{"type":"string","minLength":1,"maxLength":512,"description":"Existing JSON Pointer; /cmd, /code or /arguments/field; escapes ~0 and ~1."},
            "find":{"type":"string","minLength":1,"description":"Exact substring occurring only once in the existing string."},
            "replace":{"type":"string"},"value":{}},
        "oneOf":[{"required":["find","replace"],"not":{"required":["value"]}},{"required":["value"],"not":{"anyOf":[{"required":["find"]},{"required":["replace"]}]}}]}}},
    "description":"Explicitly run a NEW operation on this same tool from a known terminal operation; require a fresh request_id and normal active chat profile checks. No automatic replay."
})}
pub(crate) fn validate_form(name:&str,v:&Value)->Result<()> {
    if !SUPPORTED.contains(&name){return Ok(())}
    if v.get("patch_from").is_some(){
        if source_fields(name).iter().any(|k|v.get(*k).is_some()) {return Err("Supply patch_from instead of original tool arguments; put changes inside patch_from".into());}
        if !v["request_id"].as_str().is_some_and(|s|!s.trim().is_empty()&&s.len()<=128){return Err("patch_from requires a fresh explicit request_id".into());}
    }else if original_required(name).iter().any(|k|v.get(*k).is_none()) {return Err("Supply the original required arguments or patch_from".into());}
    Ok(())
}
fn pointer_ok(name:&str,path:&str)->bool{
    if path.len()>512||!path.starts_with('/')||path.split('/').count()>20{return false;}
    let mut chars=path.chars();while let Some(c)=chars.next(){if c=='~'&&!matches!(chars.next(),Some('0'|'1')){return false;}}
    match name {
        "managed_exec_command"=>matches!(path,"/cmd"|"/workdir"|"/shell"|"/login"|"/timeout_ms"),
        "managed_exec"=>path=="/code",
        "managed_call_mcp_tool"=>path.starts_with("/arguments/"),
        _=>false,
    }
}
fn apply(name:&str,mut args:Value,changes:&[Change])->Result<Value>{
    let original=args.clone();
    for (index,change) in changes.iter().enumerate(){
        let path=match change{Change::Text(c)=>&c.path,Change::Value(c)=>&c.path};
        if !pointer_ok(name,path){return Err(format!("patch change {index}: path is not a patchable argument of this tool"));}
        let existing=args.pointer_mut(path).ok_or_else(||format!("patch change {index}: path must identify an existing value"))?;
        match change {
            Change::Text(c)=>{
                let value=existing.as_str().ok_or_else(||format!("patch change {index}: find/replace requires a string"))?;
                if c.find.is_empty()||c.find==c.replace{return Err(format!("patch change {index}: empty or unchanged find/replace"));}
                let start=value.find(&c.find).ok_or_else(||format!("patch change {index}: exact substring not found"))?;
                // Count overlapping duplicates too, not just match_indices.
                let next=start+c.find.chars().next().unwrap().len_utf8();
                if value[next..].contains(&c.find){return Err(format!("patch change {index}: exact substring occurs more than once"));}
                let mut out=value.to_owned();out.replace_range(start..start+c.find.len(),&c.replace);*existing=json!(out);
            },
            Change::Value(c)=>{if *existing==c.value{return Err(format!("patch change {index}: value is unchanged"));}*existing=c.value.clone();}
        }
        if serde_json::to_vec(&args).map_err(|e|e.to_string())?.len()>4*1024*1024{return Err("Rebuilt arguments exceed the MCP request limit".into());}
    }
    if args==original{return Err("Patch leaves the original arguments unchanged".into());}Ok(args)
}
pub(crate) fn rebuild(s:&Store,run:&str,token:&str,assignment:&str,name:&str,v:&Value)->Result<Option<(Value,Link)>>{
    let Some(raw)=v.get("patch_from") else{return Ok(None)};
    validate_form(name,v)?;
    let bytes=serde_json::to_vec(raw).map_err(|e|e.to_string())?;
    if bytes.len()>256*1024{return Err("Patch exceeds 256 KiB".into());}
    let spec:Spec=serde_json::from_value(raw.clone()).map_err(|_|"Invalid patch_from; use operation_id and changes with path + find/replace or value")?;
    if spec.operation_id<=0||!(1..=16).contains(&spec.changes.len()){return Err("patch_from requires a positive operation_id and 1-16 changes".into());}
    let (call,code,source_digest)=s.patch_source(run,token,assignment,spec.operation_id)?;
    let args=match (name,call.operation) {
        ("managed_exec_command",Operation::Coding{tool:Tool::ExecCommand{cmd,workdir,shell,login,interactive:false,timeout_seconds,..}})=>{
            let mut args=json!({"cmd":cmd,"login":login});
            if let Some(w)=workdir{args["workdir"]=json!(w);}if let Some(shell)=shell{args["shell"]=json!(shell);}
            if timeout_seconds!=0{args["timeout_ms"]=json!(timeout_seconds.checked_mul(1000).ok_or("Saved timeout overflow")?);}
            args
        },
        ("managed_call_mcp_tool",Operation::Coding{tool:Tool::Mcp{request}})=>request.patchable_arguments()?,
        ("managed_exec",Operation::CodeMode{..})=>json!({"code":code.ok_or("Stored Code Mode source unavailable")?}),
        _=>return Err("patch_from requires a terminal source of this exact tool and a noninteractive execution".into()),
    };
    let args=apply(name,args,&spec.changes)?;
    let mut rebuilt=v.clone();let obj=rebuilt.as_object_mut().ok_or("Expected arguments object")?;obj.remove("patch_from");
    obj.extend(args.as_object().ok_or("Invalid rebuilt arguments")?.clone());
    crate::mcp::validate_managed_fields(name,&rebuilt)?;
    Ok(Some((rebuilt,Link{source:spec.operation_id,digest:crate::approval::hash(&bytes),source_digest})))
}
#[cfg(test)] mod tests{use super::*;
    fn edits(raw:Value)->Vec<Change>{serde_json::from_value(raw).unwrap()}
    #[test]fn exact_overlapping_and_missing_and_reserved_paths(){
        let base=json!({"cmd":"aaa unicode λ","login":false});
        assert!(apply("managed_exec_command",base.clone(),&edits(json!([{"path":"/cmd","find":"aa","replace":"b"}]))).is_err());
        assert!(apply("managed_exec_command",base.clone(),&edits(json!([{"path":"/cmd","find":"missing","replace":"b"}]))).is_err());
        assert!(apply("managed_exec_command",base.clone(),&edits(json!([{"path":"/owner_message_id","value":1}]))).is_err());
        let got=apply("managed_exec_command",base,&edits(json!([{"path":"/cmd","find":"λ","replace":"ok"},{"path":"/login","value":true}]))).unwrap();assert_eq!(got,json!({"cmd":"aaa unicode ok","login":true}));
    }
    #[test]fn structured_pointer_escapes_and_unchanged_source(){let base=json!({"arguments":{"a/b":{"~key":[1,2]}}});let out=apply("managed_call_mcp_tool",base.clone(),&edits(json!([{"path":"/arguments/a~1b/~0key/1","value":3}]))).unwrap();assert_eq!(out["arguments"]["a/b"]["~key"],json!([1,3]));assert_eq!(base["arguments"]["a/b"]["~key"],json!([1,2]));}
}
