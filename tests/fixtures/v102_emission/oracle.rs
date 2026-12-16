use std::{hint::black_box,time::Instant};
use shift::ShiftRec;

fn next(s:&mut u64)->u64{*s^=*s<<13;*s^=*s>>7;*s^=*s<<17;*s}
fn f(s:&mut u64)->f32{(next(s)%16001)as f32/8.0-1000.0}
fn instance(s:&mut u64,kind:f32,rotate:bool,page:u16)->Instance {
    let mut q=Instance{rect:[f(s),f(s),f(s).abs()/8.0,f(s).abs()/8.0],radii:[0.0;4],fill:[0.0;4],border:[0.0;4],params:[0.0,kind,f(s).abs()/32.0,1.0],uv:[0.0;4],clip:[-1000.0,-1000.0,1000.0,1000.0],fade:[0;4]};
    if kind==KIND_GLYPH{q.params[0]=if rotate{f(s)/64.0}else{0.0};q.params[2]=page as f32;q.radii[0]=if next(s)%3==0{1.0}else{0.0};if next(s)%13==0{q.radii[3]=0.5;}}
    if kind==KIND_LAYER && rotate{q.border=[0.0,f(s)/64.0,f(s),f(s)];}
    if (kind==KIND_RECT||kind==KIND_SHADOW)&&next(s)%3==0{q.uv=[f(s),f(s),-f(s).abs(),f(s).abs()];}
    q
}
fn state(s:&mut u64)->ShiftRec{ShiftRec{bounds:[f(s),f(s),f(s),f(s)],cull:[f(s),f(s),f(s),f(s)],origin:[f(s),f(s),f(s),f(s)],flags:next(s)as u8,inh_base:next(s)}}
fn same(a:ShiftRec,b:ShiftRec){
    for (x,y) in a.bounds.into_iter().chain(a.cull).chain(a.origin).zip(b.bounds.into_iter().chain(b.cull).chain(b.origin)) {assert!(x.to_bits()==y.to_bits()||(x.is_nan()&&y.is_nan()),"float {x:?} vs {y:?}");}
    assert_eq!((a.flags,a.inh_base),(b.flags,b.inh_base));
}
fn compare<const SHIFT:bool>(q:&[Instance],prefix:&[(u16,u32)],from:usize,s:ShiftRec,ok:bool){
    let (mut a,mut b,mut c)=(s,s,s);let (mut p,mut r,mut t)=(prefix.to_vec(),prefix.to_vec(),prefix.to_vec());
    let expected=old::<SHIFT>(q,&mut p,from,&mut a,ok);
    assert_eq!(expected,collect_own_instances::<SHIFT>(q,&mut r,from,&mut b,ok));assert_eq!(p,r);same(a,b);
    assert_eq!(expected,collect_local::<SHIFT>(q,&mut t,from,&mut c,ok));assert_eq!(p,t);same(a,c);
    if !SHIFT{same(s,b);same(s,c);}
}
fn oracle(){
    let mut s=0x5ca2c8bc32aa1dc7;let mut total=0;let mut empty=0;let mut unusual=0;
    for i in 0..18000{
        let n=if i%17==0{0}else{(next(&mut s)%170)as usize};empty+=usize::from(n==0);
        let mut q=Vec::new();for j in 0..n{
            let kind=if i%3==0{KIND_GLYPH}else{(next(&mut s)%14)as f32};let page=if i%7==0{j as u16}else{(next(&mut s)%8)as u16};
            let mut item=instance(&mut s,kind,j%4==0,page);
            if i%23==0 && j%13==0 {item.params[1]=f32::from_bits(next(&mut s)as u32);item.rect[(j/13)%4]=f32::from_bits(next(&mut s)as u32);unusual+=1;}
            // Avoid overflowing u32 page sums in random invalid-data cases; keep the original arithmetic domain.
            q.push(item);
        }
        let prefix:Vec<_>=(0..i%11).map(|p|((p%4)as u16,p as u32*7)).collect();let from=if i%5==0{0}else{prefix.len()};let st=state(&mut s);let ok=i%2==0;
        compare::<true>(&q,&prefix,from,st,ok);compare::<false>(&q,&prefix,from,st,ok);total+=n;
    }
    // Raw unusual geometry and kind, without atlas arithmetic overflow. Covers NaN/Inf and signed zero.
    for &v in &[f32::NAN,f32::INFINITY,f32::NEG_INFINITY,0.0,-0.0,f32::MAX,-f32::MAX,f32::MIN_POSITIVE] {
        for kind in [KIND_RECT,KIND_GLYPH,KIND_LAYER,KIND_LAYER_END,KIND_EFFECT,f32::NAN,11.5,50.0] {
            let mut q=instance(&mut s,kind,false,1);q.rect=[v,v,v,v];q.params[0]=v;if kind==KIND_GLYPH {q.radii[3]=1.0;}
            compare::<true>(&[q],&[],0,state(&mut s),true);compare::<false>(&[q],&[],0,state(&mut s),true);unusual+=1;
        }
    }
    println!("oracle PASS: 18000 ranges, {total} instances, {empty} empty, {unusual} unusual instances; shift/no-shift, old/fused/local, existing atlas prefix, ordered pages and shift fields");
}
struct Fixture{instances:Vec<Instance>,ranges:Vec<(usize,usize,bool,bool)>,start:ShiftRec}
fn fixture(mode:usize)->Fixture{
    let mut s=0x17a305a5137289;let mut instances=Vec::new();let mut ranges=Vec::new();
    for i in 0..2048 {
        let lo=instances.len();let n=match mode{0=>if i%4==0{(i%4)+1}else if i%9==0{40}else{0},1=>16+i%96,2=>if i%3==0{0}else{1+i%48},_=>32};
        for j in 0..n {
            let kind=if mode==1||mode==3{KIND_GLYPH}else if j%5==0{(next(&mut s)%14)as f32}else{KIND_GLYPH};
            let page=match mode{1=>(i%8)as u16,3=>(j%32)as u16,_=>(next(&mut s)%4)as u16};
            instances.push(instance(&mut s,kind,j%29==0,page));
        }
        ranges.push((lo,instances.len(),i%11!=0,i%9!=0));
    }
    Fixture{instances,ranges,start:state(&mut s)}
}
#[inline(never)]
fn run(f:&Fixture,mode:u8,frames:usize)->(f64,u64,test_alloc::Stats){
    let mut pages=Vec::new();let mut hash=0u64;let start=Instant::now();
    let stats=test_alloc::measure(||{
        for _ in 0..frames {pages.clear();for &(lo,hi,with_shift,ok) in &f.ranges{
            let q=black_box(&f.instances[lo..hi]);let from=pages.len();let mut st=f.start;
            let out=match (mode,with_shift){(0,true)=>old::<true>(q,&mut pages,from,&mut st,ok),(0,false)=>old::<false>(q,&mut pages,from,&mut st,ok),(1,true)=>collect_own_instances::<true>(q,&mut pages,from,&mut st,ok),(1,false)=>collect_own_instances::<false>(q,&mut pages,from,&mut st,ok),(2,true)=>collect_local::<true>(q,&mut pages,from,&mut st,ok),(2,false)=>collect_local::<false>(q,&mut pages,from,&mut st,ok),_=>unreachable!()};
            hash=hash.wrapping_add(st.bounds[0].to_bits()as u64^st.flags as u64^u64::from(out)^pages.len()as u64);black_box(&st);black_box(&pages[from..]);
        }for &(p,t) in &pages{hash=hash.wrapping_add((p as u64)<<32|t as u64);}black_box(&pages);}
    });
    (start.elapsed().as_secs_f64()*1000.0,hash,stats)
}
fn bench(){
    for (mode,name) in ["sparse-small","glyph-runs","mixed","many-pages"].into_iter().enumerate(){
        let f=fixture(mode);let frames=120;let mut expected=None;
        for arm in [0,1,1,0,0,2,2,0] {let (ms,hash,stats)=run(&f,arm,frames);if let Some(e)=expected{assert_eq!(hash,e);}else{expected=Some(hash);}println!("{name} rows={} frames={frames} arm={arm} ms={ms:.6} checksum={hash} alloc={stats:?}",f.instances.len());}
    }
}
fn main(){if std::env::args().nth(1).as_deref()==Some("bench"){bench()}else{oracle()}}
