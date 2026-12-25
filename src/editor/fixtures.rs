//! Annotations and images the editor's unit tests share.

use std::sync::OnceLock;

use emath::{Pos2, Rect, pos2};

use super::annotation::{Align, Annotation, FontSpec, Head, Kind, Line, Shape, Step, Text};
use super::fonts::Fonts;
use super::style::{Color, Dash, Length, Paint, Stroke};
use crate::image::RgbImage;
pub use crate::test_support::counting;
use crate::test_support::size;

/// A length; a test that asks for an invalid one is wrong, so it panics.
pub fn length(pixels: f32) -> Length {
    Length::new(pixels).unwrap_or_else(|| panic!("bad test length {pixels}"))
}

/// A solid black stroke.
pub fn stroke(width: f32) -> Stroke {
    Stroke {
        color: Color::BLACK,
        width: length(width),
        dash: Dash::Solid,
    }
}

/// A plain black line 4 pixels wide.
pub fn line(from: Pos2, to: Pos2) -> Kind {
    Kind::Line(Line {
        from,
        to,
        stroke: stroke(4.0),
        start: Head::None,
        end: Head::None,
    })
}

/// The rectangle from (10, 10) to (50, 30).
pub fn rectangle(paint: Paint) -> Kind {
    Kind::Rectangle(Shape {
        rect: Rect::from_min_max(pos2(10.0, 10.0), pos2(50.0, 30.0)),
        paint,
    })
}

/// A white step disc 20 pixels wide.
pub fn step(center: Pos2, number: u32) -> Kind {
    Kind::Step(Step {
        center,
        number,
        diameter: length(20.0),
        fill: Color::WHITE,
        color: Color::BLACK,
    })
}

/// Black text in `family` at `size` pixels, left aligned, with no extras.
pub fn text(content: &str, family: &str, size: f32) -> Text {
    Text {
        at: pos2(0.0, 0.0),
        content: content.to_owned(),
        font: FontSpec {
            family: family.to_owned(),
            size: length(size),
            bold: false,
            italic: false,
        },
        color: Color::BLACK,
        align: Align::Left,
        background: None,
        outline: None,
        shadow: None,
    }
}

/// The system fonts, loaded once for every test.
pub fn fonts() -> &'static Fonts {
    static FONTS: OnceLock<Fonts> = OnceLock::new();
    FONTS.get_or_init(Fonts::system)
}

/// A family the system has: Noto Sans when installed, else the first one.
pub fn family() -> String {
    let families = fonts().families();
    let noto = families.iter().find(|family| family.name == "Noto Sans");
    noto.or(families.first())
        .map(|family| family.name.clone())
        .unwrap_or_else(|| panic!("the editor tests need at least one system font"))
}

/// A `width` x `height` image of one colour.
pub fn plain(width: u32, height: u32, rgb: [u8; 3]) -> RgbImage {
    let bytes = rgb.repeat(size(width, height).area());
    RgbImage::new(size(width, height), bytes).unwrap_or_else(|e| panic!("bad test image: {e}"))
}

pub fn opaque(kind: Kind) -> Annotation {
    Annotation::opaque(kind)
}
