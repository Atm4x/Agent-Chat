"""Public Rune Runtime regression cases for the output-admission candidate.

Uses one exact retained release library; no internal cfg(test) or private runtime tests.
"""
import argparse
import hashlib
from pathlib import Path
import subprocess
import tempfile
from replay_rune_v98 import generated, ROOT

RUNTIME = ROOT / 'vendor-rune/rune/src/runtime'

def sha(p): return hashlib.sha256(p.read_bytes()).hexdigest()

def src(name):
    p = RUNTIME / name
    data = p.read_text()
    return data.replace('crate::','rune::'), sha(p)

CUSTOM = r'''
mod offscreen_projection {
    use rune::{Color,Cx,El,Env,Pick,Runtime,ScrollSpec,TextStyle,col,row,el,text};
    #[derive(Default)] struct S { pressed: Vec<usize> }
    fn view(_: &S, _: &mut Cx<S>) -> El {
        let mut content = col().key("content").gap(2.0).w_full().selection_group(true);
        for i in 0..32 {
            content = content.child(row().key(format!("row-{i}")).w_full().h(28.0)
                .child(text(format!("Message {i:02}")).key(format!("text-{i}")).w(130.0).font(TextStyle::new(14.0,400.0)).selectable(true))
                .child(el().key(format!("button-{i}")).size(48.0,24.0).fill(Color::WHITE).hit().role("button").on_press(move |s:&mut S|s.pressed.push(i))));
        }
        col().key("scroll").size(220.0,150.0).scroll(ScrollSpec{stick_bottom:false}).child(content)
    }
    fn step(rt:&mut Runtime<S>){for _ in 0..30{rt.frame(1.0/60.0);}}
    #[test]
    fn offscreen_select_all_and_scroll_reveal_keep_geometry_and_clicks() {
        let mut rt=Runtime::new(S::default(),view,(240.0,160.0),Env::new(true,1.0));
        rt.frame(0.0);step(&mut rt);
        let initial=rt.elements().into_iter().find(|e|e.key.as_deref()==Some("button-31")).unwrap().rect;
        assert!(initial[1]>160.0,"last button initially outside viewport: {initial:?}");
        rt.update(|_,tx|tx.select_all_text("content"));rt.frame(0.0);
        let selected=rt.selected_text().expect("selectable content including offscreen rows");
        assert!(selected.contains("Message 00")&&selected.contains("Message 31"),"{selected}");
        rt.update(|_,tx|tx.scroll_to_instant("scroll",0.0,2000.0));step(&mut rt);
        assert_eq!(rt.selected_text().as_deref(),Some(selected.as_str()));
        let last=rt.elements().into_iter().find(|e|e.key.as_deref()==Some("button-31")).unwrap().rect;
        assert!(last[1]>=0.0&&last[1]+last[3]<=150.1,"last button should be revealed: {last:?}");
        assert!(last[1]<initial[1]);
        rt.update(|_,tx|tx.clear_text_selection());rt.frame(0.0);
        let (x,y)=(last[0]+last[2]*0.5,last[1]+last[3]*0.5);
        assert_eq!(rt.element_at_with(x,y,Pick::new().interactive(true)).as_ref().and_then(|p|p.key()),Some("button-31"));
        rt.pointer_down(x,y);rt.pointer_up(x,y);rt.frame(0.0);
        assert_eq!(rt.state.pressed,vec![31]);
        rt.update(|_,tx|tx.scroll_to_instant("scroll",0.0,0.0));step(&mut rt);
        let first=rt.find("button-0").unwrap();
        rt.pointer_down(first.0,first.1);rt.pointer_up(first.0,first.1);rt.frame(0.0);
        assert_eq!(rt.state.pressed,vec![31,0]);
        rt.set_viewport((240.0,110.0),1.25);step(&mut rt);
        let first=rt.find("button-0").unwrap();
        assert_eq!(rt.element_at_with(first.0,first.1,Pick::new().interactive(true)).as_ref().and_then(|p|p.key()),Some("button-0"));
    }
}
'''

def source():
    hit, h = src('input/hit_tests.rs');print('hit source',h,flush=True)
    assert h == 'ea7487240edcb7ef355da249ef1e09e1b1eeab6e154a5f47ec3fab6ad86fe1fd'
    # Native overlay is a private host setting. Replay all other public assertions.
    hit = hit.replace('    rt.host.native_overlay = true;\n', '')
    start = hit.index('    assert!(\n        !rt.hit_regions().is_empty(),')
    end = hit.index('    );', start) + len('    );')
    hit = hit[:start] + hit[end:]
    print('native overlay assertion omitted: private host API', flush=True)
    select, h = src('selection_enabled_tests.rs');print('selection source',h,flush=True)
    assert h == '580c97bbafa628bd23bb88f06ab3af41880747b38a51049531332ef03b365754'
    select=select[:select.index('fn cursor_view(')]
    select=select.replace('use rune::runtime::selectable::virtual_selection::collect_virtual_row_selection;\n','')
    select=select.replace('use super::*;','use rune::Runtime;')
    link, h = src('selection/link_hover_tests.rs');print('link source',h,flush=True)
    assert h == '77bd346e2dec971dfa5b19072ee02ced137c322e1556f01a504b514c0d59086c'
    prefix=link[:link.index('#[test]')].replace('use super::*;','')
    a=link.index('#[test]\nfn link_hover_ends_on_scroll_under_pointer_unmount_exiting_and_rebuild(')
    b=link.index('#[test]\nfn link_hover_respects_occlusion_disabled_inert_and_hover_passes_below(',a)
    link=prefix+link[a:b]
    return generated()+'\nmod hit_cases {\n'+hit+'\n}\nmod selection_cases {\n'+select+'\n}\nmod link_cases {\n'+link+'\n}\n'+CUSTOM


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--rustc',default='rustc');p.add_argument('--target',type=Path,default=ROOT/'target/release');p.add_argument('--rlib',type=Path);p.add_argument('--native-lib',type=Path);args=p.parse_args()
    src=source();print('selected',src.count('#[test]'),'public tests',flush=True)
    rlibs=list(args.target.rglob('librune-*.rlib'));rlib=args.rlib or (rlibs[0] if len(rlibs)==1 else None);assert rlib,rlibs
    print('exact Rune rlib SHA-256:',sha(rlib),flush=True)
    deps=sorted({str(p.parent.resolve()) for ext in ('*.rlib','*.so','*.dylib','*.dll') for p in args.target.rglob(ext)})
    jsons=list(args.target.rglob('libserde_json-*.rlib'));assert len(jsons)==1,jsons
    links=['--extern',f'rune={rlib.resolve()}','--extern',f'serde_json={jsons[0].resolve()}']+[arg for d in deps for arg in ('-L',f'dependency={d}')]
    if args.native_lib: links+=['-L',f'native={args.native_lib.resolve()}']
    with tempfile.TemporaryDirectory(prefix='ac103-replay-') as name:
        tmp=Path(name);(tmp/'replay.rs').write_text(src);exe=tmp/'replay'
        subprocess.run([args.rustc,'--edition=2024','--test','--cfg','feature="desktop"','-C','opt-level=1',str(tmp/'replay.rs'),*links,'-o',str(exe)],check=True,cwd=ROOT)
        subprocess.run([str(exe),'--test-threads=2'],check=True,cwd=ROOT)
if __name__=='__main__':main()
