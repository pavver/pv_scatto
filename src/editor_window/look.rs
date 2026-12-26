//! The look each tool draws with: the objects a drag or a click makes, the look of an existing
//! object, and restyling it.

use std::collections::HashMap;

use emath::{Pos2, Rect};

use super::tool::Tool;
use crate::editor::annotation::{Align, Annotation, FontSpec, Head, Kind, Line, Shape, Step, Text};
use crate::editor::style::{Color, Dash, Length, Opacity, Paint, Stroke};

/// The shortest drag, in image pixels, that draws a line or a box; a shorter one is a click.
pub const MIN_DRAG: f32 = 2.0;

/// The parts of a closed shape that are painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    Outline,
    Filled,
    Both,
}

/// The kind of head at an end of a line; its size follows the stroke width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadKind {
    None,
    Triangle,
    Open,
    Disc,
}

/// Everything a tool draws with. Each tool keeps its own look and uses the parts it needs.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// The stroke, text, marker or step colour.
    pub color: Color,
    /// The fill of a closed shape.
    pub fill: Color,
    pub paint: Fill,
    pub width: Length,
    pub dash: Dash,
    pub opacity: Opacity,
    pub start: HeadKind,
    pub end: HeadKind,
    pub font: FontSpec,
    /// The box behind a text, if any.
    pub background: Option<Color>,
    /// The blur radius, the pixelate block or the step diameter.
    pub strength: Length,
}

/// The red FastStone draws with by default.
const RED: Color = Color::rgb(230, 30, 30);
/// The yellow of a highlighter.
const YELLOW: Color = Color::rgb(255, 235, 0);

impl Look {
    /// The look `tool` starts with.
    pub fn default_for(tool: Tool) -> Self {
        let mut look = Self {
            color: RED,
            fill: YELLOW,
            paint: Fill::Outline,
            width: Length::clamped(3.0),
            dash: Dash::Solid,
            opacity: Opacity::FULL,
            start: HeadKind::None,
            end: HeadKind::None,
            font: FontSpec {
                family: "Noto Sans".to_owned(),
                size: Length::clamped(24.0),
                bold: false,
                italic: false,
            },
            background: None,
            strength: Length::clamped(10.0),
        };
        match tool {
            Tool::Arrow => look.end = HeadKind::Triangle,
            Tool::Highlighter => look.color = YELLOW,
            Tool::Step => look.strength = Length::clamped(28.0),
            Tool::Blur => look.strength = Length::clamped(6.0),
            _ => {}
        }
        look
    }

    fn stroke(&self) -> Stroke {
        Stroke {
            color: self.color,
            width: self.width,
            dash: self.dash,
        }
    }

    fn paint(&self) -> Paint {
        match self.paint {
            Fill::Outline => Paint::Stroke(self.stroke()),
            Fill::Filled => Paint::Fill(self.fill),
            Fill::Both => Paint::StrokeAndFill {
                stroke: self.stroke(),
                fill: self.fill,
            },
        }
    }

    fn head(&self, kind: HeadKind) -> Head {
        let width = self.width.get();
        match kind {
            HeadKind::None => Head::None,
            HeadKind::Triangle => Head::Triangle(Length::clamped(4.0 * width + 6.0)),
            HeadKind::Open => Head::Open(Length::clamped(4.0 * width + 6.0)),
            HeadKind::Disc => Head::Disc(Length::clamped(2.0 * width + 4.0)),
        }
    }

    /// A text at `at` saying `content` in this look.
    pub fn text(&self, at: Pos2, content: &str) -> Text {
        Text {
            at,
            content: content.to_owned(),
            font: self.font.clone(),
            color: self.color,
            align: Align::Left,
            background: self.background,
            outline: None,
            shadow: None,
        }
    }

    /// The object `tool` makes from a drag from `from` to `to` (a click when they meet), with
    /// `number` for a step; none when the tool makes nothing that way or the drag is too short.
    pub fn object(&self, tool: Tool, from: Pos2, to: Pos2, number: u32) -> Option<Annotation> {
        let rect = Rect::from_two_pos(from, to);
        if tool.drags() && tool != Tool::Line && tool != Tool::Arrow {
            if rect.width() < 1.0 || rect.height() < 1.0 {
                return None;
            }
        } else if tool.drags() && from.distance(to) < MIN_DRAG {
            return None;
        }
        let kind = match tool {
            Tool::Line | Tool::Arrow => Kind::Line(Line {
                from,
                to,
                stroke: self.stroke(),
                start: self.head(self.start),
                end: self.head(self.end),
            }),
            Tool::Rectangle => Kind::Rectangle(self.shape(rect)),
            Tool::Ellipse => Kind::Ellipse(self.shape(rect)),
            Tool::Highlighter => Kind::Highlighter {
                rect,
                color: self.color,
            },
            Tool::Blur => Kind::Blur {
                rect,
                radius: self.strength,
            },
            Tool::Pixelate => Kind::Pixelate {
                rect,
                block: self.strength,
            },
            Tool::Step => Kind::Step(self.step(to, number)),
            Tool::Select | Tool::Text | Tool::Crop => return None,
        };
        Some(Annotation {
            kind,
            opacity: self.opacity,
        })
    }

    fn shape(&self, rect: Rect) -> Shape {
        Shape {
            rect,
            paint: self.paint(),
        }
    }

    fn step(&self, center: Pos2, number: u32) -> Step {
        Step {
            center,
            number,
            diameter: self.strength,
            fill: self.color,
            color: legible_on(self.color),
        }
    }

    /// `annotation` in this look: its place, shape and content stay, its style changes.
    pub fn restyle(&self, annotation: &Annotation) -> Annotation {
        let kind = match &annotation.kind {
            Kind::Line(line) => Kind::Line(Line {
                stroke: self.stroke(),
                start: self.head(self.start),
                end: self.head(self.end),
                ..line.clone()
            }),
            Kind::Rectangle(shape) => Kind::Rectangle(self.shape(shape.rect)),
            Kind::Ellipse(shape) => Kind::Ellipse(self.shape(shape.rect)),
            Kind::Highlighter { rect, .. } => Kind::Highlighter {
                rect: *rect,
                color: self.color,
            },
            Kind::Blur { rect, .. } => Kind::Blur {
                rect: *rect,
                radius: self.strength,
            },
            Kind::Pixelate { rect, .. } => Kind::Pixelate {
                rect: *rect,
                block: self.strength,
            },
            Kind::Step(step) => Kind::Step(self.step(step.center, step.number)),
            Kind::Text(text) => Kind::Text(Text {
                font: self.font.clone(),
                color: self.color,
                background: self.background,
                ..text.clone()
            }),
        };
        Annotation {
            kind,
            opacity: self.opacity,
        }
    }

    /// This look with the style of `annotation` read into it; what the object lacks stays.
    pub fn read(&self, annotation: &Annotation) -> Self {
        let mut look = self.clone();
        look.opacity = annotation.opacity;
        match &annotation.kind {
            Kind::Line(line) => {
                look.read_stroke(&line.stroke);
                look.start = head_kind(line.start);
                look.end = head_kind(line.end);
            }
            Kind::Rectangle(shape) | Kind::Ellipse(shape) => look.read_paint(&shape.paint),
            Kind::Highlighter { color, .. } => look.color = *color,
            Kind::Blur { radius, .. } => look.strength = *radius,
            Kind::Pixelate { block, .. } => look.strength = *block,
            Kind::Step(step) => {
                look.color = step.fill;
                look.strength = step.diameter;
            }
            Kind::Text(text) => {
                look.color = text.color;
                look.font = text.font.clone();
                look.background = text.background;
            }
        }
        look
    }

    fn read_stroke(&mut self, stroke: &Stroke) {
        self.color = stroke.color;
        self.width = stroke.width;
        self.dash = stroke.dash;
    }

    fn read_paint(&mut self, paint: &Paint) {
        match paint {
            Paint::Stroke(stroke) => {
                self.read_stroke(stroke);
                self.paint = Fill::Outline;
            }
            Paint::Fill(fill) => {
                self.fill = *fill;
                self.paint = Fill::Filled;
            }
            Paint::StrokeAndFill { stroke, fill } => {
                self.read_stroke(stroke);
                self.fill = *fill;
                self.paint = Fill::Both;
            }
        }
    }
}

fn head_kind(head: Head) -> HeadKind {
    match head {
        Head::None => HeadKind::None,
        Head::Triangle(_) => HeadKind::Triangle,
        Head::Open(_) => HeadKind::Open,
        Head::Disc(_) => HeadKind::Disc,
    }
}

/// Black or white, whichever reads better on `fill`.
fn legible_on(fill: Color) -> Color {
    let luma = 299 * u32::from(fill.r) + 587 * u32::from(fill.g) + 114 * u32::from(fill.b);
    if luma > 150_000 {
        Color::BLACK
    } else {
        Color::WHITE
    }
}

/// The look of every tool: the one it starts with until the user changes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Looks(HashMap<Tool, Look>);

impl Looks {
    /// The look of `tool`.
    pub fn get(&self, tool: Tool) -> Look {
        self.0
            .get(&tool)
            .cloned()
            .unwrap_or_else(|| Look::default_for(tool))
    }

    /// Gives `tool` the look `look`.
    pub fn set(&mut self, tool: Tool, look: Look) {
        self.0.insert(tool, look);
    }
}

#[cfg(test)]
mod tests {
    use emath::pos2;

    use super::*;

    fn kind(tool: Tool, from: Pos2, to: Pos2) -> Option<Kind> {
        Look::default_for(tool)
            .object(tool, from, to, 4)
            .map(|object| object.kind)
    }

    #[test]
    fn a_drag_draws_the_object_of_the_tool() {
        let (a, b) = (pos2(10.0, 20.0), pos2(40.0, 5.0));
        let rect = Rect::from_min_max(pos2(10.0, 5.0), pos2(40.0, 20.0));
        let Some(Kind::Line(arrow)) = kind(Tool::Arrow, a, b) else {
            panic!("no arrow");
        };
        assert_eq!((arrow.from, arrow.to), (a, b));
        assert_eq!(
            (arrow.start, arrow.end),
            (Head::None, Head::Triangle(Length::clamped(18.0)))
        );
        let Some(Kind::Line(line)) = kind(Tool::Line, a, b) else {
            panic!("no line");
        };
        assert_eq!((line.start, line.end), (Head::None, Head::None));
        assert!(matches!(kind(Tool::Rectangle, a, b), Some(Kind::Rectangle(s)) if s.rect == rect));
        assert!(matches!(kind(Tool::Ellipse, a, b), Some(Kind::Ellipse(s)) if s.rect == rect));
        assert!(
            matches!(kind(Tool::Highlighter, a, b), Some(Kind::Highlighter { rect: r, color }) if r == rect && color == YELLOW)
        );
        assert!(
            matches!(kind(Tool::Blur, a, b), Some(Kind::Blur { rect: r, radius }) if r == rect && radius == Length::clamped(6.0))
        );
        assert!(
            matches!(kind(Tool::Pixelate, a, b), Some(Kind::Pixelate { rect: r, .. }) if r == rect)
        );
        assert!(
            matches!(kind(Tool::Step, a, b), Some(Kind::Step(s)) if s.center == b && s.number == 4 && s.diameter == Length::clamped(28.0))
        );
        for tool in [Tool::Select, Tool::Text, Tool::Crop] {
            assert_eq!(kind(tool, a, b), None, "{tool:?}");
        }
    }

    #[test]
    fn heads_grow_with_the_line_width() {
        let mut look = Look::default_for(Tool::Arrow);
        look.width = Length::clamped(5.0);
        let length = |head| look.head(head);
        assert_eq!(
            length(HeadKind::Triangle),
            Head::Triangle(Length::clamped(26.0))
        );
        assert_eq!(length(HeadKind::Open), Head::Open(Length::clamped(26.0)));
        assert_eq!(length(HeadKind::Disc), Head::Disc(Length::clamped(14.0)));
        assert_eq!(length(HeadKind::None), Head::None);
    }

    #[test]
    fn a_click_or_a_flat_drag_draws_nothing_but_a_step() {
        let a = pos2(10.0, 10.0);
        assert_eq!(kind(Tool::Line, a, pos2(11.0, 11.0)), None);
        assert!(kind(Tool::Line, a, pos2(12.0, 10.0)).is_some());
        assert_eq!(kind(Tool::Rectangle, a, pos2(30.0, 10.5)), None);
        assert_eq!(kind(Tool::Blur, a, pos2(10.5, 30.0)), None);
        assert!(kind(Tool::Rectangle, a, pos2(11.0, 11.0)).is_some());
        assert!(kind(Tool::Step, a, a).is_some());
    }

    #[test]
    fn the_fill_choice_makes_the_paint() {
        let mut look = Look::default_for(Tool::Rectangle);
        let rect = |look: &Look| look.object(Tool::Rectangle, pos2(0.0, 0.0), pos2(9.0, 9.0), 1);
        let paint = |look: &Look| match rect(look).map(|o| o.kind) {
            Some(Kind::Rectangle(shape)) => Some(shape.paint),
            _ => None,
        };
        assert_eq!(paint(&look), Some(Paint::Stroke(look.stroke())));
        look.paint = Fill::Filled;
        assert_eq!(paint(&look), Some(Paint::Fill(YELLOW)));
        look.paint = Fill::Both;
        assert_eq!(
            paint(&look),
            Some(Paint::StrokeAndFill {
                stroke: look.stroke(),
                fill: YELLOW
            })
        );
    }

    #[test]
    fn restyle_keeps_the_place_and_read_gives_the_look_back() {
        let tools = [
            Tool::Line,
            Tool::Arrow,
            Tool::Rectangle,
            Tool::Ellipse,
            Tool::Highlighter,
            Tool::Blur,
            Tool::Pixelate,
            Tool::Step,
        ];
        for tool in tools {
            let old = Look::default_for(tool);
            let Some(object) = old.object(tool, pos2(1.0, 2.0), pos2(30.0, 40.0), 2) else {
                panic!("{tool:?} drew nothing");
            };
            let mut new = old.clone();
            new.color = Color::rgb(1, 2, 3);
            new.width = Length::clamped(7.0);
            new.dash = Dash::Dotted;
            new.opacity = Opacity::percent(50).unwrap_or(Opacity::FULL);
            new.strength = Length::clamped(13.0);
            new.paint = Fill::Both;
            new.start = HeadKind::Disc;
            new.end = HeadKind::Open;
            let restyled = new.restyle(&object);
            if let Kind::Line(line) = &restyled.kind {
                assert_eq!(line.start, new.head(HeadKind::Disc), "{tool:?}");
                assert_eq!(line.end, new.head(HeadKind::Open), "{tool:?}");
            }
            assert_eq!(
                Tool::of(&restyled.kind),
                Tool::of(&object.kind).max_arrow(),
                "{tool:?}"
            );
            assert_eq!(
                crate::editor::shape::handles(&restyled.kind),
                crate::editor::shape::handles(&object.kind),
                "{tool:?} keeps its place"
            );
            let read = old.read(&restyled);
            assert_eq!(new.restyle(&object), read.restyle(&object), "{tool:?}");
            assert_eq!(read.opacity, new.opacity);
        }
    }

    impl Tool {
        /// A line given a head becomes an arrow; other tools stay.
        fn max_arrow(self) -> Self {
            if self == Self::Line {
                Self::Arrow
            } else {
                self
            }
        }
    }

    #[test]
    fn a_text_takes_the_font_colour_and_background_of_the_look() {
        let mut look = Look::default_for(Tool::Text);
        look.font.bold = true;
        look.background = Some(Color::WHITE);
        let text = look.text(pos2(3.0, 4.0), "Hi");
        assert_eq!((text.at, text.content.as_str()), (pos2(3.0, 4.0), "Hi"));
        assert!(text.font.bold);
        assert_eq!(text.background, Some(Color::WHITE));
        let mut other = Look::default_for(Tool::Text);
        other.color = Color::BLACK;
        let restyled = other.restyle(&Annotation::opaque(Kind::Text(text.clone())));
        let Kind::Text(restyled) = &restyled.kind else {
            panic!("not a text");
        };
        assert_eq!(
            (restyled.color, restyled.content.as_str()),
            (Color::BLACK, "Hi")
        );
        assert!(!restyled.font.bold);
        assert_eq!(restyled.background, None, "the box goes with the new look");
        let read = Look::default_for(Tool::Text).read(&Annotation::opaque(Kind::Text(text)));
        assert!(read.font.bold);
        assert_eq!(read.background, Some(Color::WHITE));
    }

    #[test]
    fn a_step_number_is_written_in_black_or_white_to_be_read() {
        assert_eq!(legible_on(Color::rgb(255, 235, 0)), Color::BLACK);
        assert_eq!(legible_on(RED), Color::WHITE);
        assert_eq!(legible_on(Color::BLACK), Color::WHITE);
        assert_eq!(
            legible_on(Color::rgb(0, 230, 255)),
            Color::BLACK,
            "blue counts"
        );
        assert_eq!(
            legible_on(Color::rgb(0, 240, 80)),
            Color::WHITE,
            "the middle is white"
        );
    }

    #[test]
    fn each_tool_keeps_its_own_look() {
        let mut looks = Looks::default();
        assert_eq!(looks.get(Tool::Highlighter).color, YELLOW);
        assert_eq!(looks.get(Tool::Arrow).end, HeadKind::Triangle);
        let mut thick = looks.get(Tool::Line);
        thick.width = Length::clamped(9.0);
        looks.set(Tool::Line, thick.clone());
        assert_eq!(looks.get(Tool::Line), thick);
        assert_eq!(looks.get(Tool::Arrow).width, Length::clamped(3.0));
    }
}
