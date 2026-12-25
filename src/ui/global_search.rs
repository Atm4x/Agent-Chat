use super::{
    ACCENT, BG, INK, MUTED, PANEL, ScrollSpec, State, TextEdit, TextStyle, UiLanguage,
    action_style, c, col, icons::Icon, l, row, text_input,
};
use crate::store::{GlobalLane, Hit, SearchGroup};
use rune::{El, Key, KeyEvent, Tx};
use std::time::{Duration, Instant};

const INPUT: &str = "global-search-input";
const WAKE: rune::WakeKey = rune::WakeKey::new(0x474c4f4253454152);

#[derive(Default)]
pub(super) struct GlobalSearch {
    open: bool,
    input: TextEdit,
    group: Option<SearchGroup>,
    lane: Option<GlobalLane>,
    pending: Option<(u64, Mode)>,
    hits: Vec<Hit>,
    more: bool,
    cursor: usize,
    cursors: Vec<Option<Hit>>,
    seen: String,
    debounce: Option<Instant>,
    error: bool,
    pub target: Option<Hit>,
}
#[derive(Clone, Copy)]
enum Mode {
    Replace,
    More,
    Previous,
    Reveal,
}
impl GlobalSearch {
    fn group(&self) -> SearchGroup {
        self.group.unwrap_or(SearchGroup::Messages)
    }
    fn clear(&mut self) {
        if let Some(lane) = &self.lane {
            lane.cancel();
        }
        self.pending = None;
        self.hits.clear();
        self.more = false;
        self.cursor = 0;
        self.cursors.clear();
        self.error = false;
        self.debounce = None;
    }
}
fn loc(s: &State, en: &'static str, ru: &'static str) -> &'static str {
    if s.language == UiLanguage::Russian {
        ru
    } else {
        en
    }
}
fn toggle(s: &mut State, tx: &mut Tx) {
    if s.global_search.open {
        s.global_search.open = false;
        s.global_search.clear();
        s.global_search.seen.clear();
        tx.cancel_wake(WAKE);
        tx.focus("global-search-toggle", true);
    } else {
        s.pool_ui.chat_list = false;
        s.global_search.open = true;
        tx.focus(INPUT, true);
    }
    tx.instant();
}
pub(super) fn key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    if e.mods.ctrl
        && e.mods.shift
        && !e.mods.alt
        && !e.mods.logo
        && !e.mods.cmd
        && (e.is_command('f') || matches!(&e.key,Key::Text(x) if x.eq_ignore_ascii_case("f")))
        && s.controls.is_none()
        && s.pool_ui.modal.is_none()
        && !s.pool_ui.panel
    {
        if !tx.key_repeat() {
            toggle(s, tx);
        }
        true
    } else if s.global_search.open && e.key == Key::Escape {
        toggle(s, tx);
        true
    } else {
        false
    }
}
fn submit(s: &mut State, mode: Mode, exact: Option<Hit>, tx: &mut Tx) {
    let g = &mut s.global_search;
    let phrase = g.input.text.trim().to_owned();
    if phrase.is_empty() {
        return;
    }
    g.error = false;
    let result = (|| {
        if g.lane.is_none() {
            g.lane = Some(s.store.global_search_lane()?);
        }
        let before = match mode {
            Mode::More => g.hits.last().cloned(),
            Mode::Previous => g
                .cursors
                .get(g.cursors.len().saturating_sub(2))
                .cloned()
                .flatten(),
            _ => None,
        };
        g.lane
            .as_ref()
            .unwrap()
            .submit(g.group(), phrase, before, exact)
    })();
    match result {
        Ok(id) => g.pending = Some((id, mode)),
        Err(_) => g.error = true,
    }
    tx.instant();
    tx.wake_after_key(WAKE, Duration::from_millis(32));
}

pub(super) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    if !s.global_search.open {
        return false;
    }
    let now = Instant::now();
    if s.global_search.input.text != s.global_search.seen {
        let g = &mut s.global_search;
        g.clear();
        g.seen = g.input.text.clone();
        if !g.seen.trim().is_empty() {
            g.debounce = Some(now + Duration::from_millis(180));
            tx.wake_after_key(WAKE, Duration::from_millis(180));
        }
        tx.instant();
        return true;
    }
    if s.global_search.debounce.is_some_and(|at| at <= now) {
        s.global_search.debounce = None;
        submit(s, Mode::Replace, None, tx);
        return true;
    }
    if s.global_search.debounce.is_some() {
        tx.wake_after_key(
            WAKE,
            s.global_search
                .debounce
                .unwrap()
                .saturating_duration_since(now),
        );
    }
    let Some((id, mode)) = s.global_search.pending else {
        return false;
    };
    let Some(reply) = s.global_search.lane.as_ref().and_then(GlobalLane::take) else {
        tx.wake_after_key(WAKE, Duration::from_millis(32));
        return false;
    };
    if id != reply.id {
        return false;
    }
    s.global_search.pending = None;
    match reply.result {
        Ok(mut page) if matches!(mode, Mode::Reveal) => {
            if let Some(hit) = page.hits.pop() {
                if !s.store.global_hit_exists(&hit) {
                    s.global_search.error = true;
                    s.global_search.hits.retain(|h| {
                        h.chat != hit.chat || h.id != hit.id || h.artifact != hit.artifact
                    });
                } else {
                    let mid = hit.id;
                    let artifact = hit.artifact.clone();
                    let chat = hit.chat.clone();
                    s.select(chat.clone());
                    s.global_search.target = Some(hit);
                    if mid > 0 {
                        s.reveal_history_search_result(mid, tx);
                    }
                    if let Some(id) = artifact {
                        super::artifacts::reveal_searched_artifact(s, &chat, &id);
                    }
                    toggle(s, tx);
                }
            } else {
                s.global_search.hits.clear();
                s.global_search.more = false;
                s.global_search.error = true;
            }
        }
        Ok(page) => {
            let g = &mut s.global_search;
            g.more = page.more;
            match mode {
                Mode::Replace => {
                    g.cursors.clear();
                    g.cursors.push(None);
                }
                Mode::More => {
                    let last = g.hits.last().cloned();
                    g.cursors.push(last);
                }
                Mode::Previous => {
                    g.cursors.pop();
                }
                Mode::Reveal => unreachable!(),
            }
            g.hits = page.hits;
            g.cursor = 0;
        }
        Err(_) => s.global_search.error = true,
    }
    tx.instant();
    true
}

pub(super) fn launcher(s: &State) -> El {
    let title = loc(
        s,
        "Search all chats (Ctrl+Shift+F)",
        "Поиск по всем чатам (Ctrl+Shift+F)",
    );
    action_style::toolbar_button(title, 32.)
        .key("global-search-toggle")
        .press_on_return()
        .child(Icon::Search.draw(17., INK))
        .on_press(toggle)
}
pub(super) fn dialog(s: &State, viewport: (f32, f32), k: &rune_kit::Kit, overlays: &mut Vec<El>) {
    if !s.global_search.open {
        return;
    }
    let width = (viewport.0 - 28.).clamp(240., 760.);
    let mut surface = k.clone();
    surface.c.layer_01 = c(PANEL);
    rune_kit::Dialog::new(
        "all-chat-search",
        loc(s, "Search all chats", "Поиск по всем чатам"),
    )
    .open(true)
    .width(width)
    .height((viewport.1 * 0.72).clamp(250., 540.))
    .header(false)
    .child(panel(s, width, viewport.1))
    .on_close(|s: &mut State| {
        s.global_search.open = false;
        s.global_search.clear();
        s.global_search.seen.clear();
    })
    .build(&surface, overlays);
}

fn snippet(cxt: &[String; 3], _max: f32) -> El {
    let line = cxt.concat();
    let start = cxt[0].len();
    let end = start + cxt[1].len();
    l(&line, 13., 450., INK)
        .w_full()
        .min_w(0.)
        .truncate()
        .spans([rune::Span::new(start, end).underline(c("#e2b461"))])
        .help(line)
}

fn group_title(s: &State, g: SearchGroup) -> &'static str {
    match g {
        SearchGroup::Messages => loc(s, "Messages", "Сообщения"),
        SearchGroup::Tools => loc(s, "Commands and output", "Команды и вывод"),
        SearchGroup::Artifacts => loc(s, "Text artifacts", "Текстовые артефакты"),
    }
}

pub(super) fn panel(s: &State, width: f32, height: f32) -> El {
    let g = &s.global_search;
    let caption = loc(s, "Search all chats", "Поиск по всем чатам");
    let tabs = row()
        .key("global-search-tabs")
        .w_full()
        .min_w(0.)
        .gap(14.)
        .flex_wrap()
        .children(
            [
                SearchGroup::Messages,
                SearchGroup::Tools,
                SearchGroup::Artifacts,
            ]
            .into_iter()
            .map(|group| {
                let selected = group == g.group();
                let name = group_title(s, group);
                row()
                    .key(format!("global-search-group-{group:?}"))
                    .gap(3.)
                    .min_h(34.)
                    .items_center()
                    .radius(3.)
                    .px(8.)
                    .hover(c(BG))
                    .border_sides([0., 0., if selected { 2. } else { 0. }, 0.], c(ACCENT))
                    .role("tab")
                    .label(name)
                    .focusable(true)
                    .press_on_return()
                    .child(l(
                        name,
                        13.,
                        if selected { 650. } else { 500. },
                        if selected { INK } else { MUTED },
                    ))
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        if s.global_search.group() != group {
                            s.global_search.group = Some(group);
                            s.global_search.clear();
                            submit(s, Mode::Replace, None, tx);
                        }
                    })
            }),
        );
    let status = if g.error {
        Some(loc(
            s,
            "Search changed or is unavailable. Try again.",
            "Поиск недоступен или результат изменился. Повторите поиск.",
        ))
    } else if g.pending.is_some() || g.debounce.is_some() {
        Some(loc(s, "Searching…", "Ищем…"))
    } else if g.input.text.trim().is_empty() {
        Some(loc(
            s,
            "Search locally in current and archived chats.",
            "Локальный поиск по текущим и архивным чатам.",
        ))
    } else if g.hits.is_empty() {
        Some(loc(s, "No matches", "Ничего не найдено"))
    } else {
        None
    };
    col()
        .key("global-search-panel")
        .w_full()
        .min_w(0.)
        .px(18.)
        .py(14.)
        .gap(9.)
        .child(
            row()
                .w_full()
                .min_w(0.)
                .gap(7.)
                .items_center()
                .child(
                    text_input(&g.input, TextStyle::new(13., 400.))
                        .key(INPUT)
                        .label(caption)
                        .grow(1.)
                        .min_w(0.)
                        .padding(8.)
                        .color(c(INK))
                        .fill(c(BG))
                        .radius(14.)
                        .placeholder(caption, c(MUTED))
                        .on_edit(|s: &mut State| &mut s.global_search.input)
                        .on_input_key(|s: &mut State, e, tx| {
                            if e.key == Key::Enter {
                                if !tx.key_repeat() {
                                    if s.global_search.input.text == s.global_search.seen
                                        && s.global_search.pending.is_none()
                                        && let Some(hit) = s
                                            .global_search
                                            .hits
                                            .get(s.global_search.cursor)
                                            .cloned()
                                    {
                                        submit(s, Mode::Reveal, Some(hit), tx);
                                    } else {
                                        s.global_search.seen = s.global_search.input.text.clone();
                                        s.global_search.clear();
                                        submit(s, Mode::Replace, None, tx);
                                    }
                                }
                                true
                            } else if matches!(e.key, Key::Up | Key::Down)
                                && !s.global_search.hits.is_empty()
                                && s.global_search.pending.is_none()
                            {
                                let g = &mut s.global_search;
                                g.cursor = if e.key == Key::Up {
                                    g.cursor.checked_sub(1).unwrap_or(g.hits.len() - 1)
                                } else {
                                    (g.cursor + 1) % g.hits.len()
                                };
                                tx.scroll_center_unless_visible_in_instant(
                                    "global-search-results",
                                    format!("global-result-{}", g.cursor),
                                );
                                true
                            } else if e.key == Key::Escape {
                                toggle(s, tx);
                                true
                            } else {
                                false
                            }
                        }),
                )
                .child(
                    action_style::toolbar_button(loc(s, "Close", "Закрыть"), 27.)
                        .key("global-search-close")
                        .press_on_return()
                        .child(Icon::Close.draw(15., MUTED))
                        .on_press(toggle),
                ),
        )
        .child(tabs)
        .children((g.group() == SearchGroup::Artifacts).then(|| {
            l(
                loc(
                    s,
                    "Unchanged UTF-8 files up to 256 KiB; missing or changed files are excluded.",
                    "Неизменённые файлы UTF-8 до 256 КиБ; отсутствующие и изменённые исключены.",
                ),
                11.,
                400.,
                MUTED,
            )
        }))
        .children(status.map(|message| l(message, 12., 400., MUTED)))
        .children((!g.hits.is_empty()).then(|| {
            col()
                .key("global-search-results")
                .w_full()
                .min_w(0.)
                .gap(3.)
                .max_h((height * 0.72 - 136.).clamp(95., 390.))
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .children(g.hits.iter().enumerate().map(|(i, hit)| {
                    let target = hit.clone();
                    action_style::toolbar_button(loc(s, "Open match", "Открыть совпадение"), 29.)
                        .w_full()
                        .min_h(if hit.artifact.is_some() { 72. } else { 58. })
                        .min_w(0.)
                        .px(11.)
                        .py(7.)
                        .gap(4.)
                        .items_start()
                        .key(format!("global-result-{i}"))
                        .fill(c(if i == g.cursor { BG } else { "#00000000" }))
                        .press_on_return()
                        .label(format!("{} · {}", hit.name, hit.context.concat()))
                        .child(
                            row()
                                .w_full()
                                .gap(10.)
                                .items_center()
                                .child(l(&hit.name, 14., 650., INK).grow(1.).min_w(0.).truncate())
                                .children(hit.time.as_ref().map(|time| {
                                    l(time, 11., 450., MUTED)
                                        .key(format!("global-result-time-{i}"))
                                        .shrink()
                                })),
                        )
                        .children(
                            hit.artifact
                                .as_ref()
                                .map(|_| l(&hit.label, 11., 500., MUTED).w_full().truncate()),
                        )
                        .child(snippet(&hit.context, width.min(720.)))
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            submit(s, Mode::Reveal, Some(target.clone()), tx)
                        })
                }))
        }))
        .children((g.more || g.cursors.len() > 1).then(|| {
            row()
                .gap(6.)
                .children((g.cursors.len() > 1).then(|| {
                    action_style::text_button(
                        loc(s, "Previous results", "Предыдущие результаты"),
                        false,
                    )
                    .disabled(g.pending.is_some())
                    .press_on_return()
                    .on_press(|s: &mut State, tx: &mut Tx| submit(s, Mode::Previous, None, tx))
                }))
                .children(g.more.then(|| {
                    action_style::text_button(loc(s, "More results", "Ещё результаты"), false)
                        .disabled(g.pending.is_some())
                        .press_on_return()
                        .on_press(|s: &mut State, tx: &mut Tx| submit(s, Mode::More, None, tx))
                }))
        }))
}

pub(super) fn is_target(s: &State, mid: i64) -> bool {
    if s.history_search
        && let Some(local) = s.search_cursor.and_then(|i| s.search_results.get(i))
    {
        return local.id == mid;
    }
    s.global_search
        .target
        .as_ref()
        .is_some_and(|h| h.id == mid && s.active.as_deref() == Some(h.chat.as_str()))
}
pub(super) fn emphasize(s: &State, mid: i64, body: El) -> El {
    if is_target(s, mid) {
        body.border(1.25, c("#bf9653"))
            .shadow(0., 6., c("#bf965345"))
    } else {
        body
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    fn settle(rt: &mut rune::Runtime<State>) {
        for _ in 0..28 {
            rt.frame(0.016);
        }
    }
    fn wait(rt: &mut rune::Runtime<State>, done: impl Fn(&State) -> bool) {
        let until = Instant::now() + Duration::from_secs(8);
        loop {
            rt.update(|s, tx| {
                poll(s, tx);
            });
            rt.frame(0.016);
            if done(&rt.state) {
                return;
            }
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(6));
        }
    }
    fn click(rt: &mut rune::Runtime<State>, key: &str) {
        let [x, y, w, h] = rt
            .elements()
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .expect(key)
            .rect;
        rt.pointer_down(x + w / 2., y + h / 2.);
        rt.pointer_up(x + w / 2., y + h / 2.);
        rt.frame(0.016);
    }
    fn capture(rt: &mut rune::Runtime<State>, key: &str, file: &str) {
        if std::env::var_os("AGENT_CHAT_GLOBAL_SEARCH_CAPTURE").is_none() {
            return;
        }
        let mut painter = rune::render::cpu_boot::CpuPainter::new(1);
        painter
            .capture_subtree(rt, key)
            .unwrap()
            .with_rgba(|w, h, bytes| {
                image::save_buffer(file, bytes, w, h, image::ColorType::Rgba8).unwrap()
            })
            .unwrap();
    }
    #[test]
    fn native_global_search_reveals_old_folded_foreign_message() {
        let dir = std::path::PathBuf::from("target")
            .join(format!("global-search-ui-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("fixture.sqlite3")).unwrap();
        store.connect("a", "Текущий чат", None).unwrap();
        store.connect("b", "Старый чат", None).unwrap();
        store.send_user("a", "Обычное сообщение").unwrap();
        let mid = store
            .send_user(
                "b",
                &format!(
                    "{}\nСтарая Искомая фраза",
                    "Строка длинного текста\n".repeat(90)
                ),
            )
            .unwrap();
        for n in 0..90 {
            store
                .send_user("b", &format!("Более свежая запись {n}"))
                .unwrap();
        }
        let mut state = State::new(store.clone(), "fixture".into());
        state.language = UiLanguage::Russian;
        state.select("a".into());
        let mut rt = rune::Runtime::new(
            state,
            super::super::view,
            (900., 720.),
            rune::Env::new(true, 1.),
        );
        settle(&mut rt);
        let local = store
            .send_user("a", "Точная локальная фраза про обновление")
            .unwrap();
        let latest = store
            .send_user("a", "Вторая локальная фраза для проверки")
            .unwrap();
        store
            .send_user(
                "b",
                "Проверка обновления: результаты сверены с предыдущим запуском.",
            )
            .unwrap();
        store
            .send_user(
                "a",
                "Проверка завершена. Исправление подтверждено повторным замером.",
            )
            .unwrap();
        store
            .send_user(
                "b",
                "Повторная проверка не обнаружила расхождений в контрольных данных.",
            )
            .unwrap();
        store
            .send_user(
                "a",
                "В отчёте отмечено: проверка двух сценариев завершилась успешно.",
            )
            .unwrap();
        let third = store.send_user("a", "Третья локальная фраза").unwrap();
        let mut call: crate::local_tool::Call =
            serde_json::from_str(&super::super::history_ui_tests::fixture_call(0).text).unwrap();
        call.stdout = "Проверка: инструмент завершился с кодом 0.".into();
        store.fixture_history_tool_run("b", &serde_json::to_string(&call).unwrap(), 1);
        let document = crate::store::ArtifactDraft::new(
            "result.md",
            "Проверка: данные совпали с контрольной таблицей."
                .as_bytes()
                .to_vec(),
        )
        .unwrap();
        store
            .send_user_composed_with_artifacts("b", None, "Отчёт", &[], None, &[document])
            .unwrap();
        rt.update(|s, tx| {
            s.refresh_from_poll(tx);
        });
        settle(&mut rt);
        let frame = rt.elements();
        let geom = |key: &str| {
            frame
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap()
                .rect
        };
        let new_chat = geom("pool-new-chat");
        let launcher = geom("global-search-toggle");
        let right = geom("history-search-toggle");
        assert!(
            launcher[0] >= new_chat[0] + new_chat[2] - 1. && (launcher[1] - new_chat[1]).abs() < 8.
        );
        assert!(right[0] > 450.);
        click(&mut rt, "history-search-toggle");
        rt.update(|s, tx| {
            s.search_input.replace_text("локальная фраза");
            tx.focus("history-search-input", true);
        });
        settle(&mut rt);
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: rune::Mods::default(),
        });
        rt.frame(0.016);
        let until = Instant::now() + Duration::from_secs(8);
        while rt.state.search_pending.is_some() {
            rt.update(|s, tx| {
                s.poll_history_search(tx);
            });
            rt.frame(0.016);
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(6));
        }
        assert_eq!(
            rt.state
                .search_results
                .iter()
                .map(|h| h.id)
                .collect::<Vec<_>>(),
            [third, latest, local]
        );
        assert_eq!(rt.state.search_cursor, Some(0));
        click(&mut rt, "history-search-next");
        settle(&mut rt);
        assert!(is_target(&rt.state, latest));
        click(&mut rt, "history-search-prev");
        settle(&mut rt);
        assert!(is_target(&rt.state, third));
        rt.update(|_, tx| tx.focus("history-search-input", true));
        settle(&mut rt);
        for id in [latest, local, third] {
            rt.key(KeyEvent {
                key: Key::Enter,
                mods: rune::Mods::default(),
            });
            rt.frame(0.016);
            settle(&mut rt);
            assert!(is_target(&rt.state, id), "Enter cycle did not reach {id}");
        }
        let geometry = |r: &rune::Runtime<State>| {
            r.elements()
                .into_iter()
                .filter(|e| !e.exiting && e.key.as_ref().is_some_and(|k| k.starts_with("msg-")))
                .map(|e| (e.key.unwrap(), e.target))
                .collect::<Vec<_>>()
        };
        let marked = geometry(&rt);
        assert!(!marked.is_empty());
        rt.update(|s, _| s.search_cursor = None);
        settle(&mut rt);
        assert_eq!(
            geometry(&rt),
            marked,
            "paint highlight changed the transcript geometry"
        );
        rt.update(|s, _| s.search_cursor = Some(0));
        settle(&mut rt);
        assert!(
            rt.elements()
                .iter()
                .all(|e| e.key.as_deref() != Some("global-search-highlight"))
        );
        let frame = rt.elements();
        let local_popup_key = rune_kit::headless::content_key("local-chat-search");
        let bar = frame
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(local_popup_key.as_str()))
            .unwrap()
            .rect;
        assert!(bar[1] > right[1] + right[3]);
        capture(
            &mut rt,
            &rune_kit::headless::content_key("local-chat-search"),
            "target/current-chat-search.png",
        );
        click(&mut rt, "history-search-toggle");
        assert!(!rt.state.history_search);
        settle(&mut rt);
        // Sample the identical transcript pixels before the modal scrim is mounted.
        // Nearby pixels are not interchangeable: a glyph can lie a few pixels away.
        let mut background_painter=rune::render::cpu_boot::CpuPainter::new(1);
        let background=background_painter.capture_subtree(&mut rt,"kit-root").unwrap()
            .with_rgba(|w,h,b|(w,h,b.to_vec())).unwrap();
        click(&mut rt, "global-search-toggle");
        assert!(rt.state.global_search.open);
        settle(&mut rt);
        rt.update(|s, _| s.global_search.input.replace_text("БОЛЕЕ свежая запись"));
        wait(&mut rt, |s| !s.global_search.hits.is_empty());
        rt.update(|_, tx| tx.focus(INPUT, true));
        settle(&mut rt);
        rt.key(KeyEvent {
            key: Key::Down,
            mods: rune::Mods::default(),
        });
        rt.frame(0.016);
        assert_eq!(rt.state.global_search.cursor, 1);
        rt.update(|s, _| s.global_search.input.replace_text("ИСКОМАЯ фраза"));
        wait(&mut rt, |s| {
            s.global_search.hits.first().is_some_and(|h| h.id == mid)
        });
        settle(&mut rt);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_ref().is_some_and(|t| t.contains("Искомая фраза")))
        );
        let frame = rt.elements();
        let dialog = frame
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("all-chat-search-dialog"))
            .unwrap();
        assert!(
            (dialog.rect[0] + dialog.rect[2] * 0.5 - 450.).abs() < 3.0,
            "dialog is not horizontally centered"
        );
        assert!(
            (dialog.rect[1] + dialog.rect[3] * 0.5 - 360.).abs() < 3.0,
            "dialog is not vertically centered"
        );
        let rect = dialog.rect;
        let mut painter = rune::render::cpu_boot::CpuPainter::new(1);
        painter
            .capture_subtree(&mut rt, "kit-root")
            .unwrap()
            .with_rgba(|w, h, bytes| {
                let (x, y) = (rect[0].round() as usize, rect[1].round() as usize);
                assert_eq!((w,h),(background.0,background.1));
                let scrim=frame.iter().find(|e|!e.exiting&&e.key.as_deref()==Some("all-chat-search-scrim")).expect("modal scrim").fill;
                let tint=[scrim.r,scrim.g,scrim.b].map(|v|rune::color::srgb_encode(v)*255.);
                // Compare exact coordinates, applying the actual scrim colour and opacity.
                // The outside control also validates the compositor's expected blend.
                for corner in [x + 1, x + rect[2].round() as usize - 2] {
                    for row in [y+1,y.saturating_sub(2)] {
                        let offset=(row*w as usize+corner)*4;
                        let before=&background.2[offset..offset+3];
                        let actual=&bytes[offset..offset+3];
                        for channel in 0..3 {
                            let expected=(before[channel] as f32*(1.-scrim.a)+tint[channel]*scrim.a).round() as u8;
                            assert!(actual[channel].abs_diff(expected)<=6,
                                "dialog corner did not reveal the same composited background at ({corner},{row}): before {before:?}, actual {actual:?}, expected {expected}");
                        }
                    }
                }
                if std::env::var_os("AGENT_CHAT_GLOBAL_SEARCH_CAPTURE").is_some() {
                    image::save_buffer(
                        "target/global-search-full-background.png",
                        bytes,
                        w,
                        h,
                        image::ColorType::Rgba8,
                    )
                    .unwrap();
                }
            })
            .unwrap();
        rt.update(|s, _| s.global_search.input.replace_text("проверка"));
        wait(&mut rt, |s| {
            s.global_search.hits.len() >= 2
                && s.global_search
                    .hits
                    .iter()
                    .any(|h| h.context[1] == "Проверка")
        });
        settle(&mut rt);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("global-result-time-0")
                    && e.text.as_ref().is_some_and(|t| t.contains(':')))
        );
        capture(
            &mut rt,
            "all-chat-search-dialog",
            "target/global-search-panel.png",
        );
        click(&mut rt, "global-search-group-Tools");
        wait(&mut rt, |s| {
            s.global_search
                .hits
                .first()
                .is_some_and(|h| h.context.concat().contains("кодом 0") && h.time.is_some())
        });
        settle(&mut rt);
        capture(
            &mut rt,
            "all-chat-search-dialog",
            "target/global-search-tools.png",
        );
        click(&mut rt, "global-search-group-Artifacts");
        wait(&mut rt, |s| {
            s.global_search
                .hits
                .first()
                .is_some_and(|h| h.label == "result.md" && h.time.is_some())
        });
        settle(&mut rt);
        capture(
            &mut rt,
            "all-chat-search-dialog",
            "target/global-search-artifacts.png",
        );
        click(&mut rt, "global-search-group-Messages");
        rt.update(|s, _| s.global_search.input.replace_text("ИСКОМАЯ фраза"));
        wait(&mut rt, |s| {
            s.global_search.hits.first().is_some_and(|h| h.id == mid)
        });
        settle(&mut rt);
        click(&mut rt, "global-result-0");
        wait(&mut rt, |s| {
            s.active.as_deref() == Some("b") && !s.global_search.open
        });
        settle(&mut rt);
        // A successful Around request is pinned by the normal scoped history
        // pipeline; it is not left as the transient requested mode.
        assert!(!rt.state.live_history());
        assert_eq!(
            rt.state.global_search.target.as_ref().map(|h| h.id),
            Some(mid)
        );
        assert!(rt.state.history.rows.iter().any(|m| m.id == mid));
        assert!(!rt.state.expanded_user_messages.contains(&mid));
        assert!(is_target(&rt.state, mid));
        let elements = rt.elements();
        let marker = elements
            .iter()
            .find(|e| {
                !e.exiting
                    && e.key.as_deref() == Some("outgoing-message-bubble")
                    && e.path.contains(&format!("msg-{mid}/"))
            })
            .unwrap();
        assert_eq!(marker.fill, c(super::super::BUBBLE));
        assert_eq!(marker.border_color, Some(c("#bf9653")));

        assert!(
            !elements
                .iter()
                .any(|e| e.key.as_deref() == Some("global-search-highlight"))
        );
        let viewport_key = rt.state.history_key();
        let viewport = elements
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(viewport_key.as_str()))
            .unwrap();
        assert!(marker.rect[1] < viewport.rect[1] + viewport.rect[3]);
        assert!(marker.rect[1] + marker.rect[3] > viewport.rect[1]);
        capture(&mut rt, "kit-root", "target/global-search-hit.png");
        drop(rt);
        drop(store);
        for f in std::fs::read_dir(&dir).unwrap() {
            let entry=f.unwrap();let path=entry.path();
            if entry.file_type().unwrap().is_dir()&&entry.file_name().to_string_lossy().ends_with(".artifacts"){
                for object in std::fs::read_dir(&path).unwrap(){let object=object.unwrap();assert!(object.file_type().unwrap().is_file());std::fs::remove_file(object.path()).unwrap();}
                std::fs::remove_dir(path).unwrap();
            }else{std::fs::remove_file(path).unwrap();}
        }
        std::fs::remove_dir(dir).unwrap();
    }
}
