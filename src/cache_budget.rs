//! Hierarchical logical retention accounting for immutable runtime caches.
//! Charges cover cache-owned references, not process RSS or external Arc owners.
use std::sync::{Arc,OnceLock,atomic::{AtomicUsize,Ordering}};
const GLOBAL_BYTES:usize=32*1024*1024;

pub(crate) struct CacheBudget {limit:usize,used:AtomicUsize,parent:Option<Arc<CacheBudget>>}
impl CacheBudget {
    pub(crate) fn new(limit:usize)->Self{Self{limit,used:AtomicUsize::new(0),parent:None}}
    pub(crate) fn child(limit:usize,parent:Arc<Self>)->Self{Self{parent:Some(parent),..Self::new(limit)}}
    pub(crate) fn used(&self)->usize{self.used.load(Ordering::Acquire)}
    pub(crate) fn available(&self)->usize{let own=self.limit.saturating_sub(self.used());self.parent.as_ref().map_or(own,|p|own.min(p.available()))}
    fn acquire(&self,charge:usize)->bool{
        if charge==0{return true;}
        if self.parent.as_ref().is_some_and(|p|!p.acquire(charge)){return false;}
        if self.used.try_update(Ordering::AcqRel,Ordering::Acquire,|used|used.checked_add(charge).filter(|n|*n<=self.limit)).is_ok(){true}
        else{if let Some(p)=&self.parent{p.release(charge);}false}
    }
    fn release(&self,charge:usize){if charge==0{return;}let previous=self.used.fetch_sub(charge,Ordering::AcqRel);debug_assert!(previous>=charge);if let Some(p)=&self.parent{p.release(charge);}}
    pub(crate) fn reserve(self:&Arc<Self>,charge:usize)->Option<CacheLease>{self.acquire(charge).then(||CacheLease{budget:self.clone(),charge})}
}
pub(crate) struct CacheLease {budget:Arc<CacheBudget>,charge:usize}
impl CacheLease {
    pub(crate) fn resize(&mut self,charge:usize)->bool{
        if charge>self.charge&&!self.budget.acquire(charge-self.charge){return false;}
        if charge<self.charge{self.budget.release(self.charge-charge);}
        self.charge=charge;true
    }
}
impl Drop for CacheLease{fn drop(&mut self){self.budget.release(self.charge);}}

pub(crate) fn global()->Arc<CacheBudget>{static GLOBAL:OnceLock<Arc<CacheBudget>>=OnceLock::new();GLOBAL.get_or_init(||Arc::new(CacheBudget::new(GLOBAL_BYTES))).clone()}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn hierarchical_cache_leases_account_and_release_v89(){
        let root=Arc::new(CacheBudget::new(1000));let a=Arc::new(CacheBudget::child(700,root.clone()));let b=Arc::new(CacheBudget::child(700,root.clone()));
        let mut x=a.reserve(600).unwrap();assert_eq!(root.used(),600);assert!(a.reserve(200).is_none());assert_eq!(root.used(),600,"failed child admission releases parent reservation");
        assert!(b.reserve(500).is_none());assert_eq!(b.used(),0);let mut y=b.reserve(400).unwrap();assert_eq!(root.available(),0);assert!(!x.resize(601));assert_eq!(a.used(),600);
        assert!(y.resize(200));assert_eq!(root.used(),800);assert!(x.resize(700));assert_eq!(root.used(),900);drop(x);assert_eq!(root.used(),200);drop(y);assert_eq!(root.used(),0);
    }
    #[test]
    fn concurrent_child_admission_stays_bounded_v89(){
        let root=Arc::new(CacheBudget::new(100));std::thread::scope(|s|{for _ in 0..8{let r=root.clone();s.spawn(move||{let child=Arc::new(CacheBudget::child(60,r.clone()));for _ in 0..1000{if let Some(mut lease)=child.reserve(30){let _=lease.resize(60);assert!(r.used()<=100);}}});}});assert_eq!(root.used(),0);
    }
}
