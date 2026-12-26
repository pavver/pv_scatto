//! What a recording draws over its frames: a translucent halo around the pointer, drawn with the
//! editor's renderer on the small patch of the frame it covers, where the KWin script last
//! reported the pointer.

use anyhow::Result;
use emath::{Pos2, Rect, pos2, vec2};

use crate::editor::annotation::{Annotation, Kind, Shape};
use crate::editor::document::{Document, Object, ObjectId};
use crate::editor::effects::pixel_rect_of;
use crate::editor::fonts::Fonts;
use crate::editor::render::render;
use crate::editor::style::{Color, Opacity, Paint};
use crate::geometry::Pixel;
use crate::image::RgbImage;

use super::pointer::{Frame, Latest, Pointer, Tracker, latest};
use super::source::Source;

/// The halo's colour: a warm yellow that shows on light and dark screens.
const HALO: Color = Color::rgb(255, 200, 0);
/// How opaque the halo is, in percent: the text under it stays readable.
const HALO_OPACITY: u8 = 40;
/// The halo's radius in logical pixels.
const HALO_RADIUS: f32 = 22.0;

/// The pointer highlight of a recording: the halo drawn over each frame, and KWin's click rings
/// on the screen while it runs.
pub struct Highlight {
    tracker: Tracker,
    pointer: Latest,
    fonts: Fonts,
}

impl Highlight {
    /// Starts following the pointer over `frame`.
    pub fn start(frame: &Frame<'_>) -> Result<Self> {
        let (tracker, pointer) = Tracker::start(frame)?;
        Ok(Self {
            tracker,
            pointer,
            fonts: Fonts::system(),
        })
    }

    /// Draws the halo where the pointer is onto `frame`, a frame of `source`.
    pub fn draw(&self, frame: &mut RgbImage, source: &Source) -> Result<()> {
        let place = |pointer| source.place(pointer);
        mark(frame, latest(&self.pointer), place, &self.fonts)
    }

    /// Stops following the pointer and puts KWin's effects back as they were.
    pub fn stop(self) -> Result<()> {
        self.tracker.stop()
    }
}

/// Draws the halo around `pointer`, which `place` puts in frame pixels, onto `frame`; nothing
/// before the pointer is known.
fn mark(
    frame: &mut RgbImage,
    pointer: Option<Pointer>,
    place: impl Fn(Pointer) -> Pos2,
    fonts: &Fonts,
) -> Result<()> {
    match pointer {
        Some(pointer) => {
            let radius = HALO_RADIUS * pointer.scale as f32;
            halo(frame, place(pointer), radius, fonts)
        }
        None => Ok(()),
    }
}

/// Draws the halo of `radius` pixels around `center` (frame pixels, may be off the frame) onto
/// `frame`; `fonts` is what the renderer takes.
pub fn halo(frame: &mut RgbImage, center: Pos2, radius: f32, fonts: &Fonts) -> Result<()> {
    let reach = Rect::from_center_size(center, vec2(2.0 * radius + 2.0, 2.0 * radius + 2.0));
    let Some(patch) = pixel_rect_of(reach, frame.size()) else {
        return Ok(());
    };
    let origin = pos2(patch.left() as f32, patch.top() as f32);
    let disc = Rect::from_center_size(center, vec2(2.0 * radius, 2.0 * radius));
    let shape = Shape {
        rect: disc.translate(-origin.to_vec2()),
        paint: Paint::Fill(HALO),
    };
    let annotation = Annotation {
        kind: Kind::Ellipse(shape),
        opacity: Opacity::percent(HALO_OPACITY).unwrap_or(Opacity::FULL),
    };
    let object = Object {
        id: ObjectId(1),
        annotation,
    };
    let document = Document::from_parts(frame.crop(patch)?, vec![object], 2)?;
    let drawn = render(&document, fonts)?.image;
    frame.paste(
        Pixel {
            x: patch.left(),
            y: patch.top(),
        },
        &drawn,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::fixtures::fonts;
    use crate::test_support::{px, size};

    fn black() -> RgbImage {
        RgbImage::new(size(20, 20), vec![0; 20 * 20 * 3]).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn the_halo_tints_the_pixels_around_the_pointer_only() -> Result<()> {
        let mut frame = black();
        halo(&mut frame, pos2(10.0, 10.0), 5.0, fonts())?;
        let [r, g, b] = frame.pixel(px(10, 10)).unwrap_or_default();
        assert!(r > 50 && g > 40 && b < 10, "{:?}", [r, g, b]);
        assert_eq!(frame.pixel(px(0, 0)), Some([0, 0, 0]));
        assert_eq!(frame.pixel(px(16, 10)), Some([0, 0, 0]));
        Ok(())
    }

    #[test]
    fn the_halo_follows_the_placed_pointer_and_grows_with_the_scale() -> Result<()> {
        let mut frame = black();
        mark(&mut frame, None, |_| pos2(10.0, 10.0), fonts())?;
        assert_eq!(frame, black(), "no pointer known yet");
        let pointer = Pointer {
            x: 1.0,
            y: 1.0,
            scale: 0.25,
        };
        let place = |p: Pointer| pos2((p.x * 10.0) as f32, (p.y * 10.0) as f32);
        mark(&mut frame, Some(pointer), place, fonts())?;
        assert_ne!(frame.pixel(px(10, 10)), Some([0, 0, 0]));
        assert_ne!(frame.pixel(px(14, 10)), Some([0, 0, 0]), "a radius of 5.5");
        assert_eq!(frame.pixel(px(17, 10)), Some([0, 0, 0]));
        Ok(())
    }

    #[test]
    fn the_whole_halo_is_drawn_out_to_its_rim() -> Result<()> {
        let mut frame = RgbImage::new(size(40, 40), vec![0; 40 * 40 * 3])?;
        halo(&mut frame, pos2(20.0, 20.0), 10.0, fonts())?;
        for rim in [px(10, 20), px(29, 20), px(20, 10), px(20, 29)] {
            assert_ne!(frame.pixel(rim), Some([0, 0, 0]), "{rim:?}");
        }
        assert_eq!(frame.pixel(px(31, 20)), Some([0, 0, 0]));
        Ok(())
    }

    #[test]
    fn a_halo_at_the_edge_is_cut_and_one_off_the_frame_draws_nothing() -> Result<()> {
        let mut frame = black();
        halo(&mut frame, pos2(0.0, 0.0), 5.0, fonts())?;
        assert_ne!(frame.pixel(px(0, 0)), Some([0, 0, 0]));
        let mut untouched = black();
        halo(&mut untouched, pos2(-40.0, 30.0), 5.0, fonts())?;
        assert_eq!(untouched, black());
        Ok(())
    }
}
