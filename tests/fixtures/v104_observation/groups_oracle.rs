fn rng(s:&mut u64)->u32{*s^=*s<<13;*s^=*s>>7;*s^=*s<<17;*s as u32}
fn fv(s:&mut u64)->f32 { f32::from_bits(rng(s)) }
fn arr<const N:usize>(s:&mut u64)->[f32;N]{core::array::from_fn(|_|fv(s))}
fn mutate(s:&mut u64,p:&mut Inh,c:&mut InhCold,k:usize)->u16 {
    macro_rules! field {($f:expr,$g:expr)=>{{let old=$f.to_bits();$f=f32::from_bits(old^1);$g}}}
    match k {
        0=>field!(p.opacity,1),1=>field!(p.paint_opacity,1),2=>field!(p.hit_opacity,1),3=>field!(p.scale,1),4=>field!(p.group,1),
        5..=8=>field!(p.clip[k-5],2),9..=12=>field!(p.paint_clip[k-9],4),13=>{p.mark^=1;8},14=>{p.turn^=1;8},15=>{p.flags^=1;8},16=>{p.scale_motion=if p.scale_motion==ScaleMotion::Still{ScaleMotion::Live}else{ScaleMotion::Still};8},
        17=>field!(c.first_fade,32),18=>field!(c.blur,32),19=>field!(c.brightness,32),20=>field!(c.pressed,32),21=>field!(c.scale_target,32),22=>{c.group_hidden=!c.group_hidden;32},23=>{c.press_to=if c.press_to.is_some(){None}else{Some(Color{r:fv(s),g:fv(s),b:fv(s),a:fv(s)})};32},
        24..=27=>field!(c.fade[k-24],64),28..=31=>field!(c.fade_origin[k-28],64),32..=35=>field!(c.paint_fade[k-32],64),36..=39=>field!(c.paint_fade_origin[k-36],64),
        40..=41=>field!(c.anchor[k-40],128),42..=43=>field!(c.anchor_to[k-42],128),44..=45=>field!(c.cover[k-44],128),46..=47=>field!(c.press_off_by[k-46],128),48=>field!(c.still.0,128),49..=50=>field!(c.still.1[k-49],128),51..=52=>field!(c.still.2[k-51],128),53=>field!(c.held.0,128),54..=55=>field!(c.held.1[k-54],128),56..=57=>field!(c.held.2[k-56],128),
        58=>{c.rounded=if c.rounded.is_some(){None}else{Some((arr(s),arr(s)))};256},59=>{c.outer=if c.outer.is_some(){None}else{Some([arr(s),arr(s),arr(s)])};256},
        60..=61=>field!(c.snap_steady[k-60],512),62..=63=>field!(c.snap_contain[k-62],512),64..=65=>field!(c.snap_offset[k-64],512),66=>field!(c.snap_phase,512),67=>{c.snap_layer^=1;512},68=>{c.snap_parent=if c.snap_parent.is_some(){None}else{Some(pixel_snap::fixture(arr(s)))};1024},
        69=>field!(p.dx,0),70=>field!(p.dy,0),71..=72=>field!(p.rigid[k-71],0),73=>{p.cold^=1;0},74..=77=>field!(c.group_rect[k-74],0),78=>{c.growth_bottom=if c.growth_bottom.is_some(){None}else{Some(fv(s))};0},_=>unreachable!()
    }
}
fn main(){
 let mut s=0x516e02e33811fe92u64;let mut tests=0;
 let mut p=Inh::default();let mut c=InhCold::DEFAULT;
 for _ in 0..2048 {
    // Randomise a subset of real hot/cold fields, including arbitrary float bits.
    for _ in 0..12{let k=(rng(&mut s)%79) as usize;mutate(&mut s,&mut p,&mut c,k);}
    for k in 0..79 {
        let mut q=p;let mut e=c;let group=mutate(&mut s,&mut q,&mut e,k);
        for (d,f) in [(false,false),(true,true),(false,true),(true,false)] {
            let old=inh_keys(&p,&c,d);let new=inh_keys(&q,&e,f);
            let mask=base_difference(&p,&c,d,&q,&e,f);
            assert_eq!(mask==0,old==new,"field={k} d={d} f={f} mask={mask}");
            if d==f {assert_eq!(mask,if d&&group>=32{0}else{group},"field={k}");}
            else {assert!(mask&16!=0);}
            tests+=1;
        }
    }
    // Every one of Parent's 20 bit fields, including signed zero and NaN.
    let x=arr::<20>(&mut s);let mut a=c; a.snap_parent=Some(pixel_snap::fixture(x));
    for k in 0..20 {let mut y=x;y[k]=f32::from_bits(y[k].to_bits()^1);let mut b=a;b.snap_parent=Some(pixel_snap::fixture(y));assert_eq!(base_difference(&p,&a,false,&p,&b,false),1024);assert_ne!(inh_keys(&p,&a,false),inh_keys(&p,&b,false));tests+=1;}
 }
 println!("PASS: {tests} exact base-transcript comparisons (79 field mutations, 4 cold modes, all 20 snap-parent words); no hash equality used");
}
