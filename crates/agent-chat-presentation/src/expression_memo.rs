//! Bounded, exact dependency memo for immutable pure expression projections.
use crate::environment::VarRead;
use crate::dsl::{Expr, RuntimeValue};
use serde::{Deserialize, Deserializer};
use std::{collections::{BTreeSet, VecDeque}, sync::{Arc, Mutex, OnceLock}};

const MAX_ENTRIES:usize=4;
const MAX_CHARGE:usize=512*1024;
const MAX_INTERNED_SOURCES:usize=128;
const MAX_DOCUMENT_CHARGE:usize=4*1024*1024;

pub use crate::cache_budget::CacheBudget as MemoBudget;
use crate::cache_budget::CacheLease as MemoLease;

pub trait MemoCharge { fn memo_charge(&self)->usize; }
impl MemoCharge for RuntimeValue { fn memo_charge(&self)->usize{RuntimeValue::memo_charge(self)} }


#[derive(Clone)]
pub struct ExpressionMemo<T>(Arc<Inner<T>>);
struct Inner<T> {
    expr: Expr,
    dependencies: OnceLock<BTreeSet<String>>,
    entries: Mutex<VecDeque<Entry<T>>>,
    budget:OnceLock<Arc<MemoBudget>>,
    #[cfg(any(test, feature="test-support"))] computations: std::sync::atomic::AtomicUsize,
}
struct Entry<T> {
    inputs: Vec<Option<RuntimeValue>>,
    result: T,
    charge:usize,
    lease:Option<MemoLease>,
}
impl<T> ExpressionMemo<T> {
    pub fn new(expr:Expr)->Self {
        Self(Arc::new(Inner{expr,dependencies:OnceLock::new(),entries:Mutex::new(VecDeque::new()),budget:OnceLock::new(),#[cfg(any(test, feature="test-support"))] computations:Default::default()}))
    }
    pub fn expression(&self)->&Expr {&self.0.expr}
    pub fn attach_budget(&self,budget:Arc<MemoBudget>){
        let _=self.0.budget.set(budget);
    }
    #[cfg(any(test, feature="test-support"))] pub fn computations(&self)->usize {self.0.computations.load(std::sync::atomic::Ordering::Relaxed)}
    #[cfg(any(test, feature="test-support"))] pub fn entry_count(&self)->usize {self.0.entries.lock().unwrap().len()}
}
impl<T:Clone+MemoCharge> ExpressionMemo<T> {
    /// A memo has one immutable expression and one projection contract. The
    /// closure must be pure and depend only on the expression and current Vars.
    pub fn project(&self,vars:&dyn VarRead,compute:impl FnOnce(&Expr)->Result<T,String>)->Result<T,String>{
        self.project_admit(vars,compute,|_|true)
    }
    fn project_admit(&self,vars:&dyn VarRead,compute:impl FnOnce(&Expr)->Result<T,String>,admit:impl FnOnce(&T)->bool)->Result<T,String>{
        let dependencies=self.0.dependencies.get_or_init(||{let mut refs=BTreeSet::new();self.0.expr.refs(&mut refs);refs});
        let mut entries=self.0.entries.lock().unwrap();
        if let Some(i)=entries.iter().position(|entry|dependencies.iter().zip(&entry.inputs).all(|(name,previous)|crate::runtime_value::optional_same_bits(vars.get(name),previous.as_ref()))){
            let mut entry=entries.remove(i).expect("located cached projection");
            let result=entry.result.clone();
            for (name,previous) in dependencies.iter().zip(&mut entry.inputs){
                if let Some((current,old))=vars.get(name).zip(previous.as_ref()){
                    if current.distinct_compound_storage(old){
                        entry.charge=entry.charge-old.memo_charge()+current.memo_charge();
                        *previous=Some(current.clone());
                    }
                }
            }
            if entry.charge<=MAX_CHARGE&&entry.lease.as_mut().is_none_or(|lease|lease.resize(entry.charge)) {
                while entries.iter().map(|e|e.charge).sum::<usize>()+entry.charge>MAX_CHARGE{entries.pop_front();}
                entries.push_back(entry);
            }
            return Ok(result);
        }
        #[cfg(any(test, feature="test-support"))] self.0.computations.fetch_add(1,std::sync::atomic::Ordering::Relaxed);
        let result=compute(&self.0.expr)?;
        if !admit(&result){return Ok(result);}
        let charge=128+result.memo_charge()+dependencies.iter().map(|name|16+vars.get(name).map_or(0,RuntimeValue::memo_charge)).sum::<usize>();
        if charge>MAX_CHARGE{return Ok(result);}
        while entries.len()>=MAX_ENTRIES||entries.iter().map(|e|e.charge).sum::<usize>()+charge>MAX_CHARGE{entries.pop_front();}
        let lease=if let Some(budget)=self.0.budget.get(){
            // No cross-source lock ordering or forced eviction. If this
            // source cannot free enough of its own old entries, do not admit.
            let mut lease=budget.reserve(charge);
            if lease.is_none()&&budget.available()+entries.iter().map(|e|e.charge).sum::<usize>()>=charge {
                while lease.is_none()&&entries.pop_front().is_some(){lease=budget.reserve(charge);}
            }
            let Some(lease)=lease else{return Ok(result);};Some(lease)
        }else{None};
        let entry=Entry{inputs:dependencies.iter().map(|name|vars.get(name).cloned()).collect(),result:result.clone(),charge,lease};
        entries.push_back(entry);Ok(result)
    }
}
impl ExpressionMemo<RuntimeValue>{
    /// Raw evaluation is shareable with a row projection. Invalid capacity
    /// is never admitted; each consumer retains its own diagnostics.
    pub fn bounded_array(&self,vars:&dyn VarRead,capacity:usize)->Result<RuntimeValue,String>{
        self.project_admit(vars,|expr|expr.eval(vars),|v|v.array_len().is_some_and(|n|n<=capacity))
    }
}

/// Canonicalization is local to one validated document. The registry exists
/// only during compilation; no process-global table retains authored sources.
struct ProjectionInterner {
    budget:Arc<MemoBudget>,
    #[cfg(feature="desktop")] geometry_budget:Arc<MemoBudget>,
    rows:Vec<Arc<crate::collection::ExpressionRows>>,
    arrays:Vec<(usize,ExpressionMemo<RuntimeValue>)>,
}
impl Default for ProjectionInterner {fn default()->Self{Self{budget:Arc::new(MemoBudget::child(MAX_DOCUMENT_CHARGE,crate::cache_budget::global())),#[cfg(feature="desktop")] geometry_budget:Arc::new(MemoBudget::child(2*1024*1024,crate::cache_budget::global())),rows:Vec::new(),arrays:Vec::new()}}}
impl ProjectionInterner {
    fn rows(&mut self,source:&mut crate::collection::RowSource){
        let crate::collection::RowSource::Expression(source)=source else{return};
        if let Some(existing)=self.rows.iter().find(|r|r.same_contract(source)){
            *source=existing.clone();return;
        }
        source.attach_budget(self.budget.clone());
        if let Some((_,raw))=self.arrays.iter().find(|(capacity,raw)|source.matches_raw(*capacity,raw.expression())){
            source.attach_raw(raw.clone());
        }
        if self.rows.len()+self.arrays.len()<MAX_INTERNED_SOURCES{self.rows.push(source.clone());}
    }
    fn scene(&mut self,nodes:&mut [crate::graphics_model::SceneNode]){
        for node in nodes{
            #[cfg(feature="desktop")]
            if let crate::graphics_model::SceneNode::Shape(p)=node {
                p.projection.get_or_init(||crate::graphics_projection::GeometryMemo::new(p,self.geometry_budget.clone()));
            }
            let crate::graphics_model::SceneNode::Group(g)=node else{continue};
            if let Some(repeat)=&mut g.repeat{
                let capacity=repeat.capacity();
                if let Some((_,existing))=self.arrays.iter().find(|(c,raw)|*c==capacity&&raw.expression().same_compiled(repeat.each.expression())){
                    repeat.each=existing.clone();
                }else{
                    repeat.each.attach_budget(self.budget.clone());
                    if self.rows.len()+self.arrays.len()<MAX_INTERNED_SOURCES{
                        self.arrays.push((capacity,repeat.each.clone()));
                        for row in &self.rows{
                            if row.matches_raw(capacity,repeat.each.expression()){row.attach_raw(repeat.each.clone());}
                        }
                    }
                }
            }
            self.scene(&mut g.nodes);
        }
    }
    fn node(&mut self,node:&mut crate::dsl::Node){
        use crate::dsl::Node::*;
        match node{
            Repeat{source,children,..}=>{self.rows(source);for child in children{self.node(child);}},
            DataTable{source,..}=>self.rows(source),
            Graphics{spec}=>self.scene(&mut spec.nodes),
            Document{children,..}|LocalScope{children,..}|Box{children,..}|Column{children,..}|Row{children,..}|Grid{children,..}|Card{children,..}|Callout{children,..}|Section{children,..}|Popover{children,..}|Tooltip{children,..}|Disclosure{children,..}|FieldFeedback{children,..}|Form{children,..}=>for child in children{self.node(child);},
            If{then,otherwise,..}=>for child in then.iter_mut().chain(otherwise){self.node(child);},
            Tabs{tabs,..}|Carousel{slides:tabs,..}=>for tab in tabs{for child in &mut tab.children{self.node(child);}},
            _=>{},
        }
    }
}
pub fn intern_document(node:&mut crate::dsl::Node){ProjectionInterner::default().node(node);}
impl<T> std::ops::Deref for ExpressionMemo<T>{
    type Target=Expr;
    fn deref(&self)->&Expr {self.expression()}
}
impl<T> std::fmt::Debug for ExpressionMemo<T>{
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{self.expression().fmt(f)}
}
impl<'de,T> Deserialize<'de> for ExpressionMemo<T>{
    fn deserialize<D:Deserializer<'de>>(d:D)->Result<Self,D::Error>{Expr::deserialize(d).map(Self::new)}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsl::{Node,Vars};
    use crate::collection::RowSource;
    #[test]
    fn equivalent_document_projections_share_results_but_keep_contracts_v88(){
        let node=crate::dsl::parse(include_str!("../../../tests/fixtures/v86_projections/review.jsx")).unwrap();
        let Node::Document{state,children,..}=node else{panic!()};
        let Node::Card{children,..}=&children[0]else{panic!()};
        let Node::DataTable{source:RowSource::Expression(table),..}=&children[2]else{panic!()};
        let Node::Repeat{source:RowSource::Expression(repeat),..}=&children[3]else{panic!()};
        let Node::Graphics{spec}=&children[4]else{panic!()};
        let crate::graphics_model::SceneNode::Group(g)=&spec.nodes[0]else{panic!()};
        let group=g.repeat.as_ref().unwrap();
        assert!(Arc::ptr_eq(table,repeat));assert_eq!(table.raw_computations(),Some(0));
        let first=table.project(&state).unwrap();let second=repeat.project(&state).unwrap();
        assert!(Arc::ptr_eq(&first.0,&second.0)&&first.1.shares_storage(&second.1));
        assert_eq!(table.projection_count(),1);assert_eq!(group.each.computations(),1);
        assert_eq!(spec.resolve_leaves(&state).unwrap().shapes.len(),2);assert_eq!(group.each.computations(),1);
        let mut vars=state.clone();vars.insert("reverse".into(),RuntimeValue::Bool(true));
        let reversed=repeat.project(&vars).unwrap();assert_eq!(reversed.1[0].id,"a");assert_eq!(first.1[0].id,"b");
        spec.resolve_leaves(&vars).unwrap();assert_eq!(table.projection_count(),2);assert_eq!(group.each.computations(),2);
        vars.insert("threshold".into(),RuntimeValue::Num(9.));assert_eq!(table.project(&vars).unwrap().1.len(),1);
        assert_eq!(spec.resolve_leaves(&vars).unwrap().shapes.len(),1);assert_eq!(table.raw_computations(),Some(3));
        let other=crate::dsl::parse(include_str!("../../../tests/fixtures/v86_projections/review.jsx")).unwrap();
        let Node::Document{children,..}=other else{panic!()};let Node::Card{children,..}=&children[0]else{panic!()};
        let Node::DataTable{source:RowSource::Expression(other),..}=&children[2]else{panic!()};
        assert!(!Arc::ptr_eq(table,other));assert_eq!(other.projection_count(),0);
    }
    #[test]
    fn interning_rejects_different_keys_capacities_and_compiled_types_v88(){
        let source="state rows=[record({key:'a',name:'A',n:1})];<Column><DataTable each={rows} capacity={3} keyField='key' columns={[{field:'n',label:'N'}]}/><DataTable each={rows} capacity={2} keyField='key' columns={[{field:'n',label:'N'}]}/><DataTable each={rows} capacity={3} keyField='name' columns={[{field:'n',label:'N'}]}/></Column>";
        let Node::Document{children,..}=crate::dsl::parse(source).unwrap()else{panic!()};let Node::Column{children,..}=&children[0]else{panic!()};
        let rows=children.iter().map(|node|{let Node::DataTable{source:RowSource::Expression(r),..}=node else{panic!()};r}).collect::<Vec<_>>();
        assert!(!Arc::ptr_eq(rows[0],rows[1])&&!Arc::ptr_eq(rows[0],rows[2]));
        let a:Expr=serde_json::from_str("0.0").unwrap();let b:Expr=serde_json::from_str("-0.0").unwrap();assert!(!a.same_compiled(&b));
        let a:Expr=serde_json::from_str(r#"{"each":"map","input":{"var":"x"},"params":["v"],"body":{"bound":"v"}}"#).unwrap();let b=a.clone();
        let (Expr::Higher(ha),Expr::Higher(hb))=(&a,&b)else{panic!()};
        assert!(!a.same_compiled(&b));ha.set_type(crate::runtime_value::ValueType::NumberVector).unwrap();hb.set_type(crate::runtime_value::ValueType::array(crate::runtime_value::ValueType::Text)).unwrap();assert!(!a.same_compiled(&b));
        let c=a.clone();assert!(a.same_compiled(&c));
    }
    #[test]
    fn weighted_memo_admission_and_eviction_are_bounded_v88(){
        #[derive(Clone,Debug,PartialEq)] struct Charged(usize);
        impl MemoCharge for Charged{fn memo_charge(&self)->usize{self.0}}
        let memo=ExpressionMemo::<Charged>::new(serde_json::from_str(r#"{"var":"x"}"#).unwrap());
        let mut vars=Vars::new();
        for i in 0..8{vars.insert("x".into(),RuntimeValue::Num(i as f64));let value=Charged(MAX_CHARGE*2/3);assert_eq!(memo.project(&vars,|_|Ok(value.clone())).unwrap(),value);let e=memo.0.entries.lock().unwrap();assert!(e.iter().map(|e|e.charge).sum::<usize>()<=MAX_CHARGE);assert!(e.len()<=1);}
        vars.insert("x".into(),RuntimeValue::Num(9.));let n=memo.entry_count();let c=memo.computations();
        assert_eq!(memo.project(&vars,|_|Ok(Charged(MAX_CHARGE))).unwrap(),Charged(MAX_CHARGE));assert_eq!(memo.project(&vars,|_|Ok(Charged(MAX_CHARGE))).unwrap(),Charged(MAX_CHARGE));assert_eq!(memo.entry_count(),n);assert_eq!(memo.computations(),c+2);
    }
    #[test]
    fn document_budget_is_shared_and_released_by_source_lifetime_v88(){
        let budget=Arc::new(MemoBudget::new(1200));
        let memo=||ExpressionMemo::<RuntimeValue>::new(serde_json::from_str(r#"{"var":"x"}"#).unwrap());
        let a=memo();let b=memo();a.attach_budget(budget.clone());b.attach_budget(budget.clone());
        let vars=Vars::from([("x".into(),RuntimeValue::Text("a".repeat(350)))]);
        assert_eq!(a.project(&vars,|expr|expr.eval(&vars)).unwrap(),vars["x"]);assert_eq!(a.entry_count(),1);
        let used=budget.used();assert!(used>600&&used<=1200);
        assert_eq!(b.project(&vars,|expr|expr.eval(&vars)).unwrap(),vars["x"]);assert_eq!(b.entry_count(),0);assert_eq!(budget.used(),used);
        let alias=a.clone();drop(a);assert_eq!(budget.used(),used);drop(alias);assert_eq!(budget.used(),0);
        assert_eq!(b.project(&vars,|expr|expr.eval(&vars)).unwrap(),vars["x"]);assert_eq!(b.entry_count(),1);drop(b);assert_eq!(budget.used(),0);
    }
    #[test]
    #[ignore="manual cold projection sharing profile"]
    fn profile_cold_projections_v88(){
        let source=include_str!("../../../tests/fixtures/v86_projections/review.jsx").replace("capacity={3}","capacity={12}");
        for shared in [false,true] {
            let node=if shared{crate::dsl::parse(&source)}else{crate::dsl::validated_node(&source)}.unwrap();
            let Node::Document{state,children,..}=node else{panic!()};let Node::Card{children,..}=&children[0]else{panic!()};
            let Node::DataTable{source:RowSource::Expression(table),..}=&children[2]else{panic!()};let Node::Repeat{source:RowSource::Expression(repeat),..}=&children[3]else{panic!()};
            let Node::Graphics{spec}=&children[4]else{panic!()};let crate::graphics_model::SceneNode::Group(g)=&spec.nodes[0]else{panic!()};let group=g.repeat.as_ref().unwrap();
            let mut vars=state;let rows=(0..48).map(|i|RuntimeValue::record(Vars::from([("id".into(),RuntimeValue::Text(format!("row-{i}"))),("name".into(),RuntimeValue::Text(format!("Record {i}"))),("ms".into(),RuntimeValue::Num(if i<12{(i+1) as f64}else{1000.+i as f64}))])).unwrap()).collect();
            vars.insert("runs".into(),RuntimeValue::array(None,rows).unwrap());
            let start=std::time::Instant::now();let stats=crate::test_alloc::measure(||for i in 0..200{
                let threshold=i+8;*vars.get_mut("threshold").unwrap()=RuntimeValue::Num(threshold as f64);
                let (schema,a)=table.project(&vars).unwrap();let (_,b)=repeat.project(&vars).unwrap();let c=group.each.bounded_array(&vars,group.capacity()).unwrap();
                assert_eq!(a.len(),threshold.min(12));assert_eq!(a,b);assert_eq!(c.array_len(),Some(a.len()));assert_eq!(schema.len(),2);
                if shared{assert!(a.shares_storage(&b));}
                std::hint::black_box((a,b,c));
            });
            let raw=if shared{assert!(Arc::ptr_eq(table,repeat));assert_eq!(table.raw_computations(),Some(200));group.each.computations()}else{table.projection_count()+repeat.projection_count()+group.each.computations()};
            println!("cold projections shared={shared}: elapsed_ms={:.3} raw={raw} table={} repeat={} graphics={} alloc={} realloc={} requested={} live={} peak={}",start.elapsed().as_secs_f64()*1000.,table.projection_count(),repeat.projection_count(),group.each.computations(),stats.allocations,stats.reallocations,stats.requested,stats.live_delta,stats.peak_delta);
            assert_eq!(raw,if shared{200}else{600});
        }
    }

    #[test]
    fn different_documents_share_global_admission_without_sharing_values_v89(){
        let root=Arc::new(MemoBudget::new(1200));let doc=||Arc::new(MemoBudget::child(1000,root.clone()));
        let memo=||ExpressionMemo::<RuntimeValue>::new(serde_json::from_str(r#"{"var":"x"}"#).unwrap());let a=memo();let b=memo();a.attach_budget(doc());b.attach_budget(doc());
        let va=Vars::from([("x".into(),RuntimeValue::Text("a".repeat(350)))]);let vb=Vars::from([("x".into(),RuntimeValue::Text("b".repeat(350)))]);
        assert_eq!(a.project(&va,|e|e.eval(&va)).unwrap(),va["x"]);assert_eq!(a.entry_count(),1);let charge=root.used();assert!(charge>600&&charge<=1000);
        assert_eq!(b.project(&vb,|e|e.eval(&vb)).unwrap(),vb["x"]);assert_eq!(b.entry_count(),0);assert_eq!(root.used(),charge);
        drop(a);assert_eq!(root.used(),0);assert_eq!(b.project(&vb,|e|e.eval(&vb)).unwrap(),vb["x"]);assert_eq!(b.entry_count(),1);drop(b);assert_eq!(root.used(),0);
    }

}
