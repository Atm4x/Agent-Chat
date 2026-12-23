use super::{ACCENT, BG, EDGE, HOVER, INK, MUTED, PANEL, State, c, col, l, row};
use super::{action_style, icons::Icon};
use crate::{
    change_capture::FileChange,
    store::{ChangeFile, ChangeOperation},
};
use rune::{El, ScrollSpec, TextStyle};
use rune_kit::diff::{
    DiffMode, DiffState, DiffView, FileDiff, Hunk, Line, LineKind, PreparedEmbeddedDiff,
};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Changes {
    chat: Option<String>,
    operations: Vec<ChangeOperation>,
    chosen: Option<i64>,
    files: Vec<ChangeFile>,
    selected_file: Option<String>,
    diff: Option<Rc<RefCell<DiffState>>>,
    no_diff: Option<&'static str>,
    error: Option<String>,
    last_refresh: Option<Instant>,
    split: bool,
    preferred_width: Option<f32>,
    picker: Option<Picker>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Picker {
    Operations,
    Files,
}
impl Changes {
    pub(super) fn open(&self) -> bool {
        self.chat.is_some()
    }
    pub(super) fn close(&mut self) {
        *self = Self { preferred_width: self.preferred_width, ..Self::default() };
    }
    fn reload(&mut self, store: &crate::store::Store) -> bool {
        let Some(chat) = self.chat.as_deref() else {
            return false;
        };
        let latest = match store.desktop_change_operations(chat) {
            Ok(v) => v,
            Err(e) => {
                let changed = self.error.as_deref() != Some(&e);
                self.error = Some(e);
                return changed;
            }
        };
        let changed = self.error.take().is_some() || latest != self.operations;
        self.operations = latest;
        if changed {
            let selected = self
                .chosen
                .filter(|id| self.operations.iter().any(|op| op.id == *id))
                .or_else(|| self.operations.first().map(|op| op.id));
            if let Some(id) = selected {
                self.choose(store, id);
            } else {
                self.chosen = None;
                self.files.clear();
                self.diff = None;
                self.selected_file = None;
                self.no_diff = None;
            }
        }
        changed
    }
    fn choose(&mut self, store: &crate::store::Store, id: i64) {
        let Some(chat) = self.chat.as_deref() else {
            return;
        };
        let Some(op) = self.operations.iter().find(|op| op.id == id) else {
            return;
        };
        let last = self
            .chosen
            .filter(|old| *old == id)
            .and(self.selected_file.take());
        self.chosen = Some(id);
        self.diff = None;
        self.selected_file = None;
        self.no_diff = None;
        match store.desktop_change_files(chat, id, op.source == "patch") {
            Ok(f) => self.files = f,
            Err(e) => {
                self.files.clear();
                self.error = Some(e);
            }
        }
        if let Some(path) = last
            .filter(|p| self.files.iter().any(|f| f.path == *p))
            .or_else(|| self.files.first().map(|f| f.path.clone()))
        {
            self.select_file(store, &path);
        }
    }
    fn select_file(&mut self, store: &crate::store::Store, path: &str) {
        let Some(chat) = self.chat.as_deref() else {
            return;
        };
        let Some(op) = self.operations.iter().find(|op| Some(op.id) == self.chosen) else {
            return;
        };
        if !self.files.iter().any(|f| f.path == path) {
            return;
        }
        self.selected_file = Some(path.to_owned());
        self.diff = None;
        self.no_diff = None;
        self.error = None;
        match store.desktop_change_images(chat, op.id, op.source == "patch", path) {
            Ok(Some(f)) => match change_diff(f) {
                Ok(model) => {
                    if model.hunks.is_empty() {
                        self.no_diff = Some("Bytes unchanged; file metadata may differ.");
                        return;
                    }
                    let mut diff = DiffState::from_prepared_embedded(PreparedEmbeddedDiff::new(
                        model,
                        self.mode(),
                    ));
                    diff.set_wrap(true);
                    self.diff = Some(Rc::new(RefCell::new(diff)));
                }
                Err(reason) => self.no_diff = Some(reason),
            },
            Ok(None) => self.no_diff = Some("This patch step was attempted but is not confirmed."),
            Err(e) => self.error = Some(e),
        }
    }
    fn mode(&self) -> DiffMode {
        if self.split {
            DiffMode::Split
        } else {
            DiffMode::Unified
        }
    }
}
pub(super) fn poll(s: &mut State) -> bool {
    if !s.changes.open() {
        return false;
    }
    if s.changes.chat != s.active {
        s.changes.close();
        return true;
    }
    let now = Instant::now();
    if s.changes
        .last_refresh
        .is_some_and(|last| now.duration_since(last) < Duration::from_secs(1))
    {
        return false;
    }
    s.changes.last_refresh = Some(now);
    s.changes.reload(&s.store)
}
fn translate<'a>(s: &State, english: &'a str, russian: &'a str) -> &'a str {
    if s.language.code() == "ru" {
        russian
    } else {
        english
    }
}
pub(super) fn header(s: &State, chat: &str) -> El {
    use rune::{Shape, canvas};
    let label = translate(s, "File changes", "Изменения файлов");
    let icon = Shape::new()
        .stroke(
            vec![[3., 3.], [13., 3.], [13., 14.], [3., 14.], [3., 3.]],
            1.3,
            c(if s.changes.open() { ACCENT } else { MUTED }),
        )
        .stroke(vec![[5.5, 6.], [9., 6.]], 1.2, c(ACCENT))
        .stroke(vec![[7.25, 4.35], [7.25, 7.65]], 1.2, c(ACCENT))
        .stroke(vec![[7., 10.5], [10.5, 10.5]], 1.2, c(MUTED))
        .view_box(16., 16.);
    let chat = chat.to_owned();
    super::action_style::toolbar_button(label, 34.)
        .key("chat-changes-toggle")
        .child(canvas(icon).size(17., 17.))
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            if s.changes.open() {
                s.changes.close();
                tx.instant();
            } else if s.active.as_deref() == Some(chat.as_str()) {
                s.changes.chat = Some(chat.clone());
                s.changes.reload(&s.store);
                tx.animated();
            }
        })
}
fn choice(text: String, active: bool) -> El {
    row()
        .w_full()
        .min_w(0.)
        .min_h(27.)
        .items_center()
        .px(9.)
        .py(3.)
        .radius(6.)
        .fill(c(if active { HOVER } else { PANEL }))
        .hover(c(HOVER))
        .role("button")
        .focusable(true)
        .press_on_return()
        .label(text.clone())
        .help(text.clone())
        .child(
            l(text, 12., if active { 600. } else { 450. }, INK)
                .truncate()
                .min_w(0.),
        )
}
fn icon_control(icon: Icon, label: &str, key: &str) -> El {
    action_style::toolbar_button(label, 27.)
        .key(key)
        .press_on_return()
        .child(icon.draw(15., INK))
}
fn operation_label(s: &State, op: &ChangeOperation) -> String {
    let source = translate(
        s,
        if op.source == "patch" {
            "Patch"
        } else {
            "Command"
        },
        if op.source == "patch" {
            "Патч"
        } else {
            "Команда"
        },
    );
    format!("{source} #{}", op.id)
}
fn toggle_picker(s: &mut State, p: Picker) {
    s.changes.picker = if s.changes.picker == Some(p) {
        None
    } else {
        Some(p)
    };
}
const DIVIDER: f32 = 7.;

pub(super) fn dock(s: &State, width: f32, sidebar: f32) -> El {
    let open = s.changes.open() && s.active.is_some();
    let workspace = (width - sidebar).max(0.);
    // Keep room for the conversation and composer, including in narrow windows.
    let max = (workspace * 0.64).min(1000.);
    let min = (workspace * 0.40).min(192.);
    let desired = s.changes.preferred_width.unwrap_or((width * 0.21).max(168.)).clamp(min, max);
    let resize_label = translate(s, "Resize changes panel", "Изменить ширину панели");
    // This slot is mounted even while closed. Rune animates its layout width;
    // both the left border and the conversation edge therefore move together.
    row().key("chat-changes-dock").w(0.).min_w(0.).h_full().shrink_by(0.).clip_x()
        .animated_width(
            if open { desired } else { 0. },
            if open { rune::Spring::new(0.28, 0.) } else { rune::Spring::NONE },
        )
        .children(open.then(|| row().w(desired).h_full().shrink_by(0.)
            .child(col().key("chat-changes-resize").w(DIVIDER).h_full().shrink_by(0.)
                .fill(c(PANEL)).border_sides([0., 0., 0., 1.], c(EDGE))
                .hover(c("#474542")).press(c("#55514b"))
                .label(resize_label).role("separator").cursor(rune::Cursor::ResizeEw)
                .on_drag(move |s: &mut State, drag, tx| {
                    match drag.phase {
                        rune::Phase::Down => drag.data = desired,
                        rune::Phase::Move => {
                            s.changes.preferred_width = Some((drag.data - drag.dx).clamp(min, max));
                            tx.instant();
                        }
                        rune::Phase::Up => {}
                    }
                }))
            .child(panel(s, desired))))
}

fn panel(s: &State, width: f32) -> El {
    let changes = &s.changes;
    let operation = changes
        .operations
        .iter()
        .find(|op| Some(op.id) == changes.chosen);
    let history = translate(s, "Choose operation", "Выбрать операцию");
    let file_label = translate(s, "Choose file", "Выбрать файл");
    let mut panel = col()
        .key("chat-changes-panel")
        .grow(1.)
        .min_w(0.)
        .h_full()
        .min_h(0.)
        .fill(c(PANEL))
        .gap(5.)
        .padding(10.)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(4.)
                .child(l(translate(s, "Changes", "Изменения"), 15., 650., INK).grow(1.))
                .children(operation.map(|op| {
                    let control = if width < 265. {
                        icon_control(Icon::FileText, history, "changes-operations-toggle")
                    } else {
                        action_style::text_button(operation_label(s, op), false)
                            .key("changes-operations-toggle").label(history).help(history)
                    };
                    control.press_on_return()
                        .on_press(|s: &mut State| toggle_picker(s, Picker::Operations))
                }))
                .child(
                    icon_control(
                        Icon::Close,
                        translate(s, "Close changes", "Закрыть изменения"),
                        "close-changes-panel",
                    )
                    .on_press(|s: &mut State, tx: &mut rune::Tx| {
                        s.changes.close();
                        tx.instant();
                    }),
                ),
        );
    if let Some(error) = &changes.error {
        panel = panel.child(l(error, 11., 450., "#f0a8a9").wrap());
    }
    let Some(op) = operation else {
        return panel.child(l(
            translate(
                s,
                "No changes recorded yet.",
                "Пока нет записанных изменений.",
            ),
            12.,
            450.,
            MUTED,
        ));
    };
    if changes.picker == Some(Picker::Operations) {
        panel = panel.child(
            col()
                .key("chat-changes-operations")
                .w_full()
                .max_h(125.)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .children(changes.operations.iter().map(|op| {
                    let id = op.id;
                    choice(
                        format!("{} · {}", operation_label(s, op), op.files),
                        changes.chosen == Some(id),
                    )
                    .key(format!("changes-op-{id}"))
                    .on_press(move |s: &mut State| {
                        s.changes.picker = None;
                        s.changes.choose(&s.store, id);
                    })
                })),
        );
    }
    let coverage = if op.coverage == "not_a_repository" {
        Some(translate(
            s,
            "No Git repository in scope.",
            "В выбранной папке нет Git-репозитория.",
        ))
    } else if op.incomplete {
        Some(translate(s, "Partial record", "Неполная запись"))
    } else if op.source == "command" {
        Some(translate(
            s,
            "Observed during command",
            "Замерено во время команды",
        ))
    } else {
        None
    };
    if let Some(coverage) = coverage {
        let detail = if op.source == "command" {
            let origin = translate(
                s,
                "Simultaneous edits may be included.",
                "В замер могли попасть параллельные изменения.",
            );
            format!(
                "{coverage}
{origin}
{}
{}",
                op.workdir.as_deref().unwrap_or("."),
                op.command.as_deref().unwrap_or("")
            )
        } else {
            translate(
                s,
                "Only confirmed patch steps have a diff.",
                "Сравнение доступно только для подтверждённых шагов патча.",
            )
            .to_owned()
        };
        panel = panel.child(l(coverage, 11., 450., MUTED).help(detail));
    }
    if changes.files.is_empty() {
        return panel.child(l(
            translate(
                s,
                "No file changes in the recorded scope.",
                "В записанной области изменений файлов нет.",
            ),
            12.,
            450.,
            MUTED,
        ));
    }

    let selected = changes
        .files
        .iter()
        .find(|f| changes.selected_file.as_deref() == Some(f.path.as_str()));
    let current = selected.map_or(file_label, |f| f.path.as_str());
    let modes = selected
        .and_then(|f| f.before_mode.zip(f.after_mode))
        .filter(|(a, b)| a != b)
        .map(|(a, b)| format!("{a:o} → {b:o}"));
    let selector = action_style::toolbar_button(file_label, 29.)
        .key("changes-files-toggle")
        .w_full()
        .grow(1.)
        .min_w(0.)
        .px(6.)
        .items_start()
        .help(current)
        .press_on_return()
        .child(
            row()
                .w_full()
                .min_w(0.)
                .gap(6.)
                .items_center()
                .child(Icon::File.draw(14., MUTED))
                .child(l(current, 12., 600., INK).grow(1.).min_w(0.).truncate())
                .child(l(changes.files.len().to_string(), 11., 500., MUTED))
                .child(Icon::Down.draw(12., MUTED)),
        )
        .on_press(|s: &mut State| toggle_picker(s, Picker::Files));
    let mode = changes.diff.as_ref().map(|_| {
        let (mode, key, label) = if changes.split {
            (
                DiffMode::Unified,
                "changes-unified",
                translate(s, "Unified diff", "Единая колонка"),
            )
        } else {
            (
                DiffMode::Split,
                "changes-split",
                translate(s, "Side-by-side diff", "Две колонки"),
            )
        };
        icon_control(Icon::Panel, label, key).on_press(move |s: &mut State| {
            s.changes.split = mode == DiffMode::Split;
            if let Some(d) = &s.changes.diff {
                d.borrow_mut().set_mode(mode);
            }
        })
    });
    panel = panel
        .child(
            row()
                .w_full()
                .min_w(0.)
                .gap(4.)
                .items_center()
                .child(selector)
                .children(mode),
        )
        .children(modes.map(|m| l(m, 11., 450., MUTED)));
    if changes.picker == Some(Picker::Files) {
        panel = panel.child(
            col()
                .key("chat-changes-files")
                .w_full()
                .max_h(126.)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .children(changes.files.iter().enumerate().map(|(i, f)| {
                    let path = f.path.clone();
                    let mark = if !f.before_present {
                        "+"
                    } else if !f.after_present {
                        "−"
                    } else if f.state == "attempting" {
                        "?"
                    } else {
                        "~"
                    };
                    choice(
                        format!("{mark}  {path}"),
                        changes.selected_file.as_deref() == Some(path.as_str()),
                    )
                    .key(format!("changes-file-{i}"))
                    .on_press(move |s: &mut State| {
                        s.changes.picker = None;
                        s.changes.select_file(&s.store, &path);
                    })
                })),
        );
    }
    if let Some(error) = changes.no_diff {
        let ru = match error {
            "This patch step was attempted but is not confirmed." => "Шаг патча не подтверждён.",
            "Bytes unchanged; file metadata may differ." => {
                "Байты не изменились; свойства файла могли измениться."
            }
            "Too many lines for the diff preview." => "Слишком много строк для предпросмотра.",
            _ => "Файл нельзя сравнить в предпросмотре.",
        };
        panel = panel.child(l(translate(s, error, ru), 12., 500., MUTED).wrap());
    }
    if let Some(diff) = &changes.diff {
        let mut kit = crate::presentation::kit();
        kit.c.bg_base = c(BG);
        kit.c.layer_01 = c(PANEL);
        kit.c.border_weak = c(EDGE);
        panel = panel.child(
            col().w_full().grow(1.).min_h(0.).clip_rounded(6.).child(
                DiffView::<State>::shared(diff.clone())
                    .key("changes-native-diff")
                    .code_font(TextStyle::new(12., 400.).mono().lh(20.))
                    .scroll_bar(true)
                    .build(s, &kit),
            ),
        );
    }
    panel
}

/// Compare at most 1M line pairs for exact shortest edits. Large edited
/// regions are rendered as one verifiable replacement, not guessed lines.
fn change_diff(f: FileChange) -> Result<FileDiff, &'static str> {
    let missing = "Text preview is unavailable.";
    if f.before_present && f.before.is_none() || f.after_present && f.after.is_none() {
        return Err(missing);
    }
    let a = std::str::from_utf8(f.before.as_deref().unwrap_or_default()).map_err(|_| missing)?;
    let b = std::str::from_utf8(f.after.as_deref().unwrap_or_default()).map_err(|_| missing)?;
    let a = a.split_inclusive('\n').collect::<Vec<_>>();
    let b = b.split_inclusive('\n').collect::<Vec<_>>();
    if a.len().saturating_add(b.len()) > 10_000 {
        return Err("Too many lines for the diff preview.");
    }
    let mut edits = Vec::new();
    #[derive(PartialEq, Eq)]
    enum Kind {
        Keep,
        Remove,
        Add,
    }
    let mut prefix = 0;
    while prefix < a.len().min(b.len()) && a[prefix] == b[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < (a.len() - prefix).min(b.len() - prefix)
        && a[a.len() - suffix - 1] == b[b.len() - suffix - 1]
    {
        suffix += 1;
    }
    for _ in 0..prefix {
        edits.push(Kind::Keep);
    }
    let (n, m) = (a.len() - prefix - suffix, b.len() - prefix - suffix);
    if n.saturating_mul(m) <= 1_000_000 && n > 0 && m > 0 {
        let w = m + 1;
        let mut table = vec![0u32; (n + 1) * w];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                table[i * w + j] = if a[i + prefix] == b[j + prefix] {
                    1 + table[(i + 1) * w + j + 1]
                } else {
                    table[(i + 1) * w + j].max(table[i * w + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n || j < m {
            if i < n && j < m && a[i + prefix] == b[j + prefix] {
                edits.push(Kind::Keep);
                i += 1;
                j += 1;
            } else if i < n && (j == m || table[(i + 1) * w + j] >= table[i * w + j + 1]) {
                edits.push(Kind::Remove);
                i += 1;
            } else {
                edits.push(Kind::Add);
                j += 1;
            }
        }
    } else {
        for _ in 0..n {
            edits.push(Kind::Remove);
        }
        for _ in 0..m {
            edits.push(Kind::Add);
        }
    }
    for _ in 0..suffix {
        edits.push(Kind::Keep);
    }
    let mut windows: Vec<(usize, usize)> = Vec::new();
    for (i, k) in edits.iter().enumerate().filter(|(_, k)| **k != Kind::Keep) {
        let _ = k;
        let (start, end) = (i.saturating_sub(3), (i + 4).min(edits.len()));
        if let Some(last) = windows.last_mut().filter(|last| last.1 >= start) {
            last.1 = end;
        } else {
            windows.push((start, end));
        }
    }
    let mut old = 0usize;
    let mut new = 0usize;
    let mut cursor = 0;
    let mut hunks = Vec::new();
    for (start, end) in windows {
        for k in &edits[cursor..start] {
            old += usize::from(*k != Kind::Add);
            new += usize::from(*k != Kind::Remove);
        }
        let base = (old, new);
        let mut lines = Vec::with_capacity(end - start);
        for k in &edits[start..end] {
            let (kind, ol, nl, text) = match k {
                Kind::Keep => {
                    old += 1;
                    new += 1;
                    (
                        LineKind::Context,
                        Some(old as u32),
                        Some(new as u32),
                        a[old - 1],
                    )
                }
                Kind::Remove => {
                    old += 1;
                    (LineKind::Removed, Some(old as u32), None, a[old - 1])
                }
                Kind::Add => {
                    new += 1;
                    (LineKind::Added, None, Some(new as u32), b[new - 1])
                }
            };
            let mut line = Line::new(
                kind,
                ol,
                nl,
                text.strip_suffix("\r\n")
                    .or_else(|| text.strip_suffix('\n'))
                    .unwrap_or(text),
            );
            line.no_newline = !text.ends_with('\n');
            lines.push(line);
        }
        let (old_count, new_count) = ((old - base.0) as u32, (new - base.1) as u32);
        hunks.push(Hunk::from_validated_lines(
            base.0 as u32 + u32::from(old_count > 0),
            old_count,
            base.1 as u32 + u32::from(new_count > 0),
            new_count,
            String::new(),
            lines,
        ));
        cursor = end;
    }
    Ok(FileDiff::from_validated_hunks(
        f.before_present.then(|| f.path.clone()),
        f.after_present.then_some(f.path),
        hunks,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn change_audit_real_rune_drawer_and_numbered_hunks() {
        let examples = FileChange {
            path: "test.rs".into(),
            before_present: true,
            after_present: true,
            before: Some(b"a\nb\nc\n".to_vec()),
            after: Some(b"a\nnew\nc\n".to_vec()),
        };
        let model = change_diff(examples).unwrap();
        let lines = &model.hunks[0].lines;
        assert_eq!(lines[1].old, Some(2));
        assert_eq!(lines[1].new, None);
        assert_eq!(lines[2].old, None);
        assert_eq!(lines[2].new, Some(2));
        let store =
            crate::store::Store::open_with_desktop(std::path::Path::new(":memory:"), true).unwrap();
        let a = store.connect("changes-fixture", "Дифы", None).unwrap();
        let cwd =
            crate::project_context::canonical_directory(&std::env::current_dir().unwrap()).unwrap();
        store
            .set_project_root("changes-fixture", Some(&cwd))
            .unwrap();
        let id = store
            .fixture_command_diff("changes-fixture", &a.session_token)
            .unwrap();
        for width in [1120., 400.] {
            let mut s = State::new(store.clone(), "fixture".into());
            s.language = super::super::UiLanguage::Russian;
            s.select("changes-fixture".into());
            let mut rt = rune::Runtime::new(
                s,
                super::super::view,
                (width, 720.),
                rune::Env::new(true, 1.),
            );
            fn click(rt: &mut rune::Runtime<State>, key: &str) {
                let [x, y, w, h] = rt
                    .elements()
                    .iter()
                    .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                    .unwrap_or_else(|| panic!("missing {key}"))
                    .rect;
                rt.pointer_down(x + w / 2., y + h / 2.);
                rt.pointer_up(x + w / 2., y + h / 2.);
                for _ in 0..15 {
                    rt.frame(0.016);
                }
            }
            let has = |rt: &rune::Runtime<State>, key: &str| {
                rt.elements()
                    .iter()
                    .any(|e| !e.exiting && e.key.as_deref() == Some(key))
            };
            for _ in 0..10 {
                rt.frame(0.016);
            }
            let bounds = |rt: &rune::Runtime<State>, key: &str| {
                rt.elements()
                    .into_iter()
                    .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                    .unwrap()
                    .rect
            };
            let closed_center = bounds(&rt, "chat-center");
            let header = bounds(&rt, "chat-header");
            let toggle = bounds(&rt, "chat-changes-toggle");
            let workspace = bounds(&rt, "chat-workspace");
            let composer = bounds(&rt, "composer-frame");
            let [x, y, w, h] = bounds(&rt, "chat-changes-toggle");
            let capture = |rt: &mut rune::Runtime<State>, name: &str, key: &str| {
                if let Some(dir) = std::env::var_os("AGENT_CHAT_CHANGES_CAPTURE_DIR") {
                    let file = std::path::PathBuf::from(dir).join(format!("{name}-{width}.png"));
                    let mut painter = rune::render::cpu_boot::CpuPainter::new(1);
                    painter
                        .capture_subtree(rt, key)
                        .unwrap()
                        .with_rgba(|w, h, bytes| {
                            image::save_buffer(file, bytes, w, h, image::ColorType::Rgba8).unwrap()
                        })
                        .unwrap();
                }
            };
            capture(&mut rt, "chat-changes-closed", "kit-root");
            rt.pointer_down(x + w / 2., y + h / 2.);
            rt.pointer_up(x + w / 2., y + h / 2.);
            rt.frame(0.004);
            let first = bounds(&rt, "chat-changes-dock");
            assert_eq!(bounds(&rt, "chat-header"), header);
            assert_eq!(bounds(&rt, "chat-changes-toggle"), toggle);
            for _ in 0..6 {
                rt.frame(0.016);
            }
            let middle = bounds(&rt, "chat-changes-dock");
            assert_eq!(bounds(&rt, "chat-header"), header);
            assert_eq!(bounds(&rt, "chat-changes-toggle"), toggle);
            assert!(bounds(&rt, "chat-center")[2] < closed_center[2]);
            capture(&mut rt, "chat-changes-slide-in", "kit-root");
            for _ in 0..32 {
                rt.frame(0.016);
            }
            let last = bounds(&rt, "chat-changes-dock");
            let expected_width = if width == 1120. {235.2} else {168.};
            assert!((last[2] - expected_width).abs() < 0.5, "unexpected initial width: {last:?}");
            assert!(first[0] > middle[0] && middle[0] > last[0] + 1.,
                "{first:?} -> {middle:?} -> {last:?}");
            let check_layout = |rt: &rune::Runtime<State>| {
                assert_eq!(bounds(rt, "chat-header"), header);
                assert_eq!(bounds(rt, "chat-changes-toggle"), toggle);
                let center = bounds(rt, "chat-center");
                let panel = bounds(rt, "chat-changes-panel");
                let dock = bounds(rt, "chat-changes-dock");
                let editor = bounds(rt, "composer-frame");
                assert!((dock[0] + dock[2] - width).abs() < 0.5);
                assert!((center[0] + center[2] - dock[0]).abs() < 0.5);
                assert!((panel[1] - workspace[1]).abs() < 0.5,
                    "panel intrudes into header: {panel:?}, {workspace:?}");
                assert!((panel[3] - workspace[3]).abs() < 0.5,
                    "panel does not fill the workspace: {panel:?}, {workspace:?}");
                assert!(editor[2] < composer[2] && editor[0] + editor[2] < dock[0]);
            };
            check_layout(&rt);
            let gutter_cells = |rt: &rune::Runtime<State>, key: &str| {
                rt.elements().into_iter()
                    .filter(|e| !e.exiting && e.path.contains("changes-native-diff/")
                        && e.path.contains("/gutter/") && e.key.as_deref() == Some(key))
                    .count()
            };
            assert_eq!(gutter_cells(&rt, "no"), 0, "added file has no old numbers");
            assert!(gutter_cells(&rt, "nn") > 0);
            capture(&mut rt, "chat-changes-open", "kit-root");
            let drag = |rt: &mut rune::Runtime<State>, dx: f32| {
                let [x,y,w,h] = bounds(rt, "chat-changes-resize");
                let (x,y) = (x+w/2.,y+h/2.);
                rt.pointer_move(x,y);
                rt.pointer_down(x,y);
                rt.pointer_move(x+dx,y);
                rt.frame(0.016);
                let held = bounds(rt, "chat-changes-dock");
                rt.pointer_up(x+dx,y);
                for _ in 0..15 {rt.frame(0.016);}
                assert_eq!(bounds(rt, "chat-changes-dock"), held);
                check_layout(rt);
                held
            };
            let grow_by = if width == 1120. {235.2} else {53.};
            let wider = drag(&mut rt, -grow_by);
            assert!(wider[2] > last[2] + 10., "{last:?} -> {wider:?}");
            capture(&mut rt, "chat-changes-resized", "kit-root");
            assert!((wider[2] - (last[2] + grow_by)).abs() < 0.5);
            let narrower = drag(&mut rt, grow_by + 24.);
            assert!(narrower[2] < last[2] - 5.);
            println!("Changes width {width}: {:.1} -> {:.1} -> {:.1}", last[2], wider[2], narrower[2]);
            assert_eq!(rt.state.changes.mode(), DiffMode::Unified);
            println!(
                "drawer {width}: x {:.1} -> {:.1} -> {:.1}, height {:.1}",
                first[0], middle[0], last[0], last[3]
            );
            assert!(has(&rt, "chat-changes-panel"));
            assert!(!has(&rt, "chat-changes-operations"));
            assert!(!has(&rt, "chat-changes-files"));
            click(&mut rt, "changes-operations-toggle");
            assert!(has(&rt, &format!("changes-op-{id}")));
            click(&mut rt, &format!("changes-op-{id}"));
            assert!(!has(&rt, "chat-changes-operations"));
            assert!(has(&rt, "changes-native-diff"));
            click(&mut rt, "changes-files-toggle");
            click(&mut rt, "changes-file-1");
            assert!(!has(&rt, "chat-changes-files"));
            assert_eq!(
                rt.state.changes.selected_file.as_deref(),
                Some("src/chat.rs")
            );
            assert!(gutter_cells(&rt, "no") > 0, "modified file retains old numbers");
            assert!(gutter_cells(&rt, "nn") > 0, "modified file retains new numbers");
            click(&mut rt, "changes-split");
            assert_eq!(rt.state.changes.mode(), DiffMode::Split);
            click(&mut rt, "changes-unified");
            assert_eq!(rt.state.changes.mode(), DiffMode::Unified);
            capture(&mut rt, "chat-changes", "chat-changes-panel");
            let lines = |side: &str| {
                (0..180)
                    .map(|i| {
                        format!(
                            "{side} line {i:03}
"
                        )
                    })
                    .collect::<String>()
                    .into_bytes()
            };
            let model = change_diff(FileChange {
                path: "long.rs".into(),
                before_present: true,
                after_present: true,
                before: Some(lines("old")),
                after: Some(lines("new")),
            })
            .unwrap();
            rt.update(move |s, _| {
                s.changes.diff = Some(Rc::new(RefCell::new(DiffState::from_prepared_embedded(
                    PreparedEmbeddedDiff::new(model, DiffMode::Unified),
                ))))
            });
            for _ in 0..24 {
                rt.frame(0.016);
            }
            let tall = bounds(&rt, "chat-changes-panel")[3];
            assert!((tall - workspace[3]).abs() < 0.5);
            let scroll = rt
                .elements()
                .into_iter()
                .find(|e| {
                    e.path.contains("changes-native-diff/") && e.key.as_deref() == Some("scroll")
                })
                .unwrap();
            let [x, y, w, h] = scroll.rect;
            let max = rt.scroll_max_f64(&scroll.path).unwrap().1;
            assert!(max > 300., "long fixture should overflow: {max}");
            let before = rt.scroll_offset_f64(&scroll.path).unwrap().1;
            rt.wheel(x + w / 2., y + h / 2., -300.);
            for _ in 0..30 {
                rt.frame(0.016);
            }
            let scrolled = (rt.scroll_offset_f64(&scroll.path).unwrap().1 - before).abs();
            assert!(scrolled > 20., "long diff viewer did not scroll");
            println!(
                "long diff: {:.1}px panel, {:.1}px internal scroll",
                tall, scrolled
            );
            click(&mut rt, "close-changes-panel");
            assert!(!has(&rt, "chat-changes-panel"));
            assert_eq!(bounds(&rt, "chat-header"), header);
            for _ in 0..28 {rt.frame(0.016);}
            assert_eq!(bounds(&rt, "chat-center"), closed_center);
            click(&mut rt, "chat-changes-toggle");
            for _ in 0..28 {rt.frame(0.016);}
            assert!((bounds(&rt, "chat-changes-dock")[2] - narrower[2]).abs() < 0.5);
            check_layout(&rt);
        }
    }
}
