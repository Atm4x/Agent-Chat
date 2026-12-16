use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComparisonSpec {
    pub before_message_id: i64,
    pub after_message_id: i64,
    #[serde(default = "before")]
    pub before_label: String,
    #[serde(default = "after")]
    pub after_label: String,
}
fn before() -> String { "Before".into() }
fn after() -> String { "After".into() }
impl ComparisonSpec {
    pub fn validate(&self) -> Result<(), String> {
        if self.before_message_id <= 0 || self.after_message_id <= 0 || self.before_message_id == self.after_message_id {
            return Err("image_comparison requires two distinct positive attachment message IDs".into());
        }
        if [&self.before_label, &self.after_label].iter().any(|s| s.trim().is_empty() || s.len() > 160 || s.chars().any(char::is_control)) {
            return Err("Invalid image comparison label".into());
        }
        Ok(())
    }
}

#[cfg(any(feature = "desktop", test))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub zoom: f32,
    pub pan: [f32; 2],
}
#[cfg(any(feature = "desktop", test))]
impl Default for Camera {
    fn default() -> Self { Self { zoom: 1., pan: [0.5; 2] } }
}
#[cfg(any(feature = "desktop", test))]
impl Camera {
    pub fn zoom_to(&mut self, zoom: f32) {
        if zoom.is_finite() { self.zoom = zoom.clamp(1., 8.); }
        if self.zoom == 1. { self.pan = [0.5; 2]; }
    }
    pub fn rect(self, viewport: [f32; 2], image: [u32; 2]) -> [f32; 4] {
        let [w, h] = viewport;
        let [iw, ih] = image.map(|x| x.max(1) as f32);
        let fit = (w / iw).min(h / ih) * self.zoom;
        let size = [iw * fit, ih * fit];
        let offset = std::array::from_fn::<_, 2, _>(|i| {
            let spare = viewport[i] - size[i];
            if spare >= 0. { spare * 0.5 } else { spare * self.pan[i] }
        });
        [offset[0], offset[1], size[0], size[1]]
    }
    pub fn dragged(self, viewport: [f32; 2], images: [[u32; 2]; 2], delta: [f32; 2]) -> Self {
        let rects = images.map(|image| self.rect(viewport, image));
        let pan = std::array::from_fn(|i| {
            let overflow = (rects[0][i + 2].max(rects[1][i + 2]) - viewport[i]).max(0.);
            if overflow > 0.5 && delta[i].is_finite() { (self.pan[i] - delta[i] / overflow).clamp(0., 1.) } else { self.pan[i] }
        });
        Self { pan, ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fit_and_shared_pan_preserve_aspect_and_bounds() {
        let mut c = Camera::default();
        assert_eq!(c.rect([300., 200.], [600, 300]), [0., 25., 300., 150.]);
        c.zoom_to(2.);
        assert_eq!(c.rect([300., 200.], [600, 300]), [-150., -50., 600., 300.]);
        let d = c.dragged([300., 200.], [[600, 300], [200, 400]], [10000., -10000.]);
        assert_eq!(d.pan, [0., 1.]);
        assert_eq!(d.rect([300., 200.], [600, 300]), [0., -100., 600., 300.]);
        assert_eq!(d.rect([300., 200.], [200, 400]), [50., -200., 200., 400.]);
        c.zoom_to(100.); assert_eq!(c.zoom, 8.);
        c.zoom_to(1.); assert_eq!(c, Camera::default());
    }
    #[test]
    fn strict_standalone_schema() {
        let node = r#"{"type":"image_comparison","spec":{"before_message_id":1,"after_message_id":2}}"#;
        assert!(crate::dsl::parse(node).is_ok());
        assert!(crate::dsl::parse(&node.replace(":2", ":1")).is_err());
        assert!(crate::dsl::parse(&node.replace(":2", ":0")).is_err());
        assert!(crate::dsl::parse(&node.replace(":2", ":2,\"path\":\"a.png\"")).is_err());
        assert!(crate::dsl::parse(&format!(r#"{{"type":"column","children":[{node}]}}"#)).is_err());
    }
}
