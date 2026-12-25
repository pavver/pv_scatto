//! The opaque RGB image every capture becomes: what the frozen screen shows and what is saved.

use anyhow::{Result, ensure};

use crate::geometry::{Pixel, PixelRect, Size};

/// An opaque image, three bytes (R, G, B) per pixel, rows tightly packed. It has no alpha
/// channel, so a saved capture can never come out see-through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbImage {
    size: Size,
    rgb: Vec<u8>,
}

impl RgbImage {
    /// An image of `size` from `rgb`, which must hold exactly `3 * width * height` bytes.
    pub fn new(size: Size, rgb: Vec<u8>) -> Result<Self> {
        let expected = 3 * size.area();
        ensure!(
            rgb.len() == expected,
            "an RGB image of {}x{} needs {expected} bytes, got {}",
            size.width(),
            size.height(),
            rgb.len()
        );
        Ok(Self { size, rgb })
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// The pixel bytes, row after row.
    pub fn rgb(&self) -> &[u8] {
        &self.rgb
    }

    /// The colour of one pixel, or `None` outside the image.
    pub fn pixel(&self, p: Pixel) -> Option<[u8; 3]> {
        if p.x >= self.size.width() || p.y >= self.size.height() {
            return None;
        }
        let at = self.offset(p.x, p.y);
        Some([self.rgb[at], self.rgb[at + 1], self.rgb[at + 2]])
    }

    /// The pixels inside `rect`, copied exactly. Fails when `rect` reaches outside the image.
    pub fn crop(&self, rect: PixelRect) -> Result<RgbImage> {
        ensure!(
            rect.fits(self.size),
            "the selection {rect:?} reaches outside the {}x{} image",
            self.size.width(),
            self.size.height()
        );
        let row = 3 * rect.width() as usize;
        let mut rgb = Vec::with_capacity(row * rect.height() as usize);
        for y in rect.top()..=rect.bottom() {
            let start = self.offset(rect.left(), y);
            rgb.extend_from_slice(&self.rgb[start..start + row]);
        }
        RgbImage::new(rect.size(), rgb)
    }

    /// The index of the first byte of pixel (`x`, `y`).
    fn offset(&self, x: u32, y: u32) -> usize {
        3 * (y as usize * self.size.width() as usize + x as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{px, rect, size};

    /// A 4x3 image whose pixel (x, y) is `[x, y, 10 * y + x]`.
    fn sample() -> Result<RgbImage> {
        let mut rgb = Vec::new();
        for y in 0..3u8 {
            for x in 0..4u8 {
                rgb.extend_from_slice(&[x, y, 10 * y + x]);
            }
        }
        RgbImage::new(size(4, 3), rgb)
    }

    #[test]
    fn the_buffer_must_match_the_size() -> Result<()> {
        assert!(RgbImage::new(size(2, 2), vec![0; 11]).is_err());
        assert!(RgbImage::new(size(2, 2), vec![0; 13]).is_err());
        assert_eq!(RgbImage::new(size(2, 2), vec![0; 12])?.rgb().len(), 12);
        Ok(())
    }

    #[test]
    fn pixel_reads_one_colour() -> Result<()> {
        let image = sample()?;
        assert_eq!(image.pixel(px(3, 2)), Some([3, 2, 23]));
        assert_eq!(image.pixel(px(0, 1)), Some([0, 1, 10]));
        assert_eq!(image.pixel(px(4, 0)), None);
        assert_eq!(image.pixel(px(0, 3)), None);
        Ok(())
    }

    #[test]
    fn crop_copies_the_exact_pixels() -> Result<()> {
        let rect = rect((1, 1), (2, 2));
        let crop = sample()?.crop(rect)?;
        assert_eq!(crop.size(), size(2, 2));
        assert_eq!(crop.rgb(), &[1, 1, 11, 2, 1, 12, 1, 2, 21, 2, 2, 22]);
        Ok(())
    }

    #[test]
    fn crop_takes_a_single_pixel() -> Result<()> {
        let rect = rect((3, 0), (3, 0));
        assert_eq!(sample()?.crop(rect)?.rgb(), &[3, 0, 3]);
        Ok(())
    }

    #[test]
    fn crop_outside_the_image_fails() -> Result<()> {
        let rect = rect((2, 1), (4, 2));
        assert!(sample()?.crop(rect).is_err());
        Ok(())
    }
}
