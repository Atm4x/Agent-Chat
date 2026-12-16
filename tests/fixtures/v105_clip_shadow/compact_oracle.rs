// Model of a compact exact witness. The actual existing Runtime cold table is external;
// only genuine overrides add payload. No production code uses this representation yet.
#[derive(Clone,Copy)]
enum ColdRef { Default, Table(u32), Override(u32) }
#[derive(Clone,Copy)]
struct CompactWitness { hot: Inh, cold: ColdRef, default_cold: bool, transfer: Option<Transfer> }
#[derive(Default)]
struct Bank { generation: u64, rows: Vec<Option<CompactWitness>>, overrides: Vec<InhCold> }
impl Bank {
    fn begin(&mut self,generation:u64,n:usize) {self.generation=generation;self.rows.clear();self.rows.resize(n,None);self.overrides.clear();}
    fn capture(&mut self,i:usize,p:Inh,buf:Option<InhCold>,table:&[InhCold],transfer:Option<Transfer>) {
        let parent=p.cold.checked_sub(1).and_then(|k|table.get(k as usize));
        let (cold,default_cold)=match buf {
            None=>match parent {Some(_)=>(ColdRef::Table(p.cold),false),None=>(ColdRef::Default,true)},
            Some(c)=>{
                let same_default=cold_eq(&c,&InhCold::DEFAULT);
                let reference=if same_default{ColdRef::Default}
                    else if parent.is_some_and(|p|cold_eq(p,&c)){ColdRef::Table(p.cold)}
                    else{let k=u32::try_from(self.overrides.len()).unwrap();self.overrides.push(c);ColdRef::Override(k)};
                (reference,c==InhCold::DEFAULT)
            }
        };
        self.rows[i]=Some(CompactWitness{hot:p,cold,default_cold,transfer});
    }
    fn forget(&mut self,i:usize){self.rows[i]=None;}
    fn resolve(&self,i:usize,generation:u64,table:&[InhCold])->Option<Witness>{
        if self.generation!=generation{return None;}
        let w=self.rows.get(i)?.as_ref()?;
        let cold=match w.cold {ColdRef::Default=>InhCold::DEFAULT,ColdRef::Table(k)=>*table.get(k.checked_sub(1)? as usize)?,ColdRef::Override(k)=>*self.overrides.get(k as usize)?};
        Some(Witness{hot:w.hot,cold,default_cold:w.default_cold,transfer:w.transfer})
    }
}
fn direct(p:Inh,buf:Option<InhCold>,table:&[InhCold],transfer:Option<Transfer>)->Witness{
 let (cold,default_cold)=match buf{Some(c)=>(c,c==InhCold::DEFAULT),None=>match p.cold.checked_sub(1).and_then(|k|table.get(k as usize)){Some(c)=>(*c,false),None=>(InhCold::DEFAULT,true)}};
 Witness{hot:p,cold,default_cold,transfer}
}
fn same(a:Witness,b:Witness)->bool{
 same_nonclip_witness(&a,&b)&&eq(a.hot.clip,b.hot.clip)&&eq(a.hot.paint_clip,b.hot.paint_clip)&&eq([a.hot.dx,a.hot.dy,a.hot.rigid[0],a.hot.rigid[1]],[b.hot.dx,b.hot.dy,b.hot.rigid[0],b.hot.rigid[1]])&&a.hot.cold==b.hot.cold
 && match(a.transfer,b.transfer){(None,None)|(Some(Transfer::Pass),Some(Transfer::Pass))=>true,(Some(Transfer::Hard(x)),Some(Transfer::Hard(y)))=>eq(x,y),_=>false}
}
fn compare(bank:&Bank,generation:u64,table:&[InhCold],expected:&[Option<Witness>])->usize {
 for (i,w) in expected.iter().enumerate(){match(bank.resolve(i,generation,table),w){(Some(a),Some(b))=>assert!(same(a,*b),"row {i}"),(None,None)=>{},_=>panic!("presence mismatch")}}
 expected.len()
}
fn main(){
 let mut s=0x9bef54d7a01bc29fu64;let mut current=Bank::default();let mut previous=Bank::default();let mut curr_table=Vec::new();let mut prev_table=Vec::new();
 let mut curr_expected=Vec::new();let mut prev_expected=Vec::new();let mut prev_gen=0u64;let mut complete=false;let(mut checked,mut captured,mut overrides,mut stale,mut resets)=(0usize,0usize,0usize,0usize,0usize);
 for generation in 1..=6000 {
    if generation%137==0 {current=Bank::default();previous=Bank::default();curr_table.clear();prev_table.clear();curr_expected.clear();prev_expected.clear();prev_gen=0;complete=false;resets+=1;}
    if complete {std::mem::swap(&mut current,&mut previous);std::mem::swap(&mut curr_table,&mut prev_table);std::mem::swap(&mut curr_expected,&mut prev_expected);prev_gen=generation-1;}
    else{previous=Bank::default();prev_table.clear();prev_expected.clear();prev_gen=0;}
    let n=(rng(&mut s)%300) as usize;
    current.begin(generation,n);curr_table.clear();curr_expected.clear();curr_expected.resize(n,None);
    // Table slots may be duplicated, include NaNs and signed zero, and grow after capture.
    let mut p=Inh::default();let mut c=InhCold::DEFAULT;
    for _ in 0..n.min(9){for _ in 0..5{let k=(rng(&mut s)%79) as usize;mutate(&mut s,&mut p,&mut c,k);}curr_table.push(c);}
    for i in 0..n {
        if rng(&mut s)%7==0 {curr_table.push(c);}
        for _ in 0..3{let k=(rng(&mut s)%79) as usize;mutate(&mut s,&mut p,&mut c,k);}
        p.cold=if rng(&mut s)%5==0{u32::MAX}else{rng(&mut s)%(curr_table.len() as u32+1)};
        let buf=match rng(&mut s)%10{0=>Some(c),1=>p.cold.checked_sub(1).and_then(|k|curr_table.get(k as usize)).copied(),2=>{let mut b=InhCold::DEFAULT;b.blur=-0.0;Some(b)},3=>Some(InhCold::DEFAULT),_=>None};
        let transfer=match rng(&mut s)%3{0=>None,1=>Some(Transfer::Pass),_=>Some(Transfer::Hard(arr(&mut s)))};
        current.capture(i,p,buf,&curr_table,transfer);curr_expected[i]=Some(direct(p,buf,&curr_table,transfer));captured+=1;
        if rng(&mut s)%9==0{current.forget(i);curr_expected[i]=None;}
        // Generations must reject even if the table has a matching numerical handle.
        assert!(current.resolve(i,generation+1,&curr_table).is_none());stale+=1;
    }
    checked+=compare(&current,generation,&curr_table,&curr_expected);
    if prev_gen!=0{checked+=compare(&previous,prev_gen,&prev_table,&prev_expected);for i in 0..prev_expected.len(){assert!(previous.resolve(i,generation,&curr_table).is_none());stale+=1;}}
    overrides+=current.overrides.len();complete=generation%17!=0;
 }
 // An override equal to default by PartialEq may contain distinct signed-zero bits.
 let mut z=InhCold::DEFAULT;z.blur=-0.0;assert!(z==InhCold::DEFAULT);assert!(!cold_eq(&z,&InhCold::DEFAULT));
 current.begin(9999,1);current.capture(0,Inh::default(),Some(z),&[],None);let w=current.resolve(0,9999,&[]).unwrap();assert!(w.default_cold);assert!(cold_eq(&w.cold,&z));
 println!("PASS: {checked} snapshot resolutions, {captured} captures, {overrides} override payloads, {stale} stale-generation rejections, {resets} rests, 6000 frames");
 let full=std::mem::size_of::<Option<Witness>>();let compact=std::mem::size_of::<Option<CompactWitness>>();let cold=std::mem::size_of::<InhCold>();
 println!("full_row={full} compact_row={compact} override_payload={cold}");
 for rate in [0,1,5,10,25,50,100]{let n=4096usize;let m=n*rate/100;println!("nodes={n} override_percent={rate} full_bytes={} compact_bytes={}",2*n*full,2*(n*compact+m*cold));}
}
