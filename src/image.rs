//! The opaque RGB image every capture becomes: what the frozen screen shows and what is saved.

use anyhow::{Result, anyhow, ensure};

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

    /// This image scaled down so its longer side is at most `side` pixels, each pixel the average
    /// of the pixels it covers, as for a thumbnail; a smaller image stays as it is.
    pub fn shrunk(&self, side: u32) -> Result<RgbImage> {
        let image = self;
        let size = image.size();
        let longer = size.width().max(size.height());
        if longer <= side {
            return Ok(image.clone());
        }
        let scaled = |n: u32| (u64::from(n) * u64::from(side) / u64::from(longer)).max(1) as u32;
        let (width, height) = (scaled(size.width()), scaled(size.height()));
        // Every side shrinks or stays (`from >= to`), so each span holds at least one pixel.
        let span = |i: u32, to: u32, from: u32| {
            let edge = |i: u32| (u64::from(i) * u64::from(from) / u64::from(to)) as u32;
            edge(i)..edge(i + 1)
        };
        let source = image.rgb();
        let mut rgb = Vec::with_capacity(3 * width as usize * height as usize);
        for y in 0..height {
            for x in 0..width {
                let mut sum = [0u64; 3];
                let mut count = 0u64;
                for sy in span(y, height, size.height()) {
                    for sx in span(x, width, size.width()) {
                        let at = 3 * (sy as usize * size.width() as usize + sx as usize);
                        for (total, channel) in sum.iter_mut().zip(&source[at..at + 3]) {
                            *total += u64::from(*channel);
                        }
                        count += 1;
                    }
                }
                rgb.extend(sum.map(|total| (total / count) as u8));
            }
        }
        let size =
            Size::new(width, height).ok_or_else(|| anyhow!("a scaled image has no pixels"))?;
        RgbImage::new(size, rgb)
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

    /// Lays `patch` over this image with its top-left corner at `at`. Fails when the patch
    /// reaches outside the image.
    pub fn paste(&mut self, at: Pixel, patch: &RgbImage) -> Result<()> {
        let size = patch.size();
        let fits = u64::from(at.x) + u64::from(size.width()) <= u64::from(self.size.width())
            && u64::from(at.y) + u64::from(size.height()) <= u64::from(self.size.height());
        ensure!(
            fits,
            "a {}x{} patch at {at:?} reaches outside the {}x{} image",
            size.width(),
            size.height(),
            self.size.width(),
            self.size.height()
        );
        let row = 3 * size.width() as usize;
        for (y, source) in patch.rgb.chunks_exact(row).enumerate() {
            let start = self.offset(at.x, at.y + y as u32);
            self.rgb[start..start + row].copy_from_slice(source);
        }
        Ok(())
    }

    /// This image laid into an image of `size` from the top-left corner: cut where it is
    /// bigger, black where it is smaller, as a window that changed size fits its video.
    pub fn fitted(self, size: Size) -> Result<RgbImage> {
        if self.size == size {
            return Ok(self);
        }
        let mut canvas = RgbImage::new(size, vec![0; 3 * size.area()])?;
        let kept = Size::new(
            self.size.width().min(size.width()),
            self.size.height().min(size.height()),
        )
        .ok_or_else(|| anyhow!("an image has no pixels"))?;
        canvas.paste(Pixel { x: 0, y: 0 }, &self.crop(PixelRect::covering(kept))?)?;
        Ok(canvas)
    }

    /// Gives the pixel `p` the colour `rgb`; a pixel outside the image is left alone.
    pub fn set(&mut self, p: Pixel, rgb: [u8; 3]) {
        self.blend(p, rgb, 1.0);
    }

    /// Mixes `rgb` into the pixel `p` by `amount`, from 0 (unchanged) to 1 (all `rgb`); a pixel
    /// outside the image is left alone.
    pub fn blend(&mut self, p: Pixel, rgb: [u8; 3], amount: f32) {
        if p.x >= self.size.width() || p.y >= self.size.height() {
            return;
        }
        let amount = amount.clamp(0.0, 1.0);
        let at = self.offset(p.x, p.y);
        for (channel, new) in self.rgb[at..at + 3].iter_mut().zip(rgb) {
            let mixed = f32::from(*channel) * (1.0 - amount) + f32::from(new) * amount;
            *channel = mixed.round() as u8;
        }
    }

    /// The index of the first byte of pixel (`x`, `y`).
    fn offset(&self, x: u32, y: u32) -> usize {
        3 * (y as usize * self.size.width() as usize + x as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{counting, px, rect, size};

    #[test]
    fn set_and_blend_change_one_pixel_inside_the_image() {
        let mut image = counting();
        image.set(px(1, 1), [200, 100, 50]);
        assert_eq!(image.pixel(px(1, 1)), Some([200, 100, 50]));
        image.blend(px(1, 1), [0, 0, 0], 0.5);
        assert_eq!(image.pixel(px(1, 1)), Some([100, 50, 25]));
        image.blend(px(1, 1), [0, 0, 0], 0.0);
        assert_eq!(image.pixel(px(1, 1)), Some([100, 50, 25]));
        image.blend(px(0, 0), [255, 255, 255], 7.0);
        assert_eq!(image.pixel(px(0, 0)), Some([255, 255, 255]));
        let before = image.clone();
        image.set(px(4, 0), [1, 1, 1]);
        image.set(px(0, 3), [1, 1, 1]);
        assert_eq!(image, before, "outside the image nothing changes");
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
        let image = counting();
        assert_eq!(image.pixel(px(3, 2)), Some([3, 2, 23]));
        assert_eq!(image.pixel(px(0, 1)), Some([0, 1, 10]));
        assert_eq!(image.pixel(px(4, 0)), None);
        assert_eq!(image.pixel(px(0, 3)), None);
        Ok(())
    }

    #[test]
    fn crop_copies_the_exact_pixels() -> Result<()> {
        let rect = rect((1, 1), (2, 2));
        let crop = counting().crop(rect)?;
        assert_eq!(crop.size(), size(2, 2));
        assert_eq!(crop.rgb(), &[1, 1, 11, 2, 1, 12, 1, 2, 21, 2, 2, 22]);
        Ok(())
    }

    #[test]
    fn crop_takes_a_single_pixel() -> Result<()> {
        let rect = rect((3, 0), (3, 0));
        assert_eq!(counting().crop(rect)?.rgb(), &[3, 0, 3]);
        Ok(())
    }

    #[test]
    fn crop_outside_the_image_fails() -> Result<()> {
        let rect = rect((2, 1), (4, 2));
        assert!(counting().crop(rect).is_err());
        Ok(())
    }

    #[test]
    fn shrinking_averages_rows_as_well_as_columns() -> Result<()> {
        let rgb = [0u8, 0, 100, 100].iter().flat_map(|&v| [v, v, v]).collect();
        let image = RgbImage::new(size(2, 2), rgb)?;
        assert_eq!(image.shrunk(1)?.rgb(), [50, 50, 50]);
        Ok(())
    }

    #[test]
    fn shrinking_averages_each_span_of_a_gradient() -> Result<()> {
        let rgb = [0u8, 10, 20, 30].iter().flat_map(|&v| [v, v, v]).collect();
        let image = RgbImage::new(size(4, 1), rgb)?;
        assert_eq!(image.shrunk(2)?.rgb(), [5, 5, 5, 25, 25, 25]);
        Ok(())
    }

    #[test]
    fn shrinking_averages_the_pixels_it_covers() -> Result<()> {
        // 4x2: a dark left half and a light right half.
        let rgb = (0..8).flat_map(|i| if i % 4 < 2 { [0, 0, 0] } else { [200, 100, 50] });
        let image = RgbImage::new(size(4, 2), rgb.collect())?;
        let small = image.shrunk(2)?;
        assert_eq!(small.size(), size(2, 1));
        assert_eq!(small.rgb(), [0, 0, 0, 200, 100, 50]);
        assert_eq!(image.shrunk(4)?, image);
        let tall = RgbImage::new(size(1, 9), vec![9; 27])?;
        assert_eq!(tall.shrunk(3)?.size(), size(1, 3));
        Ok(())
    }

    #[test]
    fn paste_lays_an_image_over_this_one() -> Result<()> {
        let mut image = counting();
        let patch = RgbImage::new(size(2, 1), vec![9; 6])?;
        image.paste(px(2, 2), &patch)?;
        assert_eq!(image.pixel(px(2, 2)), Some([9, 9, 9]));
        assert_eq!(image.pixel(px(3, 2)), Some([9, 9, 9]));
        assert_eq!(image.pixel(px(1, 2)), Some([1, 2, 21]));
        assert_eq!(image.pixel(px(3, 1)), Some([3, 1, 13]));
        assert!(image.paste(px(3, 2), &patch).is_err(), "it reaches outside");
        Ok(())
    }

    #[test]
    fn fitting_cuts_what_is_too_big_and_fills_the_rest_with_black() -> Result<()> {
        let fitted = counting().fitted(size(3, 4))?;
        assert_eq!(fitted.size(), size(3, 4));
        assert_eq!(fitted.pixel(px(2, 2)), Some([2, 2, 22]));
        assert_eq!(fitted.pixel(px(0, 3)), Some([0, 0, 0]));
        assert_eq!(counting().fitted(size(4, 3))?, counting());
        Ok(())
    }
}
