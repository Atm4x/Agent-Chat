//! Virtual row layout, row keying, line lookup, gap discovery, and chunked syntax highlighting.

use std::rc::Rc;

use super::{DiffState, Row};
use crate::diff::model::Side;
use crate::syntax::Highlight;

/// Highlights of 128 lines of one side, by line number.
pub(super) struct Chunk {
    /// Byte offset of each line in the chunk's text, and one past the last.
    starts: Vec<usize>,
    hl: Rc<[Highlight]>,
}

impl Chunk {
    /// The bytes this chunk holds: its line offsets and its highlights.
    pub(super) fn bytes(&self) -> usize {
        size_of::<Chunk>() + self.starts.capacity() * size_of::<usize>() + self.hl.len() * size_of::<Highlight>()
    }
}

pub(super) const CHUNK: u32 = 128;

impl DiffState {
    /// Line `n` of `side` of file `f`, from its whole text, its hunks or an unchanged range.
    pub(crate) fn side_line(&self, f: usize, side: Side, n: u32) -> Option<&str> {
        let file = self.files.get(f)?;
        if let Some(text) = file.side_text_line(side, n) {
            return Some(text);
        }
        let hunks = &file.hunks;
        let line_in = |h: usize| -> Option<&str> {
            let hunk = hunks.get(h)?;
            let off = u64::from(n).checked_sub(hunk.first_u64(side))?;
            let &i = self.side_lines[f][h][side as usize].get(usize::try_from(off).ok()?)?;
            hunk.lines.get(i as usize).map(|l| l.text.as_str())
        };
        let n64 = u64::from(n);
        let h = hunks.partition_point(|h| h.end_u64(side) <= n64);
        if let Some(text) = line_in(h) {
            return Some(text);
        }
        if !self.hunks_ordered[f][side as usize] {
            for idx in 0..hunks.len() {
                if let Some(text) = line_in(idx) {
                    return Some(text);
                }
            }
        }
        let g = self.gaps[f].get(h)?;
        let start = if side == Side::Old { g.old } else { g.new };
        let off = n.checked_sub(start)?;
        if g.len.is_some_and(|len| off >= len) {
            return None;
        }
        file.context_line(g.old.checked_add(off)?, g.new.checked_add(off)?)
    }

    /// Colour-only highlights of line `n` of `side` of file `f`, relative to the line.
    pub(crate) fn highlights(&self, f: usize, side: Side, n: u32) -> Vec<(std::ops::Range<usize>, crate::syntax::Paint)> {
        let Some(file) = self.files.get(f) else { return Vec::new() };
        if n == 0 {
            return Vec::new();
        }
        let lang = file.language();
        if self.highlighter.is_builtin() && !lang.is_some_and(crate::syntax::known) {
            return Vec::new();
        }
        let c = (n - 1) / CHUNK;
        let key = (f as u32, side, c);
        let chunk = self.chunks.borrow().get(&key);
        let chunk = chunk.unwrap_or_else(|| {
            let mut text = String::new();
            let mut starts = Vec::with_capacity(CHUNK as usize + 1);
            let base = c * CHUNK + 1;
            for i in 0..CHUNK {
                starts.push(text.len());
                if let Some(m) = base.checked_add(i) {
                    text.push_str(self.side_line(f, side, m).unwrap_or(""));
                }
                text.push('\n');
            }
            starts.push(text.len());
            let hl = self.highlighter.highlight(lang, &text);
            let chunk = Rc::new(Chunk { starts, hl });
            self.chunks.borrow_mut().insert(key, chunk.clone());
            chunk
        });
        let k = ((n - 1) % CHUNK) as usize;
        let (a, b) = (chunk.starts[k], chunk.starts[k + 1] - 1);
        let first = chunk.hl.partition_point(|(r, _)| r.end <= a);
        chunk.hl[first..]
            .iter()
            .take_while(|(r, _)| r.start < b)
            .map(|(r, p)| (r.start.max(a).saturating_sub(a)..r.end.min(b).saturating_sub(a), *p))
            .filter(|(r, _)| !r.is_empty())
            .collect()
    }

    /// Colour-only highlights of `text` at line `n` of `side` of file `f`. Uses the cached
    /// chunk when `side_line` holds `text`, and highlights `text` alone when colliding or
    /// saturated line numbers map `n` to a different line.
    pub(crate) fn highlights_for(&self, f: usize, side: Side, n: u32, text: &str) -> Vec<(std::ops::Range<usize>, crate::syntax::Paint)> {
        if n > 0 && self.side_line(f, side, n) == Some(text) {
            return self.highlights(f, side, n);
        }
        let Some(file) = self.files.get(f) else { return Vec::new() };
        let lang = file.language();
        if self.highlighter.is_builtin() && !lang.is_some_and(crate::syntax::known) {
            return Vec::new();
        }
        self.highlighter.highlight(lang, text).iter().cloned().collect()
    }

    /// Row `r`'s line number on `side`.
    pub(crate) fn row_line(&self, r: Row, side: Side) -> Option<u32> {
        super::prepared::row_line(&self.files, r, side)
    }

    pub(super) fn rebuild(&mut self) {
        let index = super::prepared::RowIndex {
            row_of: std::mem::take(&mut self.row_of),
            file_rows: std::mem::take(&mut self.file_rows),
            hunk_rows: std::mem::take(&mut self.hunk_rows),
        };
        let built = super::prepared::build_rows(&self.files, &self.ui, &self.gaps, self.mode, self.embedded_hunks, index);
        self.install_rows(built);
    }

    pub(super) fn install_rows(&mut self, built: super::prepared::BuiltRows) {
        let super::prepared::BuiltRows { rows, keys, index } = built;
        self.rev += 1;
        self.nav = None;
        if !self.visible_rows.is_empty() {
            if let Some(top) = self.keys.get(self.visible_rows.start)
                && let Some(start) = keys.iter().position(|k| k == top)
            {
                let len = self.visible_rows.len();
                self.visible_rows = start..start.saturating_add(len).min(rows.len());
            } else {
                self.visible_rows = 0..0;
            }
        }
        self.keys = keys;
        static KEYS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.keys_rev = KEYS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.rows = rows;
        self.row_of = index.row_of;
        self.file_rows = index.file_rows;
        self.hunk_rows = index.hunk_rows;
    }
}
