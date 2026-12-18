use crate::environment::VarRead;
#[cfg(any(feature="desktop",test))] use crate::environment::{InlineBindings,Overlay};
use crate::dsl::{Action, ChangeHandler, DataColumn, DataRow, Datasets, Expr, Node, RuntimeValue, Vars};
use std::collections::{BTreeMap, BTreeSet};

fn ident(s: &str) -> bool {
    !s.is_empty() && s.len() <= 48 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}
fn valid_state_value(v: &RuntimeValue) -> bool {
    v.valid(1024)
}

pub fn derived_order(state: &Vars, derived: &BTreeMap<String, Expr>) -> Result<Vec<String>, String> {
    derived_order_in(state.keys().cloned().collect(), derived)
}
pub fn document_names(state: &Vars, datasets: &Datasets) -> Result<BTreeSet<String>, String> {
    let mut names: BTreeSet<_> = state.keys().cloned().collect();
    for name in datasets.keys() {
        if !ident(name) || name.starts_with("item_") || name.starts_with("sim_") ||
            matches!(name.as_str(), "x"|"y"|"t"|"scene_time"|"scene_progress"|"shape_index"|"scene_cell_width"|"scene_cell_height"|"event_value"|"event_previous"|"local"|"global"|"param"|"true"|"false"|"null") ||
            !names.insert(name.clone()) {
            return Err(format!("Dataset name conflicts with the expression namespace: {name}"));
        }
    }
    Ok(names)
}
pub fn derived_order_in(mut known: BTreeSet<String>, derived: &BTreeMap<String, Expr>) -> Result<Vec<String>, String> {
    if derived.len() > 32 {return Err("Too many derived variables".into());}
    let mut pending = BTreeMap::new();
    for (name, expr) in derived {
        if !ident(name) || name.starts_with("item_") || matches!(name.as_str(),"event_value"|"event_previous") || known.contains(name) || matches!(name.as_str(), "x"|"y"|"t"|"scene_time"|"scene_progress"|"shape_index") {return Err(format!("Invalid derived variable: {name}"));}
        expr.validate_arity()?;let mut refs = BTreeSet::new(); expr.refs(&mut refs);
        if refs.iter().any(|r| !known.contains(r) && !derived.contains_key(r)) {return Err(format!("Unknown dependency of {name}"));}
        pending.insert(name.clone(), refs);
    }
    let mut result = Vec::new();
    while !pending.is_empty() {
        let Some(name) = pending.iter().find(|(_, refs)| refs.is_subset(&known)).map(|(n,_)| n.clone()) else {return Err("Cyclic derived variables".into());};
        pending.remove(&name); known.insert(name.clone()); result.push(name);
    }
    Ok(result)
}
#[derive(Clone,Default)]
pub struct DerivedPlan(std::sync::Arc<DerivedSchedule>);
#[derive(Default)]
struct DerivedSchedule {
    nodes: Vec<(String, BTreeSet<String>)>,
    dependencies: BTreeSet<String>,
    external: BTreeSet<String>,
    definitions: BTreeMap<String,Expr>,
}
impl DerivedPlan {
    pub fn definitions(&self)->&BTreeMap<String,Expr>{&self.0.definitions}
    pub fn compile(state:&Vars, derived:&BTreeMap<String,Expr>)->Result<Self,String>{
        Self::compile_in(state.keys().cloned().collect(),derived)
    }
    pub fn compile_in(known:BTreeSet<String>,derived:&BTreeMap<String,Expr>)->Result<Self,String>{
        let nodes:Vec<_>=derived_order_in(known,derived)?.into_iter().map(|name|{let mut refs=BTreeSet::new();derived[&name].refs(&mut refs);(name,refs)}).collect();
        let dependencies:BTreeSet<_>=nodes.iter().flat_map(|(_,refs)|refs.iter().cloned()).collect();
        let external=dependencies.iter().filter(|name|!derived.contains_key(*name)).cloned().collect();
        Ok(Self(std::sync::Arc::new(DerivedSchedule{nodes,dependencies,external,definitions:derived.clone()})))
    }
    // The semantic pass has already checked the lexical environment. The
    // evaluation schedule depends only on the definition graph, not on which
    // external expressions succeeded at runtime.
    #[cfg(feature="desktop")]
    pub fn compile_lexical(derived:&BTreeMap<String,Expr>)->Result<Self,String>{
        let mut external=BTreeSet::new();
        for expr in derived.values(){expr.refs(&mut external);}
        external.retain(|name|!derived.contains_key(name));
        Self::compile_in(external,derived)
    }
}
#[derive(Default)]
pub struct DerivedCache {
    previous:Vars,
    results:BTreeMap<String,Result<RuntimeValue,String>>,
    last:Option<(DerivedPlan,std::sync::Arc<DerivedOutput>)>,
    lease:Option<crate::cache_budget::CacheLease>,
    #[cfg(any(test, feature="test-support"))] pub evaluations:usize,
}
#[derive(Default)]
pub struct DerivedOutput {pub values:Vars,pub errors:Vec<String>}
/// A failed derived binding masks its name rather than revealing a stale
/// outer value. Definitions and successfully evaluated outputs form one layer.
pub struct DerivedEnvironment<'a> {
    pub parent: &'a dyn VarRead,
    pub values: &'a Vars,
    pub definitions: &'a BTreeMap<String,Expr>,
}
impl VarRead for DerivedEnvironment<'_> {
    fn get(&self,name:&str)->Option<&RuntimeValue>{
        self.values.get(name).or_else(|| if self.definitions.contains_key(name){None}else{self.parent.get(name)})
    }
    fn visit(&self,f:&mut dyn FnMut(&str,&RuntimeValue)){
        self.parent.visit(&mut |name,value|{if !self.definitions.contains_key(name){f(name,value);}});
        self.values.visit(f);
    }
}
impl DerivedCache {
    pub fn retained(budget:std::sync::Arc<crate::cache_budget::CacheBudget>)->Self{Self{lease:budget.reserve(0),..Self::default()}}
    fn retention_charge(&self,output:&DerivedOutput)->usize{
        fn vars(values:&Vars)->usize{values.iter().map(|(k,v)|64+k.len()+v.memo_charge()).sum::<usize>()}
        128+vars(&self.previous)+vars(&output.values)+self.results.iter().map(|(k,v)|64+k.len()+match v{Ok(v)=>v.memo_charge(),Err(e)=>e.len()}).sum::<usize>()+output.errors.iter().map(|e|32+e.len()).sum::<usize>()
    }
    pub fn evaluate(&mut self,mut vars:Vars,plan:&DerivedPlan)->(Vars,Vec<String>){
        let output=self.evaluate_layer(&vars,plan);
        vars.retain(|name,_|!plan.definitions().contains_key(name));
        vars.extend(output.values.iter().map(|(k,v)|(k.clone(),v.clone())));
        (vars,output.errors.clone())
    }
    pub fn evaluate_layer(&mut self,parent:&dyn VarRead,plan:&DerivedPlan)->std::sync::Arc<DerivedOutput>{
        if let Some((last,output))=&self.last {
            if std::sync::Arc::ptr_eq(&last.0,&plan.0) {
                if plan.0.external.iter().all(|name|crate::runtime_value::optional_same_bits(parent.get(name),self.previous.get(name))){return output.clone();}
            }else{self.previous.clear();self.results.clear();}
        }
        let derived=plan.definitions();
        let mut errors=Vec::new();let mut values=Vars::new();
        for (name,deps) in &plan.0.nodes {
            let env=DerivedEnvironment{parent,values:&values,definitions:derived};
            let unchanged=deps.iter().all(|dep|crate::runtime_value::optional_same_bits(env.get(dep),self.previous.get(dep)));
            let result=if unchanged {self.results.get(name).cloned()} else {None};
            let result=result.unwrap_or_else(||{
                #[cfg(any(test, feature="test-support"))] {self.evaluations+=1;}
                derived[name].eval(&env)
            });
            match &result {Ok(v)=>{values.insert(name.clone(),v.clone());},Err(e)=>{errors.push(format!("{name}: {e}"));}}
            self.results.insert(name.clone(),result);
        }
        let env=DerivedEnvironment{parent,values:&values,definitions:derived};
        self.previous=plan.0.dependencies.iter().filter_map(|name|env.get(name).map(|value|(name.clone(),value.clone()))).collect();
        let output=std::sync::Arc::new(DerivedOutput{values,errors});
        if self.lease.is_some(){
            let charge=self.retention_charge(&output);let lease=self.lease.as_mut().unwrap();
            if charge>512*1024||!lease.resize(charge){self.previous.clear();self.results.clear();self.last=None;let _=lease.resize(0);return output;}
        }
        self.last=Some((plan.clone(),output.clone()));output
    }
}
#[cfg(any(feature="desktop",test))]
#[derive(Default)]
pub struct ScopedDerivedCache {
    previous: BTreeMap<(usize,String),DerivedCache>,
    current: BTreeMap<(usize,String),DerivedCache>,
    budget:Option<std::sync::Arc<crate::cache_budget::CacheBudget>>,
    #[cfg(any(test, feature="test-support"))] pub evaluations: usize,
}
#[cfg(any(feature="desktop",test))]
impl ScopedDerivedCache {
    pub fn retained(budget:std::sync::Arc<crate::cache_budget::CacheBudget>)->Self{Self{budget:Some(budget),..Self::default()}}
    pub fn begin(&mut self){
        self.previous=std::mem::take(&mut self.current);
    }
    #[cfg(any(test, feature="test-support"))]
    pub fn evaluate(&mut self,node:usize,path:&str,mut vars:Vars,plan:&DerivedPlan)->(Vars,Vec<String>){
        let output=self.evaluate_layer(node,path,&vars,plan);
        vars.retain(|name,_|!plan.definitions().contains_key(name));vars.extend(output.values.iter().map(|(k,v)|(k.clone(),v.clone())));(vars,output.errors.clone())
    }
    pub fn evaluate_layer(&mut self,node:usize,path:&str,vars:&dyn VarRead,plan:&DerivedPlan)->std::sync::Arc<DerivedOutput>{
        let key=(node,path.to_owned());
        let cache=self.current.entry(key.clone()).or_insert_with(||self.previous.remove(&key).unwrap_or_else(||self.budget.as_ref().map_or_else(DerivedCache::default,|budget|DerivedCache::retained(budget.clone()))));
        #[cfg(any(test, feature="test-support"))] let before=cache.evaluations;
        let result=cache.evaluate_layer(vars,plan);
        #[cfg(any(test, feature="test-support"))] {self.evaluations+=cache.evaluations-before;}
        if cache.last.is_none(){self.current.remove(&key);}
        result
    }
    pub fn finish(&mut self){self.previous.clear();}
    #[cfg(any(test, feature="test-support"))] pub fn live_entries(&self)->usize{self.current.len()}
}
#[cfg(any(test, feature="test-support"))]
fn derive(vars:Vars,derived:&BTreeMap<String,Expr>,_order:&[String])->(Vars,Vec<String>){
    let plan=DerivedPlan::compile(&vars,derived).unwrap();DerivedCache::default().evaluate(vars,&plan)
}
pub fn batch(defaults: &Vars, vars: &dyn VarRead, values: &BTreeMap<String, Expr>) -> Result<Vars, String> {
    if values.is_empty() || values.len()>32 {return Err("Invalid batch size".into());}
    values.iter().map(|(key,e)| {
        let v=e.eval(vars)?;
        if !defaults.get(key).is_some_and(|d| d.same_kind(&v)) || !valid_state_value(&v) { return Err(format!("Batch target is not writable: {key}")); }
        Ok((key.clone(),v))
    }).collect()
}
#[cfg(any(feature="desktop",test))]
pub type ResolvedMutation = (Vars, Vec<(String, crate::collection::ResolvedEdit)>);
#[cfg(any(feature="desktop",test))]
pub fn resolve_mutation(defaults:&Vars,env:&dyn VarRead,assignments:&BTreeMap<String,Expr>,edits:&[crate::collection::EditStep])->Result<ResolvedMutation,String>{
    let values=if assignments.is_empty(){Vars::new()}else{batch(defaults,env,assignments)?};
    let edits=edits.iter().map(|step|Ok((step.dataset.clone(),step.edit.evaluate(env)?))).collect::<Result<Vec<_>,String>>()?;
    Ok((values,edits))
}
#[cfg(any(feature="desktop",test))]
pub fn resolve_control_mutation(defaults:&Vars,before:&Vars,var:&str,value:RuntimeValue,handler:&ChangeHandler)->Result<ResolvedMutation,String>{
    handler.validate_binding(var)?;
    let default=defaults.get(var).ok_or("Unknown event binding")?;
    if !default.same_kind(&value)||!valid_state_value(&value){return Err("Invalid control event".into());}
    let local=InlineBindings([("event_value",value.clone()),("event_previous",before.get(var).filter(|v|default.same_kind(v)).unwrap_or(default).clone())]);
    let env=Overlay{parent:before,local:&local};
    let (mut values,edits)=resolve_mutation(defaults,&env,&handler.values,&handler.edits)?;
    values.insert(var.to_owned(),value);Ok((values,edits))
}
#[cfg(any(test, feature="test-support"))]
pub fn control_updates(defaults:&Vars,before:&Vars,var:&str,value:RuntimeValue,assignments:&BTreeMap<String,Expr>)->Result<Vars,String>{
    resolve_control_mutation(defaults,before,var,value,&ChangeHandler{values:assignments.clone(),edits:vec![]}).map(|(values,_)|values)
}
pub fn row_prefix(alias: Option<&str>) -> Result<String,String> {
    match alias {
        None => Ok("item_".into()),
        Some(a) if ident(a) && a.len() <= 16 => Ok(format!("item_{a}_")),
        _ => Err("Invalid repeat alias".into()),
    }
}
#[cfg(any(test, feature="test-support"))]
pub fn row_scope(vars: &Vars, row: &DataRow) -> Vars { row_scope_named(vars,row,"item_") }
#[cfg(any(test, feature="test-support"))]
pub fn row_scope_named(vars: &Vars, row: &DataRow, prefix:&str) -> Vars {
    let mut vars=vars.clone();bind_row(&mut vars,row,prefix);vars
}
pub fn bind_row(vars:&mut Vars,row:&DataRow,prefix:&str){
    vars.insert(format!("{prefix}id"),RuntimeValue::Text(row.id.clone()));
    for (k,v) in &row.values {vars.insert(format!("{prefix}{k}"),v.clone());}
}
/// A row projects names lazily onto immutable data; no parent map or row field
/// name is copied merely to enter a render scope.
pub struct RowBindings<'a>{row:&'a DataRow,prefix:&'a str,id:RuntimeValue}
impl<'a> RowBindings<'a>{
    pub fn new(row:&'a DataRow,prefix:&'a str)->Self{Self{row,prefix,id:RuntimeValue::Text(row.id.clone())}}
}
impl VarRead for RowBindings<'_>{
    fn get(&self,name:&str)->Option<&RuntimeValue>{
        let key=name.strip_prefix(self.prefix)?;
        self.row.values.get(key).or_else(||(key=="id").then_some(&self.id))
    }
    fn visit(&self,f:&mut dyn FnMut(&str,&RuntimeValue)){
        f(&format!("{}id",self.prefix),&self.id);
        for (key,value) in &self.row.values{f(&format!("{}{key}",self.prefix),value);}
    }
}
fn cmp(a:&RuntimeValue,b:&RuntimeValue)->std::cmp::Ordering {
    match (a,b) {
        (RuntimeValue::Num(a),RuntimeValue::Num(b))=>a.total_cmp(b),
        (RuntimeValue::Bool(a),RuntimeValue::Bool(b))=>a.cmp(b),
        (RuntimeValue::Text(a),RuntimeValue::Text(b))=>a.to_lowercase().cmp(&b.to_lowercase()),
        (RuntimeValue::Vector(a),RuntimeValue::Vector(b))=>a.iter().zip(b.iter()).map(|(a,b)|a.total_cmp(b)).find(|x|!x.is_eq()).unwrap_or_else(||a.len().cmp(&b.len())),
        (RuntimeValue::Array(_),RuntimeValue::Array(_))=>{let na=a.array_len().unwrap();let nb=b.array_len().unwrap();(0..na.min(nb)).map(|i|cmp(&a.array_at(i).unwrap(),&b.array_at(i).unwrap())).find(|x|!x.is_eq()).unwrap_or_else(||na.cmp(&nb))},
        (RuntimeValue::Record(_),RuntimeValue::Record(_))=>{let a=a.fields().unwrap();let b=b.fields().unwrap();a.iter().zip(b.iter()).map(|((ka,a),(kb,b))|ka.cmp(kb).then_with(||cmp(a,b))).find(|x|!x.is_eq()).unwrap_or_else(||a.len().cmp(&b.len()))},
        _=>std::cmp::Ordering::Equal,
    }
}
pub fn table_cell<'a>(row:&'a DataRow,field:&str)->Option<std::borrow::Cow<'a,RuntimeValue>> {
    if field=="id"{Some(std::borrow::Cow::Owned(RuntimeValue::Text(row.id.clone())))}else{row.values.get(field).map(std::borrow::Cow::Borrowed)}
}
/// Preserve Rust's Unicode lowercase semantics (including contextual sigma),
/// but borrow already-lowercase ASCII instead of allocating a copy.
fn folded_text(text:&str)->std::borrow::Cow<'_,str> {
    if text.is_ascii() && !text.bytes().any(|b|b.is_ascii_uppercase()) {
        std::borrow::Cow::Borrowed(text)
    } else {std::borrow::Cow::Owned(text.to_lowercase())}
}
fn row_matches(row:&DataRow, columns:&[DataColumn], folded_query:&str)->bool {
    folded_query.is_empty() || columns.iter().any(|column| {
        if column.field=="id" {return folded_text(&row.id).contains(folded_query);}
        match row.values.get(&column.field) {
            Some(RuntimeValue::Text(text))=>folded_text(text).contains(folded_query),
            Some(value)=>folded_text(&value.display()).contains(folded_query),
            None=>false,
        }
    })
}
/// Membership is independent of sorting, and uses the same filter as rendering.
pub fn table_row_visible(rows:&[DataRow], columns:&[DataColumn], query:&str,id:&str)->bool {
    let q=folded_text(query.trim());
    rows.iter().any(|row| row.id==id && row_matches(row,columns,&q))
}
fn compare_optional(a:Option<&RuntimeValue>, b:Option<&RuntimeValue>)->std::cmp::Ordering {
    match (a,b) {
        (Some(a),Some(b))=>cmp(a,b),
        (None,None)=>std::cmp::Ordering::Equal,
        (None,Some(_))=>std::cmp::Ordering::Less,
        (Some(_),None)=>std::cmp::Ordering::Greater,
    }
}
pub fn table_rows<'a>(rows:&'a [DataRow], columns:&[DataColumn], query:&str, sort:&str)->Vec<&'a DataRow> {
    let q=folded_text(query.trim());
    let mut result:Vec<_>=rows.iter().filter(|row|row_matches(row,columns,&q)).collect();
    if let Some((field,dir))=sort.rsplit_once(':') {
        if columns.iter().any(|c|c.field==field) && matches!(dir,"asc"|"desc") {
            let descending=dir=="desc";
            // Validated tables have a single type per column. For a text
            // column, normalize each surviving key once, not per comparison.
            // Stable ties remain in source order in both sort directions.
            let text_column=field=="id" || result.iter().all(|row|matches!(row.values.get(field),None|Some(RuntimeValue::Text(_))));
            if text_column {
                let text_key=|row:&&'a DataRow|->Option<std::borrow::Cow<'a,str>>{
                    if field=="id" {Some(folded_text(&row.id))}
                    else if let Some(RuntimeValue::Text(text))=row.values.get(field){Some(folded_text(text))}else{None}
                };
                if descending {result.sort_by_cached_key(|row|std::cmp::Reverse(text_key(row)));}
                else {result.sort_by_cached_key(text_key);}
            } else {
                result.sort_by(|a,b|{
                    let order=compare_optional(a.values.get(field),b.values.get(field));
                    if descending {order.reverse()} else {order}
                });
            }
        }
    }
    result
}
pub fn next_sort(current:&str,field:&str)->String {
    if current==format!("{field}:asc") {format!("{field}:desc")} else if current==format!("{field}:desc") {String::new()} else {format!("{field}:asc")}
}

pub fn validate_document(root: &Node)->Result<(),String> {
    let empty=Vars::new();let no_data=Datasets::new();
    let (state,data)=if let Node::Document{state,derived,datasets,..}=root {
        derived_order_in(document_names(state,datasets)?,derived)?;
        if state.keys().any(|k|k.starts_with("item_")||matches!(k.as_str(),"scene_time"|"scene_progress"|"shape_index"|"event_value"|"event_previous")) {return Err("Reserved row, scene or event variable".into());}
        if datasets.len()>6 || datasets.values().map(crate::collection::Dataset::capacity).sum::<usize>()>crate::collection::MAX_TOTAL_ROWS {return Err("Dataset budget exceeded".into());}
        for (name,dataset) in datasets {
            if !ident(name) {return Err("Invalid dataset name".into());}
            dataset.validate()?;
        }
        (state,datasets)
    } else {(&empty,&no_data)};
    fn walk(n:&Node,state:&Vars,data:&Datasets,repeated:usize,weight:usize, count:&mut usize, local_count:&mut usize)->Result<(),String>{
        *count+=weight;if *count>256{return Err("Expanded layout limit".into());}
        let writable=|v:&str|if state.contains_key(v){Ok(())}else{Err(format!("Control requires writable state: {v}"))};
        let change=|var:&str,handler:&ChangeHandler|->Result<(),String>{writable(var)?;handler.validate_binding(var)?;for name in handler.values.keys(){writable(name)?;}Ok(())};
        let text_var=|v:&str|if matches!(state.get(v),Some(RuntimeValue::Text(_))){Ok(())}else{Err(format!("Control requires writable text state: {v}"))};
        use Node::*;
        let children=match n {
            LocalScope{state:locals,derived,children}=>{
                if repeated==0 && !locals.is_empty() {return Err("Local mutable scope requires a repeated row".into());}
                if locals.keys().any(|key|state.contains_key(key)||key.starts_with("item_")||matches!(key.as_str(),"x"|"y"|"t"|"scene_time"|"scene_progress"|"shape_index"|"event_value"|"event_previous")) {return Err("Local scope cannot shadow state or reserved names".into());}
                *count+=weight*derived.len();if *count>256{return Err("Expanded layout/derived limit".into());}
                *local_count+=weight*locals.len();if *local_count>64{return Err("Expanded local state limit (64 cells)".into());}
                let mut scoped=state.clone();scoped.extend(locals.clone());
                for c in children {walk(c,&scoped,data,repeated,weight,count,local_count)?;}return Ok(());
            },
            Repeat{source,alias,children,..}=>{
                row_prefix(alias.as_deref())?;
                let capacity=source.capacity(data)?;
                if repeated>=3||capacity>crate::collection::MAX_REPEAT_ROWS {return Err("Repeat requires at most 12 rows and depth at most 3".into());}
                for c in children {walk(c,state,data,repeated+1,weight*capacity,count,local_count)?;}return Ok(());
            },
            DataTable{source,columns,query,sort,selection}=>{
                let capacity=source.capacity(data)?;
                if repeated>0 {
                    *count+=weight*capacity*columns.len();
                    if *count>256{return Err("Expanded nested table cell budget exceeded".into());}
                }
                let mut unique=BTreeSet::new();
                if columns.iter().any(|c|!unique.insert(&c.field)){return Err("Invalid table columns".into());}
                let mut vars=BTreeSet::new();
                for v in [query,sort,selection].into_iter().flatten(){text_var(v)?;if !vars.insert(v){return Err("Table state fields must be distinct".into());}}
                return Ok(());
            },
            FileTree{..}|Diff{..}|Benchmark{..}=>{if repeated>0{return Err("Workspace views cannot be nested in repeat".into());}return Ok(());},
            Graphics{spec}=>{
                if repeated>0&&(spec.timeline.is_some()||spec.simulation.is_some()){return Err("Timed graphics and simulations cannot be nested in repeat".into());}
                spec.validate_binding(state)?;return Ok(());
            },
            Flowchart{spec}=>{spec.validate_binding(state)?;return Ok(());},
            ChoiceCards{spec}=>{if repeated>0{return Err("Choice cards cannot be repeated".into());}spec.validate(state)?;return Ok(());},
            Quiz{spec}=>{if repeated>0{return Err("Quiz cannot be repeated".into());}spec.validate()?;return Ok(());},
            Slider{var,on_change,..}|Checkbox{var,on_change,..}|Select{var,on_change,..}|Radio{var,on_change,..}|Switch{var,on_change,..}|Input{var,on_change,..}=>{
                change(var,on_change)?;return Ok(());
            },
            Button{action,..}=>{match action{Action::Set{var,..}=>writable(var)?,Action::Batch{values}=>{if values.is_empty()||values.len()>32{return Err("Invalid batch size".into());}for v in values.keys(){writable(v)?;}},Action::Transaction{values,edits}=>{if values.len()+edits.len()>16||values.is_empty()&&edits.is_empty(){return Err("Invalid transaction size".into());}for v in values.keys(){writable(v)?;}},_=>{}}return Ok(());},
            Tabs{var,tabs,on_change}|Carousel{var,slides:tabs,on_change}=>{change(var,on_change)?;for t in tabs{for c in &t.children{walk(c,state,data,repeated,weight,count,local_count)?;}}return Ok(());},
            Disclosure{var,children,on_change,..}=>{change(var,on_change)?;children},
            Form{fields,children,..}=>{
                *count+=weight*fields.iter().map(|f|1+usize::from(f.when.is_some())+f.checks.len()+f.row_checks.len()).sum::<usize>();if *count>256{return Err("Expanded form field budget exceeded".into());}
                children
            },
            Document{children,..}|Box{children,..}|Column{children,..}|Row{children,..}|Grid{children,..}|Card{children,..}|Section{children,..}|Callout{children,..}|Popover{children,..}|Tooltip{children,..}|FieldFeedback{children,..}=>children,
            If{then,otherwise,..}=>{for c in otherwise{walk(c,state,data,repeated,weight,count,local_count)?;}then},
            _=>return Ok(())
        };
        for c in children{walk(c,state,data,repeated,weight,count,local_count)?;}Ok(())
    }
    walk(root,state,data,0,1,&mut 0,&mut 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_row_and_derived_layers_match_flat_oracle(){
        let parent=Vars::from([("outer".into(),RuntimeValue::Text("kept".into())),("item_score".into(),RuntimeValue::Num(9.))]);
        let row=DataRow{id:"a".into(),values:Vars::from([("score".into(),RuntimeValue::Num(-0.)),("title".into(),RuntimeValue::Text("candidate".into()))])};
        let bindings=RowBindings::new(&row,"item_");let env=Overlay{parent:&parent,local:&bindings};
        let flat=row_scope_named(&parent,&row,"item_");let materialized=env.materialize();
        assert_eq!(materialized.len(),flat.len());assert!(flat.iter().all(|(k,v)|v.same_bits(&materialized[k])));
        assert!(std::ptr::eq(env.get("item_title").unwrap(),&row.values["title"]));
        let defs:BTreeMap<String,Expr>=serde_json::from_str(r#"{"ok":{"op":"add","args":[{"var":"item_score"},2]},"bad":{"op":"div","args":[1,0]},"dependent":{"op":"add","args":[{"var":"bad"},1]}}"#).unwrap();
        let plan=DerivedPlan::compile(&flat,&defs).unwrap();let mut cache=DerivedCache::default();
        let output=cache.evaluate_layer(&env,&plan);let (values,errors)=(&output.values,&output.errors);let (expected,expected_errors)=DerivedCache::default().evaluate(flat,&plan);
        let projected=DerivedEnvironment{parent:&env,values,definitions:&defs};let actual=projected.materialize();
        assert_eq!(errors,&expected_errors);assert_eq!(errors.len(),2);assert!(projected.get("bad").is_none());assert!(projected.get("dependent").is_none());assert_eq!(actual.len(),expected.len());assert!(expected.iter().all(|(k,v)|v.same_bits(&actual[k])));
        let _=cache.evaluate_layer(&env,&plan);assert_eq!(cache.evaluations,3);
    }
    #[test]
    fn nested_tables_compile_with_local_bindings_and_enforce_expanded_budget(){
        let source=include_str!("../../../tests/fixtures/v76_nested/review.jsx");
        assert!(crate::dsl::parse(source).is_ok());
        let over=source.replace("capacity:2","capacity:12");
        assert!(crate::dsl::parse(&over).unwrap_err().contains("Expanded nested table cell budget"));
    }
    #[test]
    fn scoped_graphics_compile_in_repeat_and_preserve_budgets(){
        let source=include_str!("../../../tests/fixtures/v75_scoped/review.jsx");
        let root=crate::dsl::parse(source).unwrap();
        assert!(format!("{root:?}").contains("Graphics"));
        let jsx="collection runs=[{id:'a',values:{score:1}}];state total=0;<For each={runs} as='run'><Graphics width={200} height={100}><SceneBlock at={[10,10]} size={[80,40]} id='cell' onClick={()=>setTotal(total+run.score)}>{run.score}</SceneBlock></Graphics></For>";
        let json=r#"{"type":"document","state":{"total":0},"datasets":{"runs":[{"id":"a","values":{"score":1}}]},"children":[{"type":"repeat","dataset":"runs","alias":"run","children":[{"type":"graphics","spec":{"width":200,"height":100,"nodes":[{"type":"block","at":[10,10],"size":[80,40],"id":"cell","on_click":{"total":{"op":"add","args":[{"var":"total"},{"var":"item_run_score"}]}},"value":{"var":"item_run_score"}}]}}]}]}"#;
        let a=crate::dsl::parse(jsx).unwrap();let b=crate::dsl::parse(json).unwrap();assert_eq!(format!("{a:?}"),format!("{b:?}"));
        let timed=jsx.replace("width={200} height={100}","width={200} height={100} timeline={{duration:2}}");assert!(crate::dsl::parse(&timed).unwrap_err().contains("Timed graphics"));
        let unknown=jsx.replace("run.score","run.missing");assert!(crate::dsl::parse(&unknown).is_err());
    }
    #[test]
    fn dataset_reads_share_expression_types_and_invalidate_derived_cache(){
        let jsx=r#"collection audit={schema:{score:'number'},capacity:2,rows:[{id:'a',values:{score:8}}]};derive total=reduce(audit,0,(acc,r)=>acc+r.score);<Value label='Score' value={total}/>"#;
        let json=r#"{"type":"document","datasets":{"audit":{"schema":{"score":"number"},"capacity":2,"rows":[{"id":"a","values":{"score":8}}]}},"derived":{"total":{"each":"reduce","input":{"var":"audit"},"seed":0,"params":["acc","r"],"body":{"op":"add","args":[{"bound":"acc"},{"op":"field","args":[{"bound":"r"},"score"]}]}}},"children":[{"type":"value","label":"Score","value":{"var":"total"}}]}"#;
        let a=crate::dsl::parse(jsx).unwrap();let b=crate::dsl::parse(json).unwrap();assert_eq!(format!("{a:?}"),format!("{b:?}"));
        let Node::Document{state,derived,datasets,dataset_reads,..}=&a else{panic!()};
        assert_eq!(dataset_reads.get().unwrap(),&BTreeSet::from(["audit".into()]));
        let d=&datasets["audit"];let plan=DerivedPlan::compile_in(document_names(state,datasets).unwrap(),derived).unwrap();let mut cache=DerivedCache::default();
        let environment=|rows:&[DataRow]|Vars::from([("audit".into(),d.expression_snapshot(rows).unwrap())]);
        let (vars,err)=cache.evaluate(environment(d.initial()),&plan);assert!(err.is_empty());assert_eq!(vars["total"].num(),Some(8.));assert_eq!(cache.evaluations,1);
        let _=cache.evaluate(environment(d.initial()),&plan);assert_eq!(cache.evaluations,1);
        let mut next=d.initial().to_vec();next[0].values.insert("score".into(),RuntimeValue::Num(9.));
        let (vars,err)=cache.evaluate(environment(&next),&plan);assert!(err.is_empty());assert_eq!(vars["total"].num(),Some(9.));assert_eq!(cache.evaluations,2);
        let (vars,err)=cache.evaluate(environment(&[]),&plan);assert!(err.is_empty());assert_eq!(vars["total"].num(),Some(0.));
        let (vars,err)=cache.evaluate(Vars::new(),&plan);assert!(!vars.contains_key("total"));assert!(err[0].contains("Dataset audit is unavailable"));
        let (vars,err)=cache.evaluate(environment(d.initial()),&plan);assert!(err.is_empty());assert_eq!(vars["total"].num(),Some(8.));
    }
    #[test]
    fn dataset_reads_are_not_writable_and_do_not_shadow_names(){
        let prefix="collection audit={schema:{score:'number'},capacity:2,rows:[]};";
        for source in [
            format!("state audit=1;{prefix}<Text>Conflict</Text>"),
            format!("{prefix}derive audit=1;<Text>Conflict</Text>"),
            format!("{prefix}<Button onClick={{()=>setAudit(audit)}}>Invalid</Button>"),
            format!("{prefix}<Graphics><SceneGroup each={{audit}} capacity={{2}} as='audit'><SceneBlock>Invalid</SceneBlock></SceneGroup></Graphics>"),
            format!("{prefix}<Value label='Wrong field' value={{sum(map(audit,r=>r.missing))}}/>"),
        ]{assert!(crate::dsl::parse(&source).is_err(),"{source}");}
        let source=format!("{prefix}<DataTable each={{audit}} columns={{[{{field:'id',label:'ID'}}]}}/>");
        let Node::Document{dataset_reads,..}=crate::dsl::parse(&source).unwrap() else{panic!()};assert!(dataset_reads.get().unwrap().is_empty());
        let template_source=format!("{prefix}<Text text='{{{{audit}}}}'/>");
        let Node::Document{dataset_reads,..}=crate::dsl::parse(&template_source).unwrap() else{panic!()};assert!(dataset_reads.get().unwrap().contains("audit"));
        let form=crate::dsl::parse(r#"{"type":"document","datasets":{"audit":{"schema":{"score":"number"},"capacity":2,"rows":[{"id":"a","values":{"score":8}}]}},"children":[{"type":"form","title":"Submit","submit_label":"Send","fields":[{"var":"audit"}],"children":[]}]}"#).unwrap();
        let Node::Document{dataset_reads,datasets,children,..}=form else{panic!()};assert!(dataset_reads.get().unwrap().contains("audit"));
        let Node::Form{fields,..}=&children[0]else{panic!()};let payload=crate::dsl::form_payload(fields,&Vars::from([("audit".into(),datasets["audit"].expression_snapshot(datasets["audit"].initial()).unwrap())]),"Submit").unwrap();assert!(payload.contains("\"id\":\"a\""));
        assert!(crate::dsl::parse(include_str!("../../../tests/fixtures/v74_dataset/unified.jsx")).is_ok());
    }
    #[test] fn dependency_order_and_errors(){
        let state=Vars::from([("n".into(),RuntimeValue::Num(2.))]);
        let defs:BTreeMap<String,Expr>=serde_json::from_str(r#"{"a":{"op":"mul","args":[{"var":"z"},2]},"z":{"op":"add","args":[{"var":"n"},1]}}"#).unwrap();
        let order=derived_order(&state,&defs).unwrap();assert_eq!(order,vec!["z","a"]);let (v,e)=derive(state.clone(),&defs,&order);assert!(e.is_empty());assert_eq!(v["a"],RuntimeValue::Num(6.));
        let cycle=serde_json::from_str(r#"{"a":{"var":"b"},"b":{"var":"a"}}"#).unwrap();assert!(derived_order(&state,&cycle).is_err());
        let unknown=serde_json::from_str(r#"{"a":{"var":"unknown"}}"#).unwrap();assert!(derived_order(&state,&unknown).is_err());
    }
    #[test] fn typed_sort_and_filter(){
        let rows:Vec<DataRow>=serde_json::from_str(r#"[{"id":"a","values":{"n":10,"label":"Alpha"}},{"id":"b","values":{"n":2,"label":"Beta"}}]"#).unwrap();
        let cols:Vec<DataColumn>=serde_json::from_str(r#"[{"field":"n","label":"N"},{"field":"label","label":"Name"}]"#).unwrap();
        assert_eq!(table_rows(&rows,&cols,"","n:asc")[0].id,"b");assert_eq!(table_rows(&rows,&cols,"ALPHA","n:desc")[0].id,"a");assert_eq!(next_sort("n:desc","n"),"");
    }
    // Exact v0.93 row projection, kept as a test-only behavioral and allocation oracle.
    fn reference_table_rows<'a>(rows:&'a [DataRow], columns:&[DataColumn], query:&str, sort:&str)->Vec<&'a DataRow> {
        let q=query.trim().to_lowercase();
        let mut result:Vec<_>=rows.iter().filter(|r|q.is_empty() || columns.iter().any(|c|table_cell(r,&c.field).is_some_and(|v|v.display().to_lowercase().contains(&q)))).collect();
        if let Some((field,dir))=sort.rsplit_once(':') { if columns.iter().any(|c|c.field==field) && matches!(dir,"asc"|"desc") {result.sort_by(|a,b|{let v=match (table_cell(a,field),table_cell(b,field)){(Some(a),Some(b))=>cmp(&a,&b),(None,None)=>std::cmp::Ordering::Equal,(None,Some(_))=>std::cmp::Ordering::Less,(Some(_),None)=>std::cmp::Ordering::Greater};if dir=="desc"{v.reverse()}else{v}});}}
        result
    }
    #[test]
    fn table_projection_preserves_unicode_numeric_missing_and_stable_order_v94(){
        let rows:Vec<DataRow>=serde_json::from_str(r#"[
            {"id":"a","values":{"label":"ΑΒΣ","score":-0.0}},
            {"id":"b","values":{"label":"Alpha","score":0.0}},
            {"id":"c","values":{"label":"ALPHA","score":10}},
            {"id":"d","values":{"label":"İstanbul","score":2}},
            {"id":"e","values":{"label":"абв","score":2}},
            {"id":"f","values":{"label":"αβς","score":-2}},
            {"id":"g","values":{"score":1}},
            {"id":"h","values":{"label":"alpha","score":1}}
        ]"#).unwrap();
        let cols:Vec<DataColumn>=serde_json::from_str(r#"[{"field":"id","label":"ID"},{"field":"label","label":"Label"},{"field":"score","label":"Score"}]"#).unwrap();
        for query in ["", "alpha", "  ALPHA  ", "ΑΒΣ", "αβς", "αβσ", "i\u{307}", "АБВ", "0", "z"] {
            for sort in ["", "label:asc", "label:desc", "score:asc", "score:desc", "id:asc", "id:desc", "unknown:asc", "label:bad"] {
                let a=reference_table_rows(&rows,&cols,query,sort);
                let b=table_rows(&rows,&cols,query,sort);
                assert_eq!(a.iter().map(|r|&r.id).collect::<Vec<_>>(),b.iter().map(|r|&r.id).collect::<Vec<_>>(),"{query:?} {sort}");
                for id in rows.iter().map(|r|r.id.as_str()).chain(std::iter::once("absent")) {
                    assert_eq!(table_row_visible(&rows,&cols,query,id),a.iter().any(|r|r.id==id));
                }
            }
        }
        assert_eq!(table_rows(&rows,&cols,"alpha","label:desc").iter().map(|r|r.id.as_str()).collect::<Vec<_>>(),["b","c","h"]);
    }
    #[test]
    #[ignore="manual paired table projection allocation profile"]
    fn profile_table_projection_v94(){
        let rows=(0..80).map(|i|DataRow{id:format!("r{i:02}"),values:Vars::from([
            ("label".into(),RuntimeValue::Text(format!("{} {:02}",if i%3==0{"ΑΒΣ"}else if i%3==1{"Benchmark"}else{"ALPHA"},(i*37)%80))),
            ("score".into(),RuntimeValue::Num(((i*19)%80) as f64))])}).collect::<Vec<_>>();
        let cols:Vec<DataColumn>=serde_json::from_str(r#"[{"field":"id","label":"ID"},{"field":"label","label":"Label"},{"field":"score","label":"Score"}]"#).unwrap();
        for mode in ["text_sort","filtered_sort","selection","numeric_sort"] {
            for optimized in [false,true,true,false] {
                let start=std::time::Instant::now();
                let stats=crate::test_alloc::measure(||{
                    for i in 0..200 {
                        let (query,sort)=match mode{"text_sort"=>("","label:asc"),"filtered_sort"=>("alpha","label:desc"),"selection"=>("alpha","label:desc"),_=>("","score:asc")};
                        if mode=="selection" {
                            let id=if i%2==0{"r02"}else{"r00"};
                            let visible=if optimized{table_row_visible(&rows,&cols,query,id)}else{reference_table_rows(&rows,&cols,query,sort).iter().any(|row|row.id==id)};
                            assert_eq!(visible,i%2==0);std::hint::black_box(visible);
                        }else{
                            let result=if optimized{table_rows(&rows,&cols,query,sort)}else{reference_table_rows(&rows,&cols,query,sort)};
                            std::hint::black_box(result);
                        }
                    }
                });
                println!("projection {mode} optimized={optimized}: n=200 elapsed_ms={:.4} allocations={} reallocations={} requested={} peak_delta={}",start.elapsed().as_secs_f64()*1000.,stats.allocations,stats.reallocations,stats.requested,stats.peak_delta);
            }
        }
    }
    #[test] fn snapshot_batch_and_scope(){
        let s=Vars::from([("a".into(),RuntimeValue::Num(1.)),("b".into(),RuntimeValue::Num(2.))]);
        let expr=serde_json::from_str(r#"{"a":{"var":"b"},"b":{"var":"a"}}"#).unwrap();let v=batch(&s,&s,&expr).unwrap();assert_eq!(v["a"],RuntimeValue::Num(2.));assert_eq!(v["b"],RuntimeValue::Num(1.));
        let expr=serde_json::from_str(r#"{"c":1}"#).unwrap();assert!(batch(&s,&s,&expr).is_err());
        let r=DataRow{id:"a".into(),values:s.clone()};assert_eq!(row_scope(&s,&r)["item_a"],RuntimeValue::Num(1.));assert!(!s.contains_key("item_a"));
    }
    #[test]
    fn typed_nested_labels_share_semantic_validation(){
        let jsx=r#"state label='Title'; state pick='a'; <><Table columns={[label]} rows={[[1]]}/><Tabs bind={pick}><Tab label={label} value='a'><Text>Content</Text></Tab></Tabs><Radio bind={pick} label='Pick' options={[{label:label,value:'a',description:label}]}/></>"#;
        let json=r#"{"type":"document","state":{"label":"Title","pick":"a"},"children":[{"type":"table","columns":[{"var":"label"}],"rows":[[1]]},{"type":"tabs","var":"pick","tabs":[{"label":{"var":"label"},"value":"a","children":[{"type":"text","text":"Content"}]}]},{"type":"radio","var":"pick","label":"Pick","options":[{"label":{"var":"label"},"value":"a","description":{"var":"label"}}]}]}"#;
        let a=crate::dsl::parse(jsx).unwrap();let b=crate::dsl::parse(json).unwrap();assert_eq!(format!("{a:?}"),format!("{b:?}"));
        assert!(crate::dsl::parse(&jsx.replace("state label='Title'","state label=4")).is_err());
    }
    #[test]
    fn mixed_change_transaction_frontends_and_event_payloads() {
        let jsx=crate::dsl::parse(include_str!("../../../tests/fixtures/v59_change.jsx")).unwrap();
        let json=crate::dsl::parse(include_str!("../../../tests/fixtures/v59_change.json")).unwrap();
        assert_eq!(format!("{jsx:?}"),format!("{json:?}"));
        let Node::Document{state,datasets,children,..}=jsx else{panic!()};
        let Node::Card{children,..}=&children[0]else{panic!()};
        let Node::Slider{var,on_change,..}=&children[0]else{panic!()};
        let (values,edits)=resolve_control_mutation(&state,&state,var,RuntimeValue::Num(7.),on_change).unwrap();
        assert_eq!(values["threshold"],RuntimeValue::Num(7.));
        assert_eq!(values["previous"],RuntimeValue::Num(2.));
        assert_eq!(values["count"],RuntimeValue::Num(1.));
        let (candidate,removed)=crate::collection::stage_edits(&Default::default(),&datasets,&edits).unwrap();
        assert!(removed.is_empty());assert_eq!(candidate["rows"][1].id,"a");
        assert_eq!(candidate["rows"][1].values["score"],RuntimeValue::Num(7.));
        let Node::Checkbox{var,on_change,..}=&children[1]else{panic!()};
        let (_,edits)=resolve_control_mutation(&state,&state,var,RuntimeValue::Bool(true),on_change).unwrap();
        assert!(crate::collection::stage_edits(&candidate,&datasets,&edits).is_err());
        assert_eq!(candidate["rows"][0].values["score"],RuntimeValue::Num(5.));
    }
    #[test]
    fn mixed_change_rejects_bad_types_duplicate_binding_and_budget(){
        let prelude="state n=0; state old=0; collection rows={schema:{n:'number'},capacity:2};";
        for handler in ["setN(v);clear(rows)","setOld(v);update(rows,'a',{n:false})","setOld(v);update(rows,v,{n:2})","clear(other)","setOld(v);reset()","setOld(v);setOld(p);clear(rows)"] {
            let src=format!("{prelude}<Slider bind={{n}} label='N' min={{0}} max={{5}} onChange={{(v,p)=>{{{handler};}}}}/>");
            assert!(crate::dsl::parse(&src).is_err(),"{src}");
        }
        let src=format!("{prelude}<Slider bind={{n}} label='N' min={{0}} max={{5}} onChange={{v=>{{setOld(v);{}}}}}/>","clear(rows);".repeat(16));
        assert!(crate::dsl::parse(&src).is_err());
        let src=r#"{"type":"document","state":{"n":0,"kind":"old"},"children":[{"type":"slider","var":"n","label":"N","min":0,"max":5,"on_change":{"kind":"transaction"}}]}"#;
        assert!(crate::dsl::parse(src).is_ok(),"legacy state named kind must remain writable");
    }
    #[test] fn typed_change_events_are_atomic_and_lexical(){
        let defaults=Vars::from([("n".into(),RuntimeValue::Num(2.)),("delta".into(),RuntimeValue::Num(0.)),("old".into(),RuntimeValue::Num(0.))]);
        let assignments=serde_json::from_str(r#"{"delta":{"op":"sub","args":[{"var":"event_value"},{"var":"event_previous"}]},"old":{"var":"n"}}"#).unwrap();
        let next=control_updates(&defaults,&defaults,"n",RuntimeValue::Num(7.),&assignments).unwrap();
        assert_eq!(next["n"],RuntimeValue::Num(7.));assert_eq!(next["delta"],RuntimeValue::Num(5.));assert_eq!(next["old"],RuntimeValue::Num(2.));
        assert!(control_updates(&defaults,&defaults,"n",RuntimeValue::Bool(false),&assignments).is_err());
        let bad=serde_json::from_str(r#"{"n":1}"#).unwrap();assert!(control_updates(&defaults,&defaults,"n",RuntimeValue::Num(7.),&bad).is_err());
        let bad=serde_json::from_str(r#"{"delta":{"op":"div","args":[1,0]}}"#).unwrap();assert!(control_updates(&defaults,&defaults,"n",RuntimeValue::Num(7.),&bad).is_err());
        assert!(crate::dsl::parse(r#"{"type":"document","state":{"n":0,"old":0},"children":[{"type":"slider","var":"n","label":"N","min":0,"max":5,"on_change":{"old":{"var":"event_previous"}}}]}"#).is_ok());
        assert!(crate::dsl::parse(r#"{"type":"document","state":{"n":0,"old":false},"children":[{"type":"slider","var":"n","label":"N","min":0,"max":5,"on_change":{"old":{"var":"event_value"}}}]}"#).is_err());
        assert!(crate::dsl::parse(r#"{"type":"document","state":{"event_value":0},"children":[]}"#).is_err());
        assert!(crate::dsl::parse(r#"{"type":"value","label":"Leaked event","value":{"var":"event_value"}}"#).is_err());
    }
    #[test]
    fn identity_column_is_read_only_and_shared_by_search_sort_and_projection(){
        let source=include_str!("../../../tests/fixtures/v73_mixed/identity-table.jsx");
        let Node::Document{datasets,children,..}=crate::dsl::parse(source).unwrap()else{panic!()};
        let Node::Card{children,..}=&children[0]else{panic!()};
        let Node::DataTable{columns,..}=&children[1]else{panic!()};
        let rows=datasets["runs"].initial();
        assert_eq!(table_cell(&rows[0],"id").unwrap().as_ref(),&RuntimeValue::Text("recovery".into()));
        assert_eq!(table_rows(rows,columns,"SCHEMA","")[0].id,"schema");
        assert_eq!(table_rows(rows,columns,"","id:desc").iter().map(|r|r.id.as_str()).collect::<Vec<_>>(),["serving","schema","recovery"]);
        assert_eq!(table_rows(rows,columns,"","latency:asc").iter().map(|r|r.id.as_str()).collect::<Vec<_>>(),["schema","serving","recovery"]);
        assert!(!datasets["runs"].schema().contains_key("id"));
        let expr="state runs=[record({value:'z',latency:1}),record({value:'a',latency:2})];<DataTable each={runs} capacity={2} keyField='value' columns={[{field:'id',label:'ID'},{field:'value',label:'Key'},{field:'latency',label:'Latency'}]}/>";
        let Node::Document{state,children,..}=crate::dsl::parse(expr).unwrap()else{panic!()};
        let Node::DataTable{source:crate::collection::RowSource::Expression(source),columns,..}=&children[0]else{panic!()};
        let (schema,rows)=source.project(&state).unwrap();assert!(!schema.contains_key("id"));assert_eq!(table_rows(&rows,columns,"","id:asc")[0].id,"a");
        let invalid="collection runs={schema:{n:'number'},capacity:1,rows:[{id:'a',values:{n:1}}]};<Button onClick={()=>update(runs,'a',{id:'b'})}>Bad</Button>";
        assert!(crate::dsl::parse(invalid).is_err());
    }
    #[test] fn reject_mutation_and_invalid_data(){
        assert!(crate::dsl::parse(r#"{"type":"document","derived":{"a":1},"children":[{"type":"slider","var":"a","label":"A","min":0,"max":5}]}"#).is_err());
        assert!(crate::dsl::parse(r#"{"type":"document","datasets":{"d":[{"id":"a","values":{"n":1}},{"id":"a","values":{"n":2}}]},"children":[]}"#).is_err());
        assert!(crate::dsl::parse(r#"{"type":"document","datasets":{"d":[{"id":"a","values":{"n":1}}]},"children":[{"type":"data_table","dataset":"d","columns":[{"field":"x","label":"X"}]}]}"#).is_err());
    }
}

#[cfg(test)]
mod incremental_tests {
    use super::*;
    #[test]
    fn unchanged_derived_output_is_shared_allocation_free_and_plan_bound(){
        use std::sync::Arc;
        let mut env=Vars::from([("n".into(),RuntimeValue::Num(0.)),("unused".into(),RuntimeValue::Num(0.)),("caption".into(),RuntimeValue::Text("stable".into()))]);
        let defs:BTreeMap<String,Expr>=serde_json::from_str(r#"{"angle":{"op":"atan2","args":[{"var":"n"},-1]},"label":{"op":"concat","args":[{"var":"caption"}," result"]},"bad":{"op":"div","args":[1,{"var":"n"}]}}"#).unwrap();
        let plan=DerivedPlan::compile(&env,&defs).unwrap();let mut cache=DerivedCache::default();
        let first=cache.evaluate_layer(&env,&plan);assert_eq!(first.values["angle"].num(),Some(std::f64::consts::PI));assert_eq!(first.errors.len(),1);
        env.insert("unused".into(),RuntimeValue::Num(7.));
        let stats=crate::test_alloc::measure(||{for _ in 0..200{let result=cache.evaluate_layer(&env,&plan);assert!(Arc::ptr_eq(&result,&first));std::hint::black_box(result);}});
        println!("derived warm reads=200 allocations={} reallocations={} requested={}",stats.allocations,stats.reallocations,stats.requested);
        assert_eq!((stats.allocations,stats.reallocations,stats.requested),(0,0,0));assert_eq!(cache.evaluations,3);
        env.insert("n".into(),RuntimeValue::Num(-0.));let signed=cache.evaluate_layer(&env,&plan);assert!(!Arc::ptr_eq(&signed,&first));assert_eq!(signed.values["angle"].num(),Some(-std::f64::consts::PI));
        env.insert("n".into(),RuntimeValue::Num(2.));let valid=cache.evaluate_layer(&env,&plan);assert!(valid.errors.is_empty());assert_eq!(valid.values["bad"].num(),Some(0.5));
        env.remove("caption");let missing=cache.evaluate_layer(&env,&plan);assert!(!missing.values.contains_key("label"));assert_eq!(missing.errors.len(),1);
        let alternate:BTreeMap<String,Expr>=serde_json::from_str(r#"{"angle":7}"#).unwrap();let alternate=DerivedPlan::compile(&env,&alternate).unwrap();let replacement=cache.evaluate_layer(&env,&alternate);assert_eq!(replacement.values.len(),1);assert_eq!(replacement.values["angle"].num(),Some(7.));assert!(replacement.errors.is_empty());
        assert_eq!(first.values["angle"].num(),Some(std::f64::consts::PI));assert_eq!(first.errors.len(),1);
    }
    #[test]
    fn skips_unrelated_and_unchanged_dependencies_and_recovers_errors(){
        let mut state=Vars::from([("x".into(),RuntimeValue::Num(2.)),("y".into(),RuntimeValue::Num(3.)),("unused".into(),RuntimeValue::Num(0.))]);
        let defs:BTreeMap<String,Expr>=serde_json::from_str(r#"{"ratio":{"op":"div","args":[10,{"var":"x"}]},"same":{"op":"mul","args":[{"var":"x"},0]},"downstream":{"op":"add","args":[{"var":"same"},1]},"other":{"op":"add","args":[{"var":"y"},1]}}"#).unwrap();
        let plan=DerivedPlan::compile(&state,&defs).unwrap();let mut cache=DerivedCache::default();
        assert!(cache.evaluate(state.clone(),&plan).1.is_empty());assert_eq!(cache.evaluations,4);
        state.insert("unused".into(),RuntimeValue::Num(7.));cache.evaluate(state.clone(),&plan);assert_eq!(cache.evaluations,4);
        state.insert("x".into(),RuntimeValue::Num(0.));let (v,e)=cache.evaluate(state.clone(),&plan);assert_eq!(cache.evaluations,6);assert!(!v.contains_key("ratio"));assert_eq!(e.len(),1);assert_eq!(v["downstream"],RuntimeValue::Num(1.));
        assert_eq!(cache.evaluate(state.clone(),&plan).1,e);assert_eq!(cache.evaluations,6);
        state.insert("x".into(),RuntimeValue::Num(5.));let(v,e)=cache.evaluate(state,&plan);assert!(e.is_empty());assert_eq!(v["ratio"],RuntimeValue::Num(2.));assert_eq!(cache.evaluations,8);
    }
    #[test]
    fn scoped_derived_cache_matches_fresh_evaluation_across_keyed_render_passes(){
        let defs:BTreeMap<String,Expr>=serde_json::from_str(r#"{"base":{"op":"mul","args":[{"var":"row_cost"},{"var":"factor"}]},"score":{"op":"add","args":[{"var":"base"},{"var":"extra"}]}}"#).unwrap();
        let vars=|cost:f64,factor:f64,extra:f64,unrelated:f64|Vars::from([("row_cost".into(),RuntimeValue::Num(cost)),("factor".into(),RuntimeValue::Num(factor)),("extra".into(),RuntimeValue::Num(extra)),("unrelated".into(),RuntimeValue::Num(unrelated))]);
        let plan=DerivedPlan::compile(&vars(1.,1.,0.,0.),&defs).unwrap();
        let mut cache=ScopedDerivedCache::default();
        let mut rows=vec![("a/x",3.,0.),("a/y",4.,0.),("a/z",7.,0.),("b/x",15.,0.),("b/y",20.,0.),("b/z",35.,0.)];
        let pass=|cache:&mut ScopedDerivedCache,rows:&[(&str,f64,f64)],factor:f64,other:f64,expected:usize|{
            let before=cache.evaluations;cache.begin();
            for &(id,cost,extra) in rows {
                let env=vars(cost,factor,extra,other);
                let (actual,errors)=cache.evaluate(1,id,env.clone(),&plan);
                let mut fresh=DerivedCache::default();let (reference,ref_errors)=fresh.evaluate(env,&plan);
                assert_eq!(actual,reference);assert_eq!(errors,ref_errors);assert_eq!(fresh.evaluations,2);
            }
            cache.finish();assert_eq!(cache.evaluations-before,expected);assert_eq!(cache.live_entries(),rows.len());
            println!("rows={} old_evaluations={} new_evaluations={expected}",rows.len(),2*rows.len());
        };
        pass(&mut cache,&rows,2.,0.,12);
        pass(&mut cache,&rows,2.,1.,0);
        rows[0].2=1.;pass(&mut cache,&rows,2.,1.,1);
        rows[0].1=9.;rows[3].1=45.;pass(&mut cache,&rows,2.,1.,4);
        rows.reverse();pass(&mut cache,&rows,2.,1.,0);
        let visible=rows.iter().copied().filter(|r|r.0.starts_with("a/")).collect::<Vec<_>>();
        pass(&mut cache,&visible,2.,1.,0);pass(&mut cache,&rows,2.,1.,6);
        pass(&mut cache,&rows,3.,1.,12);
        let without=rows.iter().copied().filter(|r|!r.0.ends_with("/x")).collect::<Vec<_>>();
        pass(&mut cache,&without,3.,1.,0);pass(&mut cache,&rows,3.,1.,4);
        let cache=cache.current.values().next().unwrap();assert!(!cache.previous.contains_key("unrelated"));
    }
    #[test]
    fn scoped_cache_keeps_definition_identity_and_missing_dependencies_separate(){
        let defs:BTreeMap<String,Expr>=serde_json::from_str(r#"{"ratio":{"op":"div","args":[1,{"var":"denom"}]}}"#).unwrap();
        let alternate:BTreeMap<String,Expr>=serde_json::from_str(r#"{"ratio":{"op":"div","args":[2,{"var":"denom"}]}}"#).unwrap();
        let env=Vars::from([("denom".into(),RuntimeValue::Num(2.))]);
        let plan=DerivedPlan::compile(&env,&defs).unwrap();let other=DerivedPlan::compile(&env,&alternate).unwrap();
        let mut cache=ScopedDerivedCache::default();cache.begin();
        assert_eq!(cache.evaluate(1,"same",env.clone(),&plan).0["ratio"].num(),Some(0.5));
        assert_eq!(cache.evaluate(2,"same",env.clone(),&other).0["ratio"].num(),Some(1.));cache.finish();
        cache.begin();assert!(!cache.evaluate(1,"same",Vars::new(),&plan).1.is_empty());cache.finish();assert_eq!(cache.live_entries(),1);
        let count=cache.evaluations;cache.begin();assert!(!cache.evaluate(1,"same",Vars::new(),&plan).1.is_empty());cache.finish();assert_eq!(cache.evaluations,count);
        cache.begin();assert_eq!(cache.evaluate(1,"same",env.clone(),&plan).0["ratio"].num(),Some(0.5));assert_eq!(cache.evaluate(2,"same",env,&other).0["ratio"].num(),Some(1.));cache.finish();assert_eq!(cache.evaluations,count+2);
    }
    #[test]
    fn distinguishes_signed_zero_for_angle(){
        let mut state=Vars::from([("n".into(),RuntimeValue::Num(0.))]);
        let defs:BTreeMap<String,Expr>=serde_json::from_str(r#"{"angle":{"op":"atan2","args":[{"var":"n"},-1]}}"#).unwrap();
        let plan=DerivedPlan::compile(&state,&defs).unwrap();let mut cache=DerivedCache::default();
        let(v,_)=cache.evaluate(state.clone(),&plan);assert_eq!(v["angle"],RuntimeValue::Num(std::f64::consts::PI));
        state.insert("n".into(),RuntimeValue::Num(-0.));let(v,_)=cache.evaluate(state,&plan);assert_eq!(v["angle"],RuntimeValue::Num(-std::f64::consts::PI));
    }
    #[test]
    fn invalid_arity_is_rejected_when_compiling(){
        let defs=serde_json::from_str(r#"{"x":{"op":"mul","args":[1,2,3]}}"#).unwrap();assert!(DerivedPlan::compile(&Vars::new(),&defs).is_err());
        let game=r##"{"type":"graphics","spec":{"width":300,"height":200,"simulation":{"initial":{"sim_n":1},"step":{"sim_n":{"op":"add","args":[1]}}},"shapes":[{"id":"a","geometry":{"kind":"circle","center":[10,10],"radius":5},"fill":"#ffffff"}]}}"##;assert!(crate::dsl::parse(game).is_err());
    }
    #[test]
    fn derived_cache_admission_preserves_results_and_reclaims_scopes_v89(){
        use std::sync::Arc;
        let root=Arc::new(crate::cache_budget::CacheBudget::new(2000));let document=Arc::new(crate::cache_budget::CacheBudget::child(1500,root.clone()));
        let vars=Vars::from([("x".into(),RuntimeValue::Text("z".repeat(200)))]);let defs:BTreeMap<String,Expr>=serde_json::from_str(r#"{"label":{"var":"x"}}"#).unwrap();let plan=DerivedPlan::compile(&vars,&defs).unwrap();
        let mut a=DerivedCache::retained(document.clone());let first=a.evaluate_layer(&vars,&plan);assert_eq!(first.values["label"],vars["x"]);assert!(Arc::ptr_eq(&first,&a.evaluate_layer(&vars,&plan)));let charge=root.used();assert!(charge>750&&charge<=1500);
        let mut scoped=ScopedDerivedCache::retained(document.clone());scoped.begin();let denied=scoped.evaluate_layer(1,"row",&vars,&plan);assert_eq!(denied.values,first.values);assert_eq!(scoped.live_entries(),0);assert_eq!(root.used(),charge);drop(a);assert_eq!(root.used(),0);
        scoped.finish();scoped.begin();let admitted=scoped.evaluate_layer(1,"row",&vars,&plan);assert!(Arc::ptr_eq(&admitted,&scoped.evaluate_layer(1,"row",&vars,&plan)));assert_eq!(scoped.live_entries(),1);assert_eq!(root.used(),charge);
        scoped.finish();scoped.begin();scoped.finish();assert_eq!(root.used(),0);assert_eq!(first.values,admitted.values);
    }

}
