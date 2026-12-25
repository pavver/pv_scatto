//! The guide lines through the pointer: the row and the column of image pixels under it, across
//! the whole frozen screen, so each is one physical pixel wide at any scale.
//!
//! Each pixel of a line is worked out from the colour shown under it (the frozen pixel, dimmed
//! by the scrim outside the selection) so that its APCA lightness contrast (`apca-w3`) reaches
//! [`TARGET_LC`], in one of two ways the user picks, a [`Tint`]:
//! * lightness: keep the hue and saturation and move only the HSL lightness, towards white or
//!   black, whichever can stand out more, to the nearest lightness that is enough;
//! * hue: keep the saturation and lightness and turn the hue, in steps, to the nearest hue that
//!   is enough; APCA measures lightness, so greys and many colours reach no hue that is enough,
//!   and those fall back to the lightness way.
//!
//! HSL rather than OKLCH: every HSL colour lies inside sRGB, so no step needs gamut clipping, and
//! the lightness ends are exactly black and white. Raising HSL lightness raises every channel, so
//! the contrast grows steadily on the way and a bisection finds the nearest lightness. Along a
//! line the previous pixel's colour is kept while it is still enough, which leaves long runs of
//! one colour; each run is one rectangle of one mesh.

use eframe::egui::{Color32, Mesh, Painter, Shape};

use crate::geometry::{Pixel, PixelRect};
use crate::image::RgbImage;

use super::layout::Mapping;

const BLACK: [u8; 3] = [0, 0, 0];
const WHITE: [u8; 3] = [255, 255, 255];

/// The APCA lightness contrast every guide pixel needs. APCA asks Lc 60 for fluent text and
/// fine detail; a line one pixel wide is such a detail, and more would turn most lines plain
/// white or black. Light mid-greys (about 155 to 172) cannot reach it at all and get white or
/// black, the most there is.
pub const TARGET_LC: f64 = 60.0;
/// The contrast a new colour is searched for: above [`TARGET_LC`], so it still holds on the
/// next, slightly different pixels and a line keeps one colour over long runs.
const AIM_LC: f64 = TARGET_LC + 10.0;
/// Halvings of the lightness range in the search: a precision of 1/1024.
const SEARCH_STEPS: u32 = 10;
/// The step of the hue search, in degrees.
const HUE_STEP: f32 = 15.0;

/// How a guide pixel gets its colour from the colour under it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tint {
    /// The same hue, lighter or darker.
    #[default]
    Lightness,
    /// Another hue, as light as before; lighter or darker when no hue is enough.
    Hue,
}

impl Tint {
    /// The other way.
    pub fn toggled(self) -> Self {
        match self {
            Self::Lightness => Self::Hue,
            Self::Hue => Self::Lightness,
        }
    }
}

/// How strongly `line` stands out on `background`: the APCA lightness contrast, either polarity.
fn strength(line: [u8; 3], background: [u8; 3]) -> f64 {
    apca_w3::lightness_contrast_srgb_u8(line, background).abs()
}

/// A colour as HSL: hue in degrees, saturation and lightness from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hsl {
    hue: f32,
    saturation: f32,
    lightness: f32,
}

impl Hsl {
    fn of([r, g, b]: [u8; 3]) -> Self {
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

    fn rgb(self) -> [u8; 3] {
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

    fn with_lightness(self, lightness: f32) -> [u8; 3] {
        Self { lightness, ..self }.rgb()
    }

    fn with_hue(self, hue: f32) -> [u8; 3] {
        Self { hue, ..self }.rgb()
    }
}

/// The colour on `rgb` with its lightness moved towards the end (white or black) that stands
/// out more, to the nearest point that reaches [`AIM_LC`]; that end itself when even it falls
/// short.
fn by_lightness(rgb: [u8; 3]) -> [u8; 3] {
    let (to_white, to_black) = (strength(WHITE, rgb), strength(BLACK, rgb));
    let (end, reachable) = if to_white >= to_black {
        (1.0, to_white)
    } else {
        (0.0, to_black)
    };
    let hsl = Hsl::of(rgb);
    if reachable < AIM_LC {
        return hsl.with_lightness(end);
    }
    // `short` falls short of the target and `enough` reaches it; the gap halves each step.
    let (mut short, mut enough) = (hsl.lightness, end);
    for _ in 0..SEARCH_STEPS {
        let middle = (short + enough) / 2.0;
        if strength(hsl.with_lightness(middle), rgb) >= AIM_LC {
            enough = middle;
        } else {
            short = middle;
        }
    }
    hsl.with_lightness(enough)
}

/// The colour on `rgb` with the hue turned least, either way, to reach [`AIM_LC`]; none when no
/// hue does.
fn by_hue(rgb: [u8; 3]) -> Option<[u8; 3]> {
    let hsl = Hsl::of(rgb);
    let turns = (1..)
        .map(|step| step as f32 * HUE_STEP)
        .take_while(|turn| *turn <= 180.0);
    turns
        .flat_map(|turn| [hsl.hue + turn, hsl.hue - turn])
        .map(|hue| hsl.with_hue(hue))
        .find(|&colour| strength(colour, rgb) >= AIM_LC)
}

/// The guide colour on `rgb` the `tint` way.
pub fn guide_colour(tint: Tint, rgb: [u8; 3]) -> [u8; 3] {
    match tint {
        Tint::Lightness => by_lightness(rgb),
        Tint::Hue => by_hue(rgb).unwrap_or_else(|| by_lightness(rgb)),
    }
}

/// The guide colours along a line over the shown colours `under`: the previous pixel's colour is
/// kept while it still reaches [`TARGET_LC`], and only otherwise worked out again.
pub fn walk(tint: Tint, under: impl IntoIterator<Item = [u8; 3]>) -> Vec<[u8; 3]> {
    let mut previous: Option<[u8; 3]> = None;
    under
        .into_iter()
        .map(|background| {
            let colour = match previous {
                Some(kept) if strength(kept, background) >= TARGET_LC => kept,
                _ => guide_colour(tint, background),
            };
            previous = Some(colour);
            colour
        })
        .collect()
}

/// `rgb` as shown under `scrim`, a premultiplied colour laid over it.
fn under(rgb: [u8; 3], scrim: Color32) -> [u8; 3] {
    let keep = 255 - u16::from(scrim.a());
    let over = [scrim.r(), scrim.g(), scrim.b()];
    let mut shown = [0; 3];
    for ((out, &pixel), &top) in shown.iter_mut().zip(&rgb).zip(&over) {
        let blended = u16::from(top) + (u16::from(pixel) * keep + 127) / 255;
        // A premultiplied colour never exceeds its alpha, so this stays within a byte.
        *out = blended.min(255) as u8;
    }
    shown
}

/// A run of equal colours along a line: where it starts, how many pixels, and the colour.
type Run = (u32, u32, [u8; 3]);

/// The runs of equal values in `values`.
fn runs(values: impl IntoIterator<Item = [u8; 3]>) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for (index, value) in (0u32..).zip(values) {
        match runs.last_mut() {
            Some((_, length, last)) if *last == value => *length += 1,
            _ => runs.push((index, 1, value)),
        }
    }
    runs
}

/// What the guide lines are drawn over.
pub struct Backdrop<'a> {
    pub image: &'a RgbImage,
    /// The selection, shown undimmed.
    pub hole: Option<PixelRect>,
    /// The colour that dims the rest.
    pub scrim: Color32,
}

impl Backdrop<'_> {
    /// The runs of guide colours over `pixels`, the `tint` way.
    fn line(&self, tint: Tint, pixels: impl Iterator<Item = Pixel>) -> Vec<Run> {
        let shown = pixels.filter_map(|p| {
            let rgb = self.image.pixel(p)?;
            let lit = self.hole.is_some_and(|hole| hole.contains(p));
            Some(if lit { rgb } else { under(rgb, self.scrim) })
        });
        runs(walk(tint, shown))
    }
}

/// What the lines were worked out for: the pixel they cross at, the selection and the tint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub at: Pixel,
    pub hole: Option<PixelRect>,
    pub tint: Tint,
}

/// The guide lines for one [`Key`], worked out once for as long as it holds.
#[derive(Debug)]
pub struct Lines {
    key: Key,
    row: Vec<Run>,
    column: Vec<Run>,
}

impl Lines {
    /// The lines `key` asks for over `backdrop`, whose selection must be `key.hole`.
    pub fn new(backdrop: &Backdrop, key: Key) -> Self {
        let size = backdrop.image.size();
        let Key { at, tint, .. } = key;
        Self {
            key,
            row: backdrop.line(tint, (0..size.width()).map(|x| Pixel { x, y: at.y })),
            column: backdrop.line(tint, (0..size.height()).map(|y| Pixel { x: at.x, y })),
        }
    }

    /// What these lines were worked out for.
    pub fn key(&self) -> Key {
        self.key
    }

    /// Each run of both lines as the pixel rectangle it covers, with its colour.
    fn pieces(&self) -> impl Iterator<Item = (PixelRect, [u8; 3])> + '_ {
        let Pixel { x, y } = self.key.at;
        let across = self.row.iter().map(move |&(start, length, colour)| {
            let last = start + length - 1;
            let rect = PixelRect::spanning(Pixel { x: start, y }, Pixel { x: last, y });
            (rect, colour)
        });
        let down = self.column.iter().map(move |&(start, length, colour)| {
            let last = start + length - 1;
            let rect = PixelRect::spanning(Pixel { x, y: start }, Pixel { x, y: last });
            (rect, colour)
        });
        across.chain(down)
    }

    /// Paints both lines as one mesh.
    pub fn paint(&self, painter: &Painter, mapping: &Mapping) {
        let mut mesh = Mesh::default();
        for (rect, [r, g, b]) in self.pieces() {
            mesh.add_colored_rect(mapping.rect_of(rect), Color32::from_rgb(r, g, b));
        }
        painter.add(Shape::mesh(mesh));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{px, rect, size};

    fn hue_distance(a: f32, b: f32) -> f32 {
        let d = (a - b).rem_euclid(360.0);
        d.min(360.0 - d)
    }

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
    fn by_lightness_a_dark_colour_lightens_and_a_light_one_darkens_keeping_its_hue() {
        let navy = [20, 30, 110];
        let line = guide_colour(Tint::Lightness, navy);
        assert!(
            Hsl::of(line).lightness > Hsl::of(navy).lightness,
            "{line:?}"
        );
        let sand = [230, 210, 160];
        let line = guide_colour(Tint::Lightness, sand);
        assert!(
            Hsl::of(line).lightness < Hsl::of(sand).lightness,
            "{line:?}"
        );
        for colour in [navy, sand] {
            let kept = Hsl::of(guide_colour(Tint::Lightness, colour)).hue;
            let hue = Hsl::of(colour).hue;
            assert!(hue_distance(hue, kept) < 3.0, "{colour:?}: {hue} -> {kept}");
        }
    }

    #[test]
    fn by_lightness_the_colour_moves_only_as_far_as_the_target_needs() {
        for colour in [
            [20, 30, 110],
            [230, 210, 160],
            [10, 10, 10],
            [250, 250, 250],
        ] {
            let line = by_lightness(colour);
            assert!(strength(line, colour) >= AIM_LC, "{colour:?}");
            let (from, to) = (Hsl::of(colour), Hsl::of(line));
            let back = (to.lightness - from.lightness) * 0.05;
            let nearer = from.with_lightness(to.lightness - back);
            assert!(strength(nearer, colour) < AIM_LC, "{colour:?} went too far");
            assert_ne!(line, WHITE, "{colour:?}");
            assert_ne!(line, BLACK, "{colour:?}");
        }
    }

    #[test]
    fn a_mid_tone_out_of_reach_gets_the_end_that_stands_out_more() {
        let grey = [163, 163, 163];
        assert!(strength(WHITE, grey).max(strength(BLACK, grey)) < TARGET_LC);
        for tint in [Tint::Lightness, Tint::Hue] {
            let line = guide_colour(tint, grey);
            assert!([WHITE, BLACK].contains(&line), "{tint:?}");
            let other = if line == WHITE { BLACK } else { WHITE };
            assert!(strength(line, grey) >= strength(other, grey));
        }
    }

    #[test]
    fn by_hue_a_colour_turns_the_nearest_whole_steps_that_stand_out() -> anyhow::Result<()> {
        // Yellow darkens towards red and magenta (a turn back), cyan towards blue (forwards):
        // both light hues reach a dark one of the same HSL lightness.
        for (colour, forwards) in [([255, 255, 0], false), ([0, 255, 255], true)] {
            let line = by_hue(colour).ok_or_else(|| anyhow::anyhow!("no hue for {colour:?}"))?;
            assert!(strength(line, colour) >= AIM_LC);
            let (from, to) = (Hsl::of(colour), Hsl::of(line));
            assert!((from.lightness - to.lightness).abs() < 0.01);
            assert!((from.saturation - to.saturation).abs() < 0.01);
            let turned = hue_distance(from.hue, to.hue);
            let steps = (turned / HUE_STEP).round();
            // The found hue comes back from rounded channels, a hair off its step.
            assert!(
                (turned - steps * HUE_STEP).abs() < 1.0,
                "{colour:?}: {turned}"
            );
            let ahead = hue_distance(from.hue + steps * HUE_STEP, to.hue) < 1.0;
            assert_eq!(ahead, forwards, "{colour:?}");
            for nearer in (1..steps as u32).map(|s| s as f32 * HUE_STEP) {
                for hue in [from.hue + nearer, from.hue - nearer] {
                    assert!(strength(from.with_hue(hue), colour) < AIM_LC, "{hue}");
                }
            }
            assert_eq!(guide_colour(Tint::Hue, colour), line);
        }
        Ok(())
    }

    #[test]
    fn by_hue_a_grey_has_no_hue_and_falls_back_to_lightness() {
        let dark = [30, 30, 30];
        assert_eq!(by_hue(dark), None);
        assert_eq!(guide_colour(Tint::Hue, dark), by_lightness(dark));
    }

    #[test]
    fn a_line_keeps_its_colour_while_it_still_stands_out() {
        for tint in [Tint::Lightness, Tint::Hue] {
            let dark = [20, 20, 20];
            let first = guide_colour(tint, dark);
            let walked = walk(tint, [dark, [25, 25, 25], [30, 30, 30], [240, 240, 240]]);
            assert_eq!(walked[..3], [first; 3], "{tint:?}");
            assert_eq!(walked[3], guide_colour(tint, [240, 240, 240]));
            assert_ne!(walked[3], first);
            assert_ne!(
                guide_colour(tint, [25, 25, 25]),
                first,
                "kept, not worked out again"
            );
        }
    }

    #[test]
    fn the_tint_toggles_between_the_two_ways() {
        assert_eq!(Tint::default(), Tint::Lightness);
        assert_eq!(Tint::Lightness.toggled(), Tint::Hue);
        assert_eq!(Tint::Hue.toggled(), Tint::Lightness);
    }

    #[test]
    fn a_scrim_darkens_what_is_under_it() {
        let half_black = Color32::from_black_alpha(128);
        assert_eq!(under(WHITE, half_black), [127, 127, 127]);
        assert_eq!(under([200, 100, 0], Color32::TRANSPARENT), [200, 100, 0]);
        let opaque = Color32::from_rgba_premultiplied(10, 20, 30, 255);
        assert_eq!(under(BLACK, opaque), [10, 20, 30]);
    }

    #[test]
    fn equal_neighbours_make_one_run() {
        let (a, b) = ([1, 1, 1], [2, 2, 2]);
        assert_eq!(runs([a, a, b, a, a, a]), [(0, 2, a), (2, 1, b), (3, 3, a)]);
        assert_eq!(runs([]), []);
    }

    #[test]
    fn the_selection_is_seen_undimmed_and_the_rest_through_the_scrim() -> anyhow::Result<()> {
        let image = RgbImage::new(size(4, 1), vec![200; 12])?;
        let backdrop = Backdrop {
            image: &image,
            hole: Some(rect((1, 0), (2, 0))),
            scrim: Color32::from_black_alpha(200),
        };
        let key = Key {
            at: px(1, 0),
            hole: backdrop.hole,
            tint: Tint::Lightness,
        };
        let lines = Lines::new(&backdrop, key);
        let dimmed = by_lightness(under([200; 3], backdrop.scrim));
        let lit = by_lightness([200; 3]);
        assert_eq!(lines.row, [(0, 1, dimmed), (1, 2, lit), (3, 1, dimmed)]);
        assert_eq!(lines.column, [(0, 1, lit)]);
        assert_eq!(lines.key(), key);
        let pieces: Vec<_> = lines.pieces().collect();
        assert_eq!(
            pieces,
            [
                (rect((0, 0), (0, 0)), dimmed),
                (rect((1, 0), (2, 0)), lit),
                (rect((3, 0), (3, 0)), dimmed),
                (rect((1, 0), (1, 0)), lit),
            ]
        );
        Ok(())
    }

    #[test]
    fn the_lines_of_a_4k_screen_of_changing_colours_take_milliseconds() -> anyhow::Result<()> {
        let (width, height) = (3840u32, 2160u32);
        // Every pixel a new colour, dark and light in turn and undimmed, so no colour can be
        // kept and each one is searched: the slow case.
        let rgb = (0..u64::from(width * height))
            .flat_map(|i| {
                let light = if i % 2 == 0 { 0 } else { 150 };
                [
                    light + (i % 97) as u8,
                    light + (i % 89) as u8,
                    light + (i % 83) as u8,
                ]
            })
            .collect();
        let image = RgbImage::new(size(width, height), rgb)?;
        let all = Some(PixelRect::covering(size(width, height)));
        let backdrop = Backdrop {
            image: &image,
            hole: all,
            scrim: Color32::from_black_alpha(120),
        };
        for tint in [Tint::Lightness, Tint::Hue] {
            let started = std::time::Instant::now();
            let key = Key {
                at: px(700, 500),
                hole: all,
                tint,
            };
            let lines = Lines::new(&backdrop, key);
            let took = started.elapsed();
            let count = lines.row.len() + lines.column.len();
            eprintln!("guide lines of 3840x2160, {tint:?}: {took:?}, {count} runs");
            assert!(
                took < std::time::Duration::from_secs(1),
                "{tint:?}: {took:?}"
            );
        }
        Ok(())
    }
}
