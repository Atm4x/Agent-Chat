//! Disposable negative filter for one committed conversation snapshot.
//! Every admitted candidate is still checked by the exact SQLite search.
use super::{Connection,Result,err,history_store::{HistoryMatch,SEARCH_INDEX_BUILD,SEARCH_INDEX_DELTA,SEARCH_LOOKAHEAD,search_matches_on,search_page,validate_search}};
use rusqlite::params;

// Admission covers the signature payload plus a conservative per-row charge.
// This is not a hard process RSS cap (SQLite and the allocator own their caches).
pub(super) const INDEX_BUDGET:usize=32*1024*1024;
const ROW_BUDGET:usize=32768;
const ROW_CHARGE:usize=64;
const MIN_BYTES:usize=112;
const MAX_BYTES:usize=1792;

fn hash3(p:&[u8])->u32 {
    let mut h=((p[0] as u32)<<16)|((p[1] as u32)<<8)|p[2] as u32;
    h^=h>>16;h=h.wrapping_mul(0x7feb352d);h^=h>>15;h=h.wrapping_mul(0x846ca68b);h^(h>>16)
}
fn hash5(p:&[u8])->u32 {
    let mut h=((p[0] as u64)<<32)|((p[1] as u64)<<24)|((p[2] as u64)<<16)|((p[3] as u64)<<8)|p[4] as u64;
    h^=0x9e3779b97f4a7c15;h^=h>>30;h=h.wrapping_mul(0xbf58476d1ce4e5b9);h^=h>>27;h=h.wrapping_mul(0x94d049bb133111eb);h^=h>>31;(h^(h>>32)) as u32
}
fn set(bits:&mut [u8],h:u32) {let bit=h as usize%(bits.len()*8);bits[bit/8]|=1<<(bit%8);}
fn signature(body:&[u8],cancelled:&impl Fn()->bool)->Result<Box<[u8]>> {
    let mut bytes=MIN_BYTES;
    while bytes<MAX_BYTES && bytes*4<body.len(){bytes*=2;}
    let mut scratch=[0u8;MAX_BYTES];
    for (i,p) in body.windows(3).enumerate() {
        if i%16384==0&&cancelled(){return Err("Search superseded".into());}
        set(&mut scratch[..bytes],hash3(p));
        if i+5<=body.len(){set(&mut scratch[..bytes],hash5(&body[i..i+5]));}
    }
    while bytes>MIN_BYTES {
        let half=bytes/2;
        let pop=(0..half).map(|i|(scratch[i]|scratch[i+half]).count_ones() as usize).sum::<usize>();
        if pop>half*2{break;}
        for i in 0..half {scratch[i]|=scratch[i+half];}
        bytes=half;
    }
    Ok(scratch[..bytes].into())
}
fn key(query:&[u8])->Vec<u32> {
    let mut out=Vec::with_capacity(24);
    for width in [5,3] {
        if query.len()<width{continue;}
        let last=query.len()-width;let steps=last.min(11);
        for i in 0..=steps {
            let at=if steps==0{0}else{i*last/steps};let p=&query[at..at+width];
            let h=if width==5{hash5(p)}else{hash3(p)};
            if !out.contains(&h){out.push(h);}
        }
    }
    out
}
fn may_contain(bits:&[u8],key:&[u32])->bool {
    key.iter().all(|h|{let bit=*h as usize%(bits.len()*8);bits[bit/8]&(1<<(bit%8))!=0})
}

struct Row { id:i64,bits:Box<[u8]> }
#[derive(Default)]
pub(super) struct SearchIndex { rows:Vec<Row>,charge:usize }
impl SearchIndex {
    pub(super) fn charge(&self)->usize {self.charge}
    fn upsert(&mut self,id:i64,bits:Box<[u8]>,budget:usize)->bool {
        let pos=self.rows.binary_search_by_key(&id,|r|r.id);
        let old=pos.ok().map_or(0,|i|self.rows[i].bits.len()+ROW_CHARGE);
        let next=self.charge-old+bits.len()+ROW_CHARGE;
        if next>budget||pos.is_err()&&self.rows.len()>=ROW_BUDGET{return false;}
        match pos {Ok(i)=>self.rows[i].bits=bits,Err(i)=>self.rows.insert(i,Row{id,bits})}
        self.charge=next;true
    }
    /// A failed or interrupted refresh discards the entire non-authoritative index.
    /// Caller publishes its revision only after the encompassing snapshot commits.
    pub(super) fn refresh(&mut self,db:&Connection,agent:&str,delta:Option<(i64,i64)>,budget:usize,cancelled:&impl Fn()->bool)->Result<bool> {
        let mut stmt=db.prepare(if delta.is_some(){SEARCH_INDEX_DELTA}else{SEARCH_INDEX_BUILD}).map_err(err)?;
        let mut rows=if let Some((from,to))=delta{stmt.query(params![agent,from,to])}else{stmt.query([agent])}.map_err(err)?;
        while let Some(row)=rows.next().map_err(err)? {
            if cancelled(){return Err("Search superseded".into());}
            let id=row.get(0).map_err(err)?;
            let body=row.get_ref(1).map_err(err)?.as_blob().map_err(|e|e.to_string())?;
            let bits=signature(body,cancelled)?;
            if !self.upsert(id,bits,budget){return Ok(false);}
        }
        Ok(true)
    }
    pub(super) fn search(&self,db:&Connection,agent:&str,query:&str,before:Option<i64>,cancelled:&impl Fn()->bool)->Result<(Vec<HistoryMatch>,bool)> {
        let query=validate_search(query)?;
        // Use SQLite's exact ASCII fold (including embedded NUL semantics).
        let lowered:Vec<u8>=db.query_row("SELECT CAST(lower(?1) AS BLOB)",[query],|r|r.get(0)).map_err(err)?;
        let key=key(&lowered);let before=before.unwrap_or(i64::MAX);
        if key.is_empty(){return Ok(search_page(search_matches_on(db,agent,query,before,SEARCH_LOOKAHEAD as i64,None)?));}
        let mut hits=Vec::with_capacity(SEARCH_LOOKAHEAD);
        let mut candidates=Vec::with_capacity(64);
        let end=self.rows.partition_point(|r|r.id<before);
        let mut visited=0;let mut verified=0;
        for row in self.rows[..end].iter().rev() {
            visited+=1;
            if visited%256==1&&cancelled(){return Err("Search superseded".into());}
            if !may_contain(&row.bits,&key){continue;}
            candidates.push(row.id);
            let batch=if verified==0{16}else{64};
            if candidates.len()<batch{continue;}
            hits.extend(search_matches_on(db,agent,query,before,(SEARCH_LOOKAHEAD-hits.len()) as i64,Some(&candidates))?);
            if hits.len()==SEARCH_LOOKAHEAD{return Ok(search_page(hits));}
            verified+=candidates.len();candidates.clear();
            // Dense false positives: continue the same exact cursor, avoiding
            // repeated small SQL statements on a nonselective filter.
            if verified>=256&&verified*2>=visited {
                hits.extend(search_matches_on(db,agent,query,row.id,(SEARCH_LOOKAHEAD-hits.len()) as i64,None)?);
                return Ok(search_page(hits));
            }
        }
        if !candidates.is_empty(){hits.extend(search_matches_on(db,agent,query,before,(SEARCH_LOOKAHEAD-hits.len()) as i64,Some(&candidates))?);}
        Ok(search_page(hits))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signature_never_rejects_substrings_across_all_tiers() {
        let mut seed=91u64;
        for len in [0,1,2,3,4,5,111,448,449,895,896,1792,4096,8192,65536] {
            let entropy=(0..len).map(|_|{seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);(seed>>32) as u8}).collect::<Vec<_>>();
            for body in [entropy,vec![b'x';len]] {
                let bits=signature(&body,&||false).unwrap();
                assert!([112,224,448,896,1792].contains(&bits.len()));
                for start in (0..len).step_by((len/97).max(1)) {
                    for width in [1,2,3,4,5,7,17,257] {let end=(start+width).min(len);assert!(may_contain(&bits,&key(&body[start..end])));}
                }
            }
        }
    }
    #[test]
    fn index_budget_accounts_for_replacements() {
        let mut index=SearchIndex::default();let budget=400;
        assert!(index.upsert(3,vec![0;112].into(),budget));assert!(index.upsert(1,vec![0;112].into(),budget));
        assert!(!index.upsert(3,vec![0;224].into(),budget));assert_eq!(index.charge(),352);
        assert!(!index.upsert(2,vec![0;112].into(),budget));assert_eq!(index.rows.iter().map(|r|r.id).collect::<Vec<_>>(),[1,3]);
    }
}
