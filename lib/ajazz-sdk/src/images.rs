use image::{ColorType, DynamicImage, GenericImageView, ImageError};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;

use crate::{Kind, AjazzError};

/// Image rotation
#[derive(Copy, Clone, Debug, Hash, PartialEq, Eq)]
pub enum ImageRotation {
    /// No rotation
    Rot0,
    /// 90 degrees clockwise
    Rot90,
    /// 180 degrees
    Rot180,
    /// 90 degrees counter-clockwise
    Rot270,
}

/// Image mirroring
#[derive(Copy, Clone, Debug, Hash, PartialEq, Eq)]
pub enum ImageMirroring {
    /// No image mirroring
    None,
    /// Flip by X
    X,
    /// Flip by Y
    Y,
    /// Flip by both axes
    Both,
}

/// Image format
#[derive(Copy, Clone, Debug, Hash, PartialEq, Eq)]
pub enum ImageMode {
    /// No image
    None,
    /// Jpeg image
    JPEG,
}

/// Image format used by the device
#[derive(Copy, Clone, Debug, Hash, PartialEq, Eq)]
pub struct ImageFormat {
    /// Image format/mode
    pub mode: ImageMode,
    /// Image size
    pub size: (usize, usize),
    /// Image rotation
    pub rotation: ImageRotation,
    /// Image mirroring
    pub mirror: ImageMirroring,
}

#[cfg(feature = "async")]
#[derive(Default)]
pub(crate) struct ImageEncoder {
    entries: std::collections::VecDeque<(ImageFormat, DynamicImage, Vec<u8>)>,
}

#[cfg(feature = "async")]
impl ImageEncoder {
    pub(crate) fn encode(
        &mut self,
        format: ImageFormat,
        image: DynamicImage,
    ) -> Result<Vec<u8>, ImageError> {
        if let Some(index) = self.entries.iter().position(|(cached_format, source, _)| {
            *cached_format == format && source == &image
        }) {
            let entry = self.entries.remove(index).expect("cached index exists");
            let encoded = entry.2.clone();
            self.entries.push_front(entry);
            return Ok(encoded);
        }
        if image.as_bytes().len() > 1024 * 1024 {
            return convert_image_with_format(format, image);
        }
        let encoded = convert_image_with_format(format, image.clone())?;
        self.entries.push_front((format, image, encoded.clone()));
        while self.entries.len() > 64
            || self
                .entries
                .iter()
                .map(|(_, source, bytes)| source.as_bytes().len() + bytes.len())
                .sum::<usize>()
                > 8 * 1024 * 1024
        {
            self.entries.pop_back();
        }
        Ok(encoded)
    }
}

impl Default for ImageFormat {
    fn default() -> Self {
        Self {
            mode: ImageMode::None,
            size: (0, 0),
            rotation: ImageRotation::Rot0,
            mirror: ImageMirroring::None,
        }
    }
}

/// Converts image into image data depending on provided kind of device
pub fn convert_image(kind: Kind, image: DynamicImage) -> Result<Vec<u8>, ImageError> {
    convert_image_with_format(kind.key_image_format(), image)
}

/// Converts image into image data depending on provided image format
pub fn convert_image_with_format(
    image_format: ImageFormat,
    image: DynamicImage,
) -> Result<Vec<u8>, ImageError> {
    convert_image_with_format_and_max_size(image_format, image, None)
}

pub(crate) fn convert_image_with_format_max_size(
    image_format: ImageFormat,
    image: DynamicImage,
    max_size: usize,
) -> Result<Vec<u8>, ImageError> {
    convert_image_with_format_and_max_size(image_format, image, Some(max_size))
}

fn convert_image_with_format_and_max_size(
    image_format: ImageFormat,
    image: DynamicImage,
    max_size: Option<usize>,
) -> Result<Vec<u8>, ImageError> {
    // Ensuring size of the image
    let (ws, hs) = image_format.size;

    // Applying rotation
    let image = match image_format.rotation {
        ImageRotation::Rot0 => image,
        ImageRotation::Rot90 => image.rotate90(),
        ImageRotation::Rot180 => image.rotate180(),
        ImageRotation::Rot270 => image.rotate270(),
    };

    let image = if image.dimensions() == (ws as u32, hs as u32) {
        image
    } else {
        image.resize_exact(ws as u32, hs as u32, FilterType::Triangle)
    };

    // Applying mirroring
    let image = match image_format.mirror {
        ImageMirroring::None => image,
        ImageMirroring::X => image.fliph(),
        ImageMirroring::Y => image.flipv(),
        ImageMirroring::Both => image.fliph().flipv(),
    };

    let image_data = image.into_rgb8().into_raw();

    // Encoding image
    match image_format.mode {
        ImageMode::None => Ok(vec![]),
        ImageMode::JPEG => {
            let mut last_attempt = Vec::new();
            for quality in [90, 80, 70, 60, 50, 40, 30, 20, 10, 5, 1] {
                let mut buf = Vec::new();
                let mut encoder = JpegEncoder::new_with_quality(&mut buf, quality);
                encoder.encode(&image_data, ws as u32, hs as u32, ColorType::Rgb8.into())?;

                if max_size.map(|limit| buf.len() <= limit).unwrap_or(true) {
                    return Ok(buf);
                }
                last_attempt = buf;
            }
            Ok(last_attempt)
        }
    }
}

/// Converts image into image data depending on provided kind of device, can be safely ran inside [multi_thread](tokio::runtime::Builder::new_multi_thread) runtime
#[cfg(feature = "async")]
#[cfg_attr(docsrs, doc(cfg(feature = "async")))]
pub fn convert_image_async(kind: Kind, image: DynamicImage) -> Result<Vec<u8>, AjazzError> {
    Ok(tokio::task::block_in_place(move || {
        convert_image(kind, image)
    })?)
}

/// Converts image into image data depending on provided image format, can be safely ran inside [multi_thread](tokio::runtime::Builder::new_multi_thread) runtime
#[cfg(feature = "async")]
#[cfg_attr(docsrs, doc(cfg(feature = "async")))]
pub fn convert_image_with_format_async(
    format: ImageFormat,
    image: DynamicImage,
) -> Result<Vec<u8>, AjazzError> {
    Ok(tokio::task::block_in_place(move || {
        convert_image_with_format(format, image)
    })?)
}

/// Rect to be used when trying to send image to lcd screen
pub struct ImageRect {
    /// Width of the image
    pub w: u16,

    /// Height of the image
    pub h: u16,

    /// Data of the image row by row as RGB
    pub data: Vec<u8>,
}

impl ImageRect {
    /// Converts image to image rect
    pub fn from_image(image: DynamicImage) -> Result<ImageRect, AjazzError> {
        let (image_w, image_h) = image.dimensions();

        let image_data = image.into_rgb8().to_vec();

        let mut buf = Vec::new();
        let mut encoder = JpegEncoder::new_with_quality(&mut buf, 90);
        encoder.encode(&image_data, image_w, image_h, ColorType::Rgb8.into())?;

        Ok(ImageRect {
            w: image_w as u16,
            h: image_h as u16,
            data: buf,
        })
    }

    /// Converts image to image rect, can be safely ran inside [multi_thread](tokio::runtime::Builder::new_multi_thread) runtime
    #[cfg(feature = "async")]
    #[cfg_attr(docsrs, doc(cfg(feature = "async")))]
    pub fn from_image_async(image: DynamicImage) -> Result<ImageRect, AjazzError> {
        tokio::task::block_in_place(move || ImageRect::from_image(image))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct WriteImageParameters {
    pub image_report_length: usize,
    pub image_report_payload_length: usize,
}

impl WriteImageParameters {
    pub fn for_kind(kind: Kind) -> Self {
        let image_report_length = match kind {
            kind if kind.is_v1_api() => 513,
            kind if kind.is_v2_api() => 1025,
            _ => 1024,
        };

        let image_report_header_length = 1;
        let image_report_payload_length = image_report_length - image_report_header_length;

        Self {
            image_report_length,
            image_report_payload_length,
        }
    }
}

#[cfg(test)]
mod tests {
    use image::{DynamicImage, ImageBuffer, Rgb};

    use super::{
        ImageFormat, ImageMirroring, ImageMode, ImageRotation, convert_image_with_format,
        convert_image_with_format_max_size,
    };

    #[cfg(feature = "async")]
    #[test]
    fn cached_encoding_preserves_pixels_and_device_orientation() {
        let mut encoder = super::ImageEncoder::default();
        let image = DynamicImage::ImageRgb8(ImageBuffer::from_fn(144, 144, |x, y| {
            Rgb([x as u8, y as u8, 64])
        }));
        for format in [
            crate::Kind::Akp05E552A.key_image_format(),
            crate::Kind::Akp05E552A.touch_zone_image_format().unwrap(),
        ] {
            let expected = convert_image_with_format(format, image.clone()).unwrap();
            assert_eq!(encoder.encode(format, image.clone()).unwrap(), expected);
            assert_eq!(encoder.encode(format, image.clone()).unwrap(), expected);
        }
    }

    #[test]
    fn jpeg_can_be_reduced_to_fit_a_sixteen_bit_protocol_length() {
        let image = DynamicImage::ImageRgb8(ImageBuffer::from_fn(800, 480, |x, y| {
            Rgb([
                (x.wrapping_mul(37) + y.wrapping_mul(17)) as u8,
                (x.wrapping_mul(13) + y.wrapping_mul(43)) as u8,
                (x.wrapping_mul(53) + y.wrapping_mul(29)) as u8,
            ])
        }));
        let format = ImageFormat {
            mode: ImageMode::JPEG,
            size: (800, 480),
            rotation: ImageRotation::Rot0,
            mirror: ImageMirroring::None,
        };

        let unrestricted = convert_image_with_format(format, image.clone()).unwrap();
        assert!(unrestricted.len() > u16::MAX as usize);

        let limited =
            convert_image_with_format_max_size(format, image, u16::MAX as usize).unwrap();
        assert!(limited.len() <= u16::MAX as usize);
    }
}
