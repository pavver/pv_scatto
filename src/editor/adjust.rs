//! Colour adjustments of the picture: grayscale, negative, brightness and contrast, sharpen.

use ::image::imageops;
use anyhow::{Result, ensure};

use super::picture::{buffer, from_buffer};
use crate::image::RgbImage;

/// How far [`Adjustment::Sharpen`] looks around each pixel, as a Gaussian sigma.
const SHARPEN_SIGMA: f32 = 1.0;

/// One change of colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adjustment {
    Grayscale,
    /// The negative: every channel turned over.
    Invert,
    /// Brightness and contrast, each from -100 (darkest, flattest) to 100.
    Light {
        brightness: i8,
        contrast: i8,
    },
    /// Unsharp masking: edges stand out more.
    Sharpen,
}

/// The most a brightness or contrast goes either way.
pub const MAX_LIGHT: i8 = 100;

/// `image` with `adjustment` applied.
pub fn adjust(image: &RgbImage, adjustment: Adjustment) -> Result<RgbImage> {
    if let Adjustment::Light {
        brightness,
        contrast,
    } = adjustment
    {
        let fits = |value: i8| (-MAX_LIGHT..=MAX_LIGHT).contains(&value);
        ensure!(
            fits(brightness) && fits(contrast),
            "brightness and contrast go from -{MAX_LIGHT} to {MAX_LIGHT}"
        );
    }
    adjusted(image, adjustment)
}

/// `image` with `adjustment` applied, unchecked.
fn adjusted(image: &RgbImage, adjustment: Adjustment) -> Result<RgbImage> {
    let mut pixels = buffer(image)?;
    match adjustment {
        Adjustment::Grayscale => {
            for pixel in pixels.pixels_mut() {
                let [r, g, b] = pixel.0.map(u32::from);
                // Rec. 709 luma, as the image crate weighs it.
                let luma = ((2126 * r + 7152 * g + 722 * b + 5000) / 10_000) as u8;
                pixel.0 = [luma; 3];
            }
        }
        Adjustment::Invert => imageops::invert(&mut pixels),
        Adjustment::Light {
            brightness,
            contrast,
        } => {
            let lift = i32::from(brightness) * 255 / i32::from(MAX_LIGHT);
            imageops::colorops::brighten_in_place(&mut pixels, lift);
            imageops::colorops::contrast_in_place(&mut pixels, f32::from(contrast));
        }
        Adjustment::Sharpen => pixels = imageops::unsharpen(&pixels, SHARPEN_SIGMA, 0),
    }
    from_buffer(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::fixtures::plain;
    use crate::geometry::Pixel;

    fn first(image: &RgbImage) -> Option<[u8; 3]> {
        image.pixel(Pixel { x: 0, y: 0 })
    }

    #[test]
    fn grayscale_and_invert_change_every_pixel() -> Result<()> {
        let red = plain(4, 4, [255, 0, 0]);
        let grey = adjust(&red, Adjustment::Grayscale)?;
        assert_eq!(first(&grey), Some([54, 54, 54]));
        let white = plain(2, 2, [255, 255, 255]);
        assert_eq!(
            first(&adjust(&white, Adjustment::Grayscale)?),
            Some([255; 3])
        );
        let negative = adjust(&plain(2, 2, [10, 20, 250]), Adjustment::Invert)?;
        assert_eq!(first(&negative), Some([245, 235, 5]));
        Ok(())
    }

    #[test]
    fn brightness_lifts_and_contrast_spreads() -> Result<()> {
        let mid = plain(2, 2, [100, 100, 100]);
        let light = |brightness, contrast| Adjustment::Light {
            brightness,
            contrast,
        };
        assert_eq!(first(&adjust(&mid, light(0, 0))?), Some([100; 3]));
        assert_eq!(first(&adjust(&mid, light(20, 0))?), Some([151; 3]));
        assert_eq!(first(&adjust(&mid, light(-100, 0))?), Some([0; 3]));
        let spread = first(&adjust(&mid, light(0, 50))?).map(|p| p[0]);
        assert!(
            spread.is_some_and(|v| v < 100),
            "{spread:?}: darks get darker"
        );
        let error = adjust(&mid, light(101, 0)).err().map(|e| e.to_string());
        assert_eq!(
            error.as_deref(),
            Some("brightness and contrast go from -100 to 100")
        );
        assert!(adjust(&mid, light(0, -101)).is_err());
        assert!(adjust(&mid, light(-100, 100)).is_ok());
        Ok(())
    }

    #[test]
    fn sharpen_raises_an_edge_and_leaves_a_plain_colour() -> Result<()> {
        let plain_grey = plain(6, 6, [90, 90, 90]);
        assert_eq!(adjust(&plain_grey, Adjustment::Sharpen)?, plain_grey);
        let mut edge = plain(8, 2, [60, 60, 60]);
        edge.paste(Pixel { x: 4, y: 0 }, &plain(4, 2, [200, 200, 200]))?;
        let sharp = adjust(&edge, Adjustment::Sharpen)?;
        let at = |x| sharp.pixel(Pixel { x, y: 0 }).map(|p| p[0]);
        assert!(at(3).is_some_and(|v| v < 60) && at(4).is_some_and(|v| v > 200));
        Ok(())
    }
}
