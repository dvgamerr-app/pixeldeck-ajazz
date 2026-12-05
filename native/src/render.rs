//! Composes the image of a key or touch zone: state image, title, overlays, press shrink.
//! Port of `src/lib/rendererHelper.ts`; sizes are relative to a 144 px key like the original.

use crate::model::{ActionKind, ActionState, Alignment, Controller};

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use ab_glyph::{Font as _, FontArc, PxScale, ScaleFont as _};
use base64::Engine as _;
use image::{imageops, Rgba, RgbaImage};

const BASE_SIZE: f32 = 144.0;
const MAX_DECODED_IMAGES: usize = 256;

static DEFAULT_FONT: &[u8] = include_bytes!("../assets/fonts/PixeloidSans.ttf");
static ALERT_PNG: &[u8] = include_bytes!("../assets/alert.png");
static OK_PNG: &[u8] = include_bytes!("../assets/ok.png");

/// Canvas size of a slot. Keys are square; touch zones match the device's zone upload.
pub fn canvas_size(controller: Controller) -> (u32, u32) {
	match controller {
		Controller::Keypad => (144, 144),
		Controller::Encoder => (176, 112),
	}
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Overlay {
	pub ok: bool,
	pub alert: bool,
	pub pressed: bool,
}

/// Decodes and caches images; cheap to clone.
#[derive(Clone)]
pub struct Renderer {
	font: FontArc,
	cache: Arc<Mutex<HashMap<String, Arc<RgbaImage>>>>,
}

impl Default for Renderer {
	fn default() -> Self {
		Self {
			font: FontArc::try_from_slice(DEFAULT_FONT).expect("bundled font is valid"),
			cache: Arc::default(),
		}
	}
}

impl Renderer {
	/// Render one state. `None` state renders an empty (transparent) canvas.
	pub fn render(&self, controller: Controller, kind: Option<ActionKind>, state: Option<&ActionState>, overlay: Overlay) -> RgbaImage {
		self.render_state(controller, kind, 0, state, overlay)
	}

	/// Like `render`, for state `index` (picks that state's default icon when the image is unset).
	pub fn render_state(&self, controller: Controller, kind: Option<ActionKind>, index: usize, state: Option<&ActionState>, overlay: Overlay) -> RgbaImage {
		let (width, height) = canvas_size(controller);
		let mut canvas = RgbaImage::new(width, height);
		let scale = width as f32 / BASE_SIZE;
		if let Some(state) = state {
			let source = if state.image.is_empty() { format!("builtin:{kind:?}:{index}") } else { state.image.clone() };
			let resized = self.cached(format!("scaled:{width}:{height}:{source}"), || {
				let base = self.base_image(kind, index, &state.image)?;
				Some(imageops::resize(base.as_ref(), width, height, imageops::FilterType::Triangle))
			});
			if let Some(resized) = resized {
				imageops::overlay(&mut canvas, resized.as_ref(), 0, 0);
			}
			if state.show && !state.text.is_empty() {
				draw_text(&mut canvas, &self.font, state, scale);
			}
		}
		if overlay.ok {
			draw_overlay(&mut canvas, OK_PNG);
		}
		if overlay.alert {
			draw_overlay(&mut canvas, ALERT_PNG);
		}
		if overlay.pressed {
			shrink_for_press(&mut canvas);
		}
		canvas
	}

	/// The configured image, or the action's default icon when none is set.
	/// A configured image that fails to decode yields `None`, like the original's "icon unavailable".
	fn base_image(&self, kind: Option<ActionKind>, index: usize, source: &str) -> Option<Arc<RgbaImage>> {
		if source.is_empty() {
			let spec = kind?.spec();
			let icon = spec.state_icons.get(index).copied().unwrap_or(spec.icon);
			return self.cached(format!("{}:{index}", source_key(kind?)), || decode_bytes(icon));
		}
		self.cached(source.to_owned(), || load_source(source))
	}

	fn cached(&self, key: String, load: impl FnOnce() -> Option<RgbaImage>) -> Option<Arc<RgbaImage>> {
		if let Some(image) = self.cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(&key) {
			return Some(image.clone());
		}
		let image = Arc::new(load()?);
		let mut cache = self.cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
		if cache.len() >= MAX_DECODED_IMAGES {
			cache.clear();
		}
		cache.insert(key, image.clone());
		Some(image)
	}
}

fn source_key(kind: ActionKind) -> String {
	format!("builtin:{kind:?}")
}

/// PNG, JPEG, GIF (first frame), BMP or SVG.
fn decode_bytes(bytes: &[u8]) -> Option<RgbaImage> {
	if looks_like_svg(bytes) {
		return rasterize_svg(bytes);
	}
	image::load_from_memory(bytes).ok().map(|image| image.to_rgba8())
}

fn looks_like_svg(bytes: &[u8]) -> bool {
	let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]);
	head.contains("<svg")
}

/// Rasterize so the longer side is 288 px; the caller resizes to the slot.
fn rasterize_svg(bytes: &[u8]) -> Option<RgbaImage> {
	rasterize_svg_to(bytes, 288.0)
}

static APP_ICON: &[u8] = include_bytes!("../assets/app-icon.svg");

/// The app icon as a square RGBA image (tray icon).
pub fn app_icon(size: u32) -> RgbaImage {
	let image = rasterize_svg_to(APP_ICON, size as f32).unwrap_or_else(|| RgbaImage::new(size, size));
	imageops::resize(&image, size, size, imageops::FilterType::Triangle)
}

fn rasterize_svg_to(bytes: &[u8], target: f32) -> Option<RgbaImage> {
	let tree = resvg::usvg::Tree::from_data(bytes, &resvg::usvg::Options::default()).ok()?;
	let size = tree.size();
	let scale = target / size.width().max(size.height());
	let width = (size.width() * scale).round().max(1.0) as u32;
	let height = (size.height() * scale).round().max(1.0) as u32;
	let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)?;
	resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
	// tiny-skia stores premultiplied RGBA.
	let mut image = RgbaImage::from_raw(width, height, pixmap.take())?;
	for pixel in image.pixels_mut() {
		let alpha = u16::from(pixel[3]);
		if alpha > 0 && alpha < 255 {
			for channel in 0..3 {
				pixel[channel] = ((u16::from(pixel[channel]) * 255 + alpha / 2) / alpha).min(255) as u8;
			}
		}
	}
	Some(image)
}

/// A `data:image/...;base64,` URL or a file path.
pub(crate) fn load_source(source: &str) -> Option<RgbaImage> {
	if let Some(rest) = source.strip_prefix("data:") {
		let (meta, data) = rest.split_once(',')?;
		if data.is_empty() {
			return None;
		}
		if meta.ends_with(";base64") {
			let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim_end()).ok()?;
			return decode_bytes(&bytes);
		}
		// Percent-encoded markup, e.g. `data:image/svg+xml,%3Csvg...`. A malformed sequence falls back to the raw text.
		let markup = urlencoding::decode(data).map(|text| text.into_owned()).unwrap_or_else(|_| data.to_owned());
		return decode_bytes(markup.as_bytes());
	}
	decode_bytes(&std::fs::read(source).ok()?)
}

/// `#RRGGBB` or `#RGB`; anything else is white.
pub fn parse_colour(colour: &str) -> Rgba<u8> {
	let hex = colour.trim().trim_start_matches('#');
	let expanded: String = match hex.len() {
		3 => hex.chars().flat_map(|c| [c, c]).collect(),
		6 => hex.to_owned(),
		_ => return Rgba([255, 255, 255, 255]),
	};
	match u32::from_str_radix(&expanded, 16) {
		Ok(value) => Rgba([(value >> 16) as u8, (value >> 8) as u8, value as u8, 255]),
		Err(_) => Rgba([255, 255, 255, 255]),
	}
}

fn draw_text(canvas: &mut RgbaImage, font: &FontArc, state: &ActionState, scale: f32) {
	if !state.bold && !state.italic {
		draw_text_layer(canvas, font, state, scale);
		return;
	}
	let mut layer = RgbaImage::new(canvas.width(), canvas.height());
	draw_text_layer(&mut layer, font, state, scale);
	for (x, y, pixel) in layer.enumerate_pixels() {
		if pixel[3] == 0 {
			continue;
		}
		let shear = if state.italic { ((canvas.height() as f32 / 2.0 - y as f32) * 0.2).round() as i32 } else { 0 };
		let width = if state.bold { (2.0 * scale).ceil() as i32 } else { 0 };
		for offset in 0..=width {
			blend(canvas, x as i32 + shear + offset - width / 2, y as i32, *pixel, f32::from(pixel[3]) / 255.0);
		}
	}
}

fn draw_text_layer(canvas: &mut RgbaImage, font: &FontArc, state: &ActionState, scale: f32) {
	let size = f32::from(state.size) * 2.0 * scale;
	let line_width = 3.0 * scale;
	let colour = parse_colour(&state.colour);
	let lines: Vec<&str> = state.text.split('\n').collect();
	let height = canvas.height() as f32;
	let block = size * lines.len() as f32;
	let top = match state.alignment {
		Alignment::Top => -(size * 0.2),
		Alignment::Middle => height / 2.0 - block * 0.5,
		Alignment::Bottom => height - block - line_width,
	};
	let center = canvas.width() as f32 / 2.0;
	let scaled = font.as_scaled(PxScale::from(size));
	for (index, line) in lines.iter().enumerate() {
		let line_top = top + size * index as f32;
		let width = line_advance(&scaled, line);
		let left = center - width / 2.0;
		let baseline = line_top + scaled.ascent();
		// Stroke: black copies around the glyphs, then the fill on top (like strokeText + fillText).
		let radius = line_width / 2.0;
		for (dx, dy) in stroke_offsets(radius) {
			draw_line(canvas, &scaled, line, left + dx, baseline + dy, Rgba([0, 0, 0, 255]));
		}
		draw_line(canvas, &scaled, line, left, baseline, colour);
		if state.underline {
			draw_underline(canvas, colour, center, line_top + size, width);
		}
	}
}

fn stroke_offsets(radius: f32) -> impl Iterator<Item = (f32, f32)> {
	(0..8).map(move |step| {
		let angle = step as f32 * std::f32::consts::FRAC_PI_4;
		(angle.cos() * radius, angle.sin() * radius)
	})
}

fn line_advance<F: ab_glyph::Font>(font: &ab_glyph::PxScaleFont<F>, line: &str) -> f32 {
	let mut width = 0.0;
	let mut previous = None;
	for character in line.chars() {
		let glyph = font.glyph_id(character);
		if let Some(previous) = previous {
			width += font.kern(previous, glyph);
		}
		width += font.h_advance(glyph);
		previous = Some(glyph);
	}
	width
}

fn draw_line<F: ab_glyph::Font>(canvas: &mut RgbaImage, font: &ab_glyph::PxScaleFont<F>, line: &str, left: f32, baseline: f32, colour: Rgba<u8>) {
	let mut x = left;
	let mut previous = None;
	for character in line.chars() {
		let id = font.glyph_id(character);
		if let Some(previous) = previous {
			x += font.kern(previous, id);
		}
		let glyph = id.with_scale_and_position(font.scale(), ab_glyph::point(x, baseline));
		x += font.h_advance(id);
		previous = Some(id);
		let Some(outlined) = font.outline_glyph(glyph) else { continue };
		let bounds = outlined.px_bounds();
		outlined.draw(|gx, gy, coverage| {
			let px = bounds.min.x as i32 + gx as i32;
			let py = bounds.min.y as i32 + gy as i32;
			blend(canvas, px, py, colour, coverage);
		});
	}
}

fn draw_underline(canvas: &mut RgbaImage, colour: Rgba<u8>, x: f32, y: f32, width: f32) {
	fill_rect(canvas, x - width / 2.0 - 3.0, y, width + 6.0, 9.0, Rgba([0, 0, 0, 255]));
	fill_rect(canvas, x - width / 2.0, y + 4.0, width, 3.0, colour);
}

fn fill_rect(canvas: &mut RgbaImage, x: f32, y: f32, width: f32, height: f32, colour: Rgba<u8>) {
	for py in y.round() as i32..(y + height).round() as i32 {
		for px in x.round() as i32..(x + width).round() as i32 {
			blend(canvas, px, py, colour, 1.0);
		}
	}
}

fn blend(canvas: &mut RgbaImage, x: i32, y: i32, colour: Rgba<u8>, coverage: f32) {
	if x < 0 || y < 0 || x >= canvas.width() as i32 || y >= canvas.height() as i32 || coverage <= 0.0 {
		return;
	}
	let alpha = coverage.min(1.0);
	let pixel = canvas.get_pixel_mut(x as u32, y as u32);
	let dst_alpha = f32::from(pixel[3]) / 255.0;
	let out_alpha = alpha + dst_alpha * (1.0 - alpha);
	for channel in 0..3 {
		let src = f32::from(colour[channel]);
		let dst = f32::from(pixel[channel]);
		let value = if out_alpha > 0.0 { (src * alpha + dst * dst_alpha * (1.0 - alpha)) / out_alpha } else { 0.0 };
		pixel[channel] = value.round() as u8;
	}
	pixel[3] = (out_alpha * 255.0).round() as u8;
}

fn draw_overlay(canvas: &mut RgbaImage, bytes: &[u8]) {
	// A missing overlay must not block rendering.
	let Some(overlay) = decode_bytes(bytes) else { return };
	let resized = imageops::resize(&overlay, canvas.width(), canvas.height(), imageops::FilterType::Triangle);
	imageops::overlay(canvas, &resized, 0, 0);
}

/// Draw the image 10% smaller on every side while the key is held.
fn shrink_for_press(canvas: &mut RgbaImage) {
	let (width, height) = canvas.dimensions();
	let margin = 0.1;
	let inner_width = (width as f32 * (1.0 - margin * 2.0)).round() as u32;
	let inner_height = (height as f32 * (1.0 - margin * 2.0)).round() as u32;
	let small = imageops::resize(canvas, inner_width, inner_height, imageops::FilterType::Triangle);
	*canvas = RgbaImage::new(width, height);
	imageops::overlay(canvas, &small, i64::from((width - inner_width) / 2), i64::from((height - inner_height) / 2));
}

/// Fit an image inside a 288 px square, centred, keeping its aspect ratio (port of `resizeImage`).
pub fn fit_square(image: &RgbaImage) -> RgbaImage {
	const SIZE: u32 = 288;
	let (width, height) = image.dimensions();
	let (scaled_width, scaled_height) = if width > height {
		(SIZE, (SIZE as f32 * height as f32 / width as f32).round() as u32)
	} else if width < height {
		((SIZE as f32 * width as f32 / height as f32).round() as u32, SIZE)
	} else {
		(SIZE, SIZE)
	};
	let resized = imageops::resize(image, scaled_width.max(1), scaled_height.max(1), imageops::FilterType::Triangle);
	let mut canvas = RgbaImage::new(SIZE, SIZE);
	imageops::overlay(&mut canvas, &resized, i64::from((SIZE - resized.width()) / 2), i64::from((SIZE - resized.height()) / 2));
	canvas
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn bold_and_italic_change_only_the_title_layer() {
		let renderer = Renderer::default();
		let mut state = ActionState {
			text: "Title".into(),
			..ActionState::default()
		};
		let normal = renderer.render(Controller::Keypad, None, Some(&state), Overlay::default());
		state.bold = true;
		let bold = renderer.render(Controller::Keypad, None, Some(&state), Overlay::default());
		assert_ne!(normal, bold);
		state.bold = false;
		state.italic = true;
		assert_ne!(normal, renderer.render(Controller::Keypad, None, Some(&state), Overlay::default()));
		state.show = false;
		assert!(renderer.render(Controller::Keypad, None, Some(&state), Overlay::default()).pixels().all(|pixel| pixel[3] == 0));
	}

	fn png_data_url(image: &RgbaImage) -> String {
		let mut bytes = Vec::new();
		image.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
		format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
	}

	fn state_with_image(image: String) -> ActionState {
		ActionState {
			image,
			show: false,
			..ActionState::default()
		}
	}

	#[test]
	fn keys_and_touch_zones_use_their_canvas_sizes() {
		let renderer = Renderer::default();
		assert_eq!(renderer.render(Controller::Keypad, None, None, Overlay::default()).dimensions(), (144, 144));
		assert_eq!(renderer.render(Controller::Encoder, None, None, Overlay::default()).dimensions(), (176, 112));
	}

	#[test]
	fn data_url_image_fills_the_canvas() {
		let red = RgbaImage::from_pixel(4, 4, Rgba([255, 0, 0, 255]));
		let image = Renderer::default().render(Controller::Keypad, None, Some(&state_with_image(png_data_url(&red))), Overlay::default());
		assert_eq!(*image.get_pixel(72, 72), Rgba([255, 0, 0, 255]));
	}

	#[test]
	fn broken_image_renders_nothing_instead_of_failing() {
		let state = state_with_image("data:image/png;base64,".to_owned());
		let image = Renderer::default().render(Controller::Keypad, None, Some(&state), Overlay::default());
		assert!(image.pixels().all(|pixel| pixel[3] == 0));
	}

	#[test]
	fn missing_file_renders_nothing() {
		let state = state_with_image("Z:/does/not/exist.png".to_owned());
		let image = Renderer::default().render(Controller::Keypad, None, Some(&state), Overlay::default());
		assert!(image.pixels().all(|pixel| pixel[3] == 0));
	}

	#[test]
	fn empty_image_uses_the_action_default_icon() {
		let image = Renderer::default().render(Controller::Keypad, Some(ActionKind::Multi), Some(&state_with_image(String::new())), Overlay::default());
		assert!(image.pixels().any(|pixel| pixel[3] > 0));
	}

	#[test]
	fn title_draws_pixels_in_the_title_colour() {
		let state = ActionState {
			text: "Hi".to_owned(),
			colour: "#00FF00".to_owned(),
			..ActionState::default()
		};
		let image = Renderer::default().render(Controller::Keypad, None, Some(&state), Overlay::default());
		assert!(image.pixels().any(|pixel| *pixel == Rgba([0, 255, 0, 255])));
	}

	#[test]
	fn hidden_title_draws_nothing() {
		let state = ActionState {
			text: "Hi".to_owned(),
			show: false,
			..ActionState::default()
		};
		let image = Renderer::default().render(Controller::Keypad, None, Some(&state), Overlay::default());
		assert!(image.pixels().all(|pixel| pixel[3] == 0));
	}

	#[test]
	fn pressed_key_leaves_a_transparent_border() {
		let white = RgbaImage::from_pixel(4, 4, Rgba([255, 255, 255, 255]));
		let overlay = Overlay { pressed: true, ..Overlay::default() };
		let image = Renderer::default().render(Controller::Keypad, None, Some(&state_with_image(png_data_url(&white))), overlay);
		assert_eq!(image.get_pixel(2, 2)[3], 0);
		assert_eq!(image.get_pixel(72, 72)[3], 255);
	}

	#[test]
	fn percent_encoded_svg_data_url_renders() {
		let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="176" height="112"><rect width="176" height="112" fill="#ff0000"/></svg>"##;
		let source = format!("data:image/svg+xml,{}", urlencoding::encode(svg));
		let image = Renderer::default().render(Controller::Encoder, None, Some(&state_with_image(source)), Overlay::default());
		assert_eq!(*image.get_pixel(88, 56), Rgba([255, 0, 0, 255]));
	}

	#[test]
	fn every_action_has_a_default_icon_that_decodes() {
		for kind in ActionKind::ALL {
			assert!(decode_bytes(kind.spec().icon).is_some(), "{kind:?}");
			for icon in kind.spec().state_icons {
				assert!(decode_bytes(icon).is_some(), "{kind:?} state icon");
			}
		}
	}

	#[test]
	fn app_icon_rasterizes_at_the_requested_size() {
		let icon = app_icon(32);
		assert_eq!(icon.dimensions(), (32, 32));
		assert!(icon.pixels().any(|pixel| pixel[3] > 0));
	}

	#[test]
	fn colours_parse_long_and_short_hex() {
		assert_eq!(parse_colour("#FF8000"), Rgba([255, 128, 0, 255]));
		assert_eq!(parse_colour("#0f0"), Rgba([0, 255, 0, 255]));
		assert_eq!(parse_colour("nonsense"), Rgba([255, 255, 255, 255]));
	}

	#[test]
	fn wide_image_is_letterboxed_into_a_square() {
		let wide = RgbaImage::from_pixel(200, 100, Rgba([0, 0, 255, 255]));
		let fitted = fit_square(&wide);
		assert_eq!(fitted.dimensions(), (288, 288));
		assert_eq!(fitted.get_pixel(144, 10)[3], 0);
		assert_eq!(fitted.get_pixel(144, 144)[3], 255);
	}
}
