//! Startup (boot logo) image projects: layers composed onto the device's logo canvas.
//! Port of `src/lib/startupImage.ts` (`getFittedImageSize`, `drawComposedImage`).

use image::{Rgba, RgbaImage};
use serde::{Deserialize, Serialize};

pub const MAX_LAYERS: usize = 64;
pub const MAX_FILE_SIZE: usize = 10 * 1024 * 1024;
pub const ALLOWED_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "bmp", "svg"];

/// AKP05E_552A key apertures and touch strip in the 810 x 470 logo space (preview overlay only).
pub struct Mask {
	pub key_size: u32,
	pub key_x: [u32; 5],
	pub key_y: [u32; 2],
	pub strip: (u32, u32, u32, u32),
}

pub const AKP05_MASK: Mask = Mask {
	key_size: 126,
	key_x: [0, 170, 340, 510, 680],
	key_y: [0, 170],
	strip: (0, 340, 810, 130),
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layer {
	pub id: String,
	pub name: String,
	/// `data:` URL of the source image.
	pub image: String,
	pub zoom: f32,
	pub offset_x: f32,
	pub offset_y: f32,
	/// Degrees, clockwise.
	pub rotation: f32,
}

impl Layer {
	pub fn new(id: String, name: String, image: String) -> Self {
		Self {
			id,
			name,
			image,
			zoom: 1.0,
			offset_x: 0.0,
			offset_y: 0.0,
			rotation: 0.0,
		}
	}
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Project {
	pub layers: Vec<Layer>,
}

/// Size of an image scaled to cover the output, then by `zoom`.
pub fn fitted_size(image: (u32, u32), output: (u32, u32), zoom: f32) -> (f32, f32) {
	let (width, height) = (image.0.max(1) as f32, image.1.max(1) as f32);
	let fill = (output.0 as f32 / width).max(output.1 as f32 / height);
	(width * fill * zoom, height * fill * zoom)
}

/// Draw the layers in order on black: each centred, offset, rotated about its centre.
/// `decoded[i]` is the image of `layers[i]`; layers that failed to decode are skipped.
pub fn compose(layers: &[Layer], decoded: &[Option<RgbaImage>], output: (u32, u32)) -> RgbaImage {
	compose_scaled(layers, decoded, output, 1.0)
}

pub fn preview(layers: &[Layer], decoded: &[Option<RgbaImage>], output: (u32, u32)) -> RgbaImage {
	let scale = 640.0 / output.0.max(1) as f32;
	compose_scaled(layers, decoded, (640, (output.1 as f32 * scale).round().max(1.0) as u32), scale)
}

fn compose_scaled(layers: &[Layer], decoded: &[Option<RgbaImage>], output: (u32, u32), offset_scale: f32) -> RgbaImage {
	let mut canvas = RgbaImage::from_pixel(output.0, output.1, Rgba([0, 0, 0, 255]));
	for (layer, image) in layers.iter().zip(decoded) {
		let Some(image) = image else { continue };
		let (fitted_width, fitted_height) = fitted_size(image.dimensions(), output, layer.zoom);
		if fitted_width < 0.5 || fitted_height < 0.5 {
			continue;
		}
		let center_x = output.0 as f32 / 2.0 + layer.offset_x * offset_scale;
		let center_y = output.1 as f32 / 2.0 + layer.offset_y * offset_scale;
		let (sin, cos) = layer.rotation.to_radians().sin_cos();
		let scale_x = image.width() as f32 / fitted_width;
		let scale_y = image.height() as f32 / fitted_height;
		for y in 0..output.1 {
			for x in 0..output.0 {
				// Inverse transform: canvas pixel centre -> layer space -> source pixel.
				let dx = x as f32 + 0.5 - center_x;
				let dy = y as f32 + 0.5 - center_y;
				let local_x = dx * cos + dy * sin + fitted_width / 2.0;
				let local_y = -dx * sin + dy * cos + fitted_height / 2.0;
				if local_x < 0.0 || local_y < 0.0 || local_x >= fitted_width || local_y >= fitted_height {
					continue;
				}
				let source_x = ((local_x * scale_x) as u32).min(image.width() - 1);
				let source_y = ((local_y * scale_y) as u32).min(image.height() - 1);
				let source = image.get_pixel(source_x, source_y);
				let alpha = f32::from(source[3]) / 255.0;
				if alpha <= 0.0 {
					continue;
				}
				let target = canvas.get_pixel_mut(x, y);
				for channel in 0..3 {
					target[channel] = (f32::from(source[channel]) * alpha + f32::from(target[channel]) * (1.0 - alpha)).round() as u8;
				}
			}
		}
	}
	canvas
}

/// Check a picked file before it becomes a layer.
pub fn validate_file(name: &str, size: usize) -> anyhow::Result<()> {
	let extension = name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
	if !ALLOWED_EXTENSIONS.contains(&extension.as_str()) {
		anyhow::bail!("{name} is not a PNG, JPEG, BMP or SVG image");
	}
	if size > MAX_FILE_SIZE {
		anyhow::bail!("{name} is larger than 10 MB");
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn image_is_scaled_to_cover_the_output() {
		let rounded = |(width, height): (f32, f32)| (width.round(), height.round());
		assert_eq!(rounded(fitted_size((100, 100), (810, 470), 1.0)), (810.0, 810.0));
		assert_eq!(rounded(fitted_size((1620, 470), (810, 470), 1.0)), (1620.0, 470.0));
		assert_eq!(rounded(fitted_size((100, 100), (810, 470), 0.5)), (405.0, 405.0));
	}

	#[test]
	fn empty_project_is_black() {
		let image = compose(&[], &[], (810, 470));
		assert_eq!(image.dimensions(), (810, 470));
		assert_eq!(*image.get_pixel(400, 200), Rgba([0, 0, 0, 255]));
	}

	#[test]
	fn layer_covers_the_canvas_and_offsets_move_it() {
		let red = RgbaImage::from_pixel(10, 10, Rgba([255, 0, 0, 255]));
		let mut layer = Layer::new("1".into(), "red".into(), String::new());
		layer.zoom = 0.5;
		let image = compose(std::slice::from_ref(&layer), &[Some(red.clone())], (810, 470));
		assert_eq!(*image.get_pixel(405, 235), Rgba([255, 0, 0, 255]));
		assert_eq!(*image.get_pixel(5, 5), Rgba([0, 0, 0, 255]), "a half-size layer leaves the corners black");

		layer.offset_x = 300.0;
		let moved = compose(&[layer], &[Some(red)], (810, 470));
		assert_eq!(*moved.get_pixel(200, 235), Rgba([0, 0, 0, 255]));
		assert_eq!(*moved.get_pixel(705, 235), Rgba([255, 0, 0, 255]));
	}

	#[test]
	fn later_layers_draw_on_top_and_undecoded_layers_are_skipped() {
		let red = RgbaImage::from_pixel(4, 4, Rgba([255, 0, 0, 255]));
		let blue = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 255, 255]));
		let layers = vec![
			Layer::new("1".into(), "red".into(), String::new()),
			Layer::new("2".into(), "blue".into(), String::new()),
			Layer::new("3".into(), "broken".into(), String::new()),
		];
		let image = compose(&layers, &[Some(red), Some(blue), None], (810, 470));
		assert_eq!(*image.get_pixel(405, 235), Rgba([0, 0, 255, 255]));
	}

	#[test]
	fn rotation_turns_a_wide_layer_upright() {
		// A thin horizontal bar rotated 90 degrees covers the centre column, not the centre row's ends.
		let bar = RgbaImage::from_pixel(100, 10, Rgba([0, 255, 0, 255]));
		let mut layer = Layer::new("1".into(), "bar".into(), String::new());
		layer.zoom = 0.1;
		layer.rotation = 90.0;
		let image = compose(&[layer], &[Some(bar)], (810, 470));
		assert_eq!(*image.get_pixel(405, 235), Rgba([0, 255, 0, 255]));
		assert_eq!(*image.get_pixel(405 + 100, 235), Rgba([0, 0, 0, 255]));
	}

	#[test]
	fn only_supported_files_under_10_mb_are_accepted() {
		assert!(validate_file("logo.PNG", 100).is_ok());
		assert!(validate_file("logo.gif", 100).is_err());
		assert!(validate_file("logo.png", MAX_FILE_SIZE + 1).is_err());
	}
}
