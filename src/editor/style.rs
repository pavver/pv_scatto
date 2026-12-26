//! The look of annotations: colours with alpha, strokes with width and dashes, fills and opacity.
//!
//! The types refuse values that cannot be drawn: a stroke is never zero or negative wide, a shape
//! is never neither stroked nor filled, and an object is never fully transparent as a whole. A
//! colour may still be fully transparent. Values read from a project file go through the same
//! checks, so a loaded document holds no value a new one could not.

use serde::{Deserialize, Serialize};

/// A colour in sRGB with straight (not premultiplied) alpha; alpha 255 is opaque.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    pub const WHITE: Self = Self::rgb(255, 255, 255);

    /// An opaque colour.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
}

/// A finite length above zero in image pixels: a stroke width, a font size, an arrow head.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "f32", into = "f32")]
pub struct Length(f32);

impl Length {
    /// The length, or `None` when `pixels` is zero, negative or not finite.
    pub fn new(pixels: f32) -> Option<Self> {
        (pixels.is_finite() && pixels > 0.0).then_some(Self(pixels))
    }

    /// `pixels` within [`Self::MIN`]`..=`[`Self::MAX`]; the minimum when it is not a number. It is
    /// always a length, as a user's number input needs.
    pub fn clamped(pixels: f32) -> Self {
        if pixels.is_nan() {
            return Self::MIN;
        }
        Self(pixels.clamp(Self::MIN.0, Self::MAX.0))
    }

    /// The smallest length a user can set: a tenth of a pixel.
    pub const MIN: Self = Self(0.1);
    /// The largest length a user can set.
    pub const MAX: Self = Self(10_000.0);

    pub fn get(self) -> f32 {
        self.0
    }
}

impl TryFrom<f32> for Length {
    type Error = String;

    fn try_from(pixels: f32) -> Result<Self, String> {
        Self::new(pixels).ok_or_else(|| format!("a length must be above zero, got {pixels}"))
    }
}

impl From<Length> for f32 {
    fn from(length: Length) -> f32 {
        length.0
    }
}

/// The dash pattern of a stroke.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dash {
    #[default]
    Solid,
    Dashed,
    Dotted,
    DashDot,
}

impl Dash {
    /// The lengths of the dashes and the gaps between them, as multiples of the stroke width;
    /// empty for a solid stroke.
    pub fn pattern(self) -> &'static [f32] {
        match self {
            Self::Solid => &[],
            Self::Dashed => &[3.0, 2.0],
            Self::Dotted => &[1.0, 1.0],
            Self::DashDot => &[3.0, 1.5, 1.0, 1.5],
        }
    }
}

/// How an outline is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub color: Color,
    pub width: Length,
    pub dash: Dash,
}

/// How a closed shape is drawn: outlined, filled, or both; never neither.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Paint {
    Stroke(Stroke),
    Fill(Color),
    StrokeAndFill { stroke: Stroke, fill: Color },
}

impl Paint {
    pub fn stroke(&self) -> Option<&Stroke> {
        match self {
            Self::Stroke(stroke) | Self::StrokeAndFill { stroke, .. } => Some(stroke),
            Self::Fill(_) => None,
        }
    }

    pub fn fill(&self) -> Option<Color> {
        match self {
            Self::Fill(fill) | Self::StrokeAndFill { fill, .. } => Some(*fill),
            Self::Stroke(_) => None,
        }
    }
}

/// How opaque a whole object is, in percent from 1 to 100; zero is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Opacity(u8);

impl Opacity {
    pub const FULL: Self = Self(100);

    /// The opacity, or `None` outside 1..=100.
    pub const fn percent(percent: u8) -> Option<Self> {
        if percent >= 1 && percent <= 100 {
            Some(Self(percent))
        } else {
            None
        }
    }

    /// The opacity as a fraction in `0.01..=1.0`.
    pub fn fraction(self) -> f32 {
        f32::from(self.0) / 100.0
    }

    pub fn is_full(self) -> bool {
        self == Self::FULL
    }
}

impl TryFrom<u8> for Opacity {
    type Error = String;

    fn try_from(percent: u8) -> Result<Self, String> {
        Self::percent(percent).ok_or_else(|| format!("opacity must be 1 to 100 %, got {percent}"))
    }
}

impl From<Opacity> for u8 {
    fn from(opacity: Opacity) -> u8 {
        opacity.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_is_finite_and_above_zero() {
        assert_eq!(Length::new(2.5).map(Length::get), Some(2.5));
        assert_eq!(Length::new(0.0), None);
        assert_eq!(Length::new(-1.0), None);
        assert_eq!(Length::new(f32::NAN), None);
        assert_eq!(Length::new(f32::INFINITY), None);
    }

    #[test]
    fn a_clamped_length_stays_within_its_bounds() {
        let (min, max) = (Length::MIN, Length::MAX);
        assert_eq!(Length::clamped(3.5).get(), 3.5);
        assert_eq!(Length::clamped(0.0), min);
        assert_eq!(Length::clamped(-4.0), min);
        assert_eq!(Length::clamped(f32::NAN), min);
        assert_eq!(Length::clamped(f32::INFINITY), max);
        assert_eq!(Length::clamped(1e9), max);
        assert_eq!(Length::clamped(10_000.0), max);
    }

    #[test]
    fn a_length_from_a_file_is_checked() {
        assert_eq!(serde_json::from_str::<Length>("3.0").ok(), Length::new(3.0));
        let error = serde_json::from_str::<Length>("0.0").err();
        assert!(error.is_some_and(|e| e.to_string().contains("above zero")));
        assert_eq!(
            Length::new(4.0).map(|l| serde_json::to_string(&l).ok()),
            Some(Some("4.0".to_owned()))
        );
    }

    #[test]
    fn opacity_is_one_to_a_hundred_percent() {
        assert_eq!(Opacity::percent(0), None);
        assert_eq!(Opacity::percent(101), None);
        assert_eq!(Opacity::percent(50).map(Opacity::fraction), Some(0.5));
        assert_eq!(Opacity::percent(1).map(Opacity::fraction), Some(0.01));
        assert!(Opacity::FULL.is_full());
        assert!(Opacity::percent(99).is_some_and(|o| !o.is_full()));
        assert!(serde_json::from_str::<Opacity>("0").is_err());
        assert_eq!(
            serde_json::from_str::<Opacity>("100").ok(),
            Some(Opacity::FULL)
        );
        assert_eq!(
            serde_json::to_string(&Opacity::FULL).ok().as_deref(),
            Some("100")
        );
    }

    #[test]
    fn a_paint_gives_its_stroke_and_fill() -> anyhow::Result<()> {
        let width = Length::new(2.0).ok_or_else(|| anyhow::anyhow!("width"))?;
        let stroke = Stroke {
            color: Color::BLACK,
            width,
            dash: Dash::Solid,
        };
        assert_eq!(Paint::Stroke(stroke).stroke(), Some(&stroke));
        assert_eq!(Paint::Stroke(stroke).fill(), None);
        assert_eq!(Paint::Fill(Color::WHITE).fill(), Some(Color::WHITE));
        assert_eq!(Paint::Fill(Color::WHITE).stroke(), None);
        let both = Paint::StrokeAndFill {
            stroke,
            fill: Color::WHITE,
        };
        assert_eq!(
            (both.stroke(), both.fill()),
            (Some(&stroke), Some(Color::WHITE))
        );
        Ok(())
    }

    #[test]
    fn dash_patterns_alternate_on_and_off() {
        assert!(Dash::Solid.pattern().is_empty());
        for dash in [Dash::Dashed, Dash::Dotted, Dash::DashDot] {
            let pattern = dash.pattern();
            assert_eq!(pattern.len() % 2, 0, "{dash:?}");
            assert!(pattern.iter().all(|&part| part > 0.0), "{dash:?}");
        }
        assert_ne!(Dash::Dashed.pattern(), Dash::Dotted.pattern());
    }
}
