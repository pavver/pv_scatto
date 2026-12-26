//! Operations on the whole picture: resize, rotate, flip, canvas size, and the colour, edge and
//! watermark effects of [`adjust`](super::adjust), [`edge`](super::edge) and
//! [`stamp`](super::stamp). Each takes the finished image, objects drawn in, and gives a new one;
//! [`Edit::Picture`](super::document::Edit::Picture) puts it in the document as one undo step.

use std::sync::Arc;

use ::image::imageops::{self, FilterType};
use anyhow::{Context, Result, ensure};

use super::adjust::{Adjustment, adjust};
use super::edge::{EdgeEffect, edge};
use super::stamp::watermark;
use super::style::Opacity;
use crate::geometry::{Pixel, Size};
use crate::image::RgbImage;

/// An opaque colour as red, green and blue.
pub type Rgb = [u8; 3];

/// The longest side an operation may make, in pixels: a scrolling capture's highest limit.
pub const MAX_SIDE: u32 = 100_000;
/// The most pixels an operation may make, about 200 MB of RGB, so a typo cannot ask for
/// gigabytes.
pub const MAX_PIXELS: u64 = 64_000_000;

/// A quarter turn or a half turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// Clockwise.
    Right,
    Half,
    /// Anticlockwise.
    Left,
}

/// Which way a flip mirrors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Left becomes right.
    Horizontal,
    /// Top becomes bottom.
    Vertical,
}

/// Pixels added on each side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Margins {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

impl Margins {
    /// The same margin on every side.
    pub fn even(margin: u32) -> Self {
        Self {
            left: margin,
            top: margin,
            right: margin,
            bottom: margin,
        }
    }
}

/// One change of the whole picture.
#[derive(Clone, Debug, PartialEq)]
pub enum Operation {
    /// Scales the picture to this size.
    Resize(Size),
    Rotate(Turn),
    Flip(Axis),
    /// Grows the picture by margins of a colour.
    Canvas(Margins, Rgb),
    /// Changes the colours of the picture.
    Adjust(Adjustment),
    Edge(EdgeEffect),
    /// Lays an image over the bottom-right corner, this opaque.
    Watermark(Arc<RgbImage>, Opacity),
}

/// The picture `image` changed by `operation`.
pub fn apply(operation: &Operation, image: &RgbImage) -> Result<RgbImage> {
    match operation {
        Operation::Resize(size) => resize(image, *size),
        Operation::Rotate(turn) => rotate(image, *turn),
        Operation::Flip(axis) => flip(image, *axis),
        Operation::Canvas(margins, colour) => canvas(image, *margins, *colour),
        Operation::Adjust(adjustment) => adjust(image, *adjustment),
        Operation::Edge(effect) => edge(image, effect),
        Operation::Watermark(mark, opacity) => watermark(image, mark, *opacity),
    }
}

/// The image-crate buffer holding the pixels of `image`.
pub fn buffer(image: &RgbImage) -> Result<::image::RgbImage> {
    let size = image.size();
    ::image::RgbImage::from_raw(size.width(), size.height(), image.rgb().to_vec())
        .context("an image's bytes do not match its size")
}

/// The image the image-crate `buffer` holds.
pub fn from_buffer(buffer: ::image::RgbImage) -> Result<RgbImage> {
    let size = Size::new(buffer.width(), buffer.height()).context("the image has no pixels")?;
    RgbImage::new(size, buffer.into_raw())
}

/// Fails when `width` by `height` is past [`MAX_SIDE`] or [`MAX_PIXELS`].
pub fn check_size(width: u64, height: u64) -> Result<Size> {
    ensure!(
        width <= u64::from(MAX_SIDE)
            && height <= u64::from(MAX_SIDE)
            && width * height <= MAX_PIXELS,
        "{width} \u{d7} {height} pixels is too large: at most {MAX_SIDE} on a side and \
         {MAX_PIXELS} in all"
    );
    Size::new(width as u32, height as u32).context("the image would have no pixels")
}

/// `image` scaled to `size` with a Lanczos filter, which keeps text sharp.
pub fn resize(image: &RgbImage, size: Size) -> Result<RgbImage> {
    check_size(size.width().into(), size.height().into())?;
    if size == image.size() {
        return Ok(image.clone());
    }
    let scaled = imageops::resize(
        &buffer(image)?,
        size.width(),
        size.height(),
        FilterType::Lanczos3,
    );
    from_buffer(scaled)
}

fn rotate(image: &RgbImage, turn: Turn) -> Result<RgbImage> {
    let pixels = buffer(image)?;
    from_buffer(match turn {
        Turn::Right => imageops::rotate90(&pixels),
        Turn::Half => imageops::rotate180(&pixels),
        Turn::Left => imageops::rotate270(&pixels),
    })
}

fn flip(image: &RgbImage, axis: Axis) -> Result<RgbImage> {
    let pixels = buffer(image)?;
    from_buffer(match axis {
        Axis::Horizontal => imageops::flip_horizontal(&pixels),
        Axis::Vertical => imageops::flip_vertical(&pixels),
    })
}

/// `image` on a canvas of `colour` grown by `margins`.
pub fn canvas(image: &RgbImage, margins: Margins, colour: Rgb) -> Result<RgbImage> {
    let size = image.size();
    let width = u64::from(size.width()) + u64::from(margins.left) + u64::from(margins.right);
    let height = u64::from(size.height()) + u64::from(margins.top) + u64::from(margins.bottom);
    let grown = check_size(width, height)?;
    let mut canvas = RgbImage::new(grown, colour.repeat(grown.area()))?;
    let at = Pixel {
        x: margins.left,
        y: margins.top,
    };
    canvas.paste(at, image)?;
    Ok(canvas)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::size;

    /// A 3x2 image whose red bytes count 0, 3, 6 / 9, 12, 15.
    fn counting() -> RgbImage {
        let rgb = (0..6u8).flat_map(|i| [3 * i, 1, 2]).collect();
        RgbImage::new(size(3, 2), rgb).unwrap_or_else(|e| panic!("bad test image: {e}"))
    }

    /// The rows of an image's pixels as RGB triples' first bytes, for small test images.
    fn reds(image: &RgbImage) -> Vec<u8> {
        image.rgb().iter().step_by(3).copied().collect()
    }

    #[test]
    fn turns_and_flips_move_the_pixels() -> Result<()> {
        assert_eq!(reds(&counting()), [0, 3, 6, 9, 12, 15]);
        let right = apply(&Operation::Rotate(Turn::Right), &counting())?;
        assert_eq!(right.size(), size(2, 3));
        assert_eq!(reds(&right), [9, 0, 12, 3, 15, 6]);
        let left = apply(&Operation::Rotate(Turn::Left), &counting())?;
        assert_eq!(reds(&left), [6, 15, 3, 12, 0, 9]);
        let half = apply(&Operation::Rotate(Turn::Half), &counting())?;
        assert_eq!(reds(&half), [15, 12, 9, 6, 3, 0]);
        let mirrored = apply(&Operation::Flip(Axis::Horizontal), &counting())?;
        assert_eq!(reds(&mirrored), [6, 3, 0, 15, 12, 9]);
        let upside = apply(&Operation::Flip(Axis::Vertical), &counting())?;
        assert_eq!(reds(&upside), [9, 12, 15, 0, 3, 6]);
        Ok(())
    }

    #[test]
    fn resize_scales_and_keeps_a_plain_colour() -> Result<()> {
        let plain = crate::editor::fixtures::plain(40, 20, [10, 200, 30]);
        let half = apply(&Operation::Resize(size(20, 10)), &plain)?;
        assert_eq!(half.size(), size(20, 10));
        assert!(half.rgb().chunks(3).all(|p| p == [10, 200, 30]));
        let double = apply(&Operation::Resize(size(80, 40)), &plain)?;
        assert_eq!(double.size(), size(80, 40));
        assert_eq!(
            apply(&Operation::Resize(counting().size()), &counting())?,
            counting()
        );
        let huge = apply(&Operation::Resize(size(MAX_SIDE + 1, 1)), &plain)
            .err()
            .map(|e| e.to_string());
        assert_eq!(
            huge.as_deref(),
            Some(
                "100001 \u{d7} 1 pixels is too large: at most 100000 on a side and \
                 64000000 in all"
            )
        );
        assert!(apply(&Operation::Resize(size(MAX_SIDE, 1)), &plain).is_ok());
        assert!(check_size(8000, 8000).is_ok());
        assert!(check_size(8001, 8000).is_err(), "too many pixels in all");
        Ok(())
    }

    #[test]
    fn canvas_adds_coloured_margins_around_the_picture() -> Result<()> {
        let margins = Margins {
            left: 1,
            top: 2,
            right: 0,
            bottom: 1,
        };
        let grown = apply(&Operation::Canvas(margins, [255, 0, 0]), &counting())?;
        assert_eq!(grown.size(), size(4, 5));
        assert_eq!(grown.pixel(Pixel { x: 0, y: 0 }), Some([255, 0, 0]));
        assert_eq!(
            grown.pixel(Pixel { x: 1, y: 2 }),
            counting().pixel(Pixel { x: 0, y: 0 })
        );
        assert_eq!(
            grown.pixel(Pixel { x: 3, y: 3 }),
            counting().pixel(Pixel { x: 2, y: 1 })
        );
        assert_eq!(grown.pixel(Pixel { x: 3, y: 4 }), Some([255, 0, 0]));
        assert_eq!(Margins::even(3).right, 3);
        let wide = Margins {
            left: MAX_SIDE,
            ..Margins::default()
        };
        assert!(canvas(&counting(), wide, [0; 3]).is_err());
        Ok(())
    }

    #[test]
    fn buffers_convert_both_ways() -> Result<()> {
        assert_eq!(from_buffer(buffer(&counting())?)?, counting());
        assert!(from_buffer(::image::RgbImage::new(0, 3)).is_err());
        assert!(check_size(0, 5).is_err());
        assert_eq!(check_size(MAX_SIDE.into(), 1)?, size(MAX_SIDE, 1));
        Ok(())
    }
}
