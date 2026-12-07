//! SVG text helpers shared by the built-in actions.

use std::sync::LazyLock;

use super::svg_text;

pub use svg_text::data_uri;

static PIXELOID: LazyLock<skrifa::FontRef<'static>> = LazyLock::new(|| skrifa::FontRef::new(include_bytes!("../../assets/fonts/PixeloidSans.ttf")).expect("bundled font is valid"));

pub fn text_path(text: &str, center: f32, baseline: u8, size: u8, fill: &str) -> String {
	svg_text::text_path(&PIXELOID, text, svg_text::Placement { center, baseline, size }, fill)
}

/// Smallest size that can still be read on the real hardware.
pub const MIN_SIZE: u8 = 9;

pub fn text_width(text: &str, size: u8) -> f32 {
	svg_text::text_width(&PIXELOID, text, size)
}

/// Shrinks text that would be wider than `width`, never below [`MIN_SIZE`].
pub fn fit_text_path(text: &str, center: f32, baseline: u8, size: u8, width: f32, fill: &str) -> String {
	let measured = text_width(text, size);
	let size = if measured > width {
		((f32::from(size) * width / measured).floor() as u8).max(MIN_SIZE)
	} else {
		size
	};
	text_path(text, center, baseline, size, fill)
}
