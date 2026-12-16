fn state(files: Vec<FileDiff>, mode: DiffMode, embedded: bool) -> DiffState {
    let p = PreparedFiles::new(files,mode,embedded);
    let mut s = DiffState {files:Arc::new(p.files),ui:p.ui,gaps:p.gaps,mode,embedded_hunks:embedded,..Default::default()};
    s.install_rows(p.layout);
    s
}
fn same(a: &DiffState,b: &DiffState) {
    assert_eq!(a.mode,b.mode);
    assert_eq!(a.rows,b.rows);
    assert_eq!(a.keys,b.keys);
    assert_eq!(a.row_of,b.row_of);
    assert_eq!(a.file_rows,b.file_rows);
    assert_eq!(a.hunk_rows,b.hunk_rows);
    assert_eq!(a.visible_rows,b.visible_rows);
    assert_eq!(a.rev,b.rev);
    assert_eq!(a.nav,b.nav);
}
fn opposite(mode: DiffMode) -> DiffMode {
    if mode == DiffMode::Unified {DiffMode::Split} else {DiffMode::Unified}
}
pub fn run() {
    let mut seed=0x9a2cde7781_u64;
    let mut applied=0;let mut rejected=0;let mut rows=0;
    for i in 0..4096 {
        let mut files=vec![valid(&mut seed,i)];
        if i%3==0 {files.push(FileDiff::from_texts(format!("context-{i}"),"a\nb\nc\nd\ne\n","a\nb\nchanged\nd\ne\n"));}
        if i%7==0 {files.extend(crate::diff::parse("--- a/bad\n+++ b/bad\n@@ -1,2 +1,2 @@\n-a\n+b\n@@ -1 +1 @@\n-c\n+d\n"));}
        let mode=if i%2==0{DiffMode::Unified}else{DiffMode::Split};
        let mut sync=state(files.clone(),mode,i%4!=0);
        let mut worker=state(files,mode,i%4!=0);
        for step in 0..4 {
            let f=next(&mut seed)%sync.files.len();
            sync.ui[f].collapsed=next(&mut seed)%9==0;
            if !sync.ui[f].folded_hunks.is_empty() {
                let h=next(&mut seed)%sync.ui[f].folded_hunks.len();
                sync.ui[f].folded_hunks[h]=!sync.ui[f].folded_hunks[h];
            }
            let g=next(&mut seed)%sync.ui[f].revealed.len();
            sync.ui[f].revealed[g]=((next(&mut seed)%8) as u32,(next(&mut seed)%8) as u32);
            worker.ui.clone_from(&sync.ui);
            sync.rebuild();worker.rebuild();
            if !sync.rows.is_empty() {
                let at=next(&mut seed)%sync.rows.len();
                sync.visible_rows=at..(at+7).min(sync.rows.len());worker.visible_rows=sync.visible_rows.clone();
            }
            let target=opposite(sync.mode);
            assert!(worker.request_mode_layout(worker.mode).is_none());
            let request=worker.request_mode_layout(target).unwrap();
            assert!(Arc::ptr_eq(&request.files,&worker.files));
            let prepared=request.prepare();
            assert_eq!(worker.mode,sync.mode);
            if step%2==0 {
                sync.rebuild();worker.rebuild();
                let generation=worker.keys_rev;
                assert!(!worker.apply_mode_layout(prepared));
                assert_eq!(worker.keys_rev,generation);
                same(&sync,&worker);rejected+=1;
            } else {
                sync.set_mode(target);
                assert!(worker.apply_mode_layout(prepared));
                same(&sync,&worker);applied+=1;rows+=sync.rows.len();
            }
            let other=worker.request_mode_layout(opposite(worker.mode)).unwrap().prepare();
            assert!(!sync.apply_mode_layout(other));rejected+=1;
        }
    }
    for n in [30_000,100_000] {
        let lines=(1..=n).map(|i|Line::new(LineKind::Added,None,Some(i),&format!("let fixture_{i} = {i};"))).collect();
        let file=FileDiff::from_validated_hunks(None,Some("large.rs".into()),vec![Hunk::from_validated_lines(0,0,1,n,String::new(),lines)]);
        let mut a=state(vec![file.clone()],DiffMode::Unified,true);
        let mut b=state(vec![file],DiffMode::Unified,true);
        let r=b.request_mode_layout(DiffMode::Split).unwrap();
        assert!(Arc::ptr_eq(&r.files,&b.files));
        let result=std::thread::spawn(move||r.prepare()).join().unwrap();
        a.set_mode(DiffMode::Split);assert!(b.apply_mode_layout(result));same(&a,&b);
        assert_eq!(b.keys.last().unwrap(),&format!("df0.n{n}"));
    }
    cache_fixture::run();
    println!("mode layout parity: {applied} applied, {rejected} stale/cross-state rejections, {rows} row visits; shared models and 30k/100k worker transfers PASS");
}
