type Rect=[f32;4];
#[derive(Clone,Copy)] struct Node { parent:Option<usize>, screen:Rect, margin:f32, local:Option<Rect> }
#[derive(Clone,Copy)] struct Boundary { hit:Rect, paint:Rect }
fn bits(a:Rect)->[u32;4] {a.map(f32::to_bits)}
fn full(parent:Boundary, local:Option<Rect>)->Boundary {
    let hit=intersect(parent.hit,parent.paint);
    let paint=local.map_or(parent.paint,|r|intersect(r,parent.paint));
    Boundary{hit:intersect(hit,paint),paint}
}
fn projected(parent:Boundary,local:Option<Rect>)->Boundary {
    // Keep original operation order, including both intersections. Local rect is uncut.
    let paint=local.map_or(parent.paint,|r|intersect(r,parent.paint));
    let hit=intersect(intersect(parent.hit,parent.paint),paint);
    Boundary{hit,paint}
}
fn moved(r:Rect,dx:f32,dy:f32)->Rect{[r[0]+dx,r[1]+dy,r[2]+dx,r[3]+dy]}
fn rng(s:&mut u64)->u32{*s^=*s<<13;*s^=*s>>7;*s^=*s<<17;*s as u32}
fn val(s:&mut u64)->f32{(rng(s)%8192) as f32/16.0-256.0}
fn rect(s:&mut u64)->Rect{let x=val(s);let y=val(s);[x,y,x+(rng(s)%1024)as f32/16.0,y+(rng(s)%1024)as f32/16.0]}
fn clip(s:&mut u64)->Rect{if rng(s)%7==0{let a=rect(s);[a[2],a[1],a[0],a[3]]}else{rect(s)}}
fn union(a:Rect,b:Rect)->Rect{[a[0].min(b[0]),a[1].min(b[1]),a[2].max(b[2]),a[3].max(b[3])]}
fn main(){
    // Clipped snapshots cannot reconstruct a local bound that was previously occluded.
    let old=[0.,0.,1.,1.];let new=[0.,0.,4.,4.];let a=[0.,0.,2.,2.];let b=[0.,0.,3.,3.];
    assert_eq!(intersect(a,old),intersect(b,old));assert_ne!(intersect(a,new),intersect(b,new));
    let mut s=0x9beae82c13318523u64;let mut nodes=0u64;let mut certified=0u64;let mut rejected=0u64;let mut signed_zero=0;
    for _ in 0..16000 {
        let n=1+(rng(&mut s)%96)as usize;let dx=val(&mut s);let dy=val(&mut s);let vp=rect(&mut s);
        let root=Boundary{hit:clip(&mut s),paint:clip(&mut s)};
        let mut tree=Vec::new();let mut cull=[f32::INFINITY,f32::INFINITY,f32::NEG_INFINITY,f32::NEG_INFINITY];
        for i in 0..n {
            let screen=rect(&mut s);let margin=(rng(&mut s)%64)as f32/16.+2.;let local=(rng(&mut s)%3==0).then(||clip(&mut s));
            cull=union(cull,[screen[0]-margin,screen[1]-margin,screen[2]+margin,screen[3]+margin]);
            tree.push(Node{parent:if i==0{None}else{Some(rng(&mut s)as usize%i)},screen,margin,local});
        }
        let proof=disjoint(cull,root.paint,vp,dx,dy);
        if proof{certified+=1}else{rejected+=1}
        let(mut ref_out,mut proj_out)=(Vec::new(),Vec::new());
        for node in tree {
            let p=node.parent.map_or(root,|i|ref_out[i]);let q=node.parent.map_or(root,|i|proj_out[i]);
            let screen=moved(node.screen,dx,dy);let loc=node.local.map(|r|moved(r,dx,dy));
            if proof { assert!(!visible(screen,p.paint,vp,node.margin),"false disjoint certificate"); }
            let a=full(p,loc);let b=projected(q,loc);assert_eq!(bits(a.hit),bits(b.hit));assert_eq!(bits(a.paint),bits(b.paint));
            ref_out.push(a);proj_out.push(b);nodes+=1;
        }
    }
    // Preserve exact source operand order for all signs of zero; NaNs/nonfinite geometry excluded by future admission.
    for mask in 0..4096 {
        let z=|k:usize| if mask&(1<<k)!=0{-0.0}else{0.0};
        let p=Boundary{hit:std::array::from_fn(|i|z(i)),paint:std::array::from_fn(|i|z(i+4))};
        let local=Some(std::array::from_fn(|i|z(i+8)));let a=full(p,local);let b=projected(p,local);
        assert_eq!(bits(a.hit),bits(b.hit));assert_eq!(bits(a.paint),bits(b.paint));signed_zero+=1;
    }
    println!("PASS: {nodes} restricted clip projections; {certified} disjoint subtree certificates, {rejected} non-admitted; {signed_zero} signed-zero cases; occluded local rect ambiguity counterexample PASS");
}
