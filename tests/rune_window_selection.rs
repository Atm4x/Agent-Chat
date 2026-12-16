#![cfg(feature = "rune-wheel-exhaustion-preview")]

use rune::{Cx, El, Env, Key, KeyEvent, Mods, Runtime, ScrollSpec, col, text};

struct Fixture {
    rows: Vec<usize>,
    generation: u64,
    scope: usize,
    changed: bool,
    large: bool,
}

fn view(s: &Fixture, _: &mut Cx<Fixture>) -> El {
    col().key(format!("scope-{}",s.scope)).size(320.,200.).scroll(ScrollSpec{stick_bottom:false})
        .child(col().key("rows").w_full().growth(rune::GrowthSpec::default()).selection_group(true)
            .virtual_rows(s.rows.len(),32.,|s:&Fixture,i|std::borrow::Cow::Owned(format!("r-{}",s.rows[i])),move|s:&Fixture,i|{
                let id=s.rows[i];
                let body=if id==2 && s.large {"x".repeat(48*1024)}else if id==2 && s.changed{"unrelated new source".into()}else{format!("row-{id} abcdef")};
                col().h(32.).child(text(body).key("body").selectable(true))
            }).virtual_rows_version(s.generation))
}
fn settle(rt:&mut Runtime<Fixture>) {for _ in 0..16{rt.frame(0.016);}}
fn rig(large:bool)->Runtime<Fixture> {
    let mut rt=Runtime::new(Fixture{rows:(0..12).collect(),generation:0,scope:0,changed:false,large},view,(320.,200.),Env::new(true,1.));settle(&mut rt);rt
}
fn select(rt:&mut Runtime<Fixture>,id:usize) {
    rt.update(|_,tx|tx.select_text(format!("rows/r-{id}/body"),0..6));settle(rt);
    assert!(rt.selection().is_some(),"initial selection");
}
fn request_and_evict(rt:&mut Runtime<Fixture>,claim:bool) {
    rt.update(|s,tx|{
        let range=tx.virtual_document_selection().expect("virtual range").clone();
        assert_eq!(range.start().row_key(),"r-2");
        if claim{tx.retain_virtual_selection_for_window(range);}
        s.rows.retain(|&id|id!=2);s.generation+=1;
    });settle(rt);
}
fn copy(rt:&mut Runtime<Fixture>)->Option<String> {
    let board=rune::clipboard::memory();rt.use_clipboard(&board);
    rt.key(KeyEvent{key:Key::Command('c'),mods:Mods{cmd:true,..Default::default()}});settle(rt);
    board.text().as_deref().map(|t|t.to_string()).filter(|t|!t.is_empty())
}

#[test]
fn window_selection_requires_explicit_same_commit_claim() {
    let mut rt=rig(false);select(&mut rt,2);request_and_evict(&mut rt,false);
    assert!(rt.selection().is_none());assert_eq!(copy(&mut rt),None);
    let mut rt=rig(false);select(&mut rt,2);
    rt.update(|s,tx|{tx.retain_virtual_selection_for_window(tx.virtual_document_selection().unwrap().clone());s.generation+=1;});settle(&mut rt);
    assert!(rt.selection().is_some());request_and_evict(&mut rt,false);
    assert!(rt.selection().is_none(),"claim must not authorize a later removal");
}

#[test]
fn window_selection_reenters_or_drops_on_changed_content() {
    for changed in [false,true] {
        let mut rt=rig(false);select(&mut rt,2);request_and_evict(&mut rt,true);
        assert_eq!(copy(&mut rt).as_deref(),Some("row-2 "));
        rt.update(|s,_|{s.rows.insert(2,2);s.changed=changed;s.generation+=1;});settle(&mut rt);
        assert_eq!(rt.selection().map(|s|s.text().to_owned()).as_deref(),if changed{None}else{Some("row-2 ")});
    }
}

#[test]
fn window_selection_scope_and_explicit_clear_revoke_snapshot() {
    for scope in [false,true] {
        let mut rt=rig(false);select(&mut rt,2);request_and_evict(&mut rt,true);assert_eq!(copy(&mut rt).as_deref(),Some("row-2 "));
        rt.update(|s,tx|if scope{s.scope+=1;}else{tx.clear_text_selection();});settle(&mut rt);
        assert!(rt.selection().is_none());assert_eq!(copy(&mut rt),None);
    }
}

#[test]
fn window_selection_large_source_declines_retention() {
    let mut rt=rig(true);select(&mut rt,2);request_and_evict(&mut rt,true);
    assert!(rt.selection().is_none());assert_eq!(copy(&mut rt),None);
}
