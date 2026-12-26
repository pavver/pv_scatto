//! Colour notations: HSL as numbers, and a pixel colour written as HEX, RGB or HSL text for the
//! clipboard and the readouts.

/// A colour as HSL: hue in degrees, saturation and lightness from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsl {
    pub hue: f32,
    pub saturation: f32,
    pub lightness: f32,
}

impl Hsl {
    pub fn of([r, g, b]: [u8; 3]) -> Self {
        let [r, g, b] = [r, g, b].map(|c| f32::from(c) / 255.0);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let lightness = (max + min) / 2.0;
        let chroma = max - min;
        if chroma == 0.0 {
            return Self {
                hue: 0.0,
                saturation: 0.0,
                lightness,
            };
        }
        let sector = if max == r {
            (g - b) / chroma
        } else if max == g {
            (b - r) / chroma + 2.0
        } else {
            (r - g) / chroma + 4.0
        };
        Self {
            hue: (sector * 60.0).rem_euclid(360.0),
            saturation: chroma / (1.0 - (2.0 * lightness - 1.0).abs()),
            lightness,
        }
    }

    pub fn rgb(self) -> [u8; 3] {
        let chroma = (1.0 - (2.0 * self.lightness - 1.0).abs()) * self.saturation;
        let sector = self.hue.rem_euclid(360.0) / 60.0;
        let second = chroma * (1.0 - (sector.rem_euclid(2.0) - 1.0).abs());
        let (r, g, b) = match sector as u32 {
            0 => (chroma, second, 0.0),
            1 => (second, chroma, 0.0),
            2 => (0.0, chroma, second),
            3 => (0.0, second, chroma),
            4 => (second, 0.0, chroma),
            _ => (chroma, 0.0, second),
        };
        let base = self.lightness - chroma / 2.0;
        [r, g, b].map(|c| ((c + base).clamp(0.0, 1.0) * 255.0).round() as u8)
    }

    pub fn with_lightness(self, lightness: f32) -> [u8; 3] {
        Self { lightness, ..self }.rgb()
    }

    pub fn with_hue(self, hue: f32) -> [u8; 3] {
        Self { hue, ..self }.rgb()
    }
}

/// A way to write a colour as text, as CSS takes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Notation {
    /// `#0AABFF`
    #[default]
    Hex,
    /// `rgb(10, 171, 255)`
    Rgb,
    /// `hsl(200, 100%, 52%)`, the hue in whole degrees, the rest in whole percent.
    Hsl,
}

impl Notation {
    /// Every notation, in the order Tab steps through them.
    pub const ALL: [Self; 3] = [Self::Hex, Self::Rgb, Self::Hsl];

    /// `rgb` written in this notation.
    pub fn text(self, rgb: [u8; 3]) -> String {
        let [r, g, b] = rgb;
        match self {
            Self::Hex => format!("#{r:02X}{g:02X}{b:02X}"),
            Self::Rgb => format!("rgb({r}, {g}, {b})"),
            Self::Hsl => {
                let hsl = Hsl::of(rgb);
                let percent = |part: f32| (part * 100.0).round();
                // A hue that rounds up to 360 is the same as 0.
                let hue = hsl.hue.round() % 360.0;
                format!(
                    "hsl({hue}, {}%, {}%)",
                    percent(hsl.saturation),
                    percent(hsl.lightness)
                )
            }
        }
    }

    /// The notation after this one.
    pub fn next(self) -> Self {
        match self {
            Self::Hex => Self::Rgb,
            Self::Rgb => Self::Hsl,
            Self::Hsl => Self::Hex,
        }
    }

    /// The short name the user picks it by.
    pub fn name(self) -> &'static str {
        match self {
            Self::Hex => "HEX",
            Self::Rgb => "RGB",
            Self::Hsl => "HSL",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsl_reads_back_every_colour() {
        let steps = (0..=255).step_by(17).map(|c| c as u8);
        for r in steps.clone() {
            for g in steps.clone() {
                for b in steps.clone() {
                    assert_eq!(Hsl::of([r, g, b]).rgb(), [r, g, b]);
                }
            }
        }
        let orange = Hsl::of([255, 128, 0]);
        assert!((orange.hue - 30.0).abs() < 0.5 && orange.saturation == 1.0);
        assert_eq!(orange.with_hue(30.0 + 360.0), orange.with_hue(30.0));
    }

    #[test]
    fn each_notation_writes_the_colour_as_css_takes_it() {
        let sky = [10, 171, 255];
        assert_eq!(Notation::Hex.text(sky), "#0AABFF");
        assert_eq!(Notation::Rgb.text(sky), "rgb(10, 171, 255)");
        assert_eq!(Notation::Hsl.text(sky), "hsl(201, 100%, 52%)");
        assert_eq!(Notation::Hsl.text([128, 128, 128]), "hsl(0, 0%, 50%)");
        assert_eq!(Notation::Hsl.text([255, 0, 1]), "hsl(0, 100%, 50%)");
    }

    #[test]
    fn tab_steps_through_every_notation_and_back() {
        let mut seen = vec![Notation::default()];
        for _ in 0..3 {
            let next = seen.last().copied().unwrap_or_default().next();
            seen.push(next);
        }
        assert_eq!(seen[..3], Notation::ALL);
        assert_eq!(seen[3], Notation::Hex);
        let names: Vec<_> = Notation::ALL.iter().map(|n| n.name()).collect();
        assert_eq!(names, ["HEX", "RGB", "HSL"]);
    }
}
