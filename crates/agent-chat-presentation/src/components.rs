use serde::Deserialize;
use crate::ui_source::{Source as Value, Record};
use std::collections::{BTreeMap,BTreeSet};

#[derive(Clone,Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    #[serde(default)] parameters: Vec<String>,
    #[serde(default)] state: crate::dsl::Vars,
    #[serde(default)] derived: BTreeMap<String,Value>,
    children: Vec<Value>,
}
struct Expansion {
    definitions: BTreeMap<String,Definition>,
    local_state: BTreeMap<String,Value>,
    instances: BTreeSet<String>,
    budget: usize,
    slots: Vec<SlotFrame>,
}
struct SlotFrame {
    supplied: BTreeMap<String,Vec<Value>>,
    used: BTreeSet<String>,
    caller: Option<usize>,
    caller_stack: Vec<String>,
    repeat_depth: usize,
}
fn ident(s:&str)->bool {!s.is_empty() && s.len()<=16 && s.bytes().all(|c|c.is_ascii_alphanumeric() || c==b'_')}
fn rewrite_text(s:&str,locals:&BTreeMap<String,String>)->String {
    let mut result=s.to_owned();
    for (name,target) in locals {result=result.replace(&format!("{{{{local.{name}}}}}"),&format!("{{{{{target}}}}}"));}
    result
}
fn substitute(value:&Value,args:&BTreeMap<String,Value>,locals:&BTreeMap<String,String>,depth:usize,budget:&mut usize)->Result<Value,String>{
    *budget+=1;if depth>40 || *budget>12000{return Err("Component expansion budget exceeded".into());}
    Ok(match value {
        Value::Object(o) if o.len()==1 && o.contains_key("record") => {
            let fields=o["record"].as_object().ok_or("Expected record fields")?;
            Value::record([("record",Value::Object(fields.iter().map(|(k,v)|Ok((k.clone(),substitute(v,args,locals,depth+2,budget)?))).collect::<Result<_,String>>()?))])
        },
        Value::Object(o) if o.len()==2&&o.contains_key("array_type")&&o.contains_key("items") => {
            Value::record([("array_type",o["array_type"].clone()),("items",substitute(&o["items"],args,locals,depth+1,budget)?)])
        },
        Value::Object(o) if o.len()==1 && o.contains_key("param") => args.get(o["param"].as_str().ok_or("Invalid parameter")?).ok_or("Unknown component parameter")?.clone(),
        Value::Object(o) if o.len()==1 && o.contains_key("global") => {
            let name=o["global"].as_str().ok_or("Invalid global reference")?;
            Value::record([("var",name.into())])
        },
        Value::Object(o) if o.len()==1 && (o.contains_key("local")||o.contains_key("local_name")) => {
            let is_ref=o.contains_key("local");let name=o[if is_ref{"local"}else{"local_name"}].as_str().ok_or("Invalid local name")?;
            let name=locals.get(name).ok_or("Unknown component local state")?;
            if is_ref{Value::record([("var",name.as_str().into())])}else{Value::from(name.as_str())}
        },
        Value::Object(o)=>{
            let mut result=Record::new();
            for (key,value) in o {
                let key=if let Some(name)=key.strip_prefix("local."){locals.get(name).ok_or("Unknown component local assignment")?.clone()}else{key.clone()};
                if result.insert(key,substitute(value,args,locals,depth+1,budget)?).is_some(){return Err("Duplicate component assignment after expansion".into());}
            }
            Value::Object(result)
        },
        Value::Array(a)=>Value::Array(a.iter().map(|v|substitute(v,args,locals,depth+1,budget)).collect::<Result<_,_>>()?),
        Value::Text(s)=>Value::Text(rewrite_text(s,locals)),
        _=>value.clone(),
    })
}
fn slot_name(fields:&Record)->Result<String,String>{
    match fields.get("name") {
        None=>Ok(String::new()),
        Some(value)=>value.as_str().filter(|name|ident(name)).map(str::to_owned).ok_or_else(||"Invalid slot name".into()),
    }
}
fn supplied_slots(children:Vec<Value>)->Result<BTreeMap<String,Vec<Value>>,String>{
    let mut supplied=BTreeMap::new();
    let mut default=vec![];
    for child in children {
        if child.get("type").and_then(Value::as_str)==Some("fill") {
            let Value::Object(mut fields)=child else {unreachable!()};
            if fields.keys().any(|k|!matches!(k.as_str(),"type"|"name"|"children")){return Err("Unknown Fill field".into());}
            let name=slot_name(&fields)?;
            if name.is_empty(){return Err("Fill requires a name; use ordinary children for the default slot".into());}
            let nodes=match fields.remove("children") {None=>vec![],Some(Value::Array(nodes))=>nodes,_=>return Err("Fill children must be an array".into())};
            if supplied.insert(name,nodes).is_some(){return Err("Duplicate Fill".into());}
        }else{default.push(child);}
    }
    if !default.is_empty(){supplied.insert(String::new(),default);}
    if supplied.len()>8{return Err("Component slot limit".into());}
    Ok(supplied)
}
impl Expansion {
    fn expand_children(&mut self,children:Vec<Value>,path:&str,stack:&mut Vec<String>,depth:usize,repeat_depth:usize,slot:Option<usize>)->Result<Vec<Value>,String>{
        let mut expanded=Vec::new();
        for child in children {
            if child.get("type").and_then(Value::as_str)==Some("slot") {
                self.budget+=1;
                if depth>40||self.budget>12000{return Err("Component expansion budget exceeded".into());}
                let fields=child.as_object().unwrap();
                if fields.keys().any(|k|!matches!(k.as_str(),"type"|"name")){return Err("Slot accepts only an optional name".into());}
                let name=slot_name(fields)?;
                let frame=self.slots.get_mut(slot.ok_or("Slot outside a component definition")?).ok_or("Missing slot frame")?;
                if repeat_depth!=frame.repeat_depth{return Err("Slot cannot cross a repeat boundary".into());}
                if !frame.used.insert(name.clone()){return Err("Component may render each slot only once".into());}
                if frame.used.len()>8{return Err("Component slot limit".into());}
                let nodes=frame.supplied.remove(&name).unwrap_or_default();
                let caller=frame.caller;
                let mut caller_stack=frame.caller_stack.clone();
                expanded.extend(self.expand_children(nodes,path,&mut caller_stack,depth+1,repeat_depth,caller)?);
            }else{
                expanded.push(self.expand(child,path,stack,depth,repeat_depth,slot)?);
            }
        }
        Ok(expanded)
    }
    fn expand(&mut self, value:Value, path:&str, stack:&mut Vec<String>,depth:usize,repeat_depth:usize,slot:Option<usize>)->Result<Value,String>{
        self.budget+=1;if depth>40||self.budget>12000{return Err("Component expansion budget exceeded".into());}
        match value {
            Value::Object(o) if o.len()==1&&o.contains_key("record")=>{
                let fields=o["record"].as_object().ok_or("Expected record fields")?;
                Ok(Value::record([("record",Value::Object(fields.iter().map(|(k,v)|Ok((k.clone(),self.expand(v.clone(),path,stack,depth+2,repeat_depth,slot)?))).collect::<Result<_,String>>()?))]))
            },
            Value::Object(o) if o.len()==2&&o.contains_key("array_type")&&o.contains_key("items")=>{
                Ok(Value::record([("array_type",o["array_type"].clone()),("items",self.expand(o["items"].clone(),path,stack,depth+1,repeat_depth,slot)?)]))
            },
            Value::Object(o) if matches!(o.get("type").and_then(Value::as_str),Some("slot"|"fill"))=>Err("Slot must occur in a component child list; Fill must be a direct component child".into()),
            Value::Object(mut o) if o.get("type").and_then(Value::as_str)==Some("component")=>{
                if o.keys().any(|k|!matches!(k.as_str(),"type"|"name"|"id"|"args"|"children")){return Err("Unknown component instance field".into());}
                let name=o.remove("name").and_then(|v|v.as_str().map(str::to_owned)).ok_or("Missing component name")?;
                let id=o.remove("id").and_then(|v|v.as_str().map(str::to_owned)).filter(|s|ident(s)).ok_or("Invalid component instance ID")?;
                if stack.contains(&name)||stack.len()>=4{return Err("Recursive component definition".into());}
                let full=if path.is_empty(){id}else{format!("{path}_{id}")};
                if !self.instances.insert(full.clone())||self.instances.len()>12{return Err("Duplicate or excessive component instances".into());}
                let def=self.definitions.get(&name).ok_or("Unknown component definition")?.clone();
                let provided=match o.remove("children") {
                    None=>vec![], Some(Value::Array(children))=>children,
                    _=>return Err("Component children must be an array".into()),
                };
                let mut scoped_state=BTreeMap::new();
                let args:BTreeMap<String,Value>=o.remove("args").unwrap_or(Value::Object(Record::new())).decode().map_err(|_|"Invalid component arguments")?;
                if args.len()!=def.parameters.len()||def.parameters.iter().any(|p|!args.contains_key(p)){return Err("Component arguments must match declared parameters".into());}
                if args.values().any(|v|!crate::higher_order::closed_lexical_source(v)){return Err("Component argument contains a free lambda reference".into());}
                let mut locals=BTreeMap::new();
                for (key,value) in &def.state{
                    let target=format!("__cmp_{full}_{key}");if target.len()>48||self.local_state.contains_key(&target){return Err("Component local state collision or name too long".into());}
                    locals.insert(key.clone(),target.clone());
                    let value=Value::from(value.clone());
                    if repeat_depth>0 {scoped_state.insert(target,value);} else {self.local_state.insert(target,value);}
                }
                for key in def.derived.keys() {
                    let target=format!("__cmp_{full}_{key}");
                    if target.len()>48||locals.contains_key(key)||self.local_state.contains_key(&target){return Err("Component derived name collision or too long".into());}
                    locals.insert(key.clone(),target);
                }
                let mut derived=BTreeMap::new();
                for (key,value) in &def.derived {derived.insert(locals[key].clone(),substitute(value,&args,&locals,0,&mut self.budget)?);}
                let frame_index=self.slots.len();
                self.slots.push(SlotFrame{supplied:supplied_slots(provided)?,used:BTreeSet::new(),caller:slot,caller_stack:stack.clone(),repeat_depth});
                stack.push(name);
                let template=def.children.iter().map(|c|substitute(c,&args,&locals,0,&mut self.budget)).collect::<Result<Vec<_>,_>>()?;
                let children=self.expand_children(template,&full,stack,depth+1,repeat_depth,Some(frame_index))?;
                stack.pop();
                let frame=self.slots.pop().expect("balanced component expansion");
                if !frame.supplied.is_empty(){return Err("Component received content for an undeclared slot".into());}
                if scoped_state.is_empty()&&derived.is_empty(){Ok(Value::record([("type","column".into()),("children",Value::Array(children))]))}else{Ok(Value::record([("type","local_scope".into()),("state",Value::Object(scoped_state)),("derived",Value::Object(derived)),("children",Value::Array(children))]))}
            },
            Value::Object(o)=>{
                let kind=o.get("type").and_then(Value::as_str).map(str::to_owned);
                let repeat_depth=repeat_depth+usize::from(kind.as_deref()==Some("repeat"));
                let mut fields=Record::new();
                for (key,value) in o {
                    let children=key=="children"&&matches!(kind.as_deref(),Some("document"|"local_scope"|"box"|"column"|"row"|"grid"|"card"|"section"|"repeat"|"callout"|"popover"|"tooltip"|"disclosure"|"form"|"field_feedback"))
                        || kind.as_deref()==Some("if")&&matches!(key.as_str(),"then"|"otherwise");
                    let pages=matches!((kind.as_deref(),key.as_str()),(Some("tabs"),"tabs")|(Some("carousel"),"slides"));
                    let value=if children {
                        let Value::Array(nodes)=value else{return Err("Component children must be an array".into());};
                        Value::Array(self.expand_children(nodes,path,stack,depth+2,repeat_depth,slot)?)
                    }else if pages {
                        let Value::Array(entries)=value else{return Err("Component pages must be an array".into());};
                        let mut result=Vec::new();
                        for entry in entries {
                            let Value::Object(mut page)=entry else{return Err("Invalid component page".into());};
                            let children=page.remove("children");
                            let mut entry=self.expand(Value::Object(page),path,stack,depth+2,repeat_depth,slot)?;
                            if let Some(nodes)=children {
                                let Value::Array(nodes)=nodes else{return Err("Page children must be an array".into());};
                                entry.as_object_mut().ok_or("Invalid component page")?.insert("children".into(),Value::Array(self.expand_children(nodes,path,stack,depth+4,repeat_depth,slot)?));
                            }
                            result.push(entry);
                        }
                        Value::Array(result)
                    }else{self.expand(value,path,stack,depth+1,repeat_depth,slot)?};
                    fields.insert(key,value);
                }
                Ok(Value::Object(fields))
            },
            Value::Array(a)=>Ok(Value::Array(a.into_iter().map(|v|self.expand(v,path,stack,depth+1,repeat_depth,slot)).collect::<Result<_,_>>()?)),
            _=>Ok(value),
        }
    }
}
pub fn compile(mut root:Value)->Result<Value,String>{
    let Some(o)=root.as_object_mut() else {return Ok(root);};
    let Some(raw)=o.remove("components") else {return Ok(root);};
    if o.get("type").and_then(Value::as_str)!=Some("document"){return Err("Components require a document".into());}
    let definitions:BTreeMap<String,Definition>=raw.decode()?;
    if definitions.len()>8{return Err("Component definition limit".into());}
    for (name,def) in &definitions{
        let params:BTreeSet<_>=def.parameters.iter().collect();
        if !ident(name)||params.len()!=def.parameters.len()||params.len()>8||params.iter().any(|s|!ident(s))||def.state.len()>8||def.state.keys().any(|k|!ident(k))||def.derived.len()>8||def.derived.keys().any(|k|!ident(k)||def.state.contains_key(k))||def.children.is_empty(){return Err("Invalid component definition".into());}
    }
    if o.get("state").and_then(Value::as_object).is_some_and(|s|s.keys().any(|k|k.starts_with("__cmp_"))){return Err("Reserved component state prefix".into());}
    let mut exp=Expansion{definitions,local_state:BTreeMap::new(),instances:BTreeSet::new(),budget:0,slots:vec![]};
    let children=o.remove("children").ok_or("Missing document children")?;
    let Value::Array(children)=children else{return Err("Document children must be an array".into());};
    let children=Value::Array(exp.expand_children(children,"",&mut Vec::new(),1,0,None)?);
    let state=o.entry("state".to_owned()).or_insert(Value::Object(Record::new())).as_object_mut().ok_or("Invalid document state")?;
    state.extend(exp.local_state);o.insert("children".into(),children);
    Ok(root)
}
#[cfg(test)]
mod tests{
    #[test]fn instances_have_independent_state(){let v=serde_json::json!({"type":"document","components":{"Meter":{"parameters":["label"],"state":{"n":2},"children":[{"type":"slider","var":{"local_name":"n"},"label":{"param":"label"},"min":0,"max":5},{"type":"value","label":"{{local.n}}","value":{"local":"n"}}]}},"children":[{"type":"component","name":"Meter","id":"a","args":{"label":"A"}},{"type":"component","name":"Meter","id":"b","args":{"label":"B"}}]});let n=crate::dsl::parse(&v.to_string()).unwrap();let crate::dsl::Node::Document{state,..}=n else{panic!()};assert!(state.contains_key("__cmp_a_n")&&state.contains_key("__cmp_b_n"));}
    #[test]fn invalid_cycle_and_duplicate_rejected(){assert!(crate::dsl::parse(r#"{"type":"document","components":{"A":{"children":[{"type":"component","name":"A","id":"x"}]}},"children":[{"type":"component","name":"A","id":"y"}]}"#).is_err());assert!(crate::dsl::parse(r#"{"type":"document","components":{"A":{"children":[{"type":"text","text":"a"}]}},"children":[{"type":"component","name":"A","id":"x"},{"type":"component","name":"A","id":"x"}]}"#).is_err());}
}

#[cfg(test)]
mod slot_tests {
    use crate::dsl::{self,Action,Node};

    #[test]
    fn slot_composition_preserves_caller_and_callee_state() {
        let Node::Document{state,children,..}=dsl::parse(include_str!("../../../tests/fixtures/v48_slots.jsx")).unwrap() else {panic!()};
        assert_eq!(state["count"].num(),Some(10.));
        assert_eq!(state["__cmp_outer_count"].num(),Some(5.));
        assert_eq!(state["__cmp_outer_frame_count"].num(),Some(2.));
        let Node::Column{children:outer,..}=&children[0] else {panic!()};
        let Node::Column{children:frame,..}=&outer[0] else {panic!()};
        let Node::Card{children:body,..}=&frame[0] else {panic!()};
        let Node::Button{action:Action::Set{var,value},..}=&body[1] else {panic!()};
        assert_eq!(var,"__cmp_outer_frame_count");
        assert_eq!(value.eval(&state).unwrap().num(),Some(3.));
        let Node::Row{children:header,..}=&body[2] else {panic!()};
        assert_eq!(header.len(),2,"slot content must be spliced, not wrapped in a column");
        let Node::Button{action:Action::Set{var,value},..}=&header[1] else {panic!()};
        assert_eq!(var,"__cmp_outer_count");
        assert_eq!(value.eval(&state).unwrap().num(),Some(6.));
        let Node::Button{action:Action::Set{var,value},..}=&body[5] else {panic!("default slot not spliced")};
        assert_eq!(var,"count");
        assert_eq!(value.eval(&state).unwrap().num(),Some(11.));
    }

    #[test]
    fn slot_frontend_parity_and_finite_nested_instances() {
        let jsx=r#"component Panel(){<Row><Slot name='left'/><Slot/></Row>}<Panel key='outer'><Fill name='left'><Text>Left</Text></Fill><Panel key='inner'><Text>Inner</Text></Panel></Panel>"#;
        let json=r#"{"type":"document","components":{"Panel":{"children":[{"type":"row","children":[{"type":"slot","name":"left"},{"type":"slot"}]}]}},"children":[{"type":"component","name":"Panel","id":"outer","children":[{"type":"fill","name":"left","children":[{"type":"text","text":"Left"}]},{"type":"component","name":"Panel","id":"inner","children":[{"type":"text","text":"Inner"}]}]}]}"#;
        assert_eq!(format!("{:?}",dsl::parse(jsx).unwrap()),format!("{:?}",dsl::parse(json).unwrap()));
        assert!(dsl::parse("state page='a';component Pages(){<Tabs bind={page}><Tab label='A' value='a'><Slot/></Tab></Tabs>}<Pages key='p'><Text>Inside</Text></Pages>").is_ok());
    }

    #[test]
    fn slots_inside_repeat_share_correct_row_and_scoped_state() {
        let src=r#"collection runs=[{id:'a',values:{score:1}},{id:'b',values:{score:2}}];
          component Frame(){<Card><Slot/></Card>}
          component Run(){state n=0;<Frame key='f'><Value label='Score' value={run.score+n}/><Button onClick={()=>setN(n+1)}>Add</Button></Frame>}
          <For each={runs} as='run'><Run key='r'/></For>"#;
        assert!(dsl::parse(src).is_ok(),"{:?}",dsl::parse(src));
    }

    #[test]
    fn invalid_slot_ownership_and_shape_rejected() {
        for source in [
            "ui;<Slot/>",
            "component A(){<Slot/><Slot/>}<A key='a'><Text>x</Text></A>",
            "component A(){<Text>x</Text>}<A key='a'><Text>lost</Text></A>",
            "component A(){<Slot name='a'/>}<A key='a'><Fill name='b'><Text>lost</Text></Fill></A>",
            "component A(){<Slot name='a'/>}<A key='a'><Fill name='a'/><Fill name='a'/></A>",
            "component A(){<Slot/>}<A key='a'><Row><Fill name='a'/></Row></A>",
            "component A(){<Slot><Text>unexpected</Text></Slot>}<A key='a'/>",
            "component A(){<Slot/>}<A key='a'><Value label='bad' value={unknown}/></A>",
            "component A(){<Slot/>}<A key='a'><DiffRef snapshotId='123'/></A>",
            "component A(){<Slot/>}<A key='a'><ImageComparison spec={{before_message_id:1,after_message_id:2}}/></A>",
            "collection rows=[{id:'x',values:{v:1}}];component A(){<For each={rows} as='r'><Slot/></For>}<A key='a'><Text>cross scope</Text></A>",
            "component A(){<A key='nested'><Slot/></A>}<A key='a'><Text>x</Text></A>",
        ] {assert!(dsl::parse(source).is_err(),"Accepted {source}");}
    }
}
