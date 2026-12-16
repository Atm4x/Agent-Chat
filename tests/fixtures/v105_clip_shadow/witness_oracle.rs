fn main(){
 let mut s=0x516e02e33811fe92u64; let mut comparisons=0;
 let mut p=Inh::default(); let mut c=InhCold::DEFAULT;
 for _ in 0..4096 {
    for _ in 0..12{let k=(rng(&mut s)%79) as usize;mutate(&mut s,&mut p,&mut c,k);}
    for k in 0..79 {
        let mut q=p;let mut e=c;mutate(&mut s,&mut q,&mut e,k);
        let a=Witness{hot:p,cold:c,default_cold:false,transfer:None};
        let b=Witness{hot:q,cold:e,default_cold:false,transfer:None};
        // Only clip/paint_clip, rigid translation and cold table handles are deliberately excluded.
        let equal=matches!(k,5..=12|69..=73);
        assert_eq!(same_nonclip_witness(&a,&b),equal,"mutated field {k}");
        assert_eq!(same_nonclip_witness(&b,&a),equal);
        assert!(same_nonclip_witness(&a,&a)); // even NaN payloads are exact
        let b=Witness{default_cold:true,..b};assert!(!same_nonclip_witness(&a,&b));
        comparisons+=4;
    }
    let x=arr::<20>(&mut s);let mut a=c;a.snap_parent=Some(pixel_snap::fixture(x));
    for k in 0..20 {let mut y=x;y[k]=f32::from_bits(y[k].to_bits()^1);let mut b=a;b.snap_parent=Some(pixel_snap::fixture(y));assert!(!cold_eq(&a,&b));comparisons+=1;}
    let mut a=c;a.rounded=Some((arr(&mut s),arr(&mut s)));a.outer=Some([arr(&mut s),arr(&mut s),arr(&mut s)]);a.press_to=Some(Color{r:fv(&mut s),g:fv(&mut s),b:fv(&mut s),a:fv(&mut s)});a.growth_bottom=Some(fv(&mut s));
    for k in 0..25 {
        let mut b=a;
        let f=match k {
            0..=3=>&mut b.rounded.as_mut().unwrap().0[k],4..=7=>&mut b.rounded.as_mut().unwrap().1[k-4],
            8..=19=>&mut b.outer.as_mut().unwrap()[(k-8)/4][(k-8)%4],
            20=>&mut b.press_to.as_mut().unwrap().r,21=>&mut b.press_to.as_mut().unwrap().g,
            22=>&mut b.press_to.as_mut().unwrap().b,23=>&mut b.press_to.as_mut().unwrap().a,_=>b.growth_bottom.as_mut().unwrap()
        };
        *f=f32::from_bits(f.to_bits()^1);assert!(!cold_eq(&a,&b),"option payload {k}");comparisons+=1;
    }
 }
 for (x,y) in [(0.0,-0.0),(f32::from_bits(0x7fc00000),f32::from_bits(0x7fc00001)),(f32::INFINITY,f32::NEG_INFINITY)] {
    let mut a=InhCold::DEFAULT;let mut b=a;a.growth_bottom=Some(x);b.growth_bottom=Some(y);assert!(!cold_eq(&a,&b));assert!(cold_eq(&a,&a));comparisons+=2;
 }
 println!("PASS: {comparisons} exact witness checks, all 79 mutation cases, 20 snap-parent words, 25 optional payload words; no hash equality used");
 println!("Witness bytes={} hot={} cold={}",std::mem::size_of::<Option<Witness>>(),std::mem::size_of::<Inh>(),std::mem::size_of::<InhCold>());
}
