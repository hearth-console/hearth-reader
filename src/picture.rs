//! Decodes the pictures, and brings them to their size on the screen. The
//! screentones of manga turn into stripes when a picture is made smaller by the
//! graphics card: here, every pixel of the page counts.

use std::io::Cursor;

use fast_image_resize::images::Image;
use fast_image_resize::{IntoImageView, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::{DynamicImage, ImageReader, Limits};

/// In bytes, once decoded: more than the strip of any webtoon.
const LARGEST: u64 = 1 << 30;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the picture cannot be decoded: {0}")]
    Decode(#[from] image::ImageError),
    #[error("the picture cannot be read: {0}")]
    Read(#[from] std::io::Error),
    #[error("the picture cannot be resized: {0}")]
    Resize(#[from] fast_image_resize::ResizeError),
}

/// Four bytes for each pixel: red, green, blue and opacity.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Picture {
    /// The rows from `top`, at most `height` of them.
    pub fn rows(&self, top: u32, height: u32) -> &[u8] {
        let row = 4 * self.width as usize;
        let start = (row * top as usize).min(self.pixels.len());
        let end = (start + row * height as usize).min(self.pixels.len());
        &self.pixels[start..end]
    }
}

/// Reads a file, whatever its name says it is.
pub fn decode(file: &[u8]) -> Result<DynamicImage, Error> {
    let mut reader = ImageReader::new(Cursor::new(file)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(LARGEST);
    reader.limits(limits);
    // The library only resizes these two.
    Ok(match reader.decode()? {
        picture if picture.color().has_alpha() => picture.into_rgba8().into(),
        picture if picture.color().has_color() => picture.into_rgb8().into(),
        picture => picture.into_luma8().into(),
    })
}

/// The picture `width` pixels wide, or as it is when it is not wider: the
/// graphics card enlarges it as well.
pub fn fit(picture: &DynamicImage, width: u32) -> Result<Picture, Error> {
    let (own_width, own_height) = (picture.width(), picture.height());
    if width == 0 || own_width <= width {
        return Ok(Picture {
            width: own_width,
            height: own_height,
            pixels: picture.to_rgba8().into_raw(),
        });
    }
    let ratio = f64::from(width) / f64::from(own_width);
    let height = ((f64::from(own_height) * ratio).round() as u32).max(1);
    let pixel = picture.pixel_type().unwrap_or(PixelType::U8x4);
    let mut resized = Image::new(width, height, pixel);
    let filter = ResizeAlg::Convolution(fast_image_resize::FilterType::Lanczos3);
    Resizer::new().resize(
        picture,
        &mut resized,
        &ResizeOptions::new().resize_alg(filter),
    )?;
    let bytes = resized.into_vec();
    let opaque = |[red, green, blue]: [u8; 3]| [red, green, blue, u8::MAX];
    let pixels = match pixel {
        PixelType::U8 => bytes.iter().flat_map(|&grey| opaque([grey; 3])).collect(),
        PixelType::U8x3 => bytes
            .as_chunks()
            .0
            .iter()
            .flat_map(|&colour| opaque(colour))
            .collect(),
        _ => bytes,
    };
    Ok(Picture {
        width,
        height,
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use image::{GrayImage, ImageFormat, Luma, Rgb, RgbImage, RgbaImage};

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_screentone_becomes_an_even_grey() -> TestResult {
        // One dot out of four, as a printer makes a light grey.
        let tone = GrayImage::from_fn(600, 900, |x, y| {
            Luma([if x % 2 == 0 && y % 2 == 0 { 0 } else { 255 }])
        });
        let mut file = Cursor::new(Vec::new());
        tone.write_to(&mut file, ImageFormat::Png)?;
        let small = fit(&decode(file.get_ref())?, 170)?;
        assert_eq!((small.width, small.height), (170, 255));
        let row = small.rows(100, 1);
        let middle: Vec<u8> = row.as_chunks::<4>().0[10..160]
            .iter()
            .map(|it| it[0])
            .collect();
        let (darkest, lightest) = (middle.iter().min(), middle.iter().max());
        assert!(darkest > Some(&181) && lightest < Some(&201), "{middle:?}");
        Ok(())
    }

    #[test]
    fn colours_and_opacity_are_kept() -> TestResult {
        let red = DynamicImage::from(RgbImage::from_pixel(40, 40, Rgb([200, 10, 20])));
        assert_eq!(fit(&red, 10)?.rows(5, 1)[..4], [200, 10, 20, 255]);
        assert_eq!(fit(&red, 80)?.width, 40);
        let clear = DynamicImage::from(RgbaImage::new(40, 40));
        assert_eq!(fit(&clear, 10)?.rows(0, 1)[..4], [0, 0, 0, 0]);
        Ok(())
    }

    #[test]
    fn the_rows_of_a_picture_stop_at_its_end() -> TestResult {
        let grey = DynamicImage::from(GrayImage::new(8, 10));
        let picture = fit(&grey, 0)?;
        assert_eq!(picture.rows(8, 4).len(), 2 * 8 * 4);
        assert!(picture.rows(12, 4).is_empty());
        Ok(())
    }
}
