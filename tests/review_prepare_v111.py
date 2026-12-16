#!/usr/bin/env python3
"""Compile the actual data-only local diff modules and pinned upstream word diff.
The reference is extracted from v110, excluding Rune-owned state only. No desktop codegen.
"""
import argparse
import pathlib
import shutil
import subprocess
import tempfile
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser()
parser.add_argument("--baseline", required=True, type=pathlib.Path)
parser.add_argument("--rustc", default="rustc")
args = parser.parse_args()
kit = ROOT / "extensions/rune-kit/src/diff"
with zipfile.ZipFile(args.baseline) as z:
    def old(path):
        names = [name for name in z.namelist() if name.endswith("/extensions/rune-kit/src/diff/" + path)]
        assert len(names) == 1, (path, names)
        return z.read(names[0]).decode()
    state = old("state.rs")
    layout = old("state/layout.rs")
    word = old("words.rs")

mode = state[state.index("/// How a diff lays out"):state.index("/// A line of one side")]
rows = state[state.index("/// One row of the virtual list."):state.index("/// A diff and everything")]
set_files = state[state.index("        self.ui = files.iter()"):state.index("        *self.file_widths.borrow_mut() = None;")]
reference = layout[layout.index("    /// Row `r`'s line number"):layout.index("\n}\n\nfn append_hunk_rows")]
helpers = layout[layout.index("fn append_hunk_rows"):]
current_layout = (kit / "state/layout.rs").read_text()
install = current_layout[current_layout.index("    pub(super) fn rebuild"):current_layout.rindex("\n}")]
with tempfile.TemporaryDirectory(prefix="ac-review-v111-") as temp:
    d = pathlib.Path(temp)
    (d / "diff/state").mkdir(parents=True)
    for name in ["model.rs", "myers.rs", "pairs.rs"]:
        shutil.copyfile(kit / name, d / "diff" / name)
    shutil.copytree(kit / "model", d / "diff/model")
    shutil.copyfile(kit / "state/prepared.rs", d / "diff/state/prepared.rs")
    shutil.copyfile(ROOT / "vendor-rune/rune-headless-0.0.1/src/diff/words.rs", d / "upstream_words.rs")
    (d / "old_words.rs").write_text(word)
    (d / "diff/mod.rs").write_text("mod model; mod myers; mod pairs; pub use model::*; pub use crate::upstream_words::word_diff; pub mod state;\n")
    # The only stub is a syntax-language lookup that preparation never calls.
    (d / "main.rs").write_text('''#![allow(dead_code, unused_imports, private_interfaces)]
extern crate self as rune_headless;
mod upstream_words;
mod old_words;
mod diff;
mod syntax { pub fn lang_for_path(_: &str) -> Option<&'static str> { panic!("syntax lookup is not data preparation") } }
fn main() { diff::state::run(); }
''')
    (d / "diff/state.rs").write_text('''use std::collections::HashMap;
use crate::diff::{FileDiff, LineKind, Side};
use crate::diff::pairs::SplitRow;
mod prepared;
'''+mode+rows+'''
#[derive(Default)]
struct ReferenceState {
    files: Vec<FileDiff>,
    ui: Vec<FileUi>,
    side_lines: Vec<Vec<[Vec<u32>; 2]>>,
    hunks_ordered: Vec<[bool; 2]>,
    gaps: Vec<Vec<Gap>>,
    digits: Vec<u32>,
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
impl ReferenceState {
    fn set_files(&mut self, files: Vec<FileDiff>) {
'''+set_files+'''
        self.files = files;
        self.visible_rows = 0..0;
        self.rebuild();
    }
'''+reference+'''
}
'''+helpers+'''
// Run the actual new install/rebuild bodies with the same pure fields. A separate
// module preserves their original super::prepared imports.
mod new_install {
    use super::*;
    impl ReferenceState {
'''+install.replace("fn rebuild(", "fn rebuild_new(")+'''
    }
}
'''+(ROOT / "tests/fixtures/v111/review_prepare_fixture.rs").read_text())
    for profile, flags in [("debug", []), ("release", ["-O"])]:
        exe = d / profile
        subprocess.run([args.rustc, "--edition=2024", *flags, str(d / "main.rs"), "-o", str(exe)], check=True)
        print(profile, flush=True)
        subprocess.run([str(exe)], check=True)
