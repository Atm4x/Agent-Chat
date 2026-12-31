use super::*;
use crate::speech::{self, Control, Event, Service};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Installing,
    Initializing,
    Preparing,
    Recording,
    Finishing,
    Cancelling,
}
pub(super) struct SpeechUi {
    phase: Phase,
    installed: bool,
    ready: bool,
    popover: bool,
    autoload: bool,
    preferences: Option<std::path::PathBuf>,
    root: Option<std::path::PathBuf>,
    service: Option<Service>,
    control: Option<Control>,
    target: Option<String>,
    needs_space: bool,
    done: u64,
    total: u64,
    file: Option<&'static str>,
    verifying: bool,
    error: Option<String>,
    #[cfg(test)]
    fixture: Option<(std::path::PathBuf, std::path::PathBuf)>,
}
impl Default for SpeechUi {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            installed: false,
            ready: false,
            popover: false,
            autoload: false,
            preferences: None,
            root: None,
            service: None,
            control: None,
            target: None,
            needs_space: true,
            done: 0,
            total: speech::DOWNLOAD_BYTES,
            file: None,
            verifying: false,
            error: None,
            #[cfg(test)]
            fixture: None,
        }
    }
}
impl SpeechUi {
    #[cfg(test)]
    pub(super) fn set_test_root(&mut self, root: std::path::PathBuf) {
        self.root = Some(root);
    }
    pub(super) fn configure(&mut self, path: Option<&std::path::Path>) {
        let Some(path) = path else {
            return;
        };
        self.preferences = Some(path.to_path_buf());
        self.root = path.parent().map(|p| p.join("speech-models"));
        match crate::desktop_preferences::speech_autoload(path) {
            Ok(value) => self.autoload = value,
            Err(e) => self.error = Some(e.to_string()),
        }
        self.check_installation();
        self.maybe_autoload();
    }
    pub(super) fn close_popup(&mut self) {
        self.popover = false;
    }
    fn set_autoload(&mut self, enabled: bool) {
        let Some(path) = self.preferences.as_ref() else {
            self.error = Some("Speech preference directory is unavailable".into());
            return;
        };
        match crate::desktop_preferences::write_speech_autoload(path, enabled) {
            Ok(()) => {
                self.autoload = enabled;
                self.error = None;
                self.maybe_autoload();
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    fn maybe_autoload(&mut self) {
        if self.autoload && self.installed && !self.ready && self.phase == Phase::Idle {
            self.start_initialize();
        }
    }
    fn start_initialize(&mut self) {
        if self.phase != Phase::Idle || self.ready {
            return;
        }
        self.check_installation();
        if !self.installed {
            return;
        }
        self.error = None;
        self.popover = false;
        match self.service().and_then(Service::initialize) {
            Ok(ctl) => {
                self.control = Some(ctl);
                self.phase = Phase::Initializing;
            }
            Err(e) => self.error = Some(e),
        }
    }
    fn root(&mut self) -> Result<std::path::PathBuf, String> {
        if self.root.is_none() {
            self.root = speech::root();
        }
        self.root
            .clone()
            .ok_or("Speech model directory is unavailable".into())
    }
    fn check_installation(&mut self) {
        match self.root() {
            Ok(root) => self.installed = speech::installed_hint(&root),
            Err(e) => self.error = Some(e),
        }
    }
    fn service(&mut self) -> Result<&mut Service, String> {
        if self.service.is_none() {
            let root = self.root()?;
            #[cfg(test)]
            if let Some((assets, pcm)) = self.fixture.clone() {
                self.service = Some(Service::start_fixture(root.clone(), assets, pcm)?);
            }
            if self.service.is_none() {
                self.service = Some(Service::start(root)?);
            }
        }
        Ok(self.service.as_mut().unwrap())
    }
    pub(super) fn poll_delay(&self)->Option<Duration>{
        if self.phase!=Phase::Idle{Some(Duration::from_millis(50))}
        else if self.service.is_some(){Some(Duration::from_secs(1))}
        else{None}
    }
    pub(super) fn recording(&self) -> bool {
        matches!(
            self.phase,
            Phase::Preparing | Phase::Recording | Phase::Finishing | Phase::Cancelling
        ) && self.target.is_some()
    }
    pub(super) fn cancel(&mut self) {
        if let Some(ctl) = &self.control {
            ctl.cancel();
            self.phase = Phase::Cancelling;
        }
        // Fence late deltas only when explicitly discarding the remainder.
        self.target = None;
    }
    pub(super) fn cancel_recording(&mut self) {
        if self.recording() {
            self.cancel();
        }
    }
    pub(super) fn shutdown(&mut self) {
        self.cancel();
        self.ready = false;
        self.popover = false;
        if let Some(mut svc) = self.service.take() {
            svc.shutdown();
        }
    }
    pub(super) fn open(&mut self) {
        self.popover = false;
        self.check_installation();
    }
    fn start_install(&mut self) {
        if self.phase != Phase::Idle {
            return;
        }
        self.error = None;
        self.ready = false;
        self.done = 0;
        self.verifying = false;
        self.file = None;
        match self.service().and_then(Service::install) {
            Ok(ctl) => {
                self.control = Some(ctl);
                self.phase = Phase::Installing;
            }
            Err(e) => self.error = Some(e),
        }
    }
    fn start_record(&mut self, chat: String) {
        if self.phase != Phase::Idle {
            return;
        }
        self.error = None;
        self.check_installation();
        if !self.installed || !self.ready {
            return;
        }
        match self.service().and_then(Service::record) {
            Ok(ctl) => {
                self.control = Some(ctl);
                self.target = Some(chat);
                self.phase = Phase::Preparing;
                self.needs_space = true;
            }
            Err(e) => self.error = Some(e),
        }
    }
    fn stop_record(&mut self) {
        if matches!(self.phase, Phase::Preparing | Phase::Recording)
            && let Some(ctl) = &self.control
        {
            ctl.finish();
            self.phase = Phase::Finishing;
        }
    }
    fn apply_event(&mut self, event: Event) -> Option<String> {
        match event {
            Event::Download { file, done, total } => {
                self.file = Some(file);
                self.done = done;
                self.total = total;
            }
            Event::Verifying => {
                self.verifying = true;
            }
            Event::Installed => {
                self.installed = true;
                self.control = None;
                self.phase = Phase::Idle;
                self.verifying = false;
                self.done = self.total;
            }
            Event::Initialized => {
                self.ready = true;
                self.phase = Phase::Idle;
                self.control = None;
                self.error = None;
            }
            Event::Unloaded => {
                self.ready = false;
            }
            Event::Preparing => {
                if self.phase == Phase::Preparing {
                    self.phase = Phase::Preparing;
                }
            }
            Event::Recording => {
                if self.phase == Phase::Preparing {
                    self.phase = Phase::Recording;
                }
            }
            Event::Finishing => {
                if self.recording() && self.phase != Phase::Cancelling {
                    self.phase = Phase::Finishing;
                }
            }
            Event::Delta(text) => {
                if self.target.is_some() && self.phase != Phase::Cancelling {
                    return Some(text);
                }
            }
            Event::Boundary => {
                self.needs_space = true;
            }
            Event::Stopped => {
                self.phase = Phase::Idle;
                self.control = None;
                self.target = None;
                self.verifying = false;
            }
            Event::Failed(error) => {
                self.phase = Phase::Idle;
                self.control = None;
                self.target = None;
                self.verifying = false;
                self.error = Some(error);
            }
        }
        None
    }
}
impl State {
    fn toggle_dictation(&mut self, tx: &mut rune::Tx) {
        if self.speech.recording() {
            self.speech.stop_record();
            return;
        }
        if self.speech.phase != Phase::Idle {
            return;
        }
        let Some(chat) = self.active.clone() else {
            return;
        };
        if !self.is_draft_chat(&chat)
            && !self
                .agents
                .iter()
                .any(|a| a.id == chat && a.managed && !a.archived)
        {
            return;
        }
        self.speech.check_installation();
        if !self.speech.installed || !self.speech.ready {
            let was = self.speech.popover;
            self.close_controls();
            self.speech.popover = !was;
            return;
        }
        self.speech.popover = false;
        self.capture_pool_draft_target();
        self.speech.start_record(chat.clone());
        if self.speech.recording() {
            tx.focus(format!("composer-{chat}"), true);
        }
    }
    pub(super) fn poll_speech(&mut self) -> bool {
        let mut changed = false;
        if self.speech.recording() && self.speech.target.as_deref() != self.active.as_deref() {
            self.speech.cancel();
            changed = true;
        }
        while let Some(event) = self
            .speech
            .service
            .as_ref()
            .and_then(|s| s.events.try_recv().ok())
        {
            changed |= self.speech_event(event);
        }
        changed
    }
    fn speech_event(&mut self, event: Event) -> bool {
        let installed = matches!(&event, Event::Installed);
        if let Some(delta) = self.speech.apply_event(event) {
            if self.speech.target.as_deref() != self.active.as_deref() {
                return false;
            }
            if !delta.is_empty() {
                // Keep current typed contents and selection; a dictated delta is
                // an ordinary edit, not a whole-draft replacement or a send.
                let end = self.draft.text.len();
                let (anchor, focus) = (self.draft.anchor, self.draft.focus);
                if self.speech.needs_space
                    && !self.draft.text.is_empty()
                    && !self.draft.text.ends_with(char::is_whitespace)
                    && !delta.starts_with(char::is_whitespace)
                {
                    self.draft.set_selection(end, end);
                    self.draft.insert(" ");
                }
                self.speech.needs_space = false;
                let end_now = self.draft.text.len();
                self.draft.set_selection(end_now, end_now);
                self.draft.insert(&delta);
                if (anchor, focus) != (end, end) {
                    self.draft.set_selection(anchor.min(end), focus.min(end));
                }
            }
        }
        if installed {
            self.speech.maybe_autoload();
        }
        true
    }
}
/// Escape cancels the recording before Rune's default editable-field blur;
/// allow unrelated overlays to dismiss themselves normally.
pub(super) fn key_capture(s: &mut State, e: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    if e.key == rune::Key::Escape
        && !e.mods.ctrl
        && !e.mods.alt
        && !e.mods.shift
        && !e.mods.cmd
        && !e.mods.logo
        && s.speech.recording()
        && s.speech.target == s.active
        && s.pool_ui.settings_page.is_none()
        && s.controls.is_none()
        && !s.attachment_menu
        && s.pool_ui.pick_chat.is_none()
        && s.pool_ui.modal.is_none()
        && !s.pool_ui.panel
        && !s.history_search
        && s.visual.active_popup.is_none()
    {
        if global_search::key(s, e, tx) {
            return true;
        }
        s.speech.cancel_recording();
        return true;
    }
    false
}
pub(super) fn microphone(s: &State, enabled: bool, k: &Kit, layer: &mut Vec<El>) -> El {
    use rune_kit::{Placement, headless::Popover, popover};
    let (label, ink, loading) = match s.speech.phase {
        Phase::Initializing => ("Initializing recognition…", "#e8ae72", true),
        Phase::Preparing => ("Preparing microphone…", "#e8ae72", true),
        Phase::Recording => ("Stop recording", "#ff777d", false),
        Phase::Finishing | Phase::Cancelling => ("Finishing recognition…", MUTED, true),
        Phase::Installing => ("Installing speech model…", MUTED, true),
        Phase::Idle if s.speech.error.is_some() => ("Speech recognition error", "#ff777d", false),
        Phase::Idle if s.speech.ready => ("Start dictation", INK, false),
        Phase::Idle if s.speech.installed => ("Speech model not initialized", "#e8ae72", false),
        Phase::Idle => ("Speech model not installed", DIM, false),
    };
    let mut button = action_style::composer_icon(tr(label))
        .key("composer-microphone")
        .cursor(rune::Cursor::Pointer)
        .help(s.speech.error.as_deref().unwrap_or(tr(label)))
        .help_above()
        .disabled(
            !enabled
                || matches!(
                    s.speech.phase,
                    Phase::Initializing | Phase::Installing | Phase::Finishing | Phase::Cancelling
                ),
        )
        .on_press(|s: &mut State, tx: &mut rune::Tx| s.toggle_dictation(tx));
    if s.speech.phase == Phase::Recording {
        button = button
            .fill(c("#44262a"))
            .hover(c("#543035"))
            .press(c("#392125"));
    }
    if loading {
        button = button.child(
            rune_kit::Loader::new()
                .size(action_style::COMPOSER_GLYPH)
                .color(c(ink))
                .build(k)
                .key("speech-loading"),
        );
    } else {
        button = button.child(
            Icon::Microphone
                .composer_glyph(action_style::COMPOSER_GLYPH, ink)
                .key("speech-mic-glyph"),
        );
    }
    Popover::new("speech-context")
        .trigger(button)
        .open(enabled && s.speech.popover && s.speech.phase == Phase::Idle)
        .placement(Placement::TopEnd)
        .gap(7.)
        .label(tr("Speech recognition"))
        .on_close(|s: &mut State| s.speech.close_popup())
        .content_with(|| {
            let title = if s.speech.error.is_some() {
                "Speech recognition error"
            } else if s.speech.installed {
                "Speech model not initialized"
            } else {
                "Speech model not installed"
            };
            let body = col()
                .w(230.)
                .padding(10.)
                .gap(8.)
                .child(l(tr(title), 12.5, 650., INK).wrap())
                .children(
                    s.speech
                        .error
                        .as_ref()
                        .map(|err| l(err, 11.5, 450., "#ff858d").wrap()),
                )
                .child(if s.speech.installed {
                    action_style::text_button("Initialize", true)
                        .key("speech-initialize")
                        .on_press(|s: &mut State| s.speech.start_initialize())
                } else {
                    action_style::text_button("Open speech settings", true)
                        .key("speech-open-settings")
                        .on_press(|s: &mut State| s.open_settings(settings_page::Section::Speech))
                });
            popover::raised(k, body, 9.).fill(c(PANEL))
        })
        .build(layer).shrink_by(0.)
}
pub(super) fn settings(s: &State) -> El {
    let busy = matches!(s.speech.phase, Phase::Installing | Phase::Cancelling);
    let status = if busy {
        if s.speech.phase == Phase::Cancelling {
            "Cancelling…"
        } else if s.speech.verifying {
            "Verifying files…"
        } else {
            "Downloading model…"
        }
    } else if s.speech.phase == Phase::Initializing {
        "Initializing recognition…"
    } else if s.speech.ready {
        "Speech model ready"
    } else if s.speech.installed {
        "Speech model not initialized"
    } else {
        "Not installed"
    };
    let ratio = if s.speech.total == 0 {
        0.
    } else {
        (s.speech.done as f32 / s.speech.total as f32).clamp(0., 1.)
    };
    let button = if busy {
        action_style::text_button("Cancel", true)
            .key("speech-install-cancel")
            .disabled(s.speech.phase == Phase::Cancelling)
            .on_press(|s: &mut State| s.speech.cancel())
    } else {
        action_style::text_button(
            if s.speech.installed {
                "Verify / repair"
            } else {
                "Install"
            },
            true,
        )
        .key("speech-install")
        .disabled(s.speech.phase != Phase::Idle)
        .on_press(|s: &mut State| s.speech.start_install())
    };
    let tile = |body: El| {
        col()
            .w_full()
            .min_w(0.)
            .padding(14.)
            .gap(10.)
            .fill(c(PANEL))
            .radius(9.)
            .child(body)
    };
    let model = col()
        .w_full()
        .min_w(0.)
        .gap(10.)
        .child(settings_page::setting_row(
            "GigaAM v4 RNNT · E2E",
            tr("Local speech recognition"),
            button,
        ))
        .child(
            row()
                .w_full()
                .gap(6.)
                .items_center()
                .child(col().size(7., 7.).shrink().radius(3.5).fill(c(
                    if s.speech.installed && !busy {
                        ACCENT
                    } else {
                        MUTED
                    },
                )))
                .child(l(tr(status), 12., 550., MUTED).grow(1.).min_w(0.))
                .child(l(
                    format!("{} MB", speech::DOWNLOAD_BYTES / 1_000_000),
                    12.,
                    500.,
                    MUTED,
                )),
        )
        .children(busy.then(|| {
            col()
                .w_full()
                .gap(5.)
                .child(
                    row()
                        .key("speech-progress-track")
                        .w_full()
                        .h(5.)
                        .radius(2.5)
                        .fill(c(EDGE))
                        .clip_rounded(2.5)
                        .label(tr("Downloading model…"))
                        .child(
                            col()
                                .key("speech-progress-fill")
                                .w_frac(ratio)
                                .h_full()
                                .radius(2.5)
                                .fill(c(INK)),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .gap(5.)
                        .child(l(
                            format!(
                                "{:.0} / {:.0} MB",
                                s.speech.done as f64 / 1e6,
                                s.speech.total as f64 / 1e6
                            ),
                            11.5,
                            450.,
                            MUTED,
                        ))
                        .child(l(format!("{:.0}%", ratio * 100.), 11.5, 550., INK)),
                )
        }))
        .children(
            s.speech
                .error
                .as_ref()
                .map(|err| l(err, 12., 450., "#ff858d").wrap()),
        );
    col()
        .w_full()
        .gap(10.)
        .child(tile(model))
        .child(tile(settings_page::setting_row(
            "Initialize on startup",
            tr("Load the speech model in the background without opening the microphone."),
            action_style::text_button(
                if s.speech.autoload { "On" } else { "Off" },
                s.speech.autoload,
            )
            .key("speech-autoload")
            .on_press(|s: &mut State| s.speech.set_autoload(!s.speech.autoload)),
        )))
        .child(tile(settings_page::setting_row(
            "Microphone",
            tr("Recording starts only when you click the microphone."),
            l(tr("System default"), 12., 600., INK),
        )))
        .child(tile(settings_page::setting_row(
            "Recognition engine",
            tr("Speech is processed on this computer, without uploading audio."),
            l("CPU", 12., 600., INK),
        )))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn settle(rt: &mut rune::Runtime<State>) {
        for _ in 0..18 {
            rt.frame(0.016);
        }
    }
    fn click(rt: &mut rune::Runtime<State>, key: &str) {
        let [x, y, w, h] = rt
            .elements()
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing {key}"))
            .rect;
        rt.pointer_move(x + w / 2., y + h / 2.);
        rt.pointer_down(x + w / 2., y + h / 2.);
        rt.pointer_up(x + w / 2., y + h / 2.);
        settle(rt);
    }
    fn capture(rt: &mut rune::Runtime<State>, name: &str) {
        if let Some(dir) = std::env::var_os("AGENT_CHAT_SPEECH_PNG_DIR") {
            let mut painter = rune::render::cpu_boot::CpuPainter::new(1);
            painter
                .capture_subtree(rt, "kit-root")
                .unwrap()
                .with_rgba(|w, h, b| {
                    image::save_buffer(
                        std::path::Path::new(&dir).join(name),
                        b,
                        w,
                        h,
                        image::ColorType::Rgba8,
                    )
                    .unwrap()
                })
                .unwrap();
        }
    }
    fn fixture() -> (rune::Runtime<State>, String) {
        let store = Store::open_with_desktop(std::path::Path::new(":memory:"), true).unwrap();
        let base = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!("speech-ui-{}", uuid::Uuid::new_v4().simple()));
        store
            .enable_desktop_preferences(base.join("ui-language"))
            .unwrap();
        let chat = store.create_pool_chat("Speech fixture", false).unwrap();
        let (identity, _) = store
            .connect_fresh_worker("gpt-6.3-astra", Some(1), None, None)
            .unwrap();
        store.select_chat_recipient(&chat, &identity).unwrap();
        let mut s = State::new(store, "speech fixture".into());
        s.language = UiLanguage::Russian;
        s.select(chat.clone());
        let mut rt = rune::Runtime::new(
            s,
            super::super::view,
            (1120., 760.),
            rune::Env::new(true, 1.),
        );
        rt.hooks.on_key_capture = Some(key_capture);
        settle(&mut rt);
        (rt, chat)
    }
    fn open_install(rt: &mut rune::Runtime<State>) {
        click(rt, "composer-microphone");
        assert!(rt.state.speech.popover);
        assert!(rt.state.pool_ui.settings_page.is_none());
        click(rt, "speech-open-settings");
        assert_eq!(
            rt.state.pool_ui.settings_page,
            Some(settings_page::Section::Speech)
        );
    }
    fn poll_until_idle(rt: &mut rune::Runtime<State>, seconds: u64) {
        let until = std::time::Instant::now() + Duration::from_secs(seconds);
        while rt.state.speech.phase != Phase::Idle && std::time::Instant::now() < until {
            rt.update(|s, _| {
                s.poll_speech();
            });
            rt.frame(0.016);
            std::thread::sleep(Duration::from_millis(12));
        }
        assert_eq!(rt.state.speech.phase, Phase::Idle);
    }
    #[test]
    fn native_dictation_installer_draft_and_cancel_fences() {
        let (mut rt, chat) = fixture();
        capture(&mut rt, "speech-missing.png");
        open_install(&mut rt);
        assert!(rt.state.speech.service.is_none());
        capture(&mut rt, "speech-installer-idle.png");
        rt.set_viewport((430., 740.), 1.);
        settle(&mut rt);
        capture(&mut rt, "speech-settings-narrow.png");
        rt.set_viewport((1120., 760.), 1.);
        settle(&mut rt);
        click(&mut rt, "settings-back");
        assert!(rt.state.pool_ui.settings_page.is_none());
        rt.update(|s, _| {
            s.draft.replace_text("Existing draft");
            s.draft.set_selection(2, 5);
            s.speech.target = Some(chat.clone());
            s.speech.phase = Phase::Recording;
            s.speech.ready = true;
        });
        settle(&mut rt);
        capture(&mut rt, "speech-recording-narrow.png");
        rt.update(|s, _| {
            s.speech_event(Event::Delta("dictated".into()));
            s.speech_event(Event::Delta(" text.".into()));
        });
        assert_eq!(rt.state.draft.text, "Existing draft dictated text.");
        assert_eq!((rt.state.draft.anchor, rt.state.draft.focus), (2, 5));
        assert!(rt.state.store.history(&chat).unwrap().is_empty());
        // Escape is handled in the composer; no separate row or cancel control.
        rt.update(|_, tx| tx.focus(format!("composer-{chat}"), false));
        rt.key(rune::KeyEvent::from(rune::Key::Escape));
        settle(&mut rt);
        assert!(rt.state.speech.target.is_none());
        rt.update(|s, _| {
            s.speech_event(Event::Delta(" LOST".into()));
            s.speech_event(Event::Stopped);
        });
        settle(&mut rt);
        assert_eq!(rt.state.draft.text, "Existing draft dictated text.");
    }
    #[test]
    fn native_settings_shows_real_install_failure_and_allows_retry() {
        let (mut rt, _) = fixture();
        let root = rt.state.speech.root.as_ref().unwrap().clone();
        let bad = root.join("test-invalid-source");
        std::fs::create_dir_all(&bad).unwrap();
        std::fs::write(
            bad.join("gigaam-v3_v1.0.2_win_x86_64.zip"),
            b"broken archive",
        )
        .unwrap();
        rt.update(|s, _| s.speech.fixture = Some((bad.clone(), bad.join("unused.pcm"))));
        open_install(&mut rt);
        click(&mut rt, "speech-install");
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while rt.state.speech.phase != Phase::Idle && std::time::Instant::now() < until {
            rt.update(|s, _| {
                s.poll_speech();
            });
            rt.frame(0.016);
            std::thread::sleep(Duration::from_millis(12));
        }
        assert_eq!(rt.state.speech.phase, Phase::Idle);
        assert!(!rt.state.speech.installed);
        assert!(
            rt.state
                .speech
                .error
                .as_ref()
                .is_some_and(|e| e.contains("size mismatch"))
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("speech-install"))
        );
        settle(&mut rt);
        capture(&mut rt, "speech-settings-error.png");
        rt.state.speech.shutdown();
    }
    #[test]
    #[ignore = "real published worker and authorized FLEURS PCM fixture"]
    fn native_click_installs_and_dictates_real_e2e_without_microphone() {
        let (mut rt, chat) = fixture();
        let assets = std::path::PathBuf::from(
            std::env::var_os("AGENT_CHAT_SPEECH_ASSET_FIXTURE").expect("fixture path"),
        );
        rt.update(|s, _| s.speech.fixture = Some((assets.clone(), assets.join("ru-01.f32"))));
        let recipient = rt
            .state
            .pool_ui
            .selected_identity
            .get(&chat)
            .cloned()
            .unwrap();
        open_install(&mut rt);
        click(&mut rt, "speech-install");
        // Cancel after the actual verified source has begun streaming.
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while rt.state.speech.done == 0
            && rt.state.speech.phase == Phase::Installing
            && std::time::Instant::now() < until
        {
            rt.update(|s, _| {
                s.poll_speech();
            });
            rt.frame(0.016);
            std::thread::sleep(Duration::from_millis(12));
        }
        assert_eq!(rt.state.speech.phase, Phase::Installing);
        assert!(rt.state.speech.done < speech::DOWNLOAD_BYTES);
        click(&mut rt, "speech-install-cancel");
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while rt.state.speech.phase != Phase::Idle && std::time::Instant::now() < until {
            rt.update(|s, _| {
                s.poll_speech();
            });
            rt.frame(0.016);
            std::thread::sleep(Duration::from_millis(12));
        }
        assert_eq!(rt.state.speech.phase, Phase::Idle);
        assert!(!rt.state.speech.installed);
        assert_eq!(
            std::fs::read_dir(rt.state.speech.root.as_ref().unwrap())
                .unwrap()
                .count(),
            0
        );
        click(&mut rt, "speech-install");
        let until = std::time::Instant::now() + Duration::from_secs(90);
        let mut downloading = false;
        while rt.state.speech.phase != Phase::Idle && std::time::Instant::now() < until {
            rt.update(|s, _| {
                s.poll_speech();
            });
            rt.frame(0.016);
            if !downloading
                && rt.state.speech.done > 0
                && rt.state.speech.done < speech::DOWNLOAD_BYTES
            {
                settle(&mut rt);
                let track = rt
                    .elements()
                    .iter()
                    .find(|e| !e.exiting && e.key.as_deref() == Some("speech-progress-track"))
                    .unwrap()
                    .rect;
                let fill = rt
                    .elements()
                    .iter()
                    .find(|e| !e.exiting && e.key.as_deref() == Some("speech-progress-fill"))
                    .unwrap()
                    .rect;
                let ratio = rt.state.speech.done as f32 / rt.state.speech.total as f32;
                assert!(
                    (fill[2] / track[2] - ratio).abs() < 0.015,
                    "progress ratio wrong {fill:?} {track:?} {ratio}"
                );
                capture(&mut rt, "speech-installer-progress.png");
                downloading = true;
            }
            std::thread::sleep(Duration::from_millis(12));
        }
        assert!(
            rt.state.speech.installed,
            "install failed: {:?}",
            rt.state.speech.error
        );
        settle(&mut rt);
        capture(&mut rt, "speech-installer-ready.png");
        assert!(rt.state.store.history(&chat).unwrap().is_empty());
        click(&mut rt, "settings-back");
        rt.update(|s, _| s.draft.replace_text("Existing draft"));
        settle(&mut rt);
        assert!(!rt.state.speech.ready);
        capture(&mut rt, "speech-cold.png");
        click(&mut rt, "composer-microphone");
        assert!(rt.state.speech.popover);
        capture(&mut rt, "speech-context-init.png");
        click(&mut rt, "speech-initialize");
        assert_eq!(rt.state.speech.phase, Phase::Initializing);
        assert!(rt.state.speech.target.is_none());
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("speech-loading"))
        );
        capture(&mut rt, "speech-initializing-a.png");
        for _ in 0..12 {
            rt.frame(0.016);
        }
        capture(&mut rt, "speech-initializing-b.png");
        poll_until_idle(&mut rt, 20);
        assert!(rt.state.speech.ready);
        assert!(rt.state.speech.target.is_none());
        assert_eq!(rt.state.draft.text, "Existing draft");
        settle(&mut rt);
        capture(&mut rt, "speech-ready.png");
        let h = |rt: &rune::Runtime<State>| {
            rt.elements()
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("composer-frame"))
                .unwrap()
                .rect[3]
        };
        let before_height = h(&rt);
        click(&mut rt, "composer-microphone");
        let until = std::time::Instant::now() + Duration::from_secs(45);
        let mut recording = false;
        let mut delta = false;
        while rt.state.speech.phase != Phase::Idle && std::time::Instant::now() < until {
            rt.update(|s, _| {
                s.poll_speech();
            });
            rt.frame(0.016);
            if !recording && rt.state.speech.phase == Phase::Recording {
                assert_eq!(h(&rt), before_height, "recording cannot add a composer row");
                assert!(
                    !rt.elements()
                        .iter()
                        .any(|e| !e.exiting && e.key.as_deref() == Some("speech-recording-bar"))
                );
                capture(&mut rt, "speech-recording-live.png");
                recording = true;
            }
            if !delta && rt.state.draft.text.contains("Он сказал") {
                capture(&mut rt, "speech-recording-delta.png");
                delta = true;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(
            recording && delta,
            "no real recording delta: {:?}",
            rt.state.speech.error
        );
        assert_eq!(
            rt.state.draft.text,
            "Existing draft Он сказал, что создал дверной звонок, работающий от Wi-Fi."
        );
        assert_eq!(
            rt.state.pool_ui.selected_identity.get(&chat),
            Some(&recipient)
        );
        assert!(rt.state.store.history(&chat).unwrap().is_empty());
        settle(&mut rt);
        capture(&mut rt, "speech-final-draft.png");
        // Stop is a real pointer action during a second, warm stream.
        click(&mut rt, "composer-microphone");
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while rt.state.speech.phase == Phase::Preparing && std::time::Instant::now() < until {
            rt.update(|s, _| {
                s.poll_speech();
            });
            rt.frame(0.016);
            std::thread::sleep(Duration::from_millis(12));
        }
        assert_eq!(rt.state.speech.phase, Phase::Recording);
        click(&mut rt, "composer-microphone");
        let until = std::time::Instant::now() + Duration::from_secs(15);
        while rt.state.speech.phase != Phase::Idle && std::time::Instant::now() < until {
            rt.update(|s, _| {
                s.poll_speech();
            });
            rt.frame(0.016);
            std::thread::sleep(Duration::from_millis(12));
        }
        assert_eq!(rt.state.speech.phase, Phase::Idle);
        assert!(rt.state.speech.error.is_none());
        // Cancel a live third stream, then ignore any late words.
        click(&mut rt, "composer-microphone");
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while rt.state.speech.phase == Phase::Preparing && std::time::Instant::now() < until {
            rt.update(|s, _| {
                s.poll_speech();
            });
            rt.frame(0.016);
            std::thread::sleep(Duration::from_millis(12));
        }
        assert_eq!(rt.state.speech.phase, Phase::Recording);
        rt.key(rune::KeyEvent::from(rune::Key::Escape));
        settle(&mut rt);
        assert!(
            rt.state.speech.target.is_none(),
            "focused composer Escape cancels the recording"
        );
        let snapshot = rt.state.draft.text.clone();
        let until = std::time::Instant::now() + Duration::from_secs(15);
        while rt.state.speech.phase != Phase::Idle && std::time::Instant::now() < until {
            rt.update(|s, _| {
                s.poll_speech();
            });
            rt.frame(0.016);
            std::thread::sleep(Duration::from_millis(12));
        }
        assert_eq!(rt.state.speech.phase, Phase::Idle);
        assert_eq!(rt.state.draft.text, snapshot);
        assert!(rt.state.speech.error.is_none());
        assert!(rt.state.store.history(&chat).unwrap().is_empty());
        assert!(!rt.state.speech.ready);
        // Persist startup autoload via the real settings control, then reconstruct a State.
        click(&mut rt, "app-settings");
        click(&mut rt, "app-settings-speech");
        assert!(!rt.state.speech.autoload);
        click(&mut rt, "speech-autoload");
        assert!(rt.state.speech.autoload);
        assert_eq!(rt.state.speech.phase, Phase::Initializing);
        poll_until_idle(&mut rt, 20);
        assert!(rt.state.speech.ready);
        capture(&mut rt, "speech-settings-autoload.png");
        let store = rt.state.store.clone();
        let prefs = store.desktop_preferences_file().unwrap().to_path_buf();
        assert!(crate::desktop_preferences::speech_autoload(&prefs).unwrap());
        rt.state.speech.shutdown();
        drop(rt);
        let mut restarted = State::new(store, "restart fixture".into());
        assert!(restarted.speech.autoload);
        assert_eq!(restarted.speech.phase, Phase::Initializing);
        let until = std::time::Instant::now() + Duration::from_secs(20);
        while restarted.speech.phase != Phase::Idle && std::time::Instant::now() < until {
            restarted.poll_speech();
            assert!(restarted.speech.target.is_none());
            std::thread::sleep(Duration::from_millis(12));
        }
        assert!(restarted.speech.ready);
        assert!(restarted.draft.text.is_empty());
        assert!(restarted.store.history(&chat).unwrap().is_empty());
        restarted.speech.set_autoload(false);
        assert!(!crate::desktop_preferences::speech_autoload(&prefs).unwrap());
        restarted.speech.shutdown();
    }
}
