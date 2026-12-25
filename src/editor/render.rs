//! Rendering a document into the final image: the capture with every object drawn over it,
//! bottom to top, anti-aliased at the image's own resolution. This is what Save and Copy write.

use anyhow::{Context, Result};
use emath::{Pos2, Rect};
use tiny_skia::{
    BlendMode, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, Shader,
    Stroke as SkStroke, StrokeDash, Transform,
};

use super::annotation::{Align, FontSpec, Head, Kind, Line, Shape, Step, Text};
use super::document::{Document, ObjectId};
use super::effects::{blur, pixelate};
use super::fonts::{FontNote, Fonts};
use super::style::{Color, Dash, Length, Opacity, Stroke};
use super::text::layout;
use crate::image::RgbImage;

/// The family step numbers are written in; any other sans-serif stands in when it is missing.
const STEP_FAMILY: &str = "Noto Sans";
/// The height of a step number against the disc.
const STEP_TEXT: f32 = 0.55;
/// How wide a triangle head is against its length.
const HEAD_WIDTH: f32 = 0.8;
/// Half the angle between the two strokes of an open head, in radians (30 degrees).
const OPEN_ANGLE: f32 = std::f32::consts::FRAC_PI_6;

/// The rendered image, and what the user should be told about the fonts of its texts.
#[derive(Debug)]
pub struct Rendered {
    pub image: RgbImage,
    pub notes: Vec<(ObjectId, FontNote)>,
}

/// Draws every object of `document` over its image.
pub fn render(document: &Document, fonts: &Fonts) -> Result<Rendered> {
    let mut canvas = canvas_of(document.base())?;
    let mut notes = Vec::new();
    for object in document.objects() {
        let said = draw_with(&mut canvas, object.annotation.opacity, |pixmap| {
            draw(pixmap, &object.annotation.kind, fonts)
        })?;
        notes.extend(said.into_iter().map(|note| (object.id, note)));
    }
    Ok(Rendered {
        image: image_of(&canvas, document.base())?,
        notes,
    })
}

/// Runs `draw` on the canvas; for a translucent object, on a copy that is then laid over the
/// canvas at `opacity`, so effects and markers fade the same way shapes do.
fn draw_with<T>(
    canvas: &mut Pixmap,
    opacity: Opacity,
    draw: impl FnOnce(&mut Pixmap) -> Result<T>,
) -> Result<T> {
    if opacity.is_full() {
        return draw(canvas);
    }
    let mut layer = canvas.clone();
    let made = draw(&mut layer)?;
    let paint = PixmapPaint {
        opacity: opacity.fraction(),
        ..PixmapPaint::default()
    };
    canvas.draw_pixmap(0, 0, layer.as_ref(), &paint, Transform::identity(), None);
    Ok(made)
}

/// Draws one object; returns what to tell the user about a text's fonts.
fn draw(pixmap: &mut Pixmap, kind: &Kind, fonts: &Fonts) -> Result<Vec<FontNote>> {
    match kind {
        Kind::Line(line) => draw_line(pixmap, line),
        Kind::Rectangle(shape) => {
            draw_shape(pixmap, shape, PathBuilder::from_rect(sk_rect(shape.rect)?))
        }
        Kind::Ellipse(shape) => draw_ellipse(pixmap, shape)?,
        Kind::Highlighter { rect, color } => draw_marker(pixmap, *rect, *color)?,
        Kind::Blur { rect, radius } => blur(pixmap, *rect, radius.get()),
        Kind::Pixelate { rect, block } => pixelate(pixmap, *rect, block.get()),
        Kind::Step(step) => draw_step(pixmap, step, fonts)?,
        Kind::Text(text) => return draw_text(pixmap, text, fonts),
    }
    Ok(Vec::new())
}

fn draw_ellipse(pixmap: &mut Pixmap, shape: &Shape) -> Result<()> {
    if let Some(oval) = PathBuilder::from_oval(sk_rect(shape.rect)?) {
        draw_shape(pixmap, shape, oval);
    }
    Ok(())
}

/// Fills `rect` with `color` multiplied into the pixels, like a marker pen.
fn draw_marker(pixmap: &mut Pixmap, rect: Rect, color: Color) -> Result<()> {
    let mut paint = paint(color);
    paint.blend_mode = BlendMode::Multiply;
    pixmap.fill_rect(sk_rect(rect)?, &paint, Transform::identity(), None);
    Ok(())
}

fn draw_line(pixmap: &mut Pixmap, line: &Line) {
    let pointed = [line.start, line.end]
        .iter()
        .filter(|head| matches!(head, Head::Triangle(_) | Head::Open(_)))
        .count();
    let room = line.from.distance(line.to) / pointed.max(1) as f32;
    let (start, end) = (fitted(line.start, room), fitted(line.end, room));
    let from = trimmed(line.from, line.to, start);
    let to = trimmed(line.to, line.from, end);
    let mut shaft = PathBuilder::new();
    shaft.move_to(from.x, from.y);
    shaft.line_to(to.x, to.y);
    if let Some(shaft) = shaft.finish() {
        stroke_path(pixmap, &shaft, &line.stroke);
    }
    for (tip, tail, head) in [(line.from, line.to, start), (line.to, line.from, end)] {
        draw_head(pixmap, tip, tail, head, &line.stroke);
    }
}

/// `head` made no longer than `room`, so the heads of a short arrow stay on the line.
fn fitted(head: Head, room: f32) -> Head {
    let fit = |length: Length| Length::new(length.get().min(room));
    match head {
        Head::Triangle(length) => fit(length).map_or(Head::None, Head::Triangle),
        Head::Open(length) => fit(length).map_or(Head::None, Head::Open),
        Head::None | Head::Disc(_) => head,
    }
}

/// Where the shaft of a line ends at `tip` so a triangle head covers its end.
fn trimmed(tip: Pos2, tail: Pos2, head: Head) -> Pos2 {
    match head {
        Head::Triangle(length) => tip + (tail - tip).normalized() * (length.get() * 0.9),
        Head::None | Head::Open(_) | Head::Disc(_) => tip,
    }
}

/// Draws `head` at `tip` in the colour and width of the line's `stroke`.
fn draw_head(pixmap: &mut Pixmap, tip: Pos2, tail: Pos2, head: Head, stroke: &Stroke) {
    let back = (tail - tip).normalized();
    let mut path = PathBuilder::new();
    match head {
        Head::None => return,
        Head::Triangle(length) => {
            let base = tip + back * length.get();
            let side = back.rot90() * (length.get() * HEAD_WIDTH / 2.0);
            path.move_to(tip.x, tip.y);
            path.line_to(base.x + side.x, base.y + side.y);
            path.line_to(base.x - side.x, base.y - side.y);
            path.close();
        }
        Head::Open(length) => {
            for angle in [OPEN_ANGLE, -OPEN_ANGLE] {
                let end = tip + emath::Rot2::from_angle(angle) * back * length.get();
                path.move_to(tip.x, tip.y);
                path.line_to(end.x, end.y);
            }
            if let Some(path) = path.finish() {
                let solid = Stroke {
                    dash: Dash::Solid,
                    ..*stroke
                };
                stroke_path(pixmap, &path, &solid);
            }
            return;
        }
        Head::Disc(diameter) => path.push_circle(tip.x, tip.y, diameter.get() / 2.0),
    }
    if let Some(path) = path.finish() {
        pixmap.fill_path(
            &path,
            &paint(stroke.color),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn draw_shape(pixmap: &mut Pixmap, shape: &Shape, path: tiny_skia::Path) {
    if let Some(fill) = shape.paint.fill() {
        pixmap.fill_path(
            &path,
            &paint(fill),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if let Some(stroke) = shape.paint.stroke() {
        stroke_path(pixmap, &path, stroke);
    }
}

fn draw_step(pixmap: &mut Pixmap, step: &Step, fonts: &Fonts) -> Result<()> {
    let radius = step.diameter.get() / 2.0;
    if let Some(disc) = PathBuilder::from_circle(step.center.x, step.center.y, radius) {
        pixmap.fill_path(
            &disc,
            &paint(step.fill),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    let size = Length::new(step.diameter.get() * STEP_TEXT).context("a step has no size")?;
    let number = Text {
        at: Pos2::ZERO,
        content: step.number.to_string(),
        font: FontSpec {
            family: STEP_FAMILY.to_owned(),
            size,
            bold: true,
            italic: false,
        },
        color: step.color,
        align: Align::Center,
        background: None,
        outline: None,
        shadow: None,
    };
    let laid = layout(&number, fonts)?;
    if let Some(path) = laid.path {
        let ink = path.bounds();
        let shift =
            step.center - Pos2::new(ink.x() + ink.width() / 2.0, ink.y() + ink.height() / 2.0);
        if let Some(path) = path.transform(Transform::from_translate(shift.x, shift.y)) {
            fill_text(pixmap, &path, step.color, laid.embolden);
        }
    }
    Ok(())
}

fn draw_text(pixmap: &mut Pixmap, text: &Text, fonts: &Fonts) -> Result<Vec<FontNote>> {
    let laid = layout(text, fonts)?;
    if let Some(background) = text.background {
        pixmap.fill_rect(
            sk_rect(laid.bounds)?,
            &paint(background),
            Transform::identity(),
            None,
        );
    }
    if let Some(path) = &laid.path {
        if let Some(shadow) = text.shadow {
            let moved = path
                .clone()
                .transform(Transform::from_translate(shadow.offset.x, shadow.offset.y));
            if let Some(moved) = moved {
                fill_text(pixmap, &moved, shadow.color, laid.embolden);
            }
        }
        if let Some(outline) = text.outline {
            let width = 2.0 * outline.width.get() + laid.embolden.unwrap_or(0.0);
            let stroke = SkStroke {
                width,
                line_join: LineJoin::Round,
                ..SkStroke::default()
            };
            pixmap.stroke_path(
                path,
                &paint(outline.color),
                &stroke,
                Transform::identity(),
                None,
            );
        }
        fill_text(pixmap, path, text.color, laid.embolden);
    }
    Ok(laid.notes)
}

/// Fills letter outlines, stroked as well by `embolden` to make a regular face bold.
fn fill_text(pixmap: &mut Pixmap, path: &tiny_skia::Path, color: Color, embolden: Option<f32>) {
    pixmap.fill_path(
        path,
        &paint(color),
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    if let Some(width) = embolden {
        let stroke = SkStroke {
            width,
            line_join: LineJoin::Round,
            ..SkStroke::default()
        };
        pixmap.stroke_path(path, &paint(color), &stroke, Transform::identity(), None);
    }
}

fn stroke_path(pixmap: &mut Pixmap, path: &tiny_skia::Path, stroke: &Stroke) {
    let width = stroke.width.get();
    let pattern: Vec<f32> = stroke
        .dash
        .pattern()
        .iter()
        .map(|part| part * width)
        .collect();
    let dash = StrokeDash::new(pattern, 0.0);
    let sk = SkStroke {
        width,
        line_cap: if dash.is_some() {
            LineCap::Butt
        } else {
            LineCap::Round
        },
        line_join: LineJoin::Round,
        dash,
        ..SkStroke::default()
    };
    pixmap.stroke_path(path, &paint(stroke.color), &sk, Transform::identity(), None);
}

fn paint(color: Color) -> Paint<'static> {
    Paint {
        shader: Shader::SolidColor(tiny_skia::Color::from_rgba8(
            color.r, color.g, color.b, color.a,
        )),
        ..Paint::default()
    }
}

/// The tiny-skia rectangle of `rect`, at least a hair wide so a flat box still draws its stroke.
fn sk_rect(rect: Rect) -> Result<tiny_skia::Rect> {
    let (w, h) = (
        rect.width().max(f32::EPSILON),
        rect.height().max(f32::EPSILON),
    );
    tiny_skia::Rect::from_xywh(rect.min.x, rect.min.y, w, h)
        .with_context(|| format!("the rectangle {rect:?} cannot be drawn"))
}

/// An opaque pixmap holding `image`.
fn canvas_of(image: &RgbImage) -> Result<Pixmap> {
    let size = image.size();
    let rgba = image
        .rgb()
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|&[r, g, b]| [r, g, b, 255])
        .collect();
    let size = tiny_skia::IntSize::from_wh(size.width(), size.height()).context("empty image")?;
    Pixmap::from_vec(rgba, size).context("the image does not fit a canvas")
}

/// The image of `canvas`, which started as the opaque `base`: every draw keeps it opaque, so
/// its premultiplied colours are the plain ones.
fn image_of(canvas: &Pixmap, base: &RgbImage) -> Result<RgbImage> {
    let rgb = canvas
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, _]| [r, g, b])
        .collect();
    RgbImage::new(base.size(), rgb)
}

#[cfg(test)]
mod tests {
    use emath::{pos2, vec2};

    use super::*;
    use crate::editor::annotation::{Annotation, Shadow, TextOutline};
    use crate::editor::document::Edit;
    use crate::editor::fixtures::{
        family, fonts, length, line, opaque, plain, rectangle, step, stroke, text,
    };
    use crate::editor::style::{Dash, Paint as Look};
    use crate::geometry::Pixel;

    const WHITE: [u8; 3] = [255, 255, 255];
    const RED: Color = Color::rgb(255, 0, 0);

    fn rendered(base: RgbImage, annotations: Vec<Annotation>) -> Result<Rendered> {
        let mut document = Document::new(base);
        for annotation in annotations {
            document.apply(Edit::Add(annotation))?;
        }
        render(&document, fonts())
    }

    fn at(image: &RgbImage, x: u32, y: u32) -> [u8; 3] {
        image
            .pixel(Pixel { x, y })
            .unwrap_or_else(|| panic!("({x}, {y}) is outside"))
    }

    /// The pixels of `image` whose colour passes `keep`.
    fn pixels(image: &RgbImage, keep: impl Fn([u8; 3]) -> bool) -> Vec<(u32, u32)> {
        let size = image.size();
        (0..size.height())
            .flat_map(|y| (0..size.width()).map(move |x| (x, y)))
            .filter(|&(x, y)| keep(at(image, x, y)))
            .collect()
    }

    /// The pixels of `image` that are not white.
    fn inked(image: &RgbImage) -> Vec<(u32, u32)> {
        pixels(image, |rgb| rgb != WHITE)
    }

    #[test]
    fn with_no_objects_the_image_is_the_capture() -> Result<()> {
        let base = crate::editor::fixtures::counting();
        let out = rendered(base.clone(), vec![])?;
        assert_eq!(out.image, base);
        assert!(out.notes.is_empty());
        Ok(())
    }

    #[test]
    fn a_filled_rectangle_covers_its_pixels_with_soft_edges() -> Result<()> {
        let mut kind = rectangle(Look::Fill(RED));
        if let Kind::Rectangle(shape) = &mut kind {
            shape.rect = Rect::from_min_max(pos2(10.5, 10.0), pos2(20.0, 20.0));
        }
        let out = rendered(plain(30, 30, WHITE), vec![opaque(kind)])?.image;
        assert_eq!(at(&out, 15, 15), [255, 0, 0]);
        assert_eq!(at(&out, 25, 15), WHITE);
        let edge = at(&out, 10, 15);
        assert!(
            edge[0] == 255 && edge[1] > 64 && edge[1] < 192,
            "anti-aliased: {edge:?}"
        );
        Ok(())
    }

    #[test]
    fn an_outlined_shape_leaves_its_inside() -> Result<()> {
        let out = rendered(
            plain(60, 40, WHITE),
            vec![opaque(rectangle(Look::Stroke(stroke(2.0))))],
        )?
        .image;
        assert_eq!(at(&out, 10, 20), [0, 0, 0]);
        assert_eq!(at(&out, 30, 20), WHITE);
        let both = Look::StrokeAndFill {
            stroke: stroke(2.0),
            fill: RED,
        };
        let out = rendered(plain(60, 40, WHITE), vec![opaque(rectangle(both))])?.image;
        assert_eq!(
            (at(&out, 10, 20), at(&out, 30, 20)),
            ([0, 0, 0], [255, 0, 0])
        );
        let ellipse = Kind::Ellipse(Shape {
            rect: Rect::from_min_max(pos2(10.0, 10.0), pos2(50.0, 30.0)),
            paint: Look::Fill(RED),
        });
        let out = rendered(plain(60, 40, WHITE), vec![opaque(ellipse)])?.image;
        assert_eq!((at(&out, 30, 20), at(&out, 11, 11)), ([255, 0, 0], WHITE));
        Ok(())
    }

    #[test]
    fn a_line_is_drawn_along_its_stroke_and_a_dashed_one_has_gaps() -> Result<()> {
        let out = rendered(
            plain(100, 20, WHITE),
            vec![opaque(line(pos2(10.0, 10.0), pos2(90.0, 10.0)))],
        )?
        .image;
        assert!((10..=90).all(|x| at(&out, x, 10) == [0, 0, 0]));
        assert_eq!(at(&out, 50, 14), WHITE);
        let mut dashed = line(pos2(10.0, 10.0), pos2(90.0, 10.0));
        if let Kind::Line(line) = &mut dashed {
            line.stroke.dash = Dash::Dashed;
        }
        let out = rendered(plain(100, 20, WHITE), vec![opaque(dashed)])?.image;
        let row: Vec<bool> = (10..90).map(|x| at(&out, x, 10) == [0, 0, 0]).collect();
        assert!(
            row.iter().any(|&on| on) && row.iter().any(|&on| !on),
            "{row:?}"
        );
        Ok(())
    }

    #[test]
    fn arrow_heads_are_wider_than_the_shaft() -> Result<()> {
        let head_at = |head: Head| -> Result<RgbImage> {
            let mut arrow = line(pos2(10.0, 30.0), pos2(90.0, 30.0));
            if let Kind::Line(line) = &mut arrow {
                line.stroke = stroke(2.0);
                line.end = head;
            }
            Ok(rendered(plain(100, 60, WHITE), vec![opaque(arrow)])?.image)
        };
        let triangle = head_at(Head::Triangle(length(20.0)))?;
        assert_eq!(at(&triangle, 74, 33), [0, 0, 0]);
        assert_eq!(at(&triangle, 50, 35), WHITE);
        assert_eq!(at(&triangle, 86, 29), [0, 0, 0]);
        let open = head_at(Head::Open(length(20.0)))?;
        assert!(at(&open, 80, 35)[0] < 64, "on the lower stroke of the V");
        assert_eq!(at(&open, 76, 33), WHITE, "inside the V");
        let disc = head_at(Head::Disc(length(12.0)))?;
        assert_eq!(at(&disc, 90, 34), [0, 0, 0]);
        let plain_end = head_at(Head::None)?;
        assert_eq!(at(&plain_end, 90, 35), WHITE);
        Ok(())
    }

    #[test]
    fn an_arrow_head_at_the_start_points_backwards() -> Result<()> {
        let mut arrow = line(pos2(10.0, 30.0), pos2(90.0, 30.0));
        if let Kind::Line(line) = &mut arrow {
            line.stroke = stroke(2.0);
            line.start = Head::Triangle(length(20.0));
        }
        let out = rendered(plain(100, 60, WHITE), vec![opaque(arrow)])?.image;
        assert_eq!(at(&out, 25, 33), [0, 0, 0]);
        assert_eq!(at(&out, 76, 35), WHITE);
        Ok(())
    }

    #[test]
    fn a_short_arrow_draws_nothing_behind_its_start() -> Result<()> {
        let mut arrow = line(pos2(40.0, 30.0), pos2(50.0, 30.0));
        if let Kind::Line(line) = &mut arrow {
            line.stroke = stroke(2.0);
            line.end = Head::Triangle(length(20.0));
            line.start = Head::Triangle(length(20.0));
        }
        let out = rendered(plain(100, 60, WHITE), vec![opaque(arrow)])?.image;
        assert!((20..38).all(|x| at(&out, x, 30) == WHITE));
        assert!((52..80).all(|x| at(&out, x, 30) == WHITE));
        Ok(())
    }

    #[test]
    fn later_objects_cover_earlier_ones() -> Result<()> {
        let red = opaque(rectangle(Look::Fill(RED)));
        let black = opaque(rectangle(Look::Fill(Color::BLACK)));
        let out = rendered(plain(60, 40, WHITE), vec![red.clone(), black.clone()])?.image;
        assert_eq!(at(&out, 30, 20), [0, 0, 0]);
        let out = rendered(plain(60, 40, WHITE), vec![black, red])?.image;
        assert_eq!(at(&out, 30, 20), [255, 0, 0]);
        Ok(())
    }

    #[test]
    fn a_translucent_object_lets_the_image_through() -> Result<()> {
        let half = Annotation {
            kind: rectangle(Look::Fill(Color::BLACK)),
            opacity: Opacity::percent(50).unwrap_or(Opacity::FULL),
        };
        let out = rendered(plain(60, 40, WHITE), vec![half])?.image;
        let grey = at(&out, 30, 20);
        assert!(grey.iter().all(|&c| (120..=136).contains(&c)), "{grey:?}");
        assert_eq!(at(&out, 5, 5), WHITE);
        Ok(())
    }

    #[test]
    fn a_translucent_effect_is_mixed_with_the_pixels_under_it() -> Result<()> {
        let marker = Annotation {
            kind: Kind::Highlighter {
                rect: Rect::from_min_max(pos2(0.0, 0.0), pos2(20.0, 10.0)),
                color: Color::rgb(0, 0, 0),
            },
            opacity: Opacity::percent(25).unwrap_or(Opacity::FULL),
        };
        let out = rendered(plain(20, 10, WHITE), vec![marker])?.image;
        let mixed = at(&out, 10, 5);
        assert!(mixed.iter().all(|&c| (185..=196).contains(&c)), "{mixed:?}");
        Ok(())
    }

    #[test]
    fn the_highlighter_tints_light_pixels_and_keeps_dark_ones() -> Result<()> {
        let mut base = plain(20, 10, WHITE).rgb().to_vec();
        base[..30].fill(0);
        let base = RgbImage::new(crate::test_support::size(20, 10), base)?;
        let marker = Kind::Highlighter {
            rect: Rect::from_min_max(pos2(0.0, 0.0), pos2(20.0, 10.0)),
            color: Color::rgb(255, 255, 0),
        };
        let out = rendered(base, vec![opaque(marker)])?.image;
        assert_eq!(at(&out, 15, 5), [255, 255, 0]);
        assert_eq!(at(&out, 5, 0), [0, 0, 0]);
        Ok(())
    }

    #[test]
    fn blur_and_pixelate_change_only_their_region() -> Result<()> {
        let mut base = plain(40, 20, WHITE).rgb().to_vec();
        for (i, pixel) in base.chunks_mut(3).enumerate() {
            if i % 2 == 0 {
                pixel.fill(0);
            }
        }
        let base = RgbImage::new(crate::test_support::size(40, 20), base)?;
        let rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(20.0, 20.0));
        for kind in [
            Kind::Blur {
                rect,
                radius: length(2.0),
            },
            Kind::Pixelate {
                rect,
                block: length(4.0),
            },
        ] {
            let out = rendered(base.clone(), vec![opaque(kind)])?.image;
            let mid = at(&out, 10, 10);
            assert!(mid[0] > 64 && mid[0] < 192, "{mid:?}");
            assert_eq!(at(&out, 30, 10), at(&base, 30, 10));
            assert_eq!(at(&out, 31, 10), at(&base, 31, 10));
        }
        Ok(())
    }

    #[test]
    fn a_step_is_a_disc_with_its_number_inside() -> Result<()> {
        let out = rendered(
            plain(60, 60, [0, 0, 255]),
            vec![opaque(step(pos2(30.0, 30.0), 7))],
        )?
        .image;
        assert_eq!(at(&out, 21, 30), WHITE, "the disc");
        assert_eq!(at(&out, 30, 42), [0, 0, 255], "outside the disc");
        let dark = pixels(&out, |rgb| rgb == [0, 0, 0]);
        assert!(
            dark.iter()
                .all(|&(x, y)| (20..40).contains(&x) && (20..40).contains(&y))
        );
        let dark = dark.len();
        assert!(dark > 5, "the number is drawn: {dark} black pixels");
        Ok(())
    }

    #[test]
    fn text_ink_stays_inside_its_box() -> Result<()> {
        let mut note = text("Hello W", &family(), 40.0);
        note.at = pos2(10.0, 10.0);
        let mut dressed = note.clone();
        dressed.font.bold = true;
        dressed.font.italic = true;
        dressed.outline = Some(TextOutline {
            color: RED,
            width: length(3.0),
        });
        dressed.shadow = Some(Shadow {
            color: RED,
            offset: vec2(6.0, 5.0),
        });
        for note in [note, dressed] {
            let bounds = crate::editor::text::layout(&note, fonts())?.bounds;
            let out = rendered(plain(300, 120, WHITE), vec![opaque(Kind::Text(note))])?;
            let ink = inked(&out.image);
            assert!(ink.len() > 50, "{} pixels", ink.len());
            let outside: Vec<_> = ink
                .iter()
                .filter(|&&(x, y)| !bounds.expand(1.0).contains(pos2(x as f32, y as f32)))
                .collect();
            assert!(outside.is_empty(), "{outside:?} outside {bounds:?}");
            assert!(out.notes.is_empty());
        }
        Ok(())
    }

    #[test]
    fn letters_the_face_lacks_are_reported() -> Result<()> {
        let note = text("a\u{10FFFD}b\u{10FFFD} c", &family(), 24.0);
        let out = rendered(plain(200, 60, WHITE), vec![opaque(Kind::Text(note))])?;
        let missing = FontNote::Missing {
            family: family(),
            chars: "\u{10FFFD}".to_owned(),
        };
        assert_eq!(out.notes, [(ObjectId(1), missing)]);
        Ok(())
    }

    #[test]
    fn text_background_outline_and_shadow_are_drawn() -> Result<()> {
        let mut note = text("Hi", &family(), 40.0);
        note.at = pos2(10.0, 10.0);
        note.background = Some(Color::rgb(0, 0, 255));
        let bounds = crate::editor::text::layout(&note, fonts())?.bounds;
        let out = rendered(
            plain(200, 100, WHITE),
            vec![opaque(Kind::Text(note.clone()))],
        )?
        .image;
        assert_eq!(
            at(&out, bounds.min.x as u32 + 1, bounds.min.y as u32 + 1),
            [0, 0, 255]
        );
        let count = |image: &RgbImage, rgb: [u8; 3]| pixels(image, |c| c == rgb).len();
        note.background = None;
        note.outline = Some(TextOutline {
            color: RED,
            width: length(2.0),
        });
        let outlined = rendered(
            plain(200, 100, WHITE),
            vec![opaque(Kind::Text(note.clone()))],
        )?
        .image;
        assert!(count(&outlined, [255, 0, 0]) > 30);
        assert!(count(&outlined, [0, 0, 0]) > 30);
        note.outline = None;
        note.shadow = Some(Shadow {
            color: RED,
            offset: vec2(3.0, 3.0),
        });
        let shadowed = rendered(plain(200, 100, WHITE), vec![opaque(Kind::Text(note))])?.image;
        assert!(count(&shadowed, [255, 0, 0]) > 10);
        Ok(())
    }

    #[test]
    fn bold_text_has_more_ink() -> Result<()> {
        let ink_of = |bold: bool| -> Result<usize> {
            let mut note = text("Hello", &family(), 24.0);
            note.font.bold = bold;
            Ok(
                inked(&rendered(plain(200, 60, WHITE), vec![opaque(Kind::Text(note))])?.image)
                    .len(),
            )
        };
        let (regular, bold) = (ink_of(false)?, ink_of(true)?);
        assert!(bold > regular + regular / 10, "{regular} -> {bold}");
        Ok(())
    }

    #[test]
    fn a_text_in_a_missing_family_is_reported_with_its_object() -> Result<()> {
        let note = text("Hello", "No Such Family pv_scatto", 24.0);
        let out = rendered(plain(200, 60, WHITE), vec![opaque(Kind::Text(note))])?;
        assert!(inked(&out.image).len() > 50, "drawn in the fallback");
        let [(ObjectId(1), FontNote::Fallback(fallback))] = out.notes.as_slice() else {
            panic!("one fallback of object 1, got {:?}", out.notes);
        };
        assert_eq!(fallback.wanted, "No Such Family pv_scatto");
        Ok(())
    }
}
