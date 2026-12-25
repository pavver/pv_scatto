//! Text layout: the lines of a text shaped in its font and turned into one outline path in image
//! pixels, with the box the text takes up.

use anyhow::{Result, anyhow};
use emath::{Pos2, Rect, Vec2, pos2, vec2};
use harfrust::font::Font;
use harfrust::font::glyph::outline::{DrawMemory, DrawOptions, PathSink};
use harfrust::{Buffer, GlyphId, ShapeOptions, ShaperFont};
use tiny_skia::{Path, PathBuilder};

use super::annotation::{Align, Text};
use super::fonts::{Fallback, FontNote, Fonts};

/// How far a slanted face leans: the sideways shift per pixel of height.
const SLANT: f32 = 0.2;
/// The stroke that makes a regular face look bold, as a fraction of the em size.
const EMBOLDEN: f32 = 1.0 / 24.0;
/// The room between a text and the edge of its background box, as a fraction of the em size.
const PADDING: f32 = 0.25;

/// A text ready to draw.
pub struct TextLayout {
    /// The outlines of every letter; `None` when the text shows no ink, such as spaces only.
    pub path: Option<Path>,
    /// The box the text takes up: its lines with the padding of a background around them,
    /// grown to hold every bit of ink, its outline and its shadow.
    pub bounds: Rect,
    /// The width of the stroke that makes the letters bold, when the face itself is not bold.
    pub embolden: Option<f32>,
    /// What the user should be told: another family stands in, or letters the face lacks.
    pub notes: Vec<FontNote>,
}

/// Lays `text` out in the face `fonts` gives for it. Fails only when no font can be loaded.
pub fn layout(text: &Text, fonts: &Fonts) -> Result<TextLayout> {
    let face = fonts.face(&text.font)?;
    let size = text.font.size.get();
    let metrics = Metrics::of(&face.font, size)?;
    let slant = if text.font.italic && !face.italic {
        SLANT
    } else {
        0.0
    };
    let lines: Vec<Shaped> = text
        .content
        .split('\n')
        .map(|line| shape(&face.font, line, size / metrics.units_per_em))
        .collect::<Result<_>>()?;
    let width = lines.iter().map(|line| line.width).fold(0.0, f32::max);
    let padding = PADDING * size;
    let origin = text.at + Vec2::splat(padding);
    let mut builder = PathBuilder::new();
    for (row, line) in lines.iter().enumerate() {
        let left = origin.x + (width - line.width) * along(text.align);
        let baseline = origin.y + metrics.ascent + row as f32 * metrics.line_height;
        let mut pen = Pen {
            builder: &mut builder,
            at: pos2(left, baseline),
            slant,
        };
        line.draw(&face.font, size, &mut pen)?;
    }
    let height = lines.len() as f32 * metrics.line_height;
    let embolden = (text.font.bold && !face.bold).then_some(EMBOLDEN * size);
    let path = builder.finish();
    let lines_box = Rect::from_min_size(text.at, vec2(width, height) + Vec2::splat(2.0 * padding));
    let notes = notes_of(face.fallback, face.family, &lines);
    Ok(TextLayout {
        bounds: inked_bounds(text, lines_box, path.as_ref(), embolden),
        path,
        embolden,
        notes,
    })
}

/// What to tell the user: the family `fallback` stands in for, and each letter `family` lacks
/// in `lines`, once.
fn notes_of(fallback: Option<Fallback>, family: String, lines: &[Shaped]) -> Vec<FontNote> {
    let mut notes: Vec<FontNote> = fallback.into_iter().map(FontNote::Fallback).collect();
    let mut missing: Vec<char> = Vec::new();
    for c in lines.iter().flat_map(|line| &line.missing) {
        if !missing.contains(c) {
            missing.push(*c);
        }
    }
    if !missing.is_empty() {
        let chars = missing.into_iter().collect();
        notes.push(FontNote::Missing { family, chars });
    }
    notes
}

/// `lines_box` grown to hold the ink of `path` with its outline, emboldening and shadow.
fn inked_bounds(text: &Text, lines_box: Rect, path: Option<&Path>, embolden: Option<f32>) -> Rect {
    let Some(ink) = path.map(Path::bounds) else {
        return lines_box;
    };
    let spread = text.outline.map_or(0.0, |o| o.width.get()) + embolden.unwrap_or(0.0) / 2.0;
    let ink = Rect::from_min_max(pos2(ink.left(), ink.top()), pos2(ink.right(), ink.bottom()))
        .expand(spread);
    let shadow = text
        .shadow
        .map_or(ink, |shadow| ink.translate(shadow.offset));
    lines_box.union(ink).union(shadow)
}

/// The share of the free width left of a line.
fn along(align: Align) -> f32 {
    match align {
        Align::Left => 0.0,
        Align::Center => 0.5,
        Align::Right => 1.0,
    }
}

/// The vertical measures of a face at a size, in pixels.
struct Metrics {
    units_per_em: f32,
    ascent: f32,
    line_height: f32,
}

impl Metrics {
    /// The measures of `font` at `size`; a font without horizontal line metrics gets the usual
    /// 0.8 em above and 0.2 em below the baseline.
    fn of(font: &Font, size: f32) -> Result<Self> {
        let metrics = font.metrics();
        let units_per_em = f32::from(metrics.units_per_em);
        if units_per_em <= 0.0 {
            return Err(anyhow!("the font has no em size"));
        }
        let em = |value: f32| value / units_per_em * size;
        let (ascent, descent, gap) =
            metrics
                .h_line()
                .map_or((0.8 * size, -0.2 * size, 0.0), |line| {
                    let ascent = em(line.ascender.to_f32());
                    (
                        ascent,
                        em(line.descender.to_f32()),
                        em(line.line_gap.to_f32()),
                    )
                });
        Ok(Self {
            units_per_em,
            ascent,
            line_height: ascent - descent + gap,
        })
    }
}

/// One line of glyphs, positioned in pixels from its start on the baseline.
struct Shaped {
    glyphs: Vec<(GlyphId, Pos2)>,
    width: f32,
    /// The letters the face has no glyph for, drawn as its empty box.
    missing: Vec<char>,
}

impl Shaped {
    fn draw(&self, font: &Font, size: f32, pen: &mut Pen<'_>) -> Result<()> {
        let outlines = font.outline_glyphs();
        let options = DrawOptions::new().with_ppem(Some(size));
        let start = pen.at;
        for &(glyph, offset) in &self.glyphs {
            let Some(outline) = outlines.get(glyph) else {
                continue;
            };
            pen.at = start + offset.to_vec2();
            outline
                .draw(&options, DrawMemory::Scratch, pen)
                .map_err(|error| anyhow!("cannot draw a glyph: {error:?}"))?;
        }
        Ok(())
    }
}

/// Shapes one line; `scale` turns font units into pixels.
fn shape(font: &Font, line: &str, scale: f32) -> Result<Shaped> {
    let mut buffer = Buffer::new();
    buffer.push_str(line);
    buffer.guess_segment_properties();
    harfrust::shape(&ShaperFont::new(font), &mut buffer, ShapeOptions::new())
        .map_err(|error| anyhow!("cannot shape {line:?}: {error}"))?;
    let mut x = 0.0;
    let mut glyphs = Vec::new();
    let mut missing = Vec::new();
    for (info, position) in buffer.glyph_infos().iter().zip(buffer.glyph_positions()) {
        if info.glyph_id == 0 {
            missing.extend(
                line.get(info.cluster as usize..)
                    .and_then(|rest| rest.chars().next()),
            );
        }
        let offset = pos2(
            x + position.x_offset as f32 * scale,
            -(position.y_offset as f32) * scale,
        );
        glyphs.push((GlyphId::new(info.glyph_id), offset));
        x += position.x_advance as f32 * scale;
    }
    Ok(Shaped {
        glyphs,
        width: x,
        missing,
    })
}

/// Turns glyph outlines (y up, from the glyph origin) into image pixels (y down) at `at`,
/// leaning by `slant` for a made-up italic.
struct Pen<'a> {
    builder: &'a mut PathBuilder,
    at: Pos2,
    slant: f32,
}

impl Pen<'_> {
    fn point(&self, x: f32, y: f32) -> (f32, f32) {
        (self.at.x + x + self.slant * y, self.at.y - y)
    }
}

impl PathSink for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.point(x, y);
        self.builder.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.point(x, y);
        self.builder.line_to(x, y);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let ((cx, cy), (x, y)) = (self.point(cx0, cy0), self.point(x, y));
        self.builder.quad_to(cx, cy, x, y);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let (a, b, end) = (self.point(cx0, cy0), self.point(cx1, cy1), self.point(x, y));
        self.builder.cubic_to(a.0, a.1, b.0, b.1, end.0, end.1);
    }

    fn close(&mut self) {
        self.builder.close();
    }
}

#[cfg(test)]
mod tests {
    use emath::pos2;

    use super::*;
    use crate::editor::fixtures::{family, fonts, text};

    fn ink(layout: &TextLayout) -> Result<tiny_skia::Rect> {
        layout
            .path
            .as_ref()
            .map(|p| p.bounds())
            .ok_or_else(|| anyhow!("no ink"))
    }

    #[test]
    fn the_box_holds_the_ink_with_padding_from_the_corner() -> Result<()> {
        let mut note = text("Hg", &family(), 40.0);
        note.at = pos2(100.0, 50.0);
        let laid = layout(&note, fonts())?;
        assert_eq!(laid.bounds.min, pos2(100.0, 50.0));
        let ink = ink(&laid)?;
        assert!(ink.left() >= 100.0 + 0.25 * 40.0 - 4.0, "{ink:?}");
        assert!(
            ink.top() > 50.0 && ink.bottom() < laid.bounds.max.y,
            "{ink:?} {:?}",
            laid.bounds
        );
        assert!(ink.right() < laid.bounds.max.x, "{ink:?} {:?}", laid.bounds);
        assert!(
            laid.bounds.height() > 40.0 && laid.bounds.height() < 80.0,
            "{:?}",
            laid.bounds
        );
        assert!(laid.notes.is_empty());
        Ok(())
    }

    #[test]
    fn each_line_break_adds_a_line() -> Result<()> {
        let one = layout(&text("Ab", &family(), 20.0), fonts())?;
        let three = layout(&text("Ab\nAb\nAb", &family(), 20.0), fonts())?;
        let line = one.bounds.height() - 0.5 * 20.0;
        let expected = 3.0 * line + 0.5 * 20.0;
        assert!(
            (three.bounds.height() - expected).abs() < 0.01,
            "{:?}",
            three.bounds
        );
        assert!((three.bounds.width() - one.bounds.width()).abs() < 0.01);
        Ok(())
    }

    #[test]
    fn alignment_places_a_short_line_left_centred_or_right() -> Result<()> {
        // The first line is spaces only: it sets the width but leaves no ink.
        let short_line = |align| -> Result<(Rect, tiny_skia::Rect)> {
            let mut note = text("                \nl", &family(), 30.0);
            note.align = align;
            let laid = layout(&note, fonts())?;
            Ok((laid.bounds, ink(&laid)?))
        };
        let padding = 0.25 * 30.0;
        let (bounds, left) = short_line(Align::Left)?;
        assert!(
            (left.left() - (bounds.min.x + padding)).abs() < 5.0,
            "{left:?}"
        );
        let (bounds, right) = short_line(Align::Right)?;
        assert!(
            (right.right() - (bounds.max.x - padding)).abs() < 5.0,
            "{right:?}"
        );
        let (bounds, centre) = short_line(Align::Center)?;
        let middle = (centre.left() + centre.right()) / 2.0;
        assert!(
            (middle - bounds.center().x).abs() < 3.0,
            "{centre:?} {bounds:?}"
        );
        assert!(right.left() > middle + 20.0 && middle > left.right() + 20.0);
        Ok(())
    }

    #[test]
    fn a_missing_family_is_named_in_the_layout() -> Result<()> {
        let laid = layout(&text("a", "No Such Family pv_scatto", 20.0), fonts())?;
        let wanted = laid.notes.iter().map(|note| match note {
            FontNote::Fallback(fallback) => fallback.wanted.as_str(),
            FontNote::Missing { .. } => "",
        });
        assert_eq!(wanted.collect::<Vec<_>>(), ["No Such Family pv_scatto"]);
        Ok(())
    }

    #[test]
    fn spaces_only_show_no_ink() -> Result<()> {
        let laid = layout(&text("   ", &family(), 20.0), fonts())?;
        assert!(laid.path.is_none());
        assert!(laid.bounds.width() > 10.0);
        Ok(())
    }
}
