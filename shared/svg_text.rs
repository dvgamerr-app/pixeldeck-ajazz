//! SVG text helpers shared by the plugin crates through `#[path]`.
//! Each plugin supplies its own font face; everything else is identical.

use skrifa::{
	charmap::Charmap,
	instance::{LocationRef, Size},
	outline::{DrawSettings, OutlineGlyph, OutlinePen},
};

use skrifa::{FontRef, GlyphId, MetadataProvider};

use std::fmt::Write;

struct GlyphPath {
	data: String,
	x: f32,
}

impl GlyphPath {
	/// Appends one path command with the glyph x offset applied to every x coordinate.
	fn command(&mut self, op: char, points: &[(f32, f32)]) {
		self.data.push(op);
		for (index, (x, y)) in points.iter().enumerate() {
			if index > 0 {
				self.data.push(' ');
			}
			let _ = write!(self.data, "{} {}", (x + self.x) as i32, *y as i32);
		}
	}
}

impl OutlinePen for GlyphPath {
	fn move_to(&mut self, x: f32, y: f32) {
		self.command('M', &[(x, y)]);
	}

	fn line_to(&mut self, x: f32, y: f32) {
		self.command('L', &[(x, y)]);
	}

	fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
		self.command('Q', &[(x1, y1), (x, y)]);
	}

	// The argument list is dictated by the `OutlinePen` trait.
	fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
		self.command('C', &[(x1, y1), (x2, y2), (x, y)]);
	}

	fn close(&mut self) {
		self.data.push('Z');
	}
}

fn glyph_for(charmap: &Charmap<'_>, character: char) -> Option<GlyphId> {
	charmap.map(character).or_else(|| charmap.map('?'))
}

#[derive(Clone, Copy)]
pub struct Placement {
	pub center: f32,
	pub baseline: u8,
	pub size: u8,
}

fn units_per_em(face: &FontRef<'_>) -> f32 {
	let metrics = face.metrics(Size::unscaled(), LocationRef::default());
	f32::from(metrics.units_per_em)
}

fn draw_glyph(outline: &OutlineGlyph<'_>, path: &mut GlyphPath) {
	let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
	let start = path.data.len();
	if outline.draw(settings, path).is_err() {
		path.data.truncate(start);
	}
}

pub fn text_path(face: &FontRef<'_>, text: &str, placement: Placement, fill: &str) -> String {
	let center = placement.center;
	let baseline = placement.baseline;
	let size = placement.size;
	let scale = f32::from(size) / units_per_em(face);
	let charmap = face.charmap();
	let outlines = face.outline_glyphs();
	let metrics = face.glyph_metrics(Size::unscaled(), LocationRef::default());
	let mut path = GlyphPath {
		data: String::with_capacity(text.len() * 80),
		x: 0.0,
	};
	for character in text.chars() {
		let Some(glyph) = glyph_for(&charmap, character) else {
			continue;
		};
		if let Some(outline) = outlines.get(glyph) {
			draw_glyph(&outline, &mut path);
		}
		path.x += metrics.advance_width(glyph).unwrap_or_default();
	}
	let x = center - path.x * scale / 2.0;
	let data = path.data;
	let transform = format!("translate({x:.2} {baseline}) scale({scale:.5} -{scale:.5})");
	format!(r##"<path d="{data}" transform="{transform}" fill="{fill}"/>"##)
}

#[allow(dead_code)]
pub fn text_width(face: &FontRef<'_>, text: &str, size: u8) -> f32 {
	let charmap = face.charmap();
	let metrics = face.glyph_metrics(Size::unscaled(), LocationRef::default());
	let mut advance = 0.0;
	for character in text.chars() {
		if let Some(glyph) = glyph_for(&charmap, character) {
			advance += metrics.advance_width(glyph).unwrap_or_default();
		}
	}
	advance * f32::from(size) / units_per_em(face)
}

pub fn data_uri(svg: &str) -> String {
	let mut encoded = String::with_capacity(svg.len() * 2);
	for byte in svg.bytes() {
		if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
			encoded.push(byte as char);
		} else {
			let _ = write!(encoded, "%{byte:02X}");
		}
	}
	format!("data:image/svg+xml,{encoded}")
}
