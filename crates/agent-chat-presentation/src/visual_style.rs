use rune::{El,col};
use rune_kit::Kit;
use crate::c;

pub use crate::design_tokens::{SURFACE,PANEL,EDGE,MUTED,SELECTED,INFO_SOFT,SUCCESS_SOFT,WARNING_SOFT,DANGER_SOFT};

pub fn card()->El {
    col().w_full().gap(12.).padding(16.).radius(16.).fill(c(SURFACE)).border(1.,c(EDGE))
}

pub fn controls(base:&Kit)->Kit {
    let mut k=base.clone();
    k.c.layer_01=c(SURFACE);
    k.c.layer_02=c(PANEL);
    k.c.layer_03=c("#34383f");
    k.c.layer_04=c("#41454d");
    k.c.bg_button_neutral=c(PANEL);
    k.c.border_base=c(EDGE);
    k.c.border_muted=c(EDGE);
    k.c.border_weak=c("#262a30");
    k.c.text_muted=c(MUTED);
    k.c.bg_contrast=c("#eceef1");
    k.c.text_contrast=c("#16181b");
    k.radius.sm=8.;
    k.radius.md=12.;
    k
}

pub use crate::visual_core::chart_color;
