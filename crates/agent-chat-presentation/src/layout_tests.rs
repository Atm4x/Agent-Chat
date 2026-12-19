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
