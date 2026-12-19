//! Retained pure world-geometry projections. Authored primitive plans own their
//! memo; a mutable plan fork invalidates the memo before changing any expression.
type Point=[f32;2];
#[derive(Clone,Debug)]
pub enum Contour {Owned(Vec<Point>),Shared(Arc<[Point]>)}
impl Default for Contour{fn default()->Self{Self::Owned(Vec::new())}}
impl std::ops::Deref for Contour{type Target=[Point];fn deref(&self)->&[Point]{match self{Self::Owned(p)=>p,Self::Shared(p)=>p}}}
impl PartialEq for Contour{fn eq(&self,other:&Self)->bool{**self==**other}}
impl Contour{pub fn into_vec(self)->Vec<Point>{match self{Self::Owned(p)=>p,Self::Shared(p)=>p.to_vec()}}}

use crate::{cache_budget::{CacheBudget,CacheLease},dsl::RuntimeValue,environment::VarRead,graphics_model::{Primitive,SceneTransform},runtime_value::optional_same_bits};
use std::{collections::{BTreeSet,HashMap},fmt,mem::size_of,sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}}};

const MAX_ENTRIES:usize=128;
const MAX_BYTES:usize=512*1024;

#[derive(Clone)]
pub struct PreparedGeometry {
    pub points:Contour,
    pub closed:bool,
    pub area:Option<rune::Area>,
}
impl PreparedGeometry {
    fn charge(&self)->usize {
        let area=self.area.as_ref().map_or(0,|a|{
            let (vertices,triangles)=a.triangles();
            192+a.contours().iter().map(|c|size_of::<Vec<Point>>()+c.capacity()*size_of::<Point>()).sum::<usize>()+vertices.len()*size_of::<Point>()+triangles.len()*size_of::<([usize;3],u32)>()
        });
        128+self.points.len()*size_of::<Point>()+area
    }
}
struct Entry {
    parent:[u64;4],
    inputs:Vec<Option<RuntimeValue>>,
    value:PreparedGeometry,
    used:u64,
    charge:usize,
    _lease:CacheLease,
}
#[derive(Default)]
struct Retained {
    entries:HashMap<u64,Entry>,
    bytes:usize,
    tick:u64,
    #[cfg(any(test, feature="test-support"))] hits:usize,
}
impl Retained {
    fn tick(&mut self)->u64{self.tick=self.tick.checked_add(1).expect("scene projection tick overflow");self.tick}
    fn remove(&mut self,slot:u64){if let Some(e)=self.entries.remove(&slot){self.bytes-=e.charge;}}
    fn evict(&mut self)->bool{
        let Some(slot)=self.entries.iter().min_by_key(|(_,e)|e.used).map(|(slot,_)|*slot)else{return false;};self.remove(slot);true
    }
}
#[derive(Clone)]
pub struct GeometryMemo(Arc<Inner>);
struct Inner {dependencies:BTreeSet<String>,retained:Mutex<Retained>,budget:Arc<CacheBudget>,has_entries:AtomicBool}
impl fmt::Debug for GeometryMemo {
    fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{f.debug_struct("GeometryMemo").field("dependencies",&self.0.dependencies).finish_non_exhaustive()}
}
impl GeometryMemo {
    pub fn new(p:&Primitive,budget:Arc<CacheBudget>)->Self{
        let mut dependencies=BTreeSet::new();
        let _:Result<(),()>=p.geometry.try_for_each_expr(|e|{e.refs(&mut dependencies);Ok(())});
        for e in p.translate.iter().flatten().chain(p.rotation.iter()).chain(p.scale.iter()){e.refs(&mut dependencies);}
        Self(Arc::new(Inner{dependencies,retained:Mutex::new(Retained::default()),budget,has_entries:AtomicBool::new(false)}))
    }
    /// The slot hash is only a locality hint. Exact parent bits and every
    /// dependency are checked before reuse, including on hash collisions.
    pub fn lookup(&self,slot:u64,parent:SceneTransform,vars:&dyn VarRead)->Option<PreparedGeometry>{
        // A novel moving contour normally never enters the retained map.
        // Missing a concurrent admission is harmless for this pure cache.
        if !self.0.has_entries.load(Ordering::Relaxed){return None;}
        let mut r=self.0.retained.lock().unwrap();
        let hit=r.entries.get(&slot).is_some_and(|e|e.parent==parent.cache_key()&&self.0.dependencies.iter().zip(&e.inputs).all(|(name,old)|optional_same_bits(vars.get(name),old.as_ref())));
        if !hit{r.remove(slot);self.0.has_entries.store(!r.entries.is_empty(),Ordering::Relaxed);return None;}
        let tick=r.tick();let e=r.entries.get_mut(&slot).unwrap();e.used=tick;let result=e.value.clone();
        #[cfg(any(test, feature="test-support"))]{r.hits+=1;}
        Some(result)
    }
    pub fn retain(&self,slot:u64,parent:SceneTransform,vars:&dyn VarRead,value:PreparedGeometry){
        // Do not turn one-off moving geometry into retained allocation churn.
        // The existing world cache admits contours on second touch.
        if !matches!(value.points,Contour::Shared(_)){return;}
        let charge=256+value.charge()+self.0.dependencies.iter().map(|name|16+vars.get(name).map_or(0,RuntimeValue::memo_charge)).sum::<usize>();
        if charge>MAX_BYTES{return;}
        let mut r=self.0.retained.lock().unwrap();r.remove(slot);
        while r.entries.len()>=MAX_ENTRIES||r.bytes+charge>MAX_BYTES{if !r.evict(){break;}}
        let mut lease=self.0.budget.reserve(charge);
        if lease.is_none()&&self.0.budget.available()+r.bytes>=charge{
            while lease.is_none()&&r.evict(){lease=self.0.budget.reserve(charge);}
        }
        let Some(lease)=lease else{self.0.has_entries.store(!r.entries.is_empty(),Ordering::Relaxed);return;};
        let inputs=self.0.dependencies.iter().map(|name|vars.get(name).cloned()).collect();
        let used=r.tick();r.bytes+=charge;r.entries.insert(slot,Entry{parent:parent.cache_key(),inputs,value,used,charge,_lease:lease});self.0.has_entries.store(true,Ordering::Relaxed);
    }
    #[cfg(any(test, feature="test-support"))] pub fn stats(&self)->(usize,usize,usize){let r=self.0.retained.lock().unwrap();(r.hits,r.entries.len(),r.bytes)}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsl::Vars;
    #[test]
    fn exact_slot_collision_budget_and_release_v91(){
        let p:Primitive=serde_json::from_str(r#"{"id":"p","geometry":{"kind":"circle","center":[{"var":"x"},0],"radius":5}}"#).unwrap();
        let budget=Arc::new(CacheBudget::new(4096));let memo=GeometryMemo::new(&p,budget.clone());
        let mut vars=Vars::from([("x".into(),RuntimeValue::Num(0.))]);
        let g=PreparedGeometry{points:Contour::Shared(Arc::from([[0.,0.],[1.,0.],[0.,1.]])),closed:true,area:None};
        memo.retain(1,SceneTransform::IDENTITY,&vars,g.clone());assert_eq!(memo.stats().1,1);assert!(budget.used()>0);
        assert!(memo.lookup(1,SceneTransform::IDENTITY,&vars).is_some());
        vars.insert("x".into(),RuntimeValue::Num(-0.));assert!(memo.lookup(1,SceneTransform::IDENTITY,&vars).is_none());assert_eq!(budget.used(),0);
        memo.retain(1,SceneTransform::IDENTITY,&vars,g.clone());vars.remove("x");assert!(memo.lookup(1,SceneTransform::IDENTITY,&vars).is_none());assert_eq!(budget.used(),0);
        vars.insert("x".into(),RuntimeValue::Num(3.));
        for i in 0..128{memo.retain(i,SceneTransform::IDENTITY,&vars,g.clone());assert!(budget.used()<=4096);}
        assert!(memo.stats().1<128);assert!(memo.stats().1>0);assert!(memo.lookup(127,SceneTransform::IDENTITY,&vars).is_some());assert!(memo.lookup(0,SceneTransform::IDENTITY,&vars).is_none());drop(memo);assert_eq!(budget.used(),0);
        let deny=Arc::new(CacheBudget::new(0));let memo=GeometryMemo::new(&p,deny.clone());memo.retain(1,SceneTransform::IDENTITY,&vars,g);assert!(memo.lookup(1,SceneTransform::IDENTITY,&vars).is_none());assert_eq!(deny.used(),0);
    }
}
