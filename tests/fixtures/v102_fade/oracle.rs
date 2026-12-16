use std::{hint::black_box,time::Instant};
fn next(s:&mut u64)->u64{*s^=*s<<13;*s^=*s>>7;*s^=*s<<17;*s}
fn raw(s:&mut u64)->f32{f32::from_bits(next(s)as u32)}
fn coord(s:&mut u64)->f32{(next(s)%16001)as f32/8.0-1000.0}
fn instance(clip:[f32;4])->Instance{Instance{rect:[0.0;4],radii:[0.0;4],fill:[0.0;4],border:[0.0;4],params:[0.0;4],uv:[0.0;4],clip,fade:[u32::MAX;4]}}
fn old_apply(instances:&mut[Instance],width:[f32;4],origin:[f32;4],clip:[f32;4]){
    let packed_fade=old_pack_fade(width,origin,clip);
    for i in instances { i.fade=if i.clip==clip{packed_fade}else{old_pack_fade(width,origin,i.clip)}; }
}
fn oracle(){
    let mut s=0x5ca2c8bc32aa1dc7;let mut single=0;let mut total=0;
    for i in 0..1_000_000 {
        let width=std::array::from_fn(|j|match i%7 {0=>if next(&mut s)%2==0{0.0}else{-0.0},1=>if j==i%4{coord(&mut s)}else{0.0},2=>STOP_FADE_BIAS+(next(&mut s)%65504)as f32,3=>coord(&mut s),_=>raw(&mut s)});
        let origin=std::array::from_fn(|_|if i%3==0{raw(&mut s)}else{coord(&mut s)});let clip=if i%5==0{origin}else{std::array::from_fn(|_|if i%3==0{raw(&mut s)}else{coord(&mut s)})};
        let expected=old_pack_fade(width,origin,clip);assert_eq!(pack_fade(width,origin,clip),expected,"width {width:?} origin {origin:?} clip {clip:?}");
        assert_eq!(pack_fade_unshifted(width),old_pack_fade(width,clip,clip));single+=2;
        if i%32==0 {let mut a=(0..i%37).map(|j|instance(if j%3==0{clip}else{std::array::from_fn(|_|raw(&mut s))})).collect::<Vec<_>>();let mut b=a.clone();old_apply(&mut a,width,origin,clip);apply_instance_fade(&mut b,width,origin,clip);for (a,b) in a.iter().zip(&b){assert_eq!(a.fade,b.fade);assert_eq!(a.clip.map(f32::to_bits),b.clip.map(f32::to_bits));}total+=a.len();}
    }
    let edge=[0.0,-0.0,f32::INFINITY,f32::NEG_INFINITY,f32::NAN,f32::from_bits(0xffc0_0001),65504.0,-65504.0,STOP_FADE_BIAS,f32::from_bits(STOP_FADE_BIAS.to_bits()+1),f32::from_bits(1),f32::from_bits(0x80000001)];
    for &a in &edge{for &b in &edge{for &c in &edge{for &d in &edge{let w=[a,b,c,d];let origin=[b,a,d,c];let clip=[d,c,b,a];assert_eq!(pack_fade(w,origin,clip),old_pack_fade(w,origin,clip));assert_eq!(pack_fade_unshifted(w),old_pack_fade(w,clip,clip));single+=2;}}}}
    println!("oracle PASS: {single} exact 128-bit fade encodings, {total} batch instances; raw IEEE-754, signed zeros, infinities, NaNs, stop tags, mixed clips and empty batches");
}
struct Node { width:[f32;4],origin:[f32;4],clip:[f32;4],instances:Vec<Instance> }
fn fixture(mode:usize)->Vec<Node>{let mut s=0x5ca2c8bc32aa1dc7;(0..2048).map(|i|{
    let width=match mode{0=>[0.0;4],1=>[0.0,0.0,0.0,24.0],2=>[8.0,24.0,-12.0,STOP_FADE_BIAS+32.0],3=>if i%10==0{[0.0,16.0,0.0,0.0]}else{[0.0;4]},_=>[0.0;4]};
    let clip=[0.0,0.0,600.0,900.0];let origin=[-10.0,-20.0,610.0,910.0];let n=if mode==4{0}else if mode==3&&i%3!=0{0}else if mode==3{1+i%32}else{32};
    let instances=(0..n).map(|j|instance(if j%2==0{clip}else{[0.0,coord(&mut s),600.0,900.0]})).collect();Node{width,origin,clip,instances}
}).collect()}
#[inline(never)]
fn run(nodes:&mut[Node],mode:u8,frames:usize)->(f64,u64){let start=Instant::now();let mut check=0u64;for _ in 0..frames {for n in nodes.iter_mut(){let w=black_box(n.width);let o=black_box(n.origin);let c=black_box(n.clip);if mode==0{old_apply(&mut n.instances,w,o,c)}else{apply_instance_fade(&mut n.instances,w,o,c)};black_box(&n.instances);if let Some(i)=n.instances.last(){check=check.wrapping_add(i.fade.iter().map(|&x|x as u64).sum());}}} (start.elapsed().as_secs_f64()*1000.0,check)}
#[inline(never)]
fn singles(nodes:&[Node],mode:u8,frames:usize,unshifted:bool)->(f64,u64){let start=Instant::now();let mut check=0u64;for _ in 0..frames{for n in nodes{let w=black_box(n.width);let c=black_box(n.clip);let o=if unshifted{c}else{black_box(n.origin)};let v=if mode==0{old_pack_fade(w,o,c)}else if unshifted{pack_fade_unshifted(w)}else{pack_fade(w,o,c)};check=check.wrapping_add(v.iter().map(|&x|x as u64).sum());black_box(v);}}(start.elapsed().as_secs_f64()*1000.0,check)}
fn bench(){for (mode,name) in ["zero","one-edge","four-edges","sparse-mixed","empty"].into_iter().enumerate(){let mut f=fixture(mode);let frames=180;let mut expected=None;for arm in [0,1,1,0]{let(ms,h)=run(&mut f,arm,frames);if let Some(e)=expected{assert_eq!(h,e)}else{expected=Some(h)};println!("batch {name} rows={} frames={frames} arm={arm} ms={ms:.6} checksum={h}",f.iter().map(|n|n.instances.len()).sum::<usize>());}if mode==4{continue}for unshifted in [false,true]{let mut expected=None;for arm in [0,1,1,0]{let(ms,h)=singles(&f,arm,1000,unshifted);if let Some(e)=expected{assert_eq!(h,e)}else{expected=Some(h)};println!("single {name} unshifted={unshifted} arm={arm} ms={ms:.6} checksum={h}");}}}}
fn main(){if std::env::args().nth(1).as_deref()==Some("bench"){bench()}else{oracle()}}
