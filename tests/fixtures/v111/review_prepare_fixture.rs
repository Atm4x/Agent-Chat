use crate::diff::{Hunk, Line};
use prepared::{PreparedFiles, PreparedEmbeddedDiff};

fn next(seed: &mut u64) -> usize {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed as usize
}

fn same(old: &ReferenceState, new: &ReferenceState) {
    assert_eq!(old.rows, new.rows);
    assert_eq!(old.keys, new.keys);
    assert_eq!(old.row_of, new.row_of);
    assert_eq!(old.file_rows, new.file_rows);
    assert_eq!(old.hunk_rows, new.hunk_rows);
    assert_eq!(old.visible_rows, new.visible_rows);
    assert_eq!(old.rev, new.rev);
    assert_eq!(old.nav, new.nav);
}

fn prepared_state(files: Vec<FileDiff>, mode: DiffMode, embedded: bool) -> ReferenceState {
    let p = PreparedFiles::new(files, mode, embedded);
    let mut s = ReferenceState {
        files: p.files, ui: p.ui, side_lines: p.side_lines, hunks_ordered: p.hunks_ordered,
        gaps: p.gaps, digits: p.digits, mode, embedded_hunks: embedded, ..Default::default()
    };
    s.install_rows(p.layout);
    s
}

fn word_oracle() {
    let alphabet = ['a', 'Z', '0', '_', ' ', '\t', '\r', '\n', '\u{85}', '\u{a0}', '\u{feff}', 'é', 'Ж', '中', '🦀', '+', '-', '.', '\u{202f}'];
    let mut seed = 0x7ac31_u64;
    for _ in 0..20_000 {
        let mut text = || { let n = next(&mut seed) % 70; (0..n).map(|_| alphabet[next(&mut seed) % alphabet.len()]).collect::<String>() };
        let a = text(); let b = text();
        assert_eq!(crate::old_words::words(&a, &b), crate::upstream_words::word_diff(&a, &b), "{a:?} {b:?}");
    }
    let mut boundaries = 0;
    for n in [0, 1, 499, 500, 501, 998, 999, 1000, 1001, 2048] {
        for ch in ['a', '🦀', '中', ' '] {
            let a = ch.to_string().repeat(n);
            let b = format!("{a}!");
            assert_eq!(crate::old_words::words(&a,&b), crate::upstream_words::word_diff(&a,&b));
            boundaries += 1;
        }
    }
    println!("word parity: 20000 randomized + {boundaries} UTF-16 boundary pairs");
}

fn valid(seed: &mut u64, n: usize) -> FileDiff {
    let mut hunks = Vec::new();
    let (mut old, mut new) = (1_u32, 1_u32);
    for h in 0..1+next(seed)%5 {
        old += (next(seed)%8) as u32; new += (next(seed)%8) as u32;
        let (os, ns) = (old, new);
        let mut lines = Vec::new();
        for i in 0..1+next(seed)%16 {
            let text = format!("let value_{n}_{h}_{i} = {};", next(seed)%19);
            let (kind, o, ne) = match next(seed)%3 {
                0 => { let x=(LineKind::Context,Some(old),Some(new));old+=1;new+=1;x },
                1 => { let x=(LineKind::Removed,Some(old),None);old+=1;x },
                _ => { let x=(LineKind::Added,None,Some(new));new+=1;x },
            };
            let mut l = Line::new(kind, o, ne, &text);
            l.no_newline = next(seed)%11==0;
            lines.push(l);
        }
        hunks.push(Hunk::from_validated_lines(os,old-os,ns,new-ns,format!("section {h}"),lines));
    }
    FileDiff::from_validated_hunks(Some(format!("old-{n}.rs")),Some(format!("new-{n}.rs")),hunks)
}

pub fn run() {
    word_oracle();
    let mut seed = 0x1234fed9876_u64;
    let mut states=0; let mut row_visits=0;
    for i in 0..2048 {
        let mut files=vec![valid(&mut seed,i)];
        if i%3==0 { files.push(FileDiff::from_texts(format!("source-{i}"),"a\nb\nc\nd\ne\n","a\nb\nchanged\nd\ne\n")); }
        if i%7==0 {files.extend(crate::diff::parse("--- a/bad\n+++ b/bad\n@@ -1,2 +1,2 @@\n-a\n+b\n@@ -1 +1 @@\n-c\n+d\n"));}
        let mode=if i%2==0 {DiffMode::Unified} else {DiffMode::Split};
        let embedded=i%4!=0;
        let mut old=ReferenceState{mode,embedded_hunks:embedded,..Default::default()};
        old.set_files(files.clone());
        let mut new=prepared_state(files,mode,embedded);
        assert_eq!(old.side_lines,new.side_lines);
        assert_eq!(old.hunks_ordered,new.hunks_ordered);
        assert_eq!(old.gaps,new.gaps);
        assert_eq!(old.digits,new.digits);
        same(&old,&new);states+=1;row_visits+=old.rows.len();
        for _ in 0..4 {
            let f=next(&mut seed)%old.files.len();
            let ui=&mut old.ui[f];
            ui.collapsed=next(&mut seed)%9==0;
            if let Some(h)=ui.folded_hunks.get_mut(next(&mut seed)%old.files[f].hunks.len().max(1)) {*h=!*h;}
            if !ui.revealed.is_empty() {let g=next(&mut seed)%ui.revealed.len();ui.revealed[g]=((next(&mut seed)%8) as u32,(next(&mut seed)%8) as u32);}
            new.ui.clone_from(&old.ui);
            if !old.rows.is_empty() {let at=next(&mut seed)%old.rows.len();old.visible_rows=at..(at+5).min(old.rows.len());new.visible_rows=old.visible_rows.clone();}
            old.mode=if old.mode==DiffMode::Unified{DiffMode::Split}else{DiffMode::Unified};new.mode=old.mode;
            old.rebuild();new.rebuild_new();same(&old,&new);states+=1;row_visits+=old.rows.len();
        }
    }
    let mut large_rows=0;
    for n in [30_000,100_000] {
        let lines=(1..=n).map(|i|Line::new(LineKind::Added,None,Some(i),&format!("let fixture_{i} = {i};"))).collect();
        let file=FileDiff::from_validated_hunks(None,Some("large.rs".into()),vec![Hunk::from_validated_lines(0,0,1,n,String::new(),lines)]);
        let mut old=ReferenceState{embedded_hunks:true,..Default::default()};old.set_files(vec![file.clone()]);
        let p=std::thread::spawn(move||PreparedEmbeddedDiff::new(file,DiffMode::Unified)).join().unwrap();
        let PreparedFiles{files,ui,side_lines,hunks_ordered,gaps,digits,layout}=p.files;
        let mut new=ReferenceState{files,ui,side_lines,hunks_ordered,gaps,digits,embedded_hunks:true,..Default::default()};
        new.install_rows(layout);same(&old,&new);
        assert_eq!(new.keys.last().unwrap(),&format!("df0.n{n}"));
        assert_eq!(new.row_of[&(0,Side::New,n)],n);
        large_rows+=n;
    }
    println!("layout parity: {states} states, {row_visits} row visits, {large_rows} large-file lines transferred across a real worker thread");
}
