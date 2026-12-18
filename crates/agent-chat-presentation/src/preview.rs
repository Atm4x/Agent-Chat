use std::collections::BTreeSet;

use rune::{El, col};
use rune_kit::Kit;

use crate::{CodeKey, Host, Part, code_stack, md, parse};

/// Headless state for the shared prose and grouped-code renderer. It never
/// opens links or writes to the OS clipboard. Code expansion remains local.
#[derive(Default)]
pub struct TextPreviewHost {
    open: BTreeSet<CodeKey>,
}
impl Host for TextPreviewHost {
    fn code_open(&self, key: CodeKey) -> bool { self.open.contains(&key) }
    fn toggle_code(&mut self, key: CodeKey) {
        if !self.open.remove(&key) { self.open.insert(key); }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RichVisualBackendRequired;

/// Standalone preview of legacy prose and grouped code. A full Agent Chat
/// visual requires its rich backend, so this path explicitly refuses it
/// rather than silently producing a substitute.
pub fn render_text_preview(
    parts: &[Part],
    message: i64,
    host: &TextPreviewHost,
    k: &Kit,
) -> Result<El, RichVisualBackendRequired> {
    let mut result = col().w_full().gap(12.);
    for (i,p) in parts.iter().enumerate() {
        let next = match p {
            Part::Markdown(source) => md::<TextPreviewHost>(source,k),
            Part::Code(files) => code_stack(files,message,i,host,k),
            Part::Visual { .. } => return Err(RichVisualBackendRequired),
        };
        result = result.child(next);
    }
    Ok(result)
}

pub fn parse_text_preview(source: &str) -> Result<Vec<Part>, RichVisualBackendRequired> {
    let parts = parse(source);
    if parts.iter().any(|p| matches!(p, Part::Visual { .. })) {
        return Err(RichVisualBackendRequired);
    }
    Ok(parts)
}
