//! Declarative scroll-chrome adapter for certified vertical native `ScrollBarStyle`s.
//!
//! Certifies only vertical, arrow-free, trough-free, zero-hold, instant-fade, spring-free native
//! bars (`ScrollBarStyle::native(...)`, including `.inside()`, `.gutter()`, `.always_visible()`,
//! `.device_pixels(scale)`, `.thumb_only()`, `.track_offset(...)`, and `.webkit_parts(...)`).
//! All other styles (arrows, springs, timed holds, animated fades, horizontal or 2-axis bars,
//! hover-targeted bars, and user `on_scroll_offset` compositions) stay on the normal full-frame
//! observer lane fail-closed.

use std::rc::Rc;

use rune::present::ScrollChromeDriver;

use super::bar::Bar;
use super::style::ScrollBarStyle;

impl ScrollBarStyle {
    /// Returns `true` when this style belongs to the certified declarative vertical native subset
    /// eligible for `PoseOnly` GPU scroll-chrome patching.
    pub(super) fn is_certified_vertical_native(&self) -> bool {
        !self.track.x
            && self.arrows.is_none()
            && self.track.arrow == 0.0
            && self.track_fill.is_none()
            && self.track_hover.is_none()
            && self.track_border.is_none()
            && self.track.hold.is_zero()
            && self.track.enter == rune::Anim::INSTANT
            && self.track.leave == rune::Anim::INSTANT
            && self.track.tint == rune::Spring::NONE
            && !self.track.targeted
            && !self.track.scroll_only
    }
}

struct NativeBarChromeDriver {
    bar: Rc<Bar>,
    overlay: bool,
}

pub(super) fn driver(bar: Rc<Bar>, overlay: bool) -> Rc<dyn ScrollChromeDriver> {
    Rc::new(NativeBarChromeDriver { bar, overlay })
}

impl ScrollChromeDriver for NativeBarChromeDriver {
    fn on_normal_scroll(&self, at: rune::ScrollPos, _scrolled: bool, _instant: bool, _now: f64) {
        self.bar.follow_with_corner(at, self.overlay, 0.0);
    }

    fn vertical_thumb_metrics(&self, _now: f64) -> Option<(f32, f32, f32)> {
        let style = self.bar.style.get()?;
        Some((style.track.min_thumb, style.track.pixels, style.track.border))
    }
}
