use crate::{TextPreviewHost, kit, parse, render_text_preview};

#[test]
fn old_markdown_and_named_code_use_production_layout_in_two_widths() {
    thread_local!{static PARTS:Vec<crate::Part>=parse("# Shared renderer\n\nSelect this long paragraph to test the same typography and wrapping as Agent Chat uses for old Markdown replies.\n\n```rust file=src/old.rs\nlet retained = true;\n```");}
    assert_eq!(PARTS.with(Vec::len), 2);
    let frame = |width| {
        let mut rt=rune::Runtime::new(TextPreviewHost::default(), |host,_| PARTS.with(|parts|render_text_preview(parts,42,host,&kit()).unwrap()),
                                      (width,480.),rune::Env::new(true,1.));
        rt.frame(0.);
        rt.settle_all();
        rt.frame(0.);
        let head=rt.elements().into_iter()
            .find(|e| e.text.as_deref()==Some("Shared renderer")).expect("same Markdown heading");
        assert!(head.rect[2]<=width);
        let file=rt.elements().into_iter()
            .find(|e| e.text.as_deref()==Some("src/old.rs")).expect("same named code group");
        (head.rect[1],file.rect[1])
    };
    let narrow=frame(280.);
    let wide=frame(680.);
    assert!(narrow.1-narrow.0>wide.1-wide.0,"narrow prose must wrap before the code group: {narrow:?} vs {wide:?}");
}

#[test]
fn no_preview_only_substitute_for_rich_content() {
    let parts=parse("```agent-ui\nui; <Text>Visual</Text>\n```");
    assert!(render_text_preview(&parts,42,&TextPreviewHost::default(),&kit()).is_err());
}

#[test]
fn replacing_a_markdown_code_card_skips_its_unused_highlighter() {
    fn draw(replace:bool)->usize {
        let calls=std::rc::Rc::new(std::cell::Cell::new(0));
        let state=(calls.clone(),replace);
        let mut rt=rune::Runtime::new(state,|state,_|{
            let calls=state.0.clone();
            let fence=char::from(96).to_string().repeat(3);
            let markdown=rune_kit::Markdown::new(format!("{fence}rust\nlet a = 1;\n{fence}"))
                .highlight(move |_,_| {calls.set(calls.get()+1);Vec::new()});
            let style=rune_kit::MarkdownStyle::neutral(true).syntax_highlight(true);
            if state.1{
                markdown.replace_code_frame(|block|rune::text(block.source)).render(&style)
            }else{
                markdown.code_frame(|card,_|card).render(&style)
            }
        },(450.,240.),rune::Env::new(true,1.));
        rt.frame(0.016);
        assert!(rt.elements().iter().any(|e|e.text.as_deref()==Some("let a = 1;")));
        calls.get()
    }
    assert!(draw(false)>0);
    assert_eq!(draw(true),0);
}

#[test]
fn windowed_markdown_keeps_one_scrollport_and_copies_all_source_blocks() {
    use rune::{col,Key,KeyEvent,Mods,ScrollSpec};
    let text=(0..180).map(|i|format!("Paragraph **{i}** with prose.\n\n")).collect::<String>();
    let want=text.clone();
    let mut rt=rune::Runtime::new(text,|src,_|{
        col().h_full().key("scroll").scroll(ScrollSpec{stick_bottom:false}).child(
            crate::render_markdown_flow::<TextPreviewHost>(src,&crate::prepare_markdown_style(&kit()), |_|None,true)
        )
    },(440.,360.),rune::Env::new(true,1.));
    let clip=rune::clipboard::memory();rt.use_clipboard(&clip);
    rt.frame(0.016);rt.settle_all();rt.frame(0.016);
    assert!(rt.elements().iter().any(|e|e.key.as_deref()==Some("markdown-viewport")));
    let mounted=rt.elements().iter().filter(|e|e.key.as_deref().is_some_and(|k|k.strip_prefix('v').is_some_and(|n|n.parse::<usize>().is_ok()))).count();
    assert!(mounted<25,"only near-viewport chunks should mount: {mounted}");
    assert!(!rt.elements().iter().any(|e|e.text.as_deref().is_some_and(|t|t.contains("179"))));
    let visible_para=|rt:&rune::Runtime<String>|rt.elements().into_iter()
        .filter(|e|e.rect[1]>45.&&e.rect[1]+e.rect[3]<310.)
        .filter_map(|e| {
            let n=e.text.as_deref()?.strip_prefix("Paragraph ")?.split(' ').next()?.parse::<usize>().ok()?;
            Some((n,e.rect))
        }).next().unwrap();
    let (a,r)=visible_para(&rt);
    let click=|rt:&mut rune::Runtime<String>,r:[f32;4],dx:f32|{
        let x=r[0]+dx;let y=r[1]+r[3]*0.5;
        rt.pointer_move(x,y);rt.pointer_down(x,y);rt.pointer_up(x,y);rt.frame(0.016);
    };
    click(&mut rt,r,12.);
    rt.update(|_,tx|tx.scroll_to_instant("scroll",0.,2200.));rt.frame(0.016);rt.settle_all();rt.frame(0.016);
    let (b,r)=visible_para(&rt);
    assert!(b>a+30,"selection test must span unmounted blocks");
    rt.physical_input(rune::PhysicalInput::Modifiers(Mods{shift:true,..Default::default()}));
    click(&mut rt,r,120.);
    rt.physical_input(rune::PhysicalInput::Modifiers(Mods::default()));
    let got=rt.selected_text().expect("cross-viewport selection");
    let mid=a+(b-a)/2;
    assert!(got.contains(&format!("Paragraph {mid} with prose."))||got.contains(&format!("Paragraph **{mid}**")),"selection skipped a virtual row (a={a}, b={b}, bytes={})",got.len());
    rt.key(KeyEvent{key:Key::Command('c'),mods:Mods{cmd:true,..Default::default()}});rt.frame(0.016);
    let slice=clip.text().expect("cross-viewport clipboard");
    assert!(slice.contains(&format!("Paragraph **{mid}**")),"Markdown source copy skipped a virtual row");
    assert!(!got.contains("Paragraph **179**"));
    rt.update(|_,tx|tx.clear_text_selection());rt.frame(0.016);
    rt.update(|_,tx|tx.select_all_text("markdown-viewport"));rt.frame(0.016);
    rt.key(KeyEvent{key:Key::Command('c'),mods:Mods{cmd:true,..Default::default()}});rt.frame(0.016);
    assert_eq!(clip.text().as_deref().map(String::as_str),Some(want.as_str()));
    rt.update(|_,tx|{tx.clear_text_selection();tx.scroll_to_bottom_instant("scroll");});rt.frame(0.016);rt.settle_all();rt.frame(0.016);
    assert!(rt.elements().iter().any(|e|e.text.as_deref().is_some_and(|t|t.contains("179"))));
}
