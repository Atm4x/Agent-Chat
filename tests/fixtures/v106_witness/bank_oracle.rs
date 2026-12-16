fn same(a:Witness,b:Witness)->bool{
 same_nonclip_witness(&a,&b)&&eq(a.hot.clip,b.hot.clip)&&eq(a.hot.paint_clip,b.hot.paint_clip)&&eq([a.hot.dx,a.hot.dy,a.hot.rigid[0],a.hot.rigid[1]],[b.hot.dx,b.hot.dy,b.hot.rigid[0],b.hot.rigid[1]])
 && match(a.transfer,b.transfer){(None,None)|(Some(Transfer::Pass),Some(Transfer::Pass))=>true,(Some(Transfer::Hard(x)),Some(Transfer::Hard(y)))=>eq(x,y),_=>false}
}
fn direct(p:Inh,buf:Option<InhCold>,table:&[InhCold],transfer:Option<Transfer>)->Witness{
 let(cold,default_cold)=match buf{Some(c)=>(c,c==InhCold::DEFAULT),None=>match p.cold.checked_sub(1).and_then(|k|table.get(k as usize)){Some(c)=>(*c,false),None=>(InhCold::DEFAULT,true)}};
 Witness{hot:p,cold,default_cold,transfer}
}
fn compare(bank:&Bank,table:&[InhCold],expected:&[Option<Witness>])->usize {
 assert_eq!(bank.rows.len(),expected.len());
 for (i,w) in expected.iter().enumerate(){match(bank.resolve(i,table),w){(Some(a),Some(b))=>assert!(same(a,*b),"row {i}"),(None,None)=>{},_=>panic!("presence mismatch")}}
 expected.len()
}
fn main(){
 let mut s=0x9bef54d7a01bc29fu64;let mut current=Bank::default();let mut previous=Bank::default();let mut curr_table=Vec::new();let mut prev_table=Vec::new();
 let mut curr_expected=Vec::new();let mut prev_expected=Vec::new();let mut complete=false;let(mut checked,mut captured,mut overrides,mut resets)=(0usize,0usize,0usize,0usize);
 for generation in 1..=6000 {
    if generation%137==0 {current=Bank::default();previous=Bank::default();curr_table.clear();prev_table.clear();curr_expected.clear();prev_expected.clear();complete=false;resets+=1;}
    std::mem::swap(&mut curr_table,&mut prev_table);
    if complete {std::mem::swap(&mut current,&mut previous);std::mem::swap(&mut curr_expected,&mut prev_expected);}
    else{previous.clear();prev_expected.clear();}
    let n=(rng(&mut s)%300) as usize;
    current.reset(n);curr_table.clear();curr_expected.clear();curr_expected.resize(n,None);
    let mut p=Inh::default();let mut c=InhCold::DEFAULT;
    for _ in 0..n.min(9){for _ in 0..5{let k=(rng(&mut s)%79) as usize;mutate(&mut s,&mut p,&mut c,k);}curr_table.push(c);}
    for i in 0..n {
        if rng(&mut s)%7==0 {curr_table.push(c);}
        for _ in 0..3{let k=(rng(&mut s)%79) as usize;mutate(&mut s,&mut p,&mut c,k);}
        p.cold=if rng(&mut s)%5==0{u32::MAX}else{rng(&mut s)%(curr_table.len() as u32+1)};
        let buf=match rng(&mut s)%10{0=>Some(c),1=>p.cold.checked_sub(1).and_then(|k|curr_table.get(k as usize)).copied(),2=>{let mut b=InhCold::DEFAULT;b.blur=-0.0;Some(b)},3=>Some(InhCold::DEFAULT),_=>None};
        let transfer=match rng(&mut s)%3{0=>None,1=>Some(Transfer::Pass),_=>Some(Transfer::Hard(arr(&mut s)))};
        let w=direct(p,buf,&curr_table,transfer);current.put(i,w,&curr_table,false);curr_expected[i]=Some(w);captured+=1;
        if rng(&mut s)%9==0{current.rows[i]=None;curr_expected[i]=None;}
    }
    checked+=compare(&current,&curr_table,&curr_expected)+compare(&previous,&prev_table,&prev_expected);
    overrides+=current.overrides.len();complete=generation%17!=0;
 }
 let mut z=InhCold::DEFAULT;z.blur=-0.0;assert!(z==InhCold::DEFAULT);assert!(!cold_eq(&z,&InhCold::DEFAULT));
 current.reset(2);let mut p=Inh::default();p.cold=1;
 current.put(0,direct(p,Some(z),&[InhCold::DEFAULT],None),&[InhCold::DEFAULT],true);
 let w=current.resolve(0,&[]).unwrap();assert!(w.default_cold&&cold_eq(&w.cold,&z));assert!(current.rows[0].unwrap().carried);
 current.put(1,direct(p,None,&[z],None),&[z],false);assert!(current.resolve(1,&[]).is_none());assert!(!current.rows[1].unwrap().carried);
 current.clear();assert!(current.resolve(0,&[z]).is_none());
 println!("PASS: {checked} snapshot resolutions, {captured} captures, {overrides} override payloads, {resets} rests, 6000 frames; table truncation and signed-zero override PASS");
 println!("full_row={} compact_row={} override_payload={}",std::mem::size_of::<Option<Witness>>(),std::mem::size_of::<Option<PackedWitness>>(),std::mem::size_of::<InhCold>());
}
