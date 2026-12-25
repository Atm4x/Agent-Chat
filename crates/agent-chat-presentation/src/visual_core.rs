//! Shared Rune builders for the first portable rich-message slice.
use rune::{El, TextStyle, col};
use rune_kit::{BarChart, Kit};
use crate::{ACCENT, EDGE, INK, MUTED, SURFACE, c, label, dsl, environment::VarRead, visual_items};

pub fn visual_text(text:String,tone:Option<&str>)->El {
    let ink=match tone {
        Some("muted")=>MUTED,Some("accent"|"info"|"blue")=>ACCENT,
        Some("success"|"green")=>"#83d6a5",Some("danger"|"red")=>"#f28a92",
        Some("signed")=>tone_color(Some(dsl::TextTone::Signed),&text),
        Some("warning"|"yellow")=>"#e4bf87",_=>INK,
    };
    let heading=tone==Some("heading");
    if heading {label(text,17.,650.,ink)} else {crate::message_prose(text,400.,ink)}.selectable(true)
}
pub fn tone_color(tone: Option<dsl::TextTone>, value: &str) -> &'static str {
    use dsl::TextTone::*;
    match tone {
        Some(Info) => ACCENT, Some(Success) => "#83d6a5", Some(Danger) => "#f28a92", Some(Warning) => "#e4bf87", Some(Muted) => MUTED,
        Some(Signed) => {let n=value.trim().trim_end_matches('%').trim().parse::<f64>(); match n {Ok(n) if n>0.=>"#83d6a5",Ok(n) if n<0.=>"#f28a92",_=>INK}},
        _ => INK,
    }
}

pub fn metric( name: &str, value: &str, unit: &str, tone: Option<dsl::TextTone>) -> El {
        col()
            .w_full()
            .gap(3.)
            .child(label(name, 12., 500., MUTED).selectable(true))
            .child(rune::rich(format!("{value}{unit}"),if unit.is_empty(){vec![]}else{vec![rune::Span::new(value.len(),value.len()+unit.len()).size(13.).weight(450.).color(c(MUTED))]}).font(TextStyle::new(23.,600.).lh(29.).features("'tnum' 1")).color(c(tone_color(tone,value))).wrap().selectable(true))
    }

pub fn panel() -> El {
        col()
            .w_full()
            .gap(12.)
            .padding(14.)
            .radius(14.)
            .fill(c(SURFACE))
            .border(1., c(EDGE))
    }

pub fn chart_color(index: usize) -> rune::Color {
    const COLORS: [&str; 6] = ["#78b6fa", "#62d1b3", "#f4b76f", "#ec8590", "#b3a5e8", "#b3c9d9"];
    c(COLORS[index % COLORS.len()])
}

#[inline(never)]
pub fn document(children: Vec<El>) -> El {
    col().w_full().gap(12.).children(children)
}
#[inline(never)]
pub fn section(title: String, description: String, children: Vec<El>) -> El {
    col().w_full().gap(9.)
        .child(label(title,16.,650.,INK).selectable(true))
        .children((!description.is_empty()).then(|| label(description,13.,400.,MUTED).selectable(true)))
        .children(children)
}
#[inline(never)]
pub fn metrics(items: &dsl::ItemList<dsl::Metric>, vars: &dyn VarRead) -> Result<El,String> {
    let items=visual_items::metrics(items,vars)?;
    if items.is_empty(){return Ok(col().w_full().child(label("No data for this selection",12.,400.,MUTED)));}
    Ok(col().w_full().auto_fit_columns(112.).gap(12.)
        .children(items.into_iter().map(|m|metric(&m.label,&m.value,&m.unit,m.tone).min_w(0.))))
}
#[inline(never)]
pub fn bars<H:'static>(
    key: String, title: String, items: &dsl::ItemList<dsl::Bar>, vars:&dyn VarRead, kit:&Kit,
    selected: impl FnOnce(u64)->Option<usize>,
    on_hover: impl Fn(&mut H,Option<usize>,u64)+'static,
) -> Result<El,String> {
    let items=visual_items::bars(items,vars,32)?;
    if items.is_empty(){return Ok(panel().child(label(title,14.,600.,INK)).child(label("No data for this selection",12.,400.,MUTED)));}
    let revision=visual_items::bar_revision(&items);
    let mut chart=BarChart::new(&key).label(title.clone()).stacked_labels().color(chart_color(0));
    for item in items {let ink=item.ink(chart_color(0));chart=chart.bar_colored(item.name,item.value as f32,ink);}
    Ok(panel().child(label(title,14.,600.,INK))
        .child(chart.hovered(selected(revision)).on_hover(move|state:&mut H,index|on_hover(state,index,revision)).build(kit)))
}
