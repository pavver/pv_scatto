//! The annotation objects drawn over the image: what each kind is made of.
//!
//! Positions are image pixels as floats, origin at the top-left corner of the image, so shapes
//! sit between pixels and render anti-aliased at the image's own resolution. Rectangles are
//! kept with `min` above and left of `max` (build them with `Rect::from_two_pos`);
//! [`Annotation::is_valid`] checks that and that every position is finite. The document refuses
//! an annotation that fails it, whether made by an edit or read from a file; lengths and opacity
//! check themselves.

use emath::{Pos2, Rect, Vec2};
use serde::{Deserialize, Serialize};

use super::style::{Color, Length, Opacity, Paint, Stroke};

/// One object on the canvas with how opaque it is as a whole.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    pub kind: Kind,
    pub opacity: Opacity,
}

/// What an object is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    /// A straight line; with a head at either end or both it is an arrow.
    Line(Line),
    Rectangle(Shape),
    Ellipse(Shape),
    /// A translucent marker over a rectangle that darkens like ink: white turns its colour, black
    /// stays black.
    Highlighter {
        rect: Rect,
        color: Color,
    },
    /// The pixels under a rectangle blurred, `radius` pixels far.
    Blur {
        rect: Rect,
        radius: Length,
    },
    /// The pixels under a rectangle turned into squares of `block` pixels.
    Pixelate {
        rect: Rect,
        block: Length,
    },
    /// A numbered disc, for steps 1, 2, 3...
    Step(Step),
    Text(Text),
}

/// A straight line from `from` to `to`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub from: Pos2,
    pub to: Pos2,
    pub stroke: Stroke,
    /// The head at `from`.
    pub start: Head,
    /// The head at `to`.
    pub end: Head,
}

/// The end of a line.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Head {
    /// A plain end.
    None,
    /// A filled triangle this long.
    Triangle(Length),
    /// Two strokes in a V this long.
    Open(Length),
    /// A filled disc this wide.
    Disc(Length),
}

/// A rectangle or an ellipse inside `rect`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub rect: Rect,
    pub paint: Paint,
}

/// A disc of `diameter` centred at `center` with `number` written in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub center: Pos2,
    pub number: u32,
    pub diameter: Length,
    pub fill: Color,
    /// The colour of the number.
    pub color: Color,
}

/// Lines of text whose box has its top-left corner at `at`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Text {
    pub at: Pos2,
    /// The text; a line break starts a new line.
    pub content: String,
    pub font: FontSpec,
    pub color: Color,
    pub align: Align,
    /// A box filled behind the text.
    pub background: Option<Color>,
    /// A stroke around each letter.
    pub outline: Option<TextOutline>,
    /// A copy of the text drawn behind it, moved by an offset.
    pub shadow: Option<Shadow>,
}

/// Which font a text asks for. The family is a name from the system font list; when the system
/// has no such family, rendering uses another and says so.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FontSpec {
    pub family: String,
    /// The em size in image pixels.
    pub size: Length,
    pub bold: bool,
    pub italic: bool,
}

/// Where the lines of a text sit against each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextOutline {
    pub color: Color,
    pub width: Length,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shadow {
    pub color: Color,
    pub offset: Vec2,
}

impl Annotation {
    /// An annotation drawn fully opaque.
    pub fn opaque(kind: Kind) -> Self {
        Self {
            kind,
            opacity: Opacity::FULL,
        }
    }

    /// Whether every position is finite and every rectangle has `min` at or above-left of
    /// `max`, as an annotation made by the editor always has.
    pub fn is_valid(&self) -> bool {
        match &self.kind {
            Kind::Line(line) => finite(line.from) && finite(line.to),
            Kind::Rectangle(shape) | Kind::Ellipse(shape) => ordered(shape.rect),
            Kind::Highlighter { rect, .. } | Kind::Blur { rect, .. } => ordered(*rect),
            Kind::Pixelate { rect, .. } => ordered(*rect),
            Kind::Step(step) => finite(step.center),
            Kind::Text(text) => {
                finite(text.at) && text.shadow.is_none_or(|s| finite(s.offset.to_pos2()))
            }
        }
    }
}

fn finite(p: Pos2) -> bool {
    p.x.is_finite() && p.y.is_finite()
}

fn ordered(rect: Rect) -> bool {
    finite(rect.min) && finite(rect.max) && rect.min.x <= rect.max.x && rect.min.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use emath::{pos2, vec2};

    use super::*;
    use crate::editor::fixtures::{line, opaque, step, text};

    const NAN: f32 = f32::NAN;

    fn region(min: Pos2, max: Pos2) -> Annotation {
        opaque(Kind::Highlighter {
            rect: Rect { min, max },
            color: Color::WHITE,
        })
    }

    #[test]
    fn every_position_must_be_finite() {
        assert!(opaque(line(pos2(0.0, 0.0), pos2(1.0, 1.0))).is_valid());
        assert!(!opaque(line(pos2(NAN, 0.0), pos2(1.0, 1.0))).is_valid());
        assert!(!opaque(line(pos2(0.0, 0.0), pos2(1.0, f32::INFINITY))).is_valid());
        assert!(!opaque(step(pos2(0.0, NAN), 1)).is_valid());
        assert!(opaque(step(pos2(0.0, 0.0), 1)).is_valid());
        let mut note = text("a", "Any", 9.0);
        assert!(opaque(Kind::Text(note.clone())).is_valid());
        note.shadow = Some(Shadow {
            color: Color::BLACK,
            offset: vec2(NAN, 1.0),
        });
        assert!(!opaque(Kind::Text(note.clone())).is_valid());
        note.shadow = None;
        note.at = pos2(NAN, 0.0);
        assert!(!opaque(Kind::Text(note)).is_valid());
    }

    #[test]
    fn a_rectangle_must_be_finite_and_ordered() {
        assert!(region(pos2(1.0, 1.0), pos2(1.0, 1.0)).is_valid());
        assert!(region(pos2(1.0, 1.0), pos2(5.0, 3.0)).is_valid());
        assert!(!region(pos2(5.0, 1.0), pos2(1.0, 3.0)).is_valid());
        assert!(!region(pos2(1.0, 3.0), pos2(5.0, 1.0)).is_valid());
        assert!(!region(pos2(NAN, 1.0), pos2(5.0, 3.0)).is_valid());
        assert!(!region(pos2(1.0, 1.0), pos2(5.0, f32::INFINITY)).is_valid());
    }
}
