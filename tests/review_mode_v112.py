#!/usr/bin/env python3
"""Exercise the actual data-only request, layout and adoption bodies without Rune codegen."""
import argparse
import pathlib
import shutil
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser()
parser.add_argument('--rustc', default='rustc')
args = parser.parse_args()
kit = ROOT / 'extensions/rune-kit/src/diff'
state = (kit / 'state.rs').read_text()
layout = (kit / 'state/layout.rs').read_text()
workspace = (ROOT / 'src/workspace_ui.rs').read_text()
cache = workspace[workspace.index('type ReviewKey ='):workspace.index('\nfn toggle_file')]
mode = state[state.index('/// How a diff lays out'):state.index('/// A line of one side')]
rows = state[state.index('/// One row of the virtual list.'):state.index('/// A diff and everything')]
mode_methods = state[state.index('    /// Switch between unified and split.'):state.index('    /// In split mode, the one side')]
install = layout[layout.index('    pub(super) fn rebuild'):layout.rindex('\n}')]
old_fixture = (ROOT / 'tests/fixtures/v111/review_prepare_fixture.rs').read_text()
generator = old_fixture[old_fixture.index('fn next('):old_fixture.index('fn same(')] + old_fixture[old_fixture.index('fn valid('):old_fixture.index('pub fn run()')]
with tempfile.TemporaryDirectory(prefix='ac-review-mode-') as tmp:
    d = pathlib.Path(tmp)
    (d / 'diff/state').mkdir(parents=True)
    for name in ['model.rs','myers.rs','pairs.rs']:
        shutil.copyfile(kit / name,d / 'diff' / name)
    shutil.copytree(kit / 'model',d / 'diff/model')
    shutil.copyfile(kit / 'state/prepared.rs',d / 'diff/state/prepared.rs')
    shutil.copyfile(ROOT / 'src/review_jobs.rs',d / 'review_jobs.rs')
    (d / 'diff/state/cache_fixture.rs').write_text(cache+(ROOT/'tests/fixtures/v112/review_cache_fixture.rs').read_text())
    shutil.copyfile(ROOT / 'vendor-rune/rune-headless-0.0.1/src/diff/words.rs',d / 'upstream_words.rs')
    (d / 'diff/mod.rs').write_text('mod model; mod myers; mod pairs; pub use model::*; pub use crate::upstream_words::word_diff; pub mod state;\n')
    (d / 'main.rs').write_text('''#![allow(dead_code, unused_imports, private_interfaces)]
extern crate self as rune_headless;
mod upstream_words;
mod diff;
mod review_jobs;
mod store {
    use std::sync::Arc;
    use crate::diff::FileDiff;
    #[derive(Clone)]
    pub struct Store(pub Arc<Vec<FileDiff>>);
    impl Store {
        pub fn message_diff_file(&self,message:i64,_:&str,index:usize)->Result<FileDiff,String> {
            if message!=7 {return Err("foreign fixture".into());}
            self.0.get(index).cloned().ok_or_else(||"missing fixture".into())
        }
    }
}
mod syntax { pub fn lang_for_path(_: &str) -> Option<&'static str> { panic!("syntax is not preparation") } }
fn main() { diff::state::run(); }
''')
    (d / 'diff/state.rs').write_text('''use std::{collections::HashMap, sync::Arc};
use crate::diff::{FileDiff,Hunk,Line,LineKind,Side};
mod prepared;
mod cache_fixture;
use prepared::{ModeLayoutRequest,PreparedModeLayout,PreparedFiles};
'''+mode+rows+'''
#[derive(Default)]
struct DiffState {
    files: Arc<Vec<FileDiff>>,
    ui: Vec<FileUi>,
    gaps: Vec<Vec<Gap>>,
    mode: DiffMode,
    embedded_hunks: bool,
    rows: Vec<Row>,
    keys: Vec<String>,
    row_of: HashMap<(u32, Side, u32), u32>,
    file_rows: Vec<u32>,
    hunk_rows: Vec<u32>,
    visible_rows: std::ops::Range<usize>,
    rev: u64,
    keys_rev: u64,
    nav: Option<u32>,
}
impl DiffState {
'''+mode_methods+'''
}
mod install {
    use super::*;
    impl DiffState {
'''+install+'''
    }
}
'''+generator+(ROOT/'tests/fixtures/v112/review_mode_fixture.rs').read_text())
    for name,flags in [('debug',[]),('release',['-O'])]:
        print(name,flush=True)
        exe=d/name
        subprocess.run([args.rustc,'--edition=2024',*flags,str(d/'main.rs'),'-o',str(exe)],check=True)
        subprocess.run([str(exe)],check=True)
