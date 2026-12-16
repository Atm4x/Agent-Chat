//! Legacy JSON authoring codec. Semantic expansion and validation are shared.
use crate::ui_source::Source;
pub fn decode(source: &str) -> Result<Source, String> {
    serde_json::from_str(source).map_err(|error| error.to_string())
}
