fn main(){
 let mut accepted=0usize; let mut rejected=0usize; let mut seed=123456789u64;
 let mut rnd=||{seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1); (seed>>11) as f64/(1u64<<53) as f64};
 for i in 0..20000 {
   let n=3+i%126;
   let scale=10f64.powf(-4.0+5.0*rnd()); let sx=0.1+2.0*rnd(); let sy=0.1+2.0*rnd();
   let angle=rnd()*6.283185307179586; let (sin,cos)=angle.sin_cos(); let tx=(rnd()-0.5)*if i%3==0{10.0}else{18000.0};let ty=(rnd()-0.5)*if i%3==0{10.0}else{18000.0};
   let p=(0..n).map(|j|{let a=(if i%2==0{1.0}else{-1.0})*(j as f64+(rnd()-0.5)*0.3)*std::f64::consts::TAU/n as f64;let (y,x)=a.sin_cos(); let (x,y)=(x*scale*sx,y*scale*sy);[(x*cos-y*sin+tx) as f32,(x*sin+y*cos+ty) as f32]}).collect::<Vec<_>>();
   if let Some(t)=certified_fan(&p){assert_eq!(t,triangulate(&p),"case {i}");accepted+=1;}else{rejected+=1;}
 }
 for n in 4..=128 {for jump in 2..n-1 {let p=(0..n).map(|i|{let a=(i*jump%n) as f32*std::f32::consts::TAU/n as f32;[a.cos()*100.,a.sin()*100.]}).collect::<Vec<_>>(); if let Some(t)=certified_fan(&p){assert_eq!(t,triangulate(&p));accepted+=1;}else{rejected+=1;}}}
 // Independent arbitrary point orders, nearly collinear rings and duplicate vertices.
 for i in 0..10000 {
   let n=4+i%125;
   let p=(0..n).map(|j|{
     let x=(rnd()-0.5)*20000.0;
     let y=if i%3==0{x*1e-5+(rnd()-0.5)*1e-5}else{(rnd()-0.5)*20000.0};
     if i%7==0&&j%3==0{[0.,0.]}else{[x as f32,y as f32]}
   }).collect::<Vec<_>>();
   if let Some(t)=certified_fan(&p){assert_eq!(t,triangulate(&p),"arbitrary {i}");accepted+=1;}else{rejected+=1;}
 }
 assert!(certified_fan(&[[0.,0.],[1.,0.]]).is_none());
 assert!(certified_fan(&[[0.,0.];129]).is_none());
 println!("oracle accepted={accepted} rejected={rejected}");
 let cases=(0..64).map(|i|(0..48).map(|j|{let a=j as f32*std::f32::consts::TAU/48.;[a.cos()*5.+(i%16)as f32*16.,a.sin()*5.+(i/16)as f32*55.]}).collect::<Vec<_>>()).collect::<Vec<_>>();
 for mode in ["native","certified","native","certified","native","certified"] {let now=std::time::Instant::now();let mut count=0;for _ in 0..200{for p in &cases{if mode=="native"{count+=std::hint::black_box(triangulate(std::hint::black_box(p))).len();}else{count+=std::hint::black_box(certified_fan(std::hint::black_box(p)).expect("accepted")).len();}}}println!("{mode} n=12800 triangles={count} ms={:.3}",now.elapsed().as_secs_f64()*1000.);}
 for mode in ["native","certified"] {let stats=test_alloc::measure(||{for _ in 0..200{for p in &cases{if mode=="native"{std::hint::black_box(triangulate(std::hint::black_box(p)));}else{std::hint::black_box(certified_fan(std::hint::black_box(p)).unwrap());}}}});println!("alloc {mode}: {stats:?}");}
}
