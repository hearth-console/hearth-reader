//! Decodes the pictures, and brings them to their size on the screen. The
//! screentones of manga turn into stripes when a picture is made smaller by the
//! graphics card: here, every pixel of the page counts.

use std::io::Cursor;

use fast_image_resize::images::Image;
use fast_image_resize::{IntoImageView, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::{DynamicImage, ImageDecoder, ImageReader, Limits};

use crate::room::{Place, Room};
use crate::shelf::Size;

/// In bytes: what the largest page takes, at eight bytes for each pixel.
const LARGEST: u64 = 1 << 30;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no page is {0} by {1} pixels")]
    Size(u32, u32),
    #[error("the picture cannot be decoded: {0}")]
    Decode(#[from] image::ImageError),
    #[error("the picture cannot be read: {0}")]
    Read(#[from] std::io::Error),
    #[error("the picture cannot be resized: {0}")]
    Resize(#[from] fast_image_resize::ResizeError),
}

/// One byte for each pixel when it is grey, three in colour, and four when it is
/// not opaque.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pixel: PixelType,
}

impl Picture {
    /// The rows from `top`, at most `height` of them, as the graphics card wants
    /// them: red, green, blue and opacity, which the others are multiplied by.
    pub fn rows(&self, top: u32, height: u32) -> Vec<u8> {
        let row = self.pixel.size() * self.width as usize;
        let start = (row * top as usize).min(self.pixels.len());
        let end = (start + row * height as usize).min(self.pixels.len());
        let rows = &self.pixels[start..end];
        let opaque = |[red, green, blue]: [u8; 3]| [red, green, blue, u8::MAX];
        match self.pixel {
            PixelType::U8 => rows.iter().flat_map(|&grey| opaque([grey; 3])).collect(),
            PixelType::U8x3 => {
                let pixels = rows.as_chunks().0.iter();
                pixels.flat_map(|&colour| opaque(colour)).collect()
            }
            _ => {
                let pixels = rows.as_chunks().0.iter();
                pixels.flat_map(|&pixel| multiplied(pixel)).collect()
            }
        }
    }
}

fn multiplied([red, green, blue, opacity]: [u8; 4]) -> [u8; 4] {
    let by_opacity = |colour: u8| {
        let whole = u16::from(colour) * u16::from(opacity);
        ((whole + 127) / 255) as u8
    };
    [
        by_opacity(red),
        by_opacity(green),
        by_opacity(blue),
        opacity,
    ]
}

/// Reads a file, whatever its name says it is, once there is room for it. The
/// place is to be held as long as the picture is worked on.
pub fn decode<'a>(file: &[u8], room: &'a Room) -> Result<(DynamicImage, Place<'a>), Error> {
    let mut reader = ImageReader::new(Cursor::new(file)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(LARGEST);
    reader.limits(limits);
    let decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    Size::new(width, height).ok_or(Error::Size(width, height))?;
    let place = room.enter(decoder.total_bytes());
    // The library only resizes these.
    let picture = match DynamicImage::from_decoder(decoder)? {
        picture if picture.color().has_alpha() => picture.into_rgba8().into(),
        picture if picture.color().has_color() => picture.into_rgb8().into(),
        picture => picture.into_luma8().into(),
    };
    Ok((picture, place))
}

/// The picture `width` pixels wide, or as it is when it is not wider: the
/// graphics card enlarges it as well.
pub fn fit(picture: &DynamicImage, width: u32) -> Result<Picture, Error> {
    let (own_width, own_height) = (picture.width(), picture.height());
    let pixel = picture.pixel_type().unwrap_or(PixelType::U8x4);
    if width == 0 || own_width <= width {
        return Ok(Picture {
            width: own_width,
            height: own_height,
            pixels: picture.as_bytes().to_vec(),
            pixel,
        });
    }
    let ratio = f64::from(width) / f64::from(own_width);
    let height = ((f64::from(own_height) * ratio).round() as u32).max(1);
    let mut resized = Image::new(width, height, pixel);
    let filter = ResizeAlg::Convolution(fast_image_resize::FilterType::Lanczos3);
    Resizer::new().resize(
        picture,
        &mut resized,
        &ResizeOptions::new().resize_alg(filter),
    )?;
    Ok(Picture {
        width,
        height,
        pixels: resized.into_vec(),
        pixel,
    })
}

#[cfg(test)]
mod tests {
    use image::{GrayImage, ImageFormat, Luma, Rgb, RgbImage, Rgba, RgbaImage};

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
        let small = fit(&decode(file.get_ref(), &Room::new(0, 1))?.0, 170)?;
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
        let half = Rgba([200, 10, 20, 128]);
        let clear = DynamicImage::from(RgbaImage::from_pixel(40, 40, half));
        assert_eq!(fit(&clear, 10)?.rows(0, 1)[..4], [100, 5, 10, 128]);
        Ok(())
    }

    #[test]
    fn a_picture_that_is_no_page_is_not_decoded() -> TestResult {
        let mut file = Cursor::new(Vec::new());
        GrayImage::new(70_000, 1).write_to(&mut file, ImageFormat::Png)?;
        let room = Room::new(0, 1);
        let decoded = decode(file.get_ref(), &room);
        assert!(matches!(decoded, Err(Error::Size(70_000, 1))));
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
