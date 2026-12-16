use rune::{Color,Cx,El,Env,Pick,Runtime,ScrollSpec,TextStyle,col,row,el,text};
#[derive(Default)] struct S { pressed: Vec<usize> }
fn view(_: &S,_:&mut Cx<S>)->El {
    let mut groups=col().key("groups").gap(8.0).w_full().selection_group(true);
    for g in 0..12 {
        let mut rows=col().w_full().gap(2.0);
        for r in 0..18 {
            let i=g*18+r;
            rows=rows.child(row().key(format!("row-{i}")).w_full().h(28.0).clip_soft(0.0)
                .child(text(format!("Message {i:03}")).key(format!("text-{i}")).w(130.0).font(TextStyle::new(14.0,400.0)).selectable(true))
                .child(el().key(format!("button-{i}")).size(48.0,24.0).fill(Color::WHITE).hit().role("button").on_press(move|s:&mut S|s.pressed.push(i))));
        }
        groups=groups.child(col().key(format!("inner-{g}")).size(260.0,132.0).scroll(ScrollSpec{stick_bottom:false}).child(rows));
    }
    col().key("outer").size(280.0,210.0).scroll(ScrollSpec{stick_bottom:false}).child(groups)
}
fn step(rt:&mut Runtime<S>,n:usize){for _ in 0..n{rt.frame(1.0/60.0);}}
fn sample(rt:&Runtime<S>,tag:&str){
    println!("sample {tag} pressed={:?} selected={:?}",rt.state.pressed,rt.selected_text());
    for e in rt.elements(){println!("{:?} {:?} {:?} {:?} {:?} {:?} {} {} {} {}",e.path,e.key,e.rect.map(f32::to_bits),e.target.map(f32::to_bits),e.visible.map(f32::to_bits),e.scrolled.map(f32::to_bits),e.focused,e.inert,e.exiting,e.clips);}
    for y in [12.0,40.0,80.0,120.0,160.0,200.0]{for x in [20.0,150.0,240.0]{let p=rt.element_at_with(x,y,Pick::new().interactive(true));println!("pick {x} {y} {:?}",p.as_ref().and_then(|p|p.key()));}}
}
fn main(){
 for scale in [1.0,1.25,2.0]{
    let mut rt=Runtime::new(S::default(),view,(300.0,230.0),Env::new(true,scale));rt.frame(0.0);step(&mut rt,60);
    let initial=rt.elements().into_iter().find(|e|e.key.as_deref()==Some("button-198")).unwrap().rect;
    sample(&rt,&format!("{scale}-initial"));
    for (j,offset) in [63.0,184.0,518.0,1032.0,1390.0,744.0,0.0].into_iter().enumerate(){
        rt.update(|_,tx|tx.scroll_to_instant("outer",0.0,offset));step(&mut rt,12);sample(&rt,&format!("{scale}-outer-{j}"));
    }
    let after=rt.elements().into_iter().find(|e|e.key.as_deref()==Some("button-198")).unwrap().rect;
    assert!((initial[1]-after[1]).abs()<1.0,"outer returned {initial:?} {after:?}");
    for (j,offset) in [50.0,156.0,300.0,0.0].into_iter().enumerate(){
        rt.update(|_,tx|tx.scroll_to_instant("inner-0",0.0,offset));step(&mut rt,12);sample(&rt,&format!("{scale}-inner-{j}"));
    }
    if std::env::var_os("AC105_PUBLIC_WHEEL").is_some_and(|v|v=="1") {
        let before=rt.elements().into_iter().find(|e|e.key.as_deref()==Some("button-198")).unwrap().rect;
        for _ in 0..8 { rt.wheel(270.0,100.0,-48.0); step(&mut rt,8); }
        sample(&rt,&format!("{scale}-outer-wheel"));
        let moved=rt.elements().into_iter().find(|e|e.key.as_deref()==Some("button-198")).unwrap().rect;
        assert!((moved[1]-before[1]).abs()>32.0,"outer wheel did not move: {before:?} {moved:?}");
        rt.update(|_,tx|tx.scroll_to_instant("outer",0.0,0.0));step(&mut rt,24);
        for _ in 0..5 { rt.wheel(150.0,80.0,-32.0); step(&mut rt,8); }
        sample(&rt,&format!("{scale}-inner-wheel"));
        rt.update(|_,tx|{tx.scroll_to_instant("outer",0.0,0.0);tx.scroll_to_instant("inner-0",0.0,0.0);});step(&mut rt,24);
        sample(&rt,&format!("{scale}-wheel-return"));
    }
    let e=rt.elements().into_iter().find(|e|e.key.as_deref()==Some("button-0")).unwrap();let(x,y)=(e.rect[0]+e.rect[2]*0.5,e.rect[1]+e.rect[3]*0.5);
    assert_eq!(rt.element_at_with(x,y,Pick::new().interactive(true)).as_ref().and_then(|p|p.key()),Some("button-0"));
    rt.pointer_down(x,y);rt.pointer_up(x,y);step(&mut rt,12);assert_eq!(rt.state.pressed,vec![0]);sample(&rt,&format!("{scale}-click"));
    rt.update(|_,tx|tx.select_all_text("groups"));rt.frame(0.0);let selected=rt.selected_text().unwrap();assert!(selected.contains("Message 000")&&selected.contains("Message 215"));sample(&rt,&format!("{scale}-selection"));
    rt.set_viewport((300.0,185.0),scale);step(&mut rt,24);sample(&rt,&format!("{scale}-resize"));
 }
}
