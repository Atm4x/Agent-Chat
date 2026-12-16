#[derive(Clone,Debug,PartialEq)]
struct Instance { rect:[f32;4], radii:[f32;4], fill:[f32;4], border:[f32;4], params:[f32;4], uv:[f32;4], clip:[f32;4], fade:[f32;4] }
const KIND_TRIANGLE:f32=1.;
mod render { pub fn pack_fade(fade:[f32;4],_: [f32;4],_: [f32;4])->[f32;4]{fade} }
fn main(){
    use std::cell::Cell;
    let mut cases=0;
    let mut total_old=0;
    let mut total_new=0;
    for n in 3..=140 {
        let verts=(0..n).map(|i|{let a=i as f32*std::f32::consts::TAU/n as f32;[a.cos()*25.,a.sin()*17.]}).collect::<Vec<_>>();
        let boundary=|i:usize,j:usize|(i+1)%n==j||(j+1)%n==i;
        let tri=|a,b,c|([a,b,c],boundary(a,b) as u32|((boundary(b,c) as u32)<<1)|((boundary(c,a) as u32)<<2));
        let mut tris=(0..n-3).map(|i|tri(n-1,i,i+1)).collect::<Vec<_>>();tris.push(tri(n-3,n-2,n-1));
        for scale in [0.25,1.,1.5,2.,4.] {for angle in [0.0f32,0.12,1.1] {
            let (sin,cos)=angle.sin_cos();let count=Cell::new(0);
            let at=|p:[f32;2]|{count.set(count.get()+1);let x=quantize_px(p[0]*scale)+80.;let y=quantize_px(p[1]*scale)+60.;[x*cos-y*sin,y*cos+x*sin]};
            let fill=|i:usize|[i as f32/255.,0.4,0.1,0.7];let clip=[0.,0.,250.,180.];let fade=[1.,2.,3.,4.];
            let mut old=Vec::new();let mut new=Vec::new();
            push_triangles(&mut old,&verts,&tris,at,fill,clip,fade);let before=count.replace(0);
            push_indexed_triangles(&mut new,&verts,&tris,at,fill,clip,fade);let after=count.get();
            assert_eq!(old,new);for (a,b) in old.iter().zip(&new){for (x,y) in [(&a.rect,&b.rect),(&a.radii,&b.radii),(&a.fill,&b.fill),(&a.border,&b.border),(&a.params,&b.params),(&a.uv,&b.uv),(&a.clip,&b.clip),(&a.fade,&b.fade)]{assert_eq!(x.map(f32::to_bits),y.map(f32::to_bits));}}assert_eq!(before,3*(n-2));assert_eq!(after,if n<=128&&3*(n-2)>n{n}else{3*(n-2)});
            if n==48&&angle==0.0&&scale==1.0{println!("48 vertices: old projections={before}; new projections={after}");}
            total_old+=before;total_new+=after;cases+=1;
        }}
    }
    println!("emitter oracle cases={cases} projected old={total_old} new={total_new}");
}
