"""Replay pinned Rune modal/focus and memo tests using the real library's public Runtime API.

This does not enable Rune's internal cfg(test) assertions or claim its full unit suite.
The modal test bodies are unchanged apart from crate paths; the memo replay
retains public state/geometry comparisons but omits private allocations and paint-instance
checks. The original source hashes are checked; no vendor source is edited. The generated integration target is
removed after the test to avoid maintaining a second copy of the upstream suite.
"""
import argparse
import hashlib
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]
INPUT = ROOT / 'vendor-rune/rune/src/runtime/input'
HASHES = {'modal_scope_tests.rs':'7092bfc4c8ed3ae0aca2b3c3690e42eeb08d96a64f64d3a72e59b50b7a9b632a',
          'modal_focus_tests.rs':'47ea733f199852953739bfc3fae2667895eec8122d72b76c20cbcf75008bc1f5'}


def load(name):
    p=INPUT/name; raw=p.read_bytes()
    assert hashlib.sha256(raw).hexdigest()==HASHES[name], p
    return raw.decode()


def section(s, first, last=None):
    start=s.index('#[test]\nfn '+first+'(')
    end=s.index('#[test]\nfn '+last+'(') if last else len(s)
    assert start<end
    return s[start:end]


def memo_generated():
    p=INPUT.parent/'memo_reuse_tests.rs'; raw=p.read_bytes()
    assert hashlib.sha256(raw).hexdigest()=='437fdae7d476e8d54cee6b0ad0ac88fcbf6eef36bf9fa6094db86f9e37c4b152'
    s=raw.decode()
    first=s[:s.index('#[test]\nfn hover_press_focus_selection_env_blend_and_hot_clear_match_fresh_build(')]
    first=first.replace('use rune_motion::Transition;', 'use rune::Transition;').replace('use crate::render::Instance;\n','')
    start=first.index('    assert_eq!(memo_rt.tree.nodes.len()')
    end=first.index('    let (ea, eb)')
    first=first[:start]+first[end:]
    start=first.index('    assert_eq!(memo_rt.instances.len()')
    end=first.index('\n}\n\nfn step_both',start)
    first=first[:start]+first[end:]
    first=first.replace('    let first_builds = rt_m.commit.memo_builds();\n    assert!(first_builds >= 4);\n','')
    first=first.replace('    assert_eq!(rt_m.commit.memo_builds(), first_builds, "no memo rebuilt during steady ticks");\n','')
    start=s.index('struct MoveHarness {')
    end=s.index('#[test]\nfn region_virtual_list_keeps_rows_when_parent_gains_scroll_x_or_reuse_skips(')
    moved=s[start:end]
    start=moved.index('    // Proof that `same_path`')
    end=moved.index('    for k in 0..4 {',start)
    moved=moved[:start]+ '    assert_eq!(rt_m.content_height(), rt_f.content_height(), "content_height matches");\n' +moved[end:]
    start=moved.index('        assert_eq!(path_ptr(')
    end=moved.index('\n    }',start)
    moved=moved[:start]+moved[end:]
    moved='\n'.join(line for line in moved.split('\n') if 'assert_eq!(path_ptr(' not in line)
    moved=moved.replace('move_path_preserves_allocations_and_matches_fresh_across_exits_focus_selection_scroll_theme_and_long_lists','move_path_matches_fresh_public_state_across_exits_focus_selection_scroll_theme_and_long_lists')
    return (first+moved).replace('crate::','rune::')


def generated():
    scope=load('modal_scope_tests.rs')
    # The wheel test accesses private TreeState/scroll internals; it is not replayed.
    start=scope.index('#[test]\nfn scoped_modal_wheel_isolates_host_and_keeps_outside_scrolling(')
    end=scope.index('#[test]\nfn scoped_modal_returning_focus_to_nothing_does_not_leak_to_behind_controls(')
    scope=scope[:start]+scope[end:]
    focus=load('modal_focus_tests.rs')
    # Keep the first four public tests + helpers. The Playground fixture is unrelated.
    first=focus[:focus.index('#[test]\nfn playground_stage_modal_makes_side_column_inert_and_traps_tab(')]
    trap=section(focus,'modal_trap_blocks_background_ignores_escape_and_restores_focus','outside_secondary_policy_table_matches_chrome_per_os')
    replacements=section(focus,'modal_replacing_modal_in_same_commit_returns_focus_to_original_opener')
    return '#![cfg(feature="desktop")]\nmod scope {\n'+scope.replace('crate::','rune::')+'\n}\nmod focus {\n'+(first+trap+replacements).replace('crate::','rune::')+'\n}\nmod memo_replay {\n'+memo_generated()+'\n}\n'


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--cargo',default='cargo');p.add_argument('--jobs',type=int,default=2)
    args=p.parse_args(); target=ROOT/'tests/rune_projection_v98_generated.rs'
    source=generated(); print('selected',source.count('#[test]'),'public Runtime test cases (modal original, memo adapted)',flush=True)
    with target.open('x') as out:out.write(source)
    try:
        subprocess.run([args.cargo,'test','--locked','--offline','--release','-j',str(args.jobs),'--test',target.stem,'--','--test-threads=2'],cwd=ROOT,check=True)
    finally:target.unlink()


if __name__=='__main__':main()
