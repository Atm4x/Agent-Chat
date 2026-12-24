use super::{ACCENT, BG, EDGE, HOVER, INK, PANEL, c, canvas, col, l, tr};
use rune::El;

/// Control surfaces used by the agent panel. Keep semantic actions visually
/// different from status labels and disclosure text.
pub(super) const ACTION_TILE: &str = "#323232";

#[derive(Clone, Copy)]
enum ActionLook {
    Standard,
    Primary,
}

#[derive(Clone,Copy)]
pub(super) enum HoverSkin { Soft, Row, Edge, Pressable }

#[derive(Clone,Copy)]
pub(super) enum ChoiceRole { Checkbox, ComboBox, Option }


/// Common chrome semantics and interaction colors. Geometry, i18n,
/// enabled state, selection and event handlers stay with the control.
pub(super) trait ChromeControl {
    fn chrome_button(self)->El;
    fn chrome_hover(self,skin:HoverSkin)->El;
    fn chrome_choice(self,role:ChoiceRole)->El;
}
impl ChromeControl for El {
    fn chrome_button(self)->El{self.role("button")}
    fn chrome_choice(self,role:ChoiceRole)->El{
        self.role(match role{ChoiceRole::Checkbox=>"checkbox",ChoiceRole::ComboBox=>"combobox",ChoiceRole::Option=>"option"})
    }
    fn chrome_hover(self,skin:HoverSkin)->El{
        match skin {
            HoverSkin::Soft=>self.hover(c(PANEL)),
            HoverSkin::Row=>self.hover(c(HOVER)),
            HoverSkin::Edge=>self.hover(c(EDGE)),
            HoverSkin::Pressable=>self.hover(c(HOVER)).press(c(EDGE)),
        }
    }
}

pub(super) fn plan_command(label:&str)->El {
    text_button(label,true).press_on_return()
}

/// Existing owner-identity confirmation button. This is intentionally larger
/// than an inline tool action: it sits at an explicit trust boundary.
pub(super) fn owner_confirmation(text:&str,primary:bool)->El{
    col().padding(10.).radius(9.).fill(c(if primary{ACCENT}else{PANEL}))
        .hover(c(if primary{"#a4cafa"}else{EDGE}))
        .child(l(text,13.,600.,if primary{BG}else{INK}))
}

pub(super) fn danger_surface(el:El)->El {
    el.fill(c("#492a2c")).hover(c("#5a3034"))
}

pub(super) fn toolbar_button(label:&str,size:f32)->El {
    col().size(size,size).shrink().radius(7.).items_center().justify_center()
        .chrome_hover(HoverSkin::Pressable).chrome_button().focusable(true).label(label).help(label)
}

/// Composer-specific compact interactive surface. Its rest paint matches the
/// editor, but the hover layer must be visibly different on that exact surface.
/// Do not apply a global row hover token (#222222) to the same-colored editor.
// Secondary pointer targets stay at 28 logical points; the main action is
// 32. Adjacent ghost hit areas do not overlap, and their large ink and rounded
// hover surfaces provide separation without adding artificial empty gutters.
pub(super) const COMPOSER_CONTROL:f32=32.;
pub(super) const COMPOSER_GAP:f32=0.;
pub(super) const COMPOSER_VERTICAL_GAP:f32=4.;
pub(super) const COMPOSER_GLYPH:f32=21.;
pub(super) const COMPOSER_SECONDARY:f32=28.;
pub(super) const COMPOSER_RADIUS:f32=24.;
pub(super) const COMPOSER_INSET:f32=COMPOSER_RADIUS-COMPOSER_CONTROL/2.;
pub(super) fn composer_surface(el:El)->El{
    el.radius(8.).fill(c(PANEL)).hover(c("#383838")).press(c("#444444"))
        .cursor(rune::Cursor::Pointer).focus_ring(1.,-1.,c(INK))
}
pub(super) fn composer_icon(label:&str)->El{
    composer_surface(col().size(COMPOSER_SECONDARY,COMPOSER_SECONDARY).shrink_by(0.).items_center().justify_center())
        .chrome_button().focusable(true).label(label).help(label)
}

pub(super) fn danger_button(label:&str)->El {
    let title=tr(label);
    danger_surface(col().min_h(28.).items_center().justify_center().px(9.).py(5.).radius(7.))
        .press(c("#41262a"))
        .chrome_button().focusable(true).press_on_return().label(title)
        .child(l(title,11.5,650.,"#fbd5d8").truncate().min_w(0.))
}

/// An inline disclosure reads as one text control. The chevron is a
/// decorative child; mouse and keyboard activate the entire title group.
pub(super) fn inline_disclosure(el:El,label:&str,expanded:bool)->El {
    el.no_focus_ring().chrome_button().focusable(true).press_on_return().expanded(expanded).label(label)
}

pub(super) fn disclosure_chevron(expanded:bool)->El{
    let line=if expanded {vec![[2.5,4.],[5.5,7.],[8.5,4.]]}else{vec![[4.,2.5],[7.,5.5],[4.,8.5]]};
    let glyph=rune::Shape::new().stroke(line,1.3,c(INK)).view_box(11.,11.);
    canvas(glyph).size(11.,11.).shrink_by(0.)
}

fn surface(title: &str, look: ActionLook) -> El {
    let (fill, hover) = match look {
        ActionLook::Standard => (PANEL,HOVER),
        ActionLook::Primary => (ACTION_TILE,"#424242"),
    };
    col().min_h(28.).items_center().justify_center()
        .px(9.).py(5.).radius(7.).fill(c(fill)).hover(c(hover)).press(c(EDGE))
        .chrome_button().focusable(true).label(title)
}

pub(super) fn text_button(text: impl Into<String>, primary: bool) -> El {
    let title=text.into();
    let title=tr(&title).to_owned();
    let look=if primary{ActionLook::Primary}else{ActionLook::Standard};
    surface(&title,look).child(l(title,11.5,600.,if primary{ACCENT}else{INK}).truncate().min_w(0.))
}


fn outlined(el:El,selected:bool)->El {
    el.border(1.,c(if selected{ACCENT}else{EDGE}))
}

/// Compact model choice in the agent launch panel.
pub(super) fn choice_button(label:&str, selected:bool)->El {
    outlined(col().min_h(33.).items_center().justify_center()
        .grow(1.).min_w(0.).px(8.).py(6.).radius(8.)
        .fill(c(if selected{ACTION_TILE}else{BG})),selected)
        .chrome_hover(HoverSkin::Soft).chrome_button().focusable(true).label(label)
        .child(l(label,12.,600.,if selected{ACCENT}else{INK}).truncate().min_w(0.))
}
