//! Edge effects of the picture: a frame, a drop shadow, rounded corners and a torn bottom edge.
//! The picture stays opaque, so what is cut away or lies under a shadow becomes the white
//! backdrop a document page has.

use ::image::{GrayImage, Luma, imageops};
use anyhow::Result;

use super::picture::{Margins, Rgb, canvas, check_size};
use crate::geometry::Pixel;
use crate::image::RgbImage;

/// The colour behind a shadow, a cut corner or a torn edge.
pub const BACKDROP: Rgb = [255, 255, 255];
/// How far the shadow falls right and down, in pixels.
const SHADOW_OFFSET: u32 = 8;
/// How soft the shadow is, as a blur sigma in pixels.
const SHADOW_SOFTNESS: f32 = 5.0;
/// How dark the shadow is where it is darkest, from 0 to 1.
const SHADOW_DARKNESS: f32 = 0.45;
/// How deep the teeth of a torn edge reach into the picture, in pixels.
const TEAR_DEPTH: f32 = 10.0;

/// One edge effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeEffect {
    /// A border of `width` pixels in `colour` around the picture, with a drop shadow outside
    /// it when `shadow` is set.
    Frame {
        width: u32,
        colour: Rgb,
        shadow: bool,
    },
    /// A soft shadow right of and under the picture.
    DropShadow,
    /// Corners cut round with this radius in pixels.
    RoundCorners(u32),
    /// The bottom edge torn off in uneven teeth.
    TornEdge,
}

/// `image` with `effect`.
pub fn edge(image: &RgbImage, effect: &EdgeEffect) -> Result<RgbImage> {
    match *effect {
        EdgeEffect::Frame {
            width,
            colour,
            shadow,
        } => {
            let framed = canvas(image, Margins::even(width), colour)?;
            if shadow {
                drop_shadow(&framed)
            } else {
                Ok(framed)
            }
        }
        EdgeEffect::DropShadow => drop_shadow(image),
        EdgeEffect::RoundCorners(radius) => Ok(round_corners(image, radius)),
        EdgeEffect::TornEdge => Ok(torn(image)),
    }
}

/// The margin a shadow takes right of and under the picture.
fn shadow_margin() -> u32 {
    SHADOW_OFFSET + (3.0 * SHADOW_SOFTNESS).ceil() as u32
}

/// `image` on the backdrop with a soft shadow falling right and down.
fn drop_shadow(image: &RgbImage) -> Result<RgbImage> {
    let size = image.size();
    let margin = shadow_margin();
    let (width, height) = (size.width() + margin, size.height() + margin);
    check_size(width.into(), height.into())?;
    let mut mask = GrayImage::new(width, height);
    for y in SHADOW_OFFSET..SHADOW_OFFSET + size.height() {
        for x in SHADOW_OFFSET..SHADOW_OFFSET + size.width() {
            mask.put_pixel(x, y, Luma([255]));
        }
    }
    let mask = imageops::blur(&mask, SHADOW_SOFTNESS);
    let mut out = canvas(
        image,
        Margins {
            right: margin,
            bottom: margin,
            ..Margins::default()
        },
        BACKDROP,
    )?;
    let shade = |coverage: u8| {
        let dark = SHADOW_DARKNESS * f32::from(coverage) / 255.0;
        BACKDROP.map(|channel| (f32::from(channel) * (1.0 - dark)).round() as u8)
    };
    for (x, y, coverage) in mask.enumerate_pixels() {
        if x >= size.width() || y >= size.height() {
            out.set(Pixel { x, y }, shade(coverage.0[0]));
        }
    }
    Ok(out)
}

/// `image` with its corners cut round to `radius`, the cut edge smoothed.
fn round_corners(image: &RgbImage, radius: u32) -> RgbImage {
    let size = image.size();
    let radius = radius.min(size.width() / 2).min(size.height() / 2);
    let mut out = image.clone();
    let r = radius as f32;
    for y in 0..radius {
        for x in 0..radius {
            // How far the pixel's centre lies from the corner circle's centre.
            let (dx, dy) = (r - x as f32 - 0.5, r - y as f32 - 0.5);
            let inside = (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
            if inside >= 1.0 {
                continue;
            }
            let (right, bottom) = (size.width() - 1 - x, size.height() - 1 - y);
            for (px, py) in [(x, y), (right, y), (x, bottom), (right, bottom)] {
                out.blend(Pixel { x: px, y: py }, BACKDROP, 1.0 - inside);
            }
        }
    }
    out
}

/// How deep the tear reaches at column `x`: uneven teeth from two waves and a fixed jitter.
fn tear(x: u32) -> f32 {
    let x = x as f32;
    let wave = 0.5 + 0.3 * (x / 7.0).sin() + 0.2 * (x / 2.3 + 1.0).sin();
    let jitter = ((x * 12.9898).sin() * 43_758.547).fract().abs();
    TEAR_DEPTH * (0.75 * wave + 0.25 * jitter)
}

/// `image` with its bottom edge torn away to the backdrop.
fn torn(image: &RgbImage) -> RgbImage {
    let size = image.size();
    let mut out = image.clone();
    let bottom = size.height() as f32;
    for x in 0..size.width() {
        let line = bottom - tear(x).min(bottom - 1.0);
        let first = line.floor().max(0.0) as u32;
        for y in first..size.height() {
            let covered = (y as f32 + 1.0 - line).clamp(0.0, 1.0);
            out.blend(Pixel { x, y }, BACKDROP, covered);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::fixtures::plain;
    use crate::test_support::size;

    const INK: Rgb = [20, 40, 60];

    #[test]
    fn a_frame_surrounds_the_picture_and_may_cast_a_shadow() -> Result<()> {
        let image = plain(10, 6, INK);
        let effect = |shadow| EdgeEffect::Frame {
            width: 3,
            colour: [200, 0, 0],
            shadow,
        };
        let framed = edge(&image, &effect(false))?;
        assert_eq!(framed.size(), size(16, 12));
        assert_eq!(framed.pixel(Pixel { x: 0, y: 0 }), Some([200, 0, 0]));
        assert_eq!(framed.pixel(Pixel { x: 3, y: 3 }), Some(INK));
        let shadowed = edge(&image, &effect(true))?;
        let margin = shadow_margin();
        assert_eq!(shadowed.size(), size(16 + margin, 12 + margin));
        assert_eq!(shadowed.pixel(Pixel { x: 0, y: 0 }), Some([200, 0, 0]));
        Ok(())
    }

    #[test]
    fn a_drop_shadow_darkens_right_and_below_and_fades_out() -> Result<()> {
        let image = plain(40, 30, INK);
        let shadowed = edge(&image, &EdgeEffect::DropShadow)?;
        let margin = shadow_margin();
        assert_eq!(shadowed.size(), size(40 + margin, 30 + margin));
        assert_eq!(shadowed.pixel(Pixel { x: 39, y: 29 }), Some(INK));
        let under = shadowed.pixel(Pixel { x: 30, y: 31 });
        assert!(under.is_some_and(|p| p[0] < 200), "{under:?}");
        let corner = shadowed.pixel(Pixel {
            x: 39 + margin,
            y: 29 + margin,
        });
        assert!(corner.is_some_and(|p| p[0] > 250), "{corner:?}");
        let above = shadowed.pixel(Pixel { x: 41, y: 0 });
        assert!(
            above.is_some_and(|p| p[0] > 240),
            "{above:?}: the shadow starts lower"
        );
        Ok(())
    }

    #[test]
    fn round_corners_cut_to_the_backdrop_and_keep_the_middle() -> Result<()> {
        let image = plain(20, 20, INK);
        let round = edge(&image, &EdgeEffect::RoundCorners(8))?;
        for (x, y) in [(0, 0), (19, 0), (0, 19), (19, 19)] {
            assert_eq!(round.pixel(Pixel { x, y }), Some(BACKDROP), "{x},{y}");
        }
        assert_eq!(round.pixel(Pixel { x: 8, y: 0 }), Some(INK));
        assert_eq!(round.pixel(Pixel { x: 10, y: 10 }), Some(INK));
        let edge_pixel = round.pixel(Pixel { x: 1, y: 3 });
        assert!(
            edge_pixel.is_some_and(|p| p != INK && p != BACKDROP),
            "{edge_pixel:?}"
        );
        let tiny = edge(&plain(3, 3, INK), &EdgeEffect::RoundCorners(50))?;
        assert_eq!(tiny.pixel(Pixel { x: 1, y: 1 }), Some(INK));
        Ok(())
    }

    #[test]
    fn a_torn_edge_eats_into_the_bottom_unevenly() -> Result<()> {
        let image = plain(60, 30, INK);
        let torn = edge(&image, &EdgeEffect::TornEdge)?;
        assert_eq!(torn.size(), image.size());
        assert_eq!(torn.pixel(Pixel { x: 10, y: 5 }), Some(INK));
        let depths: Vec<u32> = (0..60)
            .map(|x| {
                (0..30)
                    .filter(|&y| torn.pixel(Pixel { x, y }) == Some(BACKDROP))
                    .count() as u32
            })
            .collect();
        assert!(
            depths.iter().all(|&d| d <= TEAR_DEPTH as u32 + 1),
            "{depths:?}"
        );
        assert!(
            depths.iter().max() > depths.iter().min(),
            "uneven: {depths:?}"
        );
        let short = edge(&plain(4, 2, INK), &EdgeEffect::TornEdge)?;
        assert!((0..4).any(|x| short.pixel(Pixel { x, y: 0 }) != Some(BACKDROP)));
        Ok(())
    }
}
