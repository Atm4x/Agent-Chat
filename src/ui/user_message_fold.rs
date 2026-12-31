//! Bounded preview for outgoing messages. Never pass a hidden suffix to
//! Presentation, Rune text shaping, link extraction, or the accessibility tree.
use crate::ui::action_style::{ChromeControl,HoverSkin};
use super::*;
use unicode_segmentation::UnicodeSegmentation;

const PREVIEW_BYTES: usize = 1536;
const PREVIEW_GRAPHEMES: usize = 420;
const PREVIEW_LINES: usize = 6;

pub(super) fn preview_end(text:&str)->Option<usize> {
    let slice=&text[..text.floor_char_boundary(PREVIEW_BYTES)];
    let cut=slice.len()!=text.len();
    let mut breaks=0;
    let mut last=0;
    for (count,(start,g)) in slice.grapheme_indices(true).enumerate() {
        if count==PREVIEW_GRAPHEMES {return Some(start);}
        if g.contains(['\n','\r']) {
            breaks+=1;
            if breaks==PREVIEW_LINES{return Some(start);}
        }
        last=start;
    }
    // At a byte cap the final cluster may extend into the next slice.
    cut.then_some(last)
}

pub(super) fn long_user(m:&Message,display:&str)->bool {
    m.role=="user" && m.question_answer.is_none() &&
        !matches!(m.kind.as_str(),"workspace_change"|"permission_decision") &&
        preview_end(display).is_some()
}

pub(super) fn disclosure(m:&Message,expanded:bool)->El {
    let mid=m.id;
    let label=tr(if expanded{"Collapse message"}else{"Expand message"});
    row().key(format!("user-message-toggle-{mid}")).items_center().justify_center().px(9.).min_h(24.)
            .radius(7.).hover(c("#3c3b39"))
            .focus_ring(2.,-1.,c(ACCENT))
            .chrome_button().focusable(true).press_on_return().cursor(rune::Cursor::Pointer)
            .label(label).child(l(label,12.,550.,INK))
            .on_press(move |s:&mut State,tx:&mut rune::Tx|{
                s.history_motion.discard_intent();
                tx.release_stick_bottom(s.history_key());
                tx.clear_text_selection();
                if s.expanded_user_messages.remove(&mid){
                    tx.keep_on_screen(format!("user-message-toggle-{mid}"));
                    s.parsed.remove(&mid);
                }else {
                    tx.keep_on_screen(format!("user-message-start-{mid}"));
                    s.expanded_user_messages.insert(mid);
                    s.parse_expanded_user_message(mid);
                }
                s.timeline_epoch=s.timeline_epoch.wrapping_add(1);
                s.detail_version=s.detail_version.wrapping_add(1);
                if let Some(p)=s.pass_by_row.get(&mid){s.inner_requests.insert(p.id,crate::store::InnerRequest::Around(mid));s.refresh();}
                tx.instant();
            })
}

pub(super) fn copy_control(m:&Message)->El {
    let mid=m.id;
    row().key(format!("copy-user-message-{mid}")).size(24.,22.).items_center().justify_center()
        .chrome_button().focusable(true).press_on_return().cursor(rune::Cursor::Pointer)
        .radius(4.).chrome_hover(HoverSkin::Soft).label(tr("Copy message")).help(tr("Copy message"))
        .child(Icon::Copy.draw(13.,MUTED))
        .on_press(move |s:&mut State,tx:&mut rune::Tx|{
            if let Some(m)=s.history.rows.iter().find(|m|m.id==mid && m.role=="user"){
                let display=s.active.as_deref().map_or(m.text.as_str(),|chat|
                    artifacts::owner_display_text(&s.store,chat,mid,&m.text));
                tx.copy(display.to_owned());
            }
        })
}

pub(super) fn excerpt(m:&Message,display:&str,k:&Kit)->El {
    let end=preview_end(display).unwrap_or(display.len());
    let preview=display[..end].trim_end();
    // Markdown sees only this bounded prefix. Do not frame it as an interactive
    // Rich UI document: an incomplete fence is just preview content.
    presentation::user_excerpt(&format!("{preview}…"),k)
        .key(format!("user-message-preview-{}",m.id))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_bounds_graphemes_newlines_and_huge_clusters() {
        assert_eq!(preview_end("ordinary short text"),None);
        assert_eq!(preview_end("one\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix\r\nseven"),Some(32));
        let emoji="👩‍🔬".repeat(900);
        let end=preview_end(&emoji).unwrap();
        assert!(end<PREVIEW_BYTES && emoji[..end].graphemes(true).all(|s|s=="👩‍🔬"));
        let combining=format!("a{}","\u{301}".repeat(9000));
        assert_eq!(preview_end(&combining),Some(0));
    }
}
