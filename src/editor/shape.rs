//! The pure geometry of annotation objects: moving one, its handles, reshaping it by a handle,
//! and whether a press lands on it.

use anyhow::Result;
use emath::{Pos2, Rect, Vec2};

use super::annotation::{Annotation, Head, Kind, Line, Shape, Text};
use crate::geometry::Edge;
use crate::overlay::layout;
use crate::overlay::selection::Handle;

/// What a press takes hold of on a selected object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    /// The start of a line.
    Start,
    /// The end of a line.
    End,
    /// A corner or side handle of a box-shaped object.
    Box(Handle),
    /// The object itself: dragging moves it.
    Body,
}

/// `annotation` moved by `by`.
pub fn translated(annotation: &Annotation, by: Vec2) -> Annotation {
    let mut moved = annotation.clone();
    match &mut moved.kind {
        Kind::Line(line) => {
            line.from += by;
            line.to += by;
        }
        Kind::Step(step) => step.center += by,
        Kind::Text(text) => text.at += by,
        boxed => {
            if let Some(rect) = rect_mut(boxed) {
                *rect = rect.translate(by);
            }
        }
    }
    moved
}

/// The handles of `kind` and where they sit: a line's two ends, a box's corners and sides.
/// A step stamp and a text have none; they only move.
pub fn handles(kind: &Kind) -> Vec<(Grip, Pos2)> {
    match kind {
        Kind::Line(line) => vec![(Grip::Start, line.from), (Grip::End, line.to)],
        Kind::Step(_) | Kind::Text(_) => Vec::new(),
        boxed => box_rect(boxed)
            .map(|rect| {
                layout::handles(rect)
                    .map(|(h, at)| (Grip::Box(h), at))
                    .to_vec()
            })
            .unwrap_or_default(),
    }
}

/// `kind` with the handle `grip` dragged to `to`. A box dragged past its opposite side turns
/// over instead of going inside out; `Body` and grips the kind lacks change nothing.
pub fn reshaped(kind: &Kind, grip: Grip, to: Pos2) -> Kind {
    let mut shaped = kind.clone();
    match (&mut shaped, grip) {
        (Kind::Line(line), Grip::Start) => line.from = to,
        (Kind::Line(line), Grip::End) => line.to = to,
        (boxed, Grip::Box(handle)) => {
            if let Some(rect) = rect_mut(boxed) {
                *rect = resized(*rect, handle, to);
            }
        }
        _ => {}
    }
    shaped
}

/// What a press at `pos` takes hold of on the selected `kind`: the nearest handle within
/// `reach` (a line's end before its start on a tie), else the object itself when the press lands
/// on it, so a box moves when held anywhere on it but its corners and the middles of its sides.
/// `text_box` gives the box a text takes up.
pub fn grip_at(
    kind: &Kind,
    pos: Pos2,
    reach: f32,
    text_box: &dyn Fn(&Text) -> Result<Rect>,
) -> Result<Option<Grip>> {
    let handle = handles(kind)
        .into_iter()
        .rev()
        .filter(|(_, at)| at.distance(pos) <= reach)
        .min_by(|a, b| a.1.distance(pos).total_cmp(&b.1.distance(pos)))
        .map(|(grip, _)| grip);
    match handle {
        Some(grip) => Ok(Some(grip)),
        None => Ok(hits(kind, pos, reach, text_box)?.then_some(Grip::Body)),
    }
}

/// Whether a press at `pos` within `reach` lands on `kind`: on the stroke of a line or an
/// unfilled shape, inside a filled shape, a marker, a region, a stamp or a text box.
pub fn hits(
    kind: &Kind,
    pos: Pos2,
    reach: f32,
    text_box: &dyn Fn(&Text) -> Result<Rect>,
) -> Result<bool> {
    Ok(match kind {
        Kind::Line(line) => on_line(line, pos, reach),
        Kind::Rectangle(shape) => on_rectangle(shape, pos, reach),
        Kind::Ellipse(shape) => {
            let outline = shape.paint.fill().is_none();
            let width = shape.paint.stroke().map_or(0.0, |s| s.width.get());
            on_ellipse(shape.rect, pos, reach + width / 2.0, outline)
        }
        Kind::Step(step) => step.center.distance(pos) <= step.diameter.get() / 2.0 + reach,
        Kind::Text(text) => text_box(text)?.expand(reach).contains(pos),
        boxed => box_rect(boxed).is_some_and(|rect| rect.expand(reach).contains(pos)),
    })
}

/// Whether `pos` is within `reach` of the stroke or a head of `line`.
fn on_line(line: &Line, pos: Pos2, reach: f32) -> bool {
    let half = line.stroke.width.get() / 2.0;
    distance_to_segment(pos, line.from, line.to) <= half + reach
        || on_head(line.from, line.to, line.start, pos, reach)
        || on_head(line.to, line.from, line.end, pos, reach)
}

/// Whether `pos` is within `reach` of a rectangle's stroke, or of its inside when it is filled.
fn on_rectangle(shape: &Shape, pos: Pos2, reach: f32) -> bool {
    let width = shape.paint.stroke().map_or(0.0, |s| s.width.get());
    let distance = shape.rect.signed_distance_to_pos(pos);
    let distance = if shape.paint.fill().is_none() {
        distance.abs()
    } else {
        distance
    };
    distance <= reach + width / 2.0
}

/// Whether `pos` is within `reach` of the head at `tip` of a line toward `tail`: of the disc
/// around a pointed head, or of a disc head.
fn on_head(tip: Pos2, tail: Pos2, head: Head, pos: Pos2, reach: f32) -> bool {
    let radius = match head {
        Head::None => return false,
        Head::Triangle(length) | Head::Open(length) => length.get() / 2.0,
        Head::Disc(diameter) => return tip.distance(pos) <= diameter.get() / 2.0 + reach,
    };
    let centre = tip + (tail - tip).normalized() * radius;
    centre.distance(pos) <= radius + reach
}

/// The rectangle of a box-shaped kind; `None` for a line, a step and a text.
pub fn box_rect(kind: &Kind) -> Option<Rect> {
    match kind {
        Kind::Rectangle(shape) | Kind::Ellipse(shape) => Some(shape.rect),
        Kind::Highlighter { rect, .. } | Kind::Blur { rect, .. } => Some(*rect),
        Kind::Pixelate { rect, .. } => Some(*rect),
        Kind::Line(_) | Kind::Step(_) | Kind::Text(_) => None,
    }
}

fn rect_mut(kind: &mut Kind) -> Option<&mut Rect> {
    match kind {
        Kind::Rectangle(shape) | Kind::Ellipse(shape) => Some(&mut shape.rect),
        Kind::Highlighter { rect, .. } | Kind::Blur { rect, .. } => Some(rect),
        Kind::Pixelate { rect, .. } => Some(rect),
        Kind::Line(_) | Kind::Step(_) | Kind::Text(_) => None,
    }
}

/// `rect` with the sides `handle` holds moved to `to`, turned over when they pass the others.
fn resized(rect: Rect, handle: Handle, to: Pos2) -> Rect {
    let edges = match handle {
        Handle::Corner(corner) => vec![corner.x_edge(), corner.y_edge()],
        Handle::Side(edge) => vec![edge],
    };
    let (mut a, mut b) = (rect.min, rect.max);
    for edge in edges {
        match edge {
            Edge::Left => a.x = to.x,
            Edge::Top => a.y = to.y,
            Edge::Right => b.x = to.x,
            Edge::Bottom => b.y = to.y,
        }
    }
    Rect::from_two_pos(a, b)
}

/// The distance from `p` to the segment from `a` to `b`.
fn distance_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let along = b - a;
    let length_sq = along.length_sq();
    if length_sq == 0.0 {
        return p.distance(a);
    }
    let t = ((p - a).dot(along) / length_sq).clamp(0.0, 1.0);
    p.distance(a + t * along)
}

/// Whether `pos` is within `reach` of the ellipse inside `rect`: of its outline when `outline`,
/// else of its inside. The distance is measured along the ray from the centre, close enough
/// for a press.
fn on_ellipse(rect: Rect, pos: Pos2, reach: f32, outline: bool) -> bool {
    let radii = rect.size() / 2.0;
    let offset = pos - rect.center();
    let scaled = Vec2::new(
        offset.x / radii.x.max(f32::EPSILON),
        offset.y / radii.y.max(f32::EPSILON),
    );
    let along = scaled.length();
    let rim = if along == 0.0 {
        radii.min_elem()
    } else {
        offset.length() / along
    };
    let distance = offset.length() - rim;
    if outline {
        distance.abs() <= reach
    } else {
        distance <= reach
    }
}

#[cfg(test)]
mod tests {
    use emath::{pos2, vec2};

    use super::*;
    use crate::editor::fixtures::{length, line, rectangle, step, stroke, text};
    use crate::editor::style::{Color, Paint};
    use crate::geometry::{Corner, Edge};

    fn no_text(_: &Text) -> Result<Rect> {
        Ok(Rect::NOTHING)
    }

    #[test]
    fn translated_moves_every_kind() {
        let by = vec2(5.0, -2.0);
        let moved = translated(
            &Annotation::opaque(line(pos2(0.0, 0.0), pos2(10.0, 10.0))),
            by,
        );
        assert_eq!(handles(&moved.kind)[0].1, pos2(5.0, -2.0));
        assert_eq!(handles(&moved.kind)[1].1, pos2(15.0, 8.0));
        let half = crate::editor::style::Opacity::percent(50);
        let rect = Annotation {
            kind: rectangle(Paint::Fill(Color::WHITE)),
            opacity: half.unwrap_or(crate::editor::style::Opacity::FULL),
        };
        let boxed = translated(&rect, by);
        assert_eq!(box_rect(&boxed.kind).map(|r| r.min), Some(pos2(15.0, 8.0)));
        assert_eq!(Some(boxed.opacity), half);
        let stamp = translated(&Annotation::opaque(step(pos2(1.0, 1.0), 1)), by);
        let note = translated(&Annotation::opaque(Kind::Text(text("a", "Any", 9.0))), by);
        assert!(matches!(stamp.kind, Kind::Step(s) if s.center == pos2(6.0, -1.0)));
        assert!(matches!(note.kind, Kind::Text(t) if t.at == pos2(5.0, -2.0)));
    }

    #[test]
    fn a_line_has_two_handles_and_a_box_eight() {
        assert_eq!(handles(&line(pos2(1.0, 2.0), pos2(3.0, 4.0))).len(), 2);
        let boxed = handles(&rectangle(Paint::Fill(Color::WHITE)));
        assert_eq!(boxed.len(), 8);
        assert!(boxed.contains(&(
            Grip::Box(Handle::Corner(Corner::BottomRight)),
            pos2(50.0, 30.0)
        )));
    }

    #[test]
    fn reshaping_moves_one_end_or_the_held_sides() {
        let moved = reshaped(
            &line(pos2(0.0, 0.0), pos2(10.0, 0.0)),
            Grip::End,
            pos2(20.0, 5.0),
        );
        assert_eq!(handles(&moved)[1].1, pos2(20.0, 5.0));
        assert_eq!(handles(&moved)[0].1, pos2(0.0, 0.0));
        let start = reshaped(&moved, Grip::Start, pos2(1.0, 1.0));
        assert_eq!(handles(&start)[0].1, pos2(1.0, 1.0));
        let corner = Grip::Box(Handle::Corner(Corner::BottomRight));
        let grown = reshaped(
            &rectangle(Paint::Fill(Color::WHITE)),
            corner,
            pos2(60.0, 40.0),
        );
        assert_eq!(
            box_rect(&grown),
            Some(Rect::from_min_max(pos2(10.0, 10.0), pos2(60.0, 40.0)))
        );
        let side = Grip::Box(Handle::Side(Edge::Left));
        let widened = reshaped(&rectangle(Paint::Fill(Color::WHITE)), side, pos2(0.0, 99.0));
        assert_eq!(
            box_rect(&widened),
            Some(Rect::from_min_max(pos2(0.0, 10.0), pos2(50.0, 30.0)))
        );
        let top = Grip::Box(Handle::Side(Edge::Top));
        let taller = reshaped(&rectangle(Paint::Fill(Color::WHITE)), top, pos2(99.0, 5.0));
        assert_eq!(
            box_rect(&taller),
            Some(Rect::from_min_max(pos2(10.0, 5.0), pos2(50.0, 30.0)))
        );
    }

    #[test]
    fn a_box_dragged_past_its_other_side_turns_over() {
        let side = Grip::Box(Handle::Side(Edge::Right));
        let flipped = reshaped(&rectangle(Paint::Fill(Color::WHITE)), side, pos2(4.0, 0.0));
        assert_eq!(
            box_rect(&flipped),
            Some(Rect::from_min_max(pos2(4.0, 10.0), pos2(10.0, 30.0)))
        );
    }

    #[test]
    fn body_and_missing_grips_change_nothing() {
        let kind = line(pos2(0.0, 0.0), pos2(10.0, 0.0));
        assert_eq!(reshaped(&kind, Grip::Body, pos2(5.0, 5.0)), kind);
        let corner = Grip::Box(Handle::Corner(Corner::TopLeft));
        assert_eq!(reshaped(&kind, corner, pos2(5.0, 5.0)), kind);
    }

    #[test]
    fn a_line_is_hit_near_its_stroke_only() -> Result<()> {
        let kind = line(pos2(0.0, 0.0), pos2(100.0, 0.0));
        assert!(hits(&kind, pos2(50.0, 2.0), 0.0, &no_text)?);
        assert!(hits(&kind, pos2(50.0, 5.0), 3.0, &no_text)?);
        assert!(!hits(&kind, pos2(50.0, 6.0), 3.0, &no_text)?);
        assert!(!hits(&kind, pos2(106.0, 0.0), 3.0, &no_text)?);
        assert!(hits(&kind, pos2(104.0, 0.0), 3.0, &no_text)?);
        let dot = line(pos2(5.0, 5.0), pos2(5.0, 5.0));
        assert!(hits(&dot, pos2(7.0, 5.0), 0.0, &no_text)?);
        assert!(!hits(&dot, pos2(8.0, 5.0), 0.0, &no_text)?);
        Ok(())
    }

    #[test]
    fn arrow_heads_are_hit_where_they_are_wider_than_the_line() -> Result<()> {
        let mut arrow = line(pos2(0.0, 0.0), pos2(100.0, 0.0));
        if let Kind::Line(line) = &mut arrow {
            line.end = crate::editor::annotation::Head::Triangle(length(20.0));
            line.start = crate::editor::annotation::Head::Disc(length(16.0));
        }
        assert!(hits(&arrow, pos2(92.0, 6.0), 0.0, &no_text)?);
        assert!(hits(&arrow, pos2(2.0, 7.0), 0.0, &no_text)?);
        assert!(!hits(&arrow, pos2(50.0, 6.0), 0.0, &no_text)?);
        assert!(!hits(&arrow, pos2(92.0, 14.0), 0.0, &no_text)?);
        Ok(())
    }

    #[test]
    fn a_filled_and_stroked_rectangle_is_hit_on_its_outer_stroke() -> Result<()> {
        let both = Paint::StrokeAndFill {
            stroke: stroke(10.0),
            fill: Color::WHITE,
        };
        let kind = rectangle(both);
        assert!(hits(&kind, pos2(6.0, 20.0), 0.0, &no_text)?);
        assert!(hits(&kind, pos2(30.0, 20.0), 0.0, &no_text)?);
        assert!(!hits(&kind, pos2(4.0, 20.0), 0.0, &no_text)?);
        Ok(())
    }

    #[test]
    fn an_outlined_rectangle_is_hit_on_its_border_a_filled_one_inside() -> Result<()> {
        let outlined = rectangle(Paint::Stroke(stroke(2.0)));
        assert!(hits(&outlined, pos2(10.0, 20.0), 0.0, &no_text)?);
        assert!(hits(&outlined, pos2(12.0, 20.0), 1.0, &no_text)?);
        assert!(!hits(&outlined, pos2(30.0, 20.0), 3.0, &no_text)?);
        assert!(!hits(&outlined, pos2(5.0, 20.0), 3.0, &no_text)?);
        let filled = rectangle(Paint::Fill(Color::WHITE));
        assert!(hits(&filled, pos2(30.0, 20.0), 0.0, &no_text)?);
        assert!(hits(&filled, pos2(8.0, 20.0), 2.0, &no_text)?);
        assert!(!hits(&filled, pos2(7.0, 20.0), 2.0, &no_text)?);
        Ok(())
    }

    #[test]
    fn an_ellipse_is_hit_by_its_rim_or_its_inside() -> Result<()> {
        let rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 50.0));
        let ellipse = |paint| Kind::Ellipse(crate::editor::annotation::Shape { rect, paint });
        let outlined = ellipse(Paint::Stroke(stroke(2.0)));
        assert!(hits(&outlined, pos2(100.0, 25.0), 0.0, &no_text)?);
        assert!(hits(&outlined, pos2(50.0, 2.0), 1.0, &no_text)?);
        assert!(!hits(&outlined, pos2(50.0, 25.0), 3.0, &no_text)?);
        assert!(!hits(&outlined, pos2(2.0, 2.0), 3.0, &no_text)?);
        let filled = ellipse(Paint::Fill(Color::WHITE));
        assert!(hits(&filled, pos2(50.0, 25.0), 0.0, &no_text)?);
        assert!(hits(&filled, pos2(60.0, 30.0), 0.0, &no_text)?);
        assert!(!hits(&filled, pos2(2.0, 2.0), 3.0, &no_text)?);
        assert!(!hits(&filled, pos2(105.0, 25.0), 3.0, &no_text)?);
        Ok(())
    }

    #[test]
    fn regions_stamps_and_texts_are_hit_inside() -> Result<()> {
        let blur = Kind::Blur {
            rect: Rect::from_min_max(pos2(0.0, 0.0), pos2(10.0, 10.0)),
            radius: length(3.0),
        };
        assert!(hits(&blur, pos2(5.0, 5.0), 0.0, &no_text)?);
        assert!(hits(&blur, pos2(12.0, 5.0), 2.0, &no_text)?);
        assert!(!hits(&blur, pos2(13.0, 5.0), 2.0, &no_text)?);
        let step = step(pos2(50.0, 50.0), 1);
        assert!(hits(&step, pos2(59.0, 50.0), 0.0, &no_text)?);
        assert!(hits(&step, pos2(62.0, 50.0), 2.0, &no_text)?);
        assert!(!hits(&step, pos2(63.0, 50.0), 2.0, &no_text)?);
        let text = Kind::Text(text("a", "Any", 10.0));
        let text_box = |_: &Text| Ok(Rect::from_min_max(pos2(100.0, 100.0), pos2(120.0, 110.0)));
        assert!(hits(&text, pos2(110.0, 105.0), 0.0, &text_box)?);
        assert!(!hits(&text, pos2(5.0, 5.0), 0.0, &text_box)?);
        assert!(handles(&text).is_empty() && handles(&step).is_empty());
        Ok(())
    }

    #[test]
    fn a_press_takes_the_nearest_handle_then_the_body() -> Result<()> {
        let kind = line(pos2(0.0, 0.0), pos2(4.0, 0.0));
        assert_eq!(
            grip_at(&kind, pos2(3.0, 0.0), 3.0, &no_text)?,
            Some(Grip::End)
        );
        assert_eq!(
            grip_at(&kind, pos2(1.0, 0.0), 3.0, &no_text)?,
            Some(Grip::Start)
        );
        let long = line(pos2(0.0, 0.0), pos2(100.0, 0.0));
        assert_eq!(
            grip_at(&long, pos2(50.0, 1.0), 3.0, &no_text)?,
            Some(Grip::Body)
        );
        assert_eq!(grip_at(&long, pos2(50.0, 40.0), 3.0, &no_text)?, None);
        let filled = rectangle(Paint::Fill(Color::WHITE));
        let corner = Grip::Box(Handle::Corner(Corner::TopLeft));
        assert_eq!(
            grip_at(&filled, pos2(11.0, 11.0), 3.0, &no_text)?,
            Some(corner)
        );
        assert_eq!(
            grip_at(&filled, pos2(30.0, 20.0), 3.0, &no_text)?,
            Some(Grip::Body)
        );
        assert_eq!(grip_at(&filled, pos2(90.0, 90.0), 3.0, &no_text)?, None);
        let outline = rectangle(Paint::Stroke(stroke(2.0)));
        assert_eq!(
            grip_at(&outline, pos2(30.0, 11.0), 3.0, &no_text)?,
            Some(Grip::Box(Handle::Side(Edge::Top))),
            "a side is held at its middle"
        );
        assert_eq!(
            grip_at(&outline, pos2(18.0, 11.0), 3.0, &no_text)?,
            Some(Grip::Body),
            "elsewhere on the side the shape moves"
        );
        Ok(())
    }
}
