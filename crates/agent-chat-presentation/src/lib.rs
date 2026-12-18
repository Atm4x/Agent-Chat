//! Shared message framing and Rune presentation primitives.
//! Hosts own navigation, clipboard, and persisted expansion; this crate does
//! not open files, talk to MCP, or require the application's State or Store.
mod framing;
pub use framing::{CodeFile, Part, CompiledPart, compile, compile_visual, parse};

pub mod navigation;
#[cfg(feature="rune-render")]
pub mod inline_image;
#[cfg(feature="rune-render")]
mod render;
#[cfg(feature="rune-render")]
pub use render::*;

#[cfg(feature="rune-render")]
pub type CodeKey = (i64, usize, usize);

#[cfg(feature="rune-render")]
pub trait Host: 'static {
    fn navigate(&mut self, _url: &str, _tx: &mut rune::Tx) {}
    fn copy(&mut self, _tx: &mut rune::Tx, _text: &str) {}
    fn code_open(&self, _key: CodeKey) -> bool { false }
    fn toggle_code(&mut self, _key: CodeKey) {}
}
#[cfg(all(test, feature="rune-render"))]
mod layout_tests;


#[cfg(feature="rune-render")]
mod preview;
#[cfg(feature="rune-render")]
pub use preview::{RichVisualBackendRequired, TextPreviewHost, parse_text_preview, render_text_preview};

pub mod dsl;
pub mod choice_ui;
pub mod collection;
pub mod components;
pub mod data_ui;
pub mod cache_budget;
pub mod environment;
pub mod expression_memo;
pub mod graphics_model;
#[cfg(feature="desktop")]
pub mod graphics_projection;
pub mod higher_order;
pub mod image_comparison;
pub mod layout_model;
pub mod number_vector;
pub mod numeric_prop;
#[cfg(feature="desktop")]
pub mod render_plan;
pub mod runtime_value;
pub mod scene_authoring;
pub mod scene_layout;
pub mod semantic;
pub mod simulation;
pub mod spatial_model;
pub mod ui_jsx;
pub mod ui_json;
pub mod ui_source;
pub mod visual_items;
pub mod workspace_model;
pub mod design_tokens;
#[cfg(test)]
mod test_alloc;
pub mod github_diff_ref;

#[cfg(feature="desktop")]
pub mod visual_core;

#[cfg(feature="desktop")]
mod report_preview;
#[cfg(feature="desktop")]
pub use report_preview::{ReportPreview, ReportPreviewHost};

pub mod message_format;
#[cfg(feature="desktop")]
pub mod visual_style;
