//! Lines one image pixel wide that stand out on any frozen screen: the guide lines through the
//! pointer, which cross at it across the whole screen, and the frame just outside the selection.
//! Being rows and columns of image pixels, they are one physical pixel wide at any scale.
//!
//! Each pixel of a line is worked out from the frozen pixel under it so that its APCA lightness
//! contrast (`apca-w3`) reaches [`TARGET_LC`], in one of two ways the user picks, a [`Tint`]:
//! * lightness: keep the hue and saturation and move only the HSL lightness, towards white or
//!   black, whichever can stand out more, to the nearest lightness that is enough;
//! * hue: keep the saturation and lightness and turn the hue, in steps both ways, to the nearest
//!   hue that is enough; APCA measures lightness, so greys and many colours reach no hue that is
//!   enough, and those take the hue that stood out most and move its lightness the same way.
//!
//! HSL rather than OKLCH: every HSL colour lies inside sRGB, so no step needs gamut clipping, and
//! the lightness ends are exactly black and white. Raising HSL lightness raises every channel, so
//! the contrast grows steadily on the way and a bisection finds the nearest lightness. Every sRGB
//! colour reaches the target against white or black, so the search always has an end. Along a
//! line the previous pixel's colour is kept while it is still enough, which leaves long runs of
//! one colour; each run is one rectangle of one mesh. The magnifier colours its crosshair, cell by
//! cell, the same way.

use eframe::egui::{Color32, Mesh, Painter, Rect, Shape};

use crate::geometry::{Pixel, PixelRect, Size};
use crate::image::RgbImage;

use super::layout::Mapping;

const BLACK: [u8; 3] = [0, 0, 0];
const WHITE: [u8; 3] = [255, 255, 255];

/// The APCA lightness contrast every guide pixel needs, both when a colour is searched for and
/// when a line keeps the previous pixel's colour. Lc 50 keeps the lines visible while leaving
/// them close to the colours under them; more would turn most lines plain white or black.
pub const TARGET_LC: f64 = 50.0;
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

/// `colour` with its lightness moved towards the end (white or black) that stands out more on
/// `background`, to the nearest point that reaches [`TARGET_LC`] there; that end itself when
/// even it falls short.
fn towards_contrast(colour: [u8; 3], background: [u8; 3]) -> [u8; 3] {
    let end = if strength(WHITE, background) >= strength(BLACK, background) {
        1.0
    } else {
        0.0
    };
    let hsl = Hsl::of(colour);
    // `short` falls short of the target and `enough` reaches it, or stays the end when nothing
    // does; the gap halves each step.
    let (mut short, mut enough) = (hsl.lightness, end);
    for _ in 0..SEARCH_STEPS {
        let middle = (short + enough) / 2.0;
        if strength(hsl.with_lightness(middle), background) >= TARGET_LC {
            enough = middle;
        } else {
            short = middle;
        }
    }
    hsl.with_lightness(enough)
}

/// The colour on `rgb` the lightness way.
fn by_lightness(rgb: [u8; 3]) -> [u8; 3] {
    towards_contrast(rgb, rgb)
}

/// What turning the hue of a colour found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turned {
    /// The first hue that reaches [`TARGET_LC`] on it.
    Enough([u8; 3]),
    /// No hue does; this one stood out most.
    Short([u8; 3]),
}

/// The colour on `rgb` with the hue turned in [`HUE_STEP`] steps, the nearest first and each
/// both ways, up to half the circle; a grey, with no hue to turn, stays itself.
fn turned(rgb: [u8; 3]) -> Turned {
    let hsl = Hsl::of(rgb);
    let turns = (1..)
        .map(|step| step as f32 * HUE_STEP)
        .take_while(|turn| *turn <= 180.0);
    let (mut strongest, mut best) = (rgb, strength(rgb, rgb));
    for colour in
        turns.flat_map(|turn| [hsl.with_hue(hsl.hue + turn), hsl.with_hue(hsl.hue - turn)])
    {
        let contrast = strength(colour, rgb);
        if contrast >= TARGET_LC {
            return Turned::Enough(colour);
        }
        if contrast > best {
            (strongest, best) = (colour, contrast);
        }
    }
    Turned::Short(strongest)
}

/// The colour on `rgb` the hue way: the first turned hue that is enough, else the hue that stood
/// out most, moved in lightness until it is enough.
fn by_hue(rgb: [u8; 3]) -> [u8; 3] {
    match turned(rgb) {
        Turned::Enough(colour) => colour,
        Turned::Short(strongest) => towards_contrast(strongest, rgb),
    }
}

/// The guide colour on `rgb` the `tint` way.
pub fn guide_colour(tint: Tint, rgb: [u8; 3]) -> [u8; 3] {
    match tint {
        Tint::Lightness => by_lightness(rgb),
        Tint::Hue => by_hue(rgb),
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

/// A run of equal colours along a line: where it starts, how many pixels, and the colour.
pub type Run = (u32, u32, [u8; 3]);

/// The runs of equal values in `values`.
pub fn runs(values: impl IntoIterator<Item = [u8; 3]>) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for (index, value) in (0u32..).zip(values) {
        match runs.last_mut() {
            Some((_, length, last)) if *last == value => *length += 1,
            _ => runs.push((index, 1, value)),
        }
    }
    runs
}

/// How many pixels each guide line leaves bare on either side of the pointer pixel.
const GAP: u32 = 1;

/// The guide lines through `at` on an image of `size`, as up to four arms (left, right, up,
/// down): the row and the column of `at`, without `at` and [`GAP`] pixels on each side of it,
/// so the pointer pixel shows its real colour at the centre of the gap the arms point to.
pub fn arms(at: Pixel, size: Size) -> Vec<PixelRect> {
    let reach = GAP + 1;
    let row = |from: u32, to: u32| {
        PixelRect::spanning(Pixel { x: from, y: at.y }, Pixel { x: to, y: at.y })
    };
    let column = |from: u32, to: u32| {
        PixelRect::spanning(Pixel { x: at.x, y: from }, Pixel { x: at.x, y: to })
    };
    let before = |c: u32| c.checked_sub(reach);
    let after = |c: u32, length: u32| Some(c + reach).filter(|&start| start < length);
    [
        before(at.x).map(|end| row(0, end)),
        after(at.x, size.width()).map(|start| row(start, size.width() - 1)),
        before(at.y).map(|end| column(0, end)),
        after(at.y, size.height()).map(|start| column(start, size.height() - 1)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The frame of `rect` on an image of `size`: the pixels just outside it, so it covers none of
/// the selected ones, cut to the image, as up to four lines (top and bottom with the corners,
/// then left and right). Sides that touch the image edge have none.
pub fn ring(rect: PixelRect, size: Size) -> Vec<PixelRect> {
    let span = |a: (u32, u32), b: (u32, u32)| {
        PixelRect::spanning(Pixel { x: a.0, y: a.1 }, Pixel { x: b.0, y: b.1 })
    };
    let outer = |c: u32, length: u32| Some(c + 1).filter(|&next| next < length);
    let (left, right) = (
        rect.left().checked_sub(1),
        outer(rect.right(), size.width()),
    );
    let (top, bottom) = (
        rect.top().checked_sub(1),
        outer(rect.bottom(), size.height()),
    );
    let (from, to) = (left.unwrap_or(rect.left()), right.unwrap_or(rect.right()));
    [
        top.map(|y| span((from, y), (to, y))),
        bottom.map(|y| span((from, y), (to, y))),
        left.map(|x| span((x, rect.top()), (x, rect.bottom()))),
        right.map(|x| span((x, rect.top()), (x, rect.bottom()))),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The pixels of `segment`, a rectangle one pixel high or wide, from its first to its last.
fn along(segment: PixelRect) -> impl Iterator<Item = Pixel> {
    (segment.top()..=segment.bottom())
        .flat_map(move |y| (segment.left()..=segment.right()).map(move |x| Pixel { x, y }))
}

/// What lines were worked out for: the tint and the segments, each a rectangle one pixel high
/// or wide inside the image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub tint: Tint,
    pub segments: Vec<PixelRect>,
}

/// The lines for one [`Key`], worked out once for as long as it holds.
#[derive(Debug)]
pub struct Lines {
    key: Key,
    /// Each run of equal colours as the pixel rectangle it covers, with its colour.
    pieces: Vec<(PixelRect, [u8; 3])>,
}

impl Lines {
    /// The lines `key` asks for over the frozen `image`; a segment that does not fit the image
    /// is left out.
    pub fn new(image: &RgbImage, key: Key) -> Self {
        let mut pieces = Vec::new();
        for &segment in key.segments.iter().filter(|s| s.fits(image.size())) {
            let pixels: Vec<Pixel> = along(segment).collect();
            let under = pixels.iter().filter_map(|&p| image.pixel(p));
            for (start, length, colour) in runs(walk(key.tint, under)) {
                let (first, last) = (start as usize, (start + length - 1) as usize);
                pieces.push((PixelRect::spanning(pixels[first], pixels[last]), colour));
            }
        }
        Self { key, pieces }
    }

    /// What these lines were worked out for.
    pub fn key(&self) -> &Key {
        &self.key
    }

    /// Paints the lines as one mesh.
    pub fn paint(&self, painter: &Painter, mapping: &Mapping) {
        let pieces = self
            .pieces
            .iter()
            .map(|&(rect, colour)| (mapping.rect_of(rect), colour));
        painter.add(mesh_of(pieces));
    }
}

/// One mesh of the rectangles `pieces`, each filled with its colour.
pub fn mesh_of(pieces: impl IntoIterator<Item = (Rect, [u8; 3])>) -> Shape {
    let mut mesh = Mesh::default();
    for (rect, [r, g, b]) in pieces {
        mesh.add_colored_rect(rect, Color32::from_rgb(r, g, b));
    }
    Shape::mesh(mesh)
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
            assert!(strength(line, colour) >= TARGET_LC, "{colour:?}");
            let (from, to) = (Hsl::of(colour), Hsl::of(line));
            let back = (to.lightness - from.lightness) * 0.05;
            let nearer = from.with_lightness(to.lightness - back);
            assert!(
                strength(nearer, colour) < TARGET_LC,
                "{colour:?} went too far"
            );
            assert_ne!(line, WHITE, "{colour:?}");
            assert_ne!(line, BLACK, "{colour:?}");
        }
    }

    #[test]
    fn every_colour_reaches_the_target_either_way() {
        // APCA gives every sRGB colour at least Lc 54 against white or black, so the
        // lightness search always has an end that is enough.
        let steps = (0..=255).step_by(15).map(|c| c as u8);
        for r in steps.clone() {
            for g in steps.clone() {
                for b in steps.clone() {
                    for tint in [Tint::Lightness, Tint::Hue] {
                        let line = guide_colour(tint, [r, g, b]);
                        assert!(
                            strength(line, [r, g, b]) >= TARGET_LC,
                            "{tint:?} {r} {g} {b}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn by_hue_a_colour_turns_the_nearest_whole_steps_that_stand_out() -> anyhow::Result<()> {
        // Yellow darkens towards red and magenta (a turn back), cyan towards blue (forwards):
        // both light hues reach a dark one of the same HSL lightness.
        for (colour, forwards) in [([255, 255, 0], false), ([0, 255, 255], true)] {
            let Turned::Enough(line) = turned(colour) else {
                anyhow::bail!("no hue for {colour:?}");
            };
            assert!(strength(line, colour) >= TARGET_LC);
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
                    assert!(strength(from.with_hue(hue), colour) < TARGET_LC, "{hue}");
                }
            }
            assert_eq!(guide_colour(Tint::Hue, colour), line);
        }
        Ok(())
    }

    #[test]
    fn by_hue_with_no_hue_enough_the_strongest_hue_found_is_lightened_or_darkened() {
        // Brick red: the hue 60 degrees on (a yellow) stands out most, Lc 43, short of 50.
        let brick = [200, 40, 40];
        let Turned::Short(strongest) = turned(brick) else {
            panic!("a hue of {brick:?} is enough");
        };
        let from = Hsl::of(brick);
        assert!(
            hue_distance(Hsl::of(strongest).hue, from.hue + 60.0) < 1.0,
            "{strongest:?}"
        );
        for turn in (1..=12).map(|s| s as f32 * HUE_STEP) {
            for hue in [from.hue + turn, from.hue - turn] {
                let other = strength(from.with_hue(hue), brick);
                assert!(other <= strength(strongest, brick), "{hue}");
            }
        }
        let line = guide_colour(Tint::Hue, brick);
        assert_eq!(line, towards_contrast(strongest, brick));
        assert!(strength(line, brick) >= TARGET_LC);
        let to = Hsl::of(line);
        assert!(hue_distance(to.hue, from.hue + 60.0) < 3.0, "{line:?}");
        assert_ne!(line, guide_colour(Tint::Lightness, brick));
    }

    #[test]
    fn by_hue_a_grey_has_no_hue_and_gets_the_lightness_way() {
        let dark = [30, 30, 30];
        assert_eq!(turned(dark), Turned::Short(dark));
        assert_eq!(guide_colour(Tint::Hue, dark), by_lightness(dark));
    }

    #[test]
    fn a_line_keeps_its_colour_while_it_still_stands_out() {
        for tint in [Tint::Lightness, Tint::Hue] {
            // The colour found reaches just the target, so it still holds over darker pixels.
            let dark = [30, 30, 30];
            let first = guide_colour(tint, dark);
            let walked = walk(tint, [dark, [25, 25, 25], [20, 20, 20], [240, 240, 240]]);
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
    fn equal_neighbours_make_one_run() {
        let (a, b) = ([1, 1, 1], [2, 2, 2]);
        assert_eq!(runs([a, a, b, a, a, a]), [(0, 2, a), (2, 1, b), (3, 3, a)]);
        assert_eq!(runs([]), []);
    }

    #[test]
    fn the_arms_leave_the_pointer_pixel_and_one_pixel_each_side_bare() {
        assert_eq!(
            arms(px(5, 3), size(10, 8)),
            [
                rect((0, 3), (3, 3)),
                rect((7, 3), (9, 3)),
                rect((5, 0), (5, 1)),
                rect((5, 5), (5, 7)),
            ]
        );
        assert_eq!(
            arms(px(0, 0), size(10, 8)),
            [rect((2, 0), (9, 0)), rect((0, 2), (0, 7))]
        );
        assert_eq!(
            arms(px(2, 6), size(10, 8)),
            [
                rect((0, 6), (0, 6)),
                rect((4, 6), (9, 6)),
                rect((2, 0), (2, 4)),
            ]
        );
        assert_eq!(arms(px(1, 1), size(3, 3)), []);
    }

    #[test]
    fn the_ring_lies_just_outside_the_selection_cut_to_the_image() {
        assert_eq!(
            ring(rect((2, 2), (5, 4)), size(10, 8)),
            [
                rect((1, 1), (6, 1)),
                rect((1, 5), (6, 5)),
                rect((1, 2), (1, 4)),
                rect((6, 2), (6, 4)),
            ]
        );
        assert_eq!(
            ring(rect((0, 0), (8, 4)), size(10, 8)),
            [rect((0, 5), (9, 5)), rect((9, 0), (9, 4))]
        );
        assert_eq!(ring(rect((1, 1), (8, 6)), size(10, 8)).len(), 4);
        assert_eq!(ring(PixelRect::covering(size(10, 8)), size(10, 8)), []);
    }

    #[test]
    fn each_segment_is_coloured_against_the_real_pixels_under_it() -> anyhow::Result<()> {
        let (dark, light) = ([20, 20, 20], [230, 230, 230]);
        let rgb = [dark, dark, light, dark, light, light].concat();
        let image = RgbImage::new(size(3, 2), rgb)?;
        let key = Key {
            tint: Tint::Lightness,
            segments: vec![rect((0, 0), (2, 0)), rect((2, 0), (2, 1))],
        };
        let lines = Lines::new(&image, key.clone());
        let (on_dark, on_light) = (by_lightness(dark), by_lightness(light));
        assert_eq!(
            lines.pieces,
            [
                (rect((0, 0), (1, 0)), on_dark),
                (rect((2, 0), (2, 0)), on_light),
                (rect((2, 0), (2, 1)), on_light),
            ]
        );
        assert_eq!(lines.key(), &key);
        Ok(())
    }

    #[test]
    fn the_lines_of_a_4k_screen_of_changing_colours_take_milliseconds() -> anyhow::Result<()> {
        let (width, height) = (3840u32, 2160u32);
        // Every pixel a new colour, dark and light in turn, so no colour can be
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
        for tint in [Tint::Lightness, Tint::Hue] {
            let started = std::time::Instant::now();
            let key = Key {
                tint,
                segments: arms(px(700, 500), size(width, height)),
            };
            let lines = Lines::new(&image, key);
            let took = started.elapsed();
            let count = lines.pieces.len();
            eprintln!("guide lines of 3840x2160, {tint:?}: {took:?}, {count} runs");
            assert!(
                took < std::time::Duration::from_secs(1),
                "{tint:?}: {took:?}"
            );
        }
        Ok(())
    }
}
