"""Exercise the candidate Rune through its real public Runtime API.

Includes v98 replay (17 existing cases) and three LiveText regressions derived from
pinned upstream memo_reuse_live_text_tests.rs. The added cases inspect the public
ElementInfo text, geometry, cut state, accessibility and shaping counters, not
private Node epochs, layouts, cached allocation counts or internal cfg(test) checks.
Normally run while the intended vendor source is active via Cargo. For an already
compiled and preserved release rlib, --link-spec/--rlib link the same tests directly
against that exact library and its recorded dependency search paths.
"""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
from replay_rune_v98 import generated, ROOT

LIVE = r'''
mod live_text {
    use rune::{Color, Cx, El, Env, LiveText, LoopSpec, Runtime, TextStyle, col, el, memo, row, text};

    fn info<S: 'static>(rt: &Runtime<S>, key: &str) -> rune::ElementInfo {
        rt.elements().into_iter().find(|e| !e.exiting && e.key.as_deref() == Some(key)).expect(key)
    }

    #[test]
    fn live_tabular_memo_rebuild_and_latch() {
        struct State { cells: Vec<LiveText>, tick: u64 }
        fn view(s: &State, _: &mut Cx<State>) -> El {
            let style = TextStyle::new(12.0, 400.0).features("'tnum' 1");
            let grid = memo("grid", s.cells.len(), || {
                let mut g = col().key("grid").gap(2.0);
                for i in 0..s.cells.len() {
                    g = g.child(row().key(format!("cell_{i}")).gap(4.0)
                        .child(text(format!("P{i:03}")).key(format!("tag_{i}")).font(TextStyle::new(10.0, 400.0)))
                        .child(text("000.00 bar").key(format!("val_{i}")).size(90.0, 18.0).font(style).live_text(&s.cells[i])));
                }
                g
            });
            let spinner = el().key("spinner").size(16.0,16.0).fill(Color::WHITE).looping(LoopSpec::rotation(1.0));
            let status = (0..=(s.tick%4) as usize).fold(row().key("status").gap(2.0), |r,_| r.child(el().size(6.0,6.0).fill(Color::WHITE)));
            col().w_full().h_full().padding(8.0).child(row().gap(6.0).child(spinner).child(status)).child(grid)
        }
        const N: usize = 10;
        let cells = (0..N).map(|i| LiveText::new(format!("{:6.2} bar",10.0+i as f64))).collect::<Vec<_>>();
        let handles = cells.clone();
        let mut rt = Runtime::new(State{cells,tick:0},view,(400.0,400.0),Env::new(true,2.0));
        let dt=1.0/60.0; rt.frame(0.0);rt.frame(dt);
        let geometry = (0..N).map(|i| (info(&rt,&format!("tag_{i}")).path,info(&rt,&format!("val_{i}")).target)).collect::<Vec<_>>();
        let commits=rt.stats.commits;
        for (step, base, expected_shapes) in [(0,10.0,0),(1,200.0,13),(2,210.0,0)] {
            if step!=0 {for (i,h) in handles.iter().enumerate(){h.set(format!("{:6.2} bar",base+i as f64));}}
            rt.update(|s,_|s.tick+=1);rt.frame(dt);
            assert_eq!(rt.stats.commits,commits+step+1);
            assert_eq!(rt.stats.shaped,expected_shapes);
            for i in 0..N {
                let tag=info(&rt,&format!("tag_{i}"));let val=info(&rt,&format!("val_{i}"));
                assert_eq!(tag.path,geometry[i].0);assert_eq!(val.target,geometry[i].1);
                assert_eq!(val.text.as_deref(),Some(format!("{:6.2} bar",base+i as f64).as_str()));
            }
        }
        let a11y=rt.accessibility_tree();
        let val=a11y.nodes.iter().find(|(_,n)|n.author_id()==Some("val_0")).and_then(|(_,n)|n.value().or_else(||n.label()));
        assert_eq!(val,Some("210.00 bar"));
    }

    #[test]
    fn live_wrapped_truncated_clamped_memo_rebase_and_resize() {
        struct State { wrapped: LiveText, trunc: LiveText, clamped: LiveText, box_w:f32, prefix:bool,tick:u64 }
        fn view(s:&State,_:&mut Cx<State>)->El {
            let panel=memo("panel",1u32,||col().key("panel").w_full().gap(4.0)
                .child(text("init").key("wrapped").w_full().h(60.0).wrap().live_text(&s.wrapped))
                .child(text("init").key("trunc").w_full().h(20.0).truncate().live_text(&s.trunc))
                .child(text("init").key("clamped").w_full().h(44.0).max_lines(2).live_text(&s.clamped)));
            let outer=col().w(s.box_w).h(260.0).child(el().key(format!("t{}",s.tick)).size(6.0,6.0)).child(panel);
            let mut root=col().w_full().h_full();
            if s.prefix {root=root.child(el().key("banner").size(10.0,10.0));}
            root.child(outer)
        }
        let wrapped="A long wrapped live text that breaks across multiple lines inside ninety points";
        let trunc="A very long single-line live ticker that overflows ninety points";
        let clamped="Line one and line two and line three and line four overflowing two lines";
        let mut rt=Runtime::new(State{wrapped:LiveText::new(wrapped),trunc:LiveText::new(trunc),clamped:LiveText::new(clamped),box_w:90.0,prefix:false,tick:0},view,(500.0,300.0),Env::new(true,1.0));
        let dt=1.0/60.0;rt.frame(0.0);
        let initial=info(&rt,"wrapped").text_size.unwrap();
        assert!(info(&rt,"trunc").text_cut);assert!(info(&rt,"clamped").text_cut);
        let before=info(&rt,"panel").path;
        rt.update(|s,_|s.tick+=1);rt.frame(dt);
        assert_eq!(rt.stats.shaped,0);assert_eq!(info(&rt,"wrapped").text_size.unwrap(),initial);
        assert!(info(&rt,"trunc").text_cut);assert!(info(&rt,"clamped").text_cut);
        rt.update(|s,_|{s.prefix=true;s.tick+=1;});rt.frame(dt);
        assert_eq!(rt.stats.shaped,0);assert_eq!(info(&rt,"wrapped").text.as_deref(),Some(wrapped));
        assert!(info(&rt,"trunc").text_cut);assert!(info(&rt,"clamped").text_cut);
        // The unkeyed outer parent shifts, even though the panel has a key.
        assert_ne!(info(&rt,"panel").path,before);
        rt.update(|s,_|{s.box_w=500.0;s.tick+=1;});rt.frame(dt);
        assert!(!info(&rt,"trunc").text_cut);assert!(!info(&rt,"clamped").text_cut);
        assert!(info(&rt,"wrapped").text_size.unwrap()[1]<initial[1]);
        rt.state.trunc.set("updated after resize");rt.frame(dt);
        assert_eq!(info(&rt,"trunc").text.as_deref(),Some("updated after resize"));
    }

    #[test]
    fn live_single_line_reserved_width_and_zero_shapes() {
        fn view(value:&LiveText,_:&mut Cx<LiveText>)->El {
            col().w_full().h_full().child(memo("label",(),||text("x").self_start().live_text(value)))
        }
        let mut rt=Runtime::new(LiveText::new("x"),view,(600.0,400.0),Env::new(true,1.0));
        let dt=1.0/60.0;rt.frame(0.0);
        let w0=info(&rt,"label").target[2];
        rt.state.set("A much longer live label");rt.frame(dt);
        assert_eq!(info(&rt,"label").target[2],w0);
        rt.invalidate();rt.frame(dt);
        assert_eq!(info(&rt,"label").target[2],w0);assert_eq!(rt.stats.shaped,0);
        rt.set_viewport((530.0,400.0),1.0);rt.frame(dt);
        assert_eq!(info(&rt,"label").target[2],w0);assert_eq!(rt.stats.shaped,0);
        assert_eq!(info(&rt,"label").text.as_deref(),Some("A much longer live label"));
    }
}
'''


def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--cargo',default='cargo');p.add_argument('--jobs',type=int,default=2)
    p.add_argument('--rustc',default='rustc');p.add_argument('--link-spec',type=Path);p.add_argument('--rlib',type=Path)
    args=p.parse_args();assert bool(args.link_spec)==bool(args.rlib)
    upstream=ROOT/'vendor-rune/rune/src/runtime/memo_reuse_live_text_tests.rs'
    assert sha(upstream)=='717c05343bce786fae95d0143753f640b7ce75ee160cf1e2493809fff8464c79'
    source=generated()+LIVE
    print('selected',source.count('#[test]'),'public Runtime cases; 3 new live text scenarios',flush=True)
    if args.rlib:
        spec=json.loads(args.link_spec.read_text());assert spec['crate']=='rune'
        rlib=args.rlib.resolve();assert rlib.is_file()
        print('exact Rune rlib SHA-256:',sha(rlib),flush=True)
        with tempfile.TemporaryDirectory(prefix='rune-flat-replay-') as tmp:
            src=Path(tmp)/'replay.rs';src.write_text(source);exe=Path(tmp)/'replay'
            cmd=[args.rustc,'--test','--edition=2024','--cfg','feature="desktop"','-C','opt-level=3','--extern',f'rune={rlib}']
            # Cargo may pass a direct dependency by --extern without also listing its
            # output directory in -L. Include retained release rlib directories;
            # rustc resolves transitive crates by the dependency hash in Rune's metadata.
            paths=set(spec['search_paths'])
            paths.add('dependency='+str(rlib.parent))
            paths.update('dependency='+str(x.parent.resolve()) for x in (ROOT/'target/release/build').glob('*/*/out/lib*.rlib'))
            for path in sorted(paths):cmd.extend(['-L',path])
            # The replay itself uses serde_json, not merely Rune's transitive API.
            json_libs=list((ROOT/'target/release/build/serde_json').glob('*/out/libserde_json-*.rlib'))
            assert len(json_libs)==1, 'provide a unique retained release serde_json rlib or use Cargo mode'
            cmd.extend(['--extern','serde_json='+str(json_libs[0].resolve())])
            subprocess.run(cmd+[str(src),'-o',str(exe)],cwd=ROOT,check=True)
            subprocess.run([str(exe),'--test-threads=2'],cwd=ROOT,check=True)
    else:
        target=ROOT/'tests/rune_flatten_v99_generated.rs'
        with target.open('x') as out:out.write(source)
        try:subprocess.run([args.cargo,'test','--locked','--offline','--release','-j',str(args.jobs),'--test',target.stem,'--','--test-threads=2'],cwd=ROOT,check=True)
        finally:target.unlink()


if __name__=='__main__':main()
