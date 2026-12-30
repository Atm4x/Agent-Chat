//! Visual composer controls; file references never read or execute the file.
use crate::ui::action_style::{ChromeControl,HoverSkin};
use super::*;

fn file_icon() -> El {
    Icon::File.draw(21., MUTED)
}
fn close_icon() -> El {
    Icon::Close.draw(14., MUTED)
}

fn reveal(s: &mut State, path: &str, tx: &mut rune::Tx) {
    if let Err(e) = tx.reveal_path(path) {
        s.error = e.to_string();
    }
}
pub(super) fn files(paths: &[String], draft: bool) -> El {
    row()
        .w_full()
        .gap(6.)
        .items_start()
        .flex_wrap()
        .children(paths.iter().enumerate().map(|(i, path)| {
            let name = std::path::Path::new(path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(path)
                .replace(['\n', '\r', '\t'], " ");
            let suffix = std::path::Path::new(path)
                .extension()
                .and_then(|v| v.to_str())
                .unwrap_or("File");
            let target = path.clone();
            let remove = path.clone();
            row()
                .key(format!("file-{i}-{path}"))
                .w(218.)
                .max_w(218.)
                .min_w(0.)
                .gap(4.)
                .items_center()
                .padding(6.)
                .radius(10.)
                .fill(c(SURFACE))
                .border(1., c(EDGE))
                .child(
                    row()
                        .grow(1.)
                        .min_w(0.)
                        .gap(7.)
                        .items_center()
                        .radius(5.)
                        .chrome_hover(HoverSkin::Soft)
                        .chrome_button()
                        .focusable(true)
                        .label(format!("Reveal {name}"))
                        .help(path)
                        .on_press(move |s: &mut State, tx: &mut rune::Tx| reveal(s, &target, tx))
                        .child(
                            col()
                                .size(32., 34.)
                                .radius(7.)
                                .fill(c(PANEL))
                                .items_center()
                                .justify_center()
                                .child(file_icon()),
                        )
                        .child(
                            col()
                                .grow(1.)
                                .min_w(0.)
                                .gap(2.)
                                .child(l(name, 12.5, 550., INK).truncate())
                                .child(l(suffix.to_uppercase(), 10.5, 450., MUTED).truncate()),
                        ),
                )
                .children(draft.then(|| {
                    col()
                        .size(22., 26.)
                        .radius(6.)
                        .items_center()
                        .justify_center()
                        .chrome_hover(HoverSkin::Edge)
                        .chrome_button()
                        .focusable(true)
                        .label(tr("Remove attachment"))
                        .help(tr("Remove attachment"))
                        .child(close_icon())
                        .on_press(move |s: &mut State| s.draft_attachments.retain(|p| p != &remove))
                }))
        }))
}

pub(super) fn send_button(enabled: bool) -> El {
    col()
        .key("send-message")
        .size(action_style::COMPOSER_CONTROL,action_style::COMPOSER_CONTROL)
        .shrink_by(0.)
        .radius(action_style::COMPOSER_CONTROL/2.)
        .fill(c(if enabled { ACCENT } else { EDGE }))
        .hover(c(if enabled { "#f5f5f5" } else { EDGE }))
        .press(c(if enabled{MUTED}else{EDGE}))
        .cursor(if enabled{rune::Cursor::Pointer}else{rune::Cursor::Default})
        .focus_ring(1.,-1.,c(INK))
        .items_center()
        .justify_center()
        .chrome_button()
        .focusable(true)
        .label(tr("Send message"))
        .help(tr("Send · Enter"))
        .help_above()
        .disabled(!enabled)
        .child(Icon::Send.composer_glyph(21., if enabled { BG } else { DIM }).key("composer-send-glyph"))
        .on_press(|s: &mut State,tx:&mut rune::Tx| s.send_from_ui(tx))
}

pub(super) fn interrupt_button() -> El {
    col()
        .key("interrupt-turn")
        .size(action_style::COMPOSER_CONTROL,action_style::COMPOSER_CONTROL)
        .shrink_by(0.)
        .radius(action_style::COMPOSER_CONTROL/2.)
        .fill(c(ACCENT))
        .hover(c("#f5f5f5"))
        .press(c(MUTED))
        .cursor(rune::Cursor::Pointer)
        .focus_ring(1.,-1.,c(INK))
        .items_center()
        .justify_center()
        .chrome_button()
        .focusable(true)
        .label(tr("Stop active work turn"))
        .help(tr("Stop active work turn"))
        .help_above()
        .child(Icon::Stop.composer_glyph(18., BG).key("composer-stop-glyph"))
        .on_press(|s: &mut State,_tx:&mut rune::Tx| s.interrupt_active_turn())
}

pub(super) fn question(s: &State, agent: &str, q: &crate::store::QuestionRequest) -> El {
    let qid = q.question_id.clone();
    let id = agent.to_owned();
    let options = col()
        .w_full()
        .gap(4.)
        .children(q.options.iter().enumerate().map(|(i, option)| {
            let qid = qid.clone();
            let agent = id.clone();
            row()
                .key(format!("option-{i}"))
                .w_full()
                .min_w(0.)
                .items_center()
                .gap(10.)
                .px(10.)
                .py(7.)
                .radius(8.)
                .fill(c(SURFACE))
                .chrome_hover(HoverSkin::Edge)
                .chrome_button()
                .focusable(true)
                .label(format!("Answer: {option}"))
                .on_press(move |s: &mut State| s.answer_question(&agent, &qid, Some(i)))
                .child(
                    col()
                        .size(23., 23.)
                        .radius(6.)
                        .fill(c(PANEL))
                        .items_center()
                        .justify_center()
                        .child(l(format!("{}", i + 1), 11., 600., MUTED)),
                )
                .child(l(option, 13., 450., INK).grow(1.).min_w(0.).wrap())
                .child(l("›", 15., 500., MUTED))
        }));
    let custom = text_input(&s.question_draft, TextStyle::new(13., 400.).lh(19.))
        .key(format!("custom-answer-{qid}"))
        .w_full()
        .color(c(INK))
        .placeholder(tr("Your own answer…"), c(MUTED))
        .on_edit(|s: &mut State| &mut s.question_draft);
    col()
        .key(format!("question-{qid}"))
        .w_full()
        .gap(7.)
        .padding(12.)
        .radius(12.)
        .fill(c(PANEL))
        .border(1., c(EDGE))
        .child(
            row()
                .items_center()
                .gap(6.)
                .child(l("Question", 11., 550., MUTED))
                .child(spacer())
                .children(
                    (s.questions.len() > 1)
                        .then(|| l(format!("{} waiting", s.questions.len()), 11., 400., MUTED)),
                ),
        )
        .child(l(&q.question, 15., 600., INK).wrap().selectable(true))
        .child(options)
        .child(
            row()
                .items_center()
                .gap(7.)
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .radius(8.)
                        .fill(c(SURFACE))
                        .border(1., c(EDGE))
                        .px(9.)
                        .py(5.)
                        .child(rune::auto_grow(custom, 1, 3)),
                )
                .child(
                    action_style::owner_confirmation("Reply", !s.question_draft.text.trim().is_empty())
                        .disabled(s.question_draft.text.trim().is_empty())
                        .on_press(move |s: &mut State| s.answer_question(&id, &qid, None)),
                ),
        )
}

pub(super) fn attachment_menu(s:&State,selected:Option<&Agent>,kit:&Kit,layer:&mut Vec<El>)->El {
    use rune_kit::{headless::Popover,Placement,popover};
    use super::{Icon,conversation_controls::menu_item};
    let allowed=selected.is_some_and(|a|!a.archived && !s.artifacts.importing(&a.id)) && !s.image_pick_open;
    let trigger=super::action_style::composer_icon(tr("Attach files")).child(Icon::Plus.composer_glyph(action_style::COMPOSER_GLYPH,MUTED).key("composer-attach-glyph")).key("attach-files")
        .help(tr("Attach files or paste a clipboard image")).help_above()
        .disabled(!allowed).press_on_return()
        .on_press(|s:&mut State|{
            s.close_controls();
            s.attachment_menu=!s.attachment_menu;
        });
    Popover::new("composer-attachments")
        .trigger(trigger).open(s.attachment_menu&&allowed)
        .placement(Placement::TopEnd).gap(6.).label(tr("Attachments"))
        .on_close(|s:&mut State|s.attachment_menu=false)
        .content_with(||{
            let menu=col().w(230.).padding(5.).gap(2.)
                .child(menu_item(Icon::File,tr("Attach files")).key("browse-attachment-files").press_on_return()
                    .on_press(|s:&mut State,tx:&mut rune::Tx|{s.attachment_menu=false;s.pick_artifact_files(tx);}))
                .child(menu_item(Icon::Folder,tr("Attach path")).key("browse-attachment-path").press_on_return()
                    .help(tr("Attach a path reference, not a file snapshot"))
                    .on_press(|s:&mut State,tx:&mut rune::Tx|{s.attachment_menu=false;s.pick_files(tx);}))
                .child(menu_item(Icon::Copy,tr("Paste clipboard image")).key("paste-clipboard-image").press_on_return()
                    .help(tr("Reads only the current clipboard item after you choose this action."))
                    .on_press(|s:&mut State,tx:&mut rune::Tx|s.paste_current_clipboard_image(tx)));
            popover::raised(kit,menu,9.).fill(c(PANEL))
        })
        .build(layer).shrink_by(0.)
}
