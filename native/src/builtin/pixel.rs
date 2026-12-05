//! SVG text helpers shared by the built-in actions.

use std::sync::LazyLock;

use super::svg_text;

pub use svg_text::data_uri;

static PIXELOID: LazyLock<skrifa::FontRef<'static>> = LazyLock::new(|| skrifa::FontRef::new(include_bytes!("../../assets/fonts/PixeloidSans.ttf")).expect("bundled font is valid"));

pub fn text_path(text: &str, center: f32, baseline: u8, size: u8, fill: &str) -> String {
	svg_text::text_path(&PIXELOID, text, svg_text::Placement { center, baseline, size }, fill)
}

#[allow(dead_code)]
pub fn text_width(text: &str, size: u8) -> f32 {
	svg_text::text_width(&PIXELOID, text, size)
}
