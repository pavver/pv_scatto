//! Marks put on a picture: a watermark image blended into a corner, and the texts of a
//! watermark, a caption bar and a date and time stamp. The texts are text objects placed by
//! their laid-out size, so they stay editable.

use anyhow::{Context, Result, ensure};
use emath::{Pos2, Vec2, pos2};

use super::annotation::{Align, Annotation, FontSpec, Kind, Text};
use super::fonts::Fonts;
use super::picture::{Margins, Rgb, canvas, resize};
use super::style::{Color, Opacity};
use super::text::layout;
use crate::geometry::{Pixel, Size};
use crate::image::RgbImage;

/// How far marks keep from the picture's edges, and the padding inside a caption bar, in pixels.
const MARGIN: f32 = 12.0;
/// The most of the picture's width a watermark image takes.
const MARK_SHARE: u32 = 4;
/// The colour of a caption bar.
const BAR: Rgb = [40, 40, 40];
/// The box behind a date stamp: black, half see-through.
const STAMP_BOX: Color = Color::rgba(0, 0, 0, 140);

/// Where a caption bar goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Top,
    Bottom,
}

/// `image` with `mark` blended into its bottom-right corner, `opacity` strong; a mark wider than
/// a quarter of the picture, or taller than it, is scaled down first.
pub fn watermark(image: &RgbImage, mark: &RgbImage, opacity: Opacity) -> Result<RgbImage> {
    let size = image.size();
    let fit = |side: u32, most: u32| side.min(most.max(1));
    let (most_wide, most_high) = (size.width() / MARK_SHARE, size.height());
    let scale = f64::min(
        f64::from(fit(mark.size().width(), most_wide)) / f64::from(mark.size().width()),
        f64::from(fit(mark.size().height(), most_high)) / f64::from(mark.size().height()),
    );
    let scaled = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
    let fitted = Size::new(scaled(mark.size().width()), scaled(mark.size().height()))
        .context("a scaled watermark has no pixels")?;
    let mark = resize(mark, fitted)?;
    let margin = MARGIN as u32;
    let left = size.width().saturating_sub(mark.size().width() + margin);
    let top = size.height().saturating_sub(mark.size().height() + margin);
    let mut out = image.clone();
    for y in 0..mark.size().height() {
        for x in 0..mark.size().width() {
            if let Some(rgb) = mark.pixel(Pixel { x, y }) {
                let at = Pixel {
                    x: left + x,
                    y: top + y,
                };
                out.blend(at, rgb, opacity.fraction());
            }
        }
    }
    Ok(out)
}

/// `text` moved so the box it takes up starts where `place` puts it, given that box's size.
fn placed(mut text: Text, fonts: &Fonts, place: impl FnOnce(Vec2) -> Pos2) -> Result<Text> {
    text.at = Pos2::ZERO;
    let bounds = layout(&text, fonts)?.bounds;
    text.at = place(bounds.size()) - bounds.min.to_vec2();
    Ok(text)
}

/// A plain text of `content` in `font` and `color`.
fn plain_text(content: &str, font: FontSpec, color: Color) -> Result<Text> {
    ensure!(!content.trim().is_empty(), "the text is empty");
    Ok(Text {
        at: Pos2::ZERO,
        content: content.to_owned(),
        font,
        color,
        align: Align::Center,
        background: None,
        outline: None,
        shadow: None,
    })
}

/// The width and height of `size` as a vector.
fn extent(size: Size) -> Vec2 {
    Vec2::new(size.width() as f32, size.height() as f32)
}

/// A date and time stamp `stamp` in `font`: white on a dark box in the bottom-right corner of a
/// picture of `size`.
pub fn date_stamp(size: Size, stamp: &str, font: FontSpec, fonts: &Fonts) -> Result<Annotation> {
    let mut text = plain_text(stamp, font, Color::WHITE)?;
    text.background = Some(STAMP_BOX);
    let corner = extent(size) - Vec2::splat(MARGIN);
    let text = placed(text, fonts, |taken| (corner - taken).to_pos2())?;
    Ok(Annotation::opaque(Kind::Text(text)))
}

/// A watermark text `content` in `font`, centred on a picture of `size`, light grey at
/// `opacity`.
pub fn watermark_text(
    size: Size,
    content: &str,
    font: FontSpec,
    opacity: Opacity,
    fonts: &Fonts,
) -> Result<Annotation> {
    let text = plain_text(content, font, Color::rgb(220, 220, 220))?;
    let middle = extent(size) / 2.0;
    let text = placed(text, fonts, |taken| (middle - taken / 2.0).to_pos2())?;
    Ok(Annotation {
        kind: Kind::Text(text),
        opacity,
    })
}

/// `image` grown by a dark caption bar at `place`, and the caption `content` in `font`, white
/// and centred in the bar.
pub fn caption(
    image: &RgbImage,
    content: &str,
    font: FontSpec,
    place: Place,
    fonts: &Fonts,
) -> Result<(RgbImage, Annotation)> {
    let text = plain_text(content, font, Color::WHITE)?;
    let height = layout(&text, fonts)?.bounds.height();
    let bar = (height + 2.0 * MARGIN).ceil() as u32;
    let margins = match place {
        Place::Top => Margins {
            top: bar,
            ..Margins::default()
        },
        Place::Bottom => Margins {
            bottom: bar,
            ..Margins::default()
        },
    };
    let grown = canvas(image, margins, BAR)?;
    let bar_top = match place {
        Place::Top => 0.0,
        Place::Bottom => image.size().height() as f32,
    };
    let width = grown.size().width() as f32;
    let text = placed(text, fonts, |taken| {
        pos2(
            (width - taken.x) / 2.0,
            bar_top + (bar as f32 - taken.y) / 2.0,
        )
    })?;
    Ok((grown, Annotation::opaque(Kind::Text(text))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::fixtures::{family, fonts, length, plain};
    use crate::test_support::size;

    fn font() -> FontSpec {
        FontSpec {
            family: family(),
            size: length(16.0),
            bold: false,
            italic: false,
        }
    }

    /// The box a text annotation takes up.
    fn bounds(annotation: &Annotation) -> Result<emath::Rect> {
        let Kind::Text(text) = &annotation.kind else {
            anyhow::bail!("not a text");
        };
        Ok(layout(text, fonts())?.bounds)
    }

    #[test]
    fn a_watermark_image_blends_into_the_bottom_right_corner() -> Result<()> {
        let image = plain(100, 50, [0, 0, 0]);
        let mark = plain(10, 10, [200, 200, 200]);
        let half = Opacity::percent(50).ok_or_else(|| anyhow::anyhow!("opacity"))?;
        let marked = watermark(&image, &mark, half)?;
        assert_eq!(marked.size(), image.size());
        assert_eq!(marked.pixel(Pixel { x: 78, y: 28 }), Some([100; 3]));
        assert_eq!(marked.pixel(Pixel { x: 87, y: 37 }), Some([100; 3]));
        assert_eq!(marked.pixel(Pixel { x: 88, y: 38 }), Some([0; 3]));
        assert_eq!(marked.pixel(Pixel { x: 77, y: 27 }), Some([0; 3]));
        let wide = plain(400, 20, [200, 200, 200]);
        let marked = watermark(&image, &wide, Opacity::FULL)?;
        let covered = (0..100).filter(|&x| marked.pixel(Pixel { x, y: 37 }) == Some([200; 3]));
        assert_eq!(covered.count(), 25, "scaled to a quarter of the width");
        Ok(())
    }

    #[test]
    fn a_date_stamp_sits_in_the_bottom_right_corner() -> Result<()> {
        let stamp = date_stamp(size(400, 300), "2026-12-26 10:00", font(), fonts())?;
        let taken = bounds(&stamp)?;
        assert!((taken.max.x - (400.0 - MARGIN)).abs() < 0.01, "{taken:?}");
        assert!((taken.max.y - (300.0 - MARGIN)).abs() < 0.01, "{taken:?}");
        let Kind::Text(text) = &stamp.kind else {
            anyhow::bail!("not a text");
        };
        assert_eq!(text.background, Some(STAMP_BOX));
        assert_eq!(text.color, Color::WHITE);
        assert!(date_stamp(size(10, 10), " ", font(), fonts()).is_err());
        Ok(())
    }

    #[test]
    fn a_watermark_text_is_centred_and_see_through() -> Result<()> {
        let faint = Opacity::percent(30).ok_or_else(|| anyhow::anyhow!("opacity"))?;
        let mark = watermark_text(size(400, 300), "DRAFT", font(), faint, fonts())?;
        assert_eq!(mark.opacity, faint);
        let centre = bounds(&mark)?.center();
        assert!(
            (centre.x - 200.0).abs() < 0.01 && (centre.y - 150.0).abs() < 0.01,
            "{centre:?}"
        );
        Ok(())
    }

    #[test]
    fn a_caption_bar_grows_the_picture_and_holds_the_text() -> Result<()> {
        let image = plain(300, 100, [250, 250, 250]);
        let (below, text) = caption(&image, "Figure 1", font(), Place::Bottom, fonts())?;
        let bar = below.size().height() - 100;
        assert!(bar > 2 * MARGIN as u32, "{bar}");
        assert_eq!(below.pixel(Pixel { x: 0, y: 100 }), Some(BAR));
        assert_eq!(below.pixel(Pixel { x: 0, y: 99 }), Some([250; 3]));
        let taken = bounds(&text)?;
        assert!(taken.min.y >= 100.0 && taken.max.y <= below.size().height() as f32);
        assert!((taken.center().x - 150.0).abs() < 0.01);
        let (above, text) = caption(&image, "Figure 1", font(), Place::Top, fonts())?;
        assert_eq!(above.pixel(Pixel { x: 0, y: 0 }), Some(BAR));
        assert_eq!(above.pixel(Pixel { x: 0, y: bar }), Some([250; 3]));
        assert!(bounds(&text)?.max.y <= bar as f32);
        assert!(caption(&image, "", font(), Place::Top, fonts()).is_err());
        Ok(())
    }
}
