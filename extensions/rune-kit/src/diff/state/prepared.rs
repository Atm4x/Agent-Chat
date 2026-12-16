//! Data-only diff preparation shared by synchronous replacement and worker adoption.

use std::collections::HashMap;
use std::sync::Arc;
use super::{DiffMode, FileUi, Gap, Row};
use crate::diff::model::{FileDiff, LineKind, Side};
use crate::diff::pairs::SplitRow;

pub(super) struct PreparedFiles {
    pub(super) files: Vec<FileDiff>,
    pub(super) ui: Vec<FileUi>,
    pub(super) side_lines: Vec<Vec<[Vec<u32>; 2]>>,
    pub(super) hunks_ordered: Vec<[bool; 2]>,
    pub(super) gaps: Vec<Vec<Gap>>,
    pub(super) digits: Vec<u32>,
    pub(super) layout: BuiltRows,
}

/// Owns the initial embedded view's data, but no Rune handles or UI callbacks.
/// Construct on a worker; adopt on the UI thread via `DiffState::from_prepared_embedded`.
pub struct PreparedEmbeddedDiff {
    pub(super) files: PreparedFiles,
    pub(super) mode: DiffMode,
}

impl PreparedEmbeddedDiff {
    pub fn new(file: FileDiff, mode: DiffMode) -> Self {
        Self { files: PreparedFiles::new(vec![file], mode, true), mode }
    }
}

/// A mode change bound to the exact source layout generation. The line model is shared,
/// not cloned; only the comparatively small fold/gap state is captured.
pub struct ModeLayoutRequest {
    pub(super) generation: u64,
    pub(super) files: Arc<Vec<FileDiff>>,
    pub(super) ui: Vec<FileUi>,
    pub(super) gaps: Vec<Vec<Gap>>,
    pub(super) mode: DiffMode,
    pub(super) embedded_hunks: bool,
}

pub struct PreparedModeLayout {
    pub(super) generation: u64,
    pub(super) mode: DiffMode,
    pub(super) layout: BuiltRows,
}

impl ModeLayoutRequest {
    pub fn prepare(self) -> PreparedModeLayout {
        let layout = build_rows(&self.files, &self.ui, &self.gaps, self.mode, self.embedded_hunks, RowIndex::default());
        PreparedModeLayout { generation: self.generation, mode: self.mode, layout }
    }
}

impl PreparedFiles {
    pub(super) fn new(files: Vec<FileDiff>, mode: DiffMode, embedded_hunks: bool) -> Self {
        let ui: Vec<FileUi> = files.iter().map(|f| FileUi { collapsed: false, folded_hunks: vec![false; f.hunks.len()], revealed: vec![(0, 0); f.hunks.len() + 1] }).collect();
        let side_lines: Vec<Vec<[Vec<u32>; 2]>> = files
            .iter()
            .map(|f| {
                f.hunks
                    .iter()
                    .map(|h| {
                        let on = |side: Side| (0..h.lines.len() as u32).filter(|&i| h.lines[i as usize].number(side).is_some()).collect();
                        [on(Side::Old), on(Side::New)]
                    })
                    .collect()
            })
            .collect();
        let hunks_ordered = files
            .iter()
            .zip(&side_lines)
            .map(|(f, sl)| {
                let ordered = |side: Side| {
                    let counts_match = f.hunks.iter().zip(sl).all(|(h, s)| {
                        let count = if side == Side::Old { h.old_count } else { h.new_count };
                        s[side as usize].len() == count as usize
                    });
                    counts_match && f.hunks.windows(2).all(|w| w[0].end_u64(side) <= w[1].first_u64(side))
                };
                [ordered(Side::Old), ordered(Side::New)]
            })
            .collect();
        let gaps: Vec<Vec<Gap>> = files.iter().map(gaps).collect();
        let digits = files.iter().map(|f| f.last_line().max(1).ilog10() + 1).map(|d| d.max(3)).collect();
        let layout = build_rows(&files, &ui, &gaps, mode, embedded_hunks, RowIndex::default());
        Self { files, ui, side_lines, hunks_ordered, gaps, digits, layout }
    }
}

pub(super) struct BuiltRows {
    pub(super) rows: Vec<Row>,
    pub(super) keys: Vec<String>,
    pub(super) index: RowIndex,
}

#[derive(Default)]
pub(super) struct RowIndex {
    pub(super) row_of: HashMap<(u32, Side, u32), u32>,
    pub(super) file_rows: Vec<u32>,
    pub(super) hunk_rows: Vec<u32>,
}

pub(super) fn build_rows(files: &[FileDiff], ui: &[FileUi], gaps: &[Vec<Gap>], mode: DiffMode, embedded_hunks: bool, mut index: RowIndex) -> BuiltRows {
        let mut rows = Vec::new();
        index.file_rows.clear();
        index.hunk_rows.clear();
        index.row_of.clear();
        for (f, file) in files.iter().enumerate() {
            let fu = f as u32;
            index.file_rows.push(rows.len() as u32);
            if !embedded_hunks { rows.push(Row::File(fu)); }
            if ui[f].collapsed {
                continue;
            }
            if file.hunks.is_empty() {
                rows.push(Row::Note(fu));
                continue;
            }
            for gap in 0..=file.hunks.len() {
                if embedded_hunks {
                    let Some(h) = file.hunks.get(gap) else { break };
                    index.hunk_rows.push(rows.len() as u32);
                    rows.push(Row::Hunk { f: fu, h: gap as u32 });
                    if !ui[f].folded_hunks[gap] {
                        append_hunk_rows(&mut rows, mode, fu, gap as u32, h);
                    }
                    continue;
                }
                let g = gaps[f][gap];
                let (top, bottom) = ui[f].revealed[gap];
                let top = g.len.map_or(top, |n| top.min(n));
                let bottom = g.len.map_or(0, |n| bottom.min(n.saturating_sub(top)));
                let ctx = |k: u32| Row::Ctx { f: fu, old: g.old.saturating_add(k), new: g.new.saturating_add(k) };
                rows.extend((0..top).map(ctx));
                let hidden = g.len.map(|n| n.saturating_sub(top.saturating_add(bottom)));
                let first_row = rows.len() as u32;
                if hidden.is_some_and(|n| n > 0) {
                    rows.push(Row::Gap { f: fu, gap: gap as u32 });
                }
                if let Some(n) = g.len {
                    rows.extend((n - bottom..n).map(ctx));
                }
                let Some(h) = file.hunks.get(gap) else { break };
                let hu = gap as u32;
                append_hunk_rows(&mut rows, mode, fu, hu, h);
                if rows.len() > first_row as usize {
                    index.hunk_rows.push(first_row);
                }
            }
        }
        let mut seen: HashMap<(u32, u8, u32), u32> = HashMap::with_capacity(rows.len());
        let keys: Vec<String> = rows
            .iter()
            .map(|&r| {
                let slot = key_slot(files, r);
                let count = seen.entry(slot).or_insert(0);
                *count += 1;
                let base = key_from_slot(slot);
                if *count == 1 { base } else { format!("{base}#{}", *count - 1) }
            })
            .collect();
        for (i, &r) in rows.iter().enumerate() {
            for side in [Side::Old, Side::New] {
                if let Some(n) = row_line(files, r, side) {
                    index.row_of.insert((r.file() as u32, side, n), i as u32);
                }
            }
        }
        BuiltRows { rows, keys, index }
}

pub(super) fn row_line(files: &[FileDiff], r: Row, side: Side) -> Option<u32> {
    match r {
        Row::Ctx { old, new, .. } => Some(if side == Side::Old { old } else { new }),
        Row::Line { f, h, i } => files[f as usize].hunks[h as usize].lines[i as usize].number(side),
        Row::Pair { f, h, del, add } => {
            let i = if side == Side::Old { del } else { add };
            files[f as usize].hunks[h as usize].lines[i as usize].number(side)
        }
        _ => None,
    }
}


fn key_slot(files: &[FileDiff], r: Row) -> (u32, u8, u32) {
    match r {
        Row::File(f) => (f, 0, 0),
        Row::Note(f) => (f, 1, 0),
        Row::Gap { f, gap } => (f, 2, gap),
        Row::Hunk { f, h } => (f, 6, h),
        Row::Ctx { f, old, .. } => (f, 3, old),
        Row::Line { f, h, i } => {
            let l = &files[f as usize].hunks[h as usize].lines[i as usize];
            match l.kind {
                LineKind::Context => (f, 3, l.old.unwrap_or(0)),
                LineKind::Removed => (f, 4, l.old.unwrap_or(0)),
                LineKind::Added => (f, 5, l.new.unwrap_or(0)),
            }
        }
        Row::Pair { f, h, del, .. } => (f, 4, files[f as usize].hunks[h as usize].lines[del as usize].old.unwrap_or(0)),
    }
}

fn append_hunk_rows(rows: &mut Vec<Row>, mode: DiffMode, f: u32, h: u32, hunk: &crate::diff::Hunk) {
    match mode {
        DiffMode::Split => rows.extend(hunk.split_rows().map(|r| match r {
            SplitRow::Pair { del, add } => Row::Pair { f, h, del: del as u32, add: add as u32 },
            SplitRow::Line(i) => Row::Line { f, h, i: i as u32 },
        })),
        DiffMode::Unified => rows.extend((0..hunk.lines.len() as u32).map(|i| Row::Line { f, h, i })),
    }
}

fn key_from_slot((f, kind, n): (u32, u8, u32)) -> String {
    match kind {
        0 => format!("df{f}"),
        1 => format!("df{f}.note"),
        2 => format!("df{f}.g{n}"),
        3 => format!("df{f}.c{n}"),
        4 => format!("df{f}.o{n}"),
        6 => format!("df{f}.h{n}"),
        _ => format!("df{f}.n{n}"),
    }
}

/// The unchanged ranges before each hunk of `f` and after its last.
pub(super) fn gaps(f: &FileDiff) -> Vec<Gap> {
    let mut out = Vec::with_capacity(f.hunks.len() + 1);
    let max_end = f.old_len().map(|n| u64::from(n) + 1);
    let clamp = |v: u64| v.min(u64::from(u32::MAX)) as u32;
    let (mut old, mut new) = (1u64, 1u64);
    for h in &f.hunks {
        let first = h.first_u64(Side::Old);
        let target = max_end.map_or(first, |limit| first.min(limit));
        out.push(Gap { old: clamp(old), new: clamp(new), len: Some(clamp(target.saturating_sub(old))) });
        old = h.end_u64(Side::Old);
        new = h.end_u64(Side::New);
    }
    let len = max_end.map(|limit| clamp(limit.saturating_sub(old)));
    out.push(Gap { old: clamp(old), new: clamp(new), len: if f.hunks.is_empty() { Some(0) } else { len } });
    out
}
