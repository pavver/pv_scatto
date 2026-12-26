//! Frames reduced to row signatures, and the search for where the rows of one frame sit in
//! another: the measuring part of the stitcher.
//!
//! Each row is cut into [`SEGMENTS`] column segments, each kept as a hash and whether it is one
//! colour, so two rows can match even when a small part of them differs (a caret, a floating
//! button), and a fixed patch shows up as segments that stay put while the content moves.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::{Range, RangeInclusive};

use crate::image::RgbImage;

/// The most column segments of a row.
pub const SEGMENTS: usize = 16;
/// The narrowest column segment, in pixels: a narrower one would be one colour too often.
const MIN_SEGMENT: usize = 8;

/// The share of the colourful segments of two rows that must be equal for the rows to match.
const SEGMENT_MATCH: f64 = 0.75;
/// The share of the telling rows that must match for an offset to count.
const OFFSET_MATCH: f64 = 0.8;
/// The share of the telling rows that must match at offset 0 for a frame to count as still.
const STILL_MATCH: f64 = 0.9;
/// The fewest telling rows an offset is judged on.
const MIN_EVIDENCE: usize = 4;

/// One row of a frame: a hash per column segment, and which segments are one colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Row {
    segments: [u64; SEGMENTS],
    /// Bit `k` is set when segment `k` is one colour.
    plain: u16,
}

impl Row {
    /// The signature of one row of RGB bytes: up to [`SEGMENTS`] segments, each at least
    /// [`MIN_SEGMENT`] pixels wide; the segments a narrow row does without count as one colour.
    fn of(rgb: &[u8]) -> Self {
        let pixels = rgb.len() / 3;
        let used = (pixels / MIN_SEGMENT).clamp(1, SEGMENTS);
        let mut segments = [0; SEGMENTS];
        let mut plain = u16::MAX;
        for (k, segment) in segments.iter_mut().enumerate().take(used) {
            let bytes = &rgb[3 * (k * pixels / used)..3 * ((k + 1) * pixels / used)];
            let mut hasher = DefaultHasher::new();
            bytes.hash(&mut hasher);
            *segment = hasher.finish();
            let (colours, _) = bytes.as_chunks::<3>();
            if colours.iter().any(|colour| Some(colour) != colours.first()) {
                plain &= !(1 << k);
            }
        }
        Self { segments, plain }
    }

    /// Whether segment `k` is the same in both rows.
    pub fn same_segment(&self, other: &Self, k: usize) -> bool {
        self.segments[k] == other.segments[k]
    }

    /// Whether segment `k` holds more than one colour.
    pub fn colourful(&self, k: usize) -> bool {
        self.plain & (1 << k) == 0
    }

    /// Whether the rows look alike: most of the segments that are colourful in either are equal.
    /// None when neither has a colourful segment, as such rows tell nothing.
    fn matches(&self, other: &Self) -> Option<bool> {
        let telling = (0..SEGMENTS).filter(|&k| self.colourful(k) || other.colourful(k));
        let (count, equal) = telling.fold((0, 0), |(count, equal), k| {
            (count + 1, equal + usize::from(self.same_segment(other, k)))
        });
        (count > 0).then_some(equal as f64 >= SEGMENT_MATCH * count as f64)
    }
}

/// The row signatures of `image`, top to bottom.
pub fn rows(image: &RgbImage) -> Vec<Row> {
    rows_within(image, 0..image.size().width() as usize)
}

/// The row signatures of `image` over the pixel columns `columns` only, top to bottom.
pub fn rows_within(image: &RgbImage, columns: Range<usize>) -> Vec<Row> {
    let stride = 3 * image.size().width() as usize;
    image
        .rgb()
        .chunks_exact(stride)
        .map(|row| Row::of(&row[3 * columns.start..3 * columns.end]))
        .collect()
}

/// How many rows from the top are exactly equal in `a` and `b`.
pub fn same_top(a: &[Row], b: &[Row]) -> usize {
    a.iter().zip(b).take_while(|(a, b)| a == b).count()
}

/// How many rows from the bottom are exactly equal in `a` and `b`.
pub fn same_bottom(a: &[Row], b: &[Row]) -> usize {
    a.iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(a, b)| a == b)
        .count()
}

/// The rows of `needle` an offset is judged on: colourful rows no other row of it repeats, since
/// a blank or repeated row lines up at many offsets.
fn telling(needle: &[Row]) -> Vec<usize> {
    let mut counts: HashMap<&Row, usize> = HashMap::new();
    for row in needle {
        *counts.entry(row).or_default() += 1;
    }
    (0..needle.len())
        .filter(|&i| needle[i].plain != u16::MAX && counts.get(&needle[i]) == Some(&1))
        .collect()
}

/// How `needle` lines up with `hay` when `needle[i]` lies over `hay[offset + i]`: the telling
/// rows that overlap, and how many of them match.
fn score(hay: &[Row], needle: &[Row], telling: &[usize], offset: usize) -> (usize, usize) {
    telling
        .iter()
        .filter_map(|&i| hay.get(offset + i).and_then(|row| needle[i].matches(row)))
        .fold((0, 0), |(count, matched), hit| {
            (count + 1, matched + usize::from(hit))
        })
}

/// Whether a score shows the rows line up, at least `share` of enough telling rows matching.
fn convincing((count, matched): (usize, usize), share: f64) -> bool {
    count >= MIN_EVIDENCE && matched as f64 >= share * count as f64
}

/// The offset among `candidates` at which `needle` lies over `hay` (`needle[i]` over
/// `hay[offset + i]`), judged on the rows of `needle` that tell: none when no offset is
/// convincing. Repeated content lines up at several offsets; then the one nearest `expected`
/// wins, or without one the offset where the most rows match.
pub fn locate(
    hay: &[Row],
    needle: &[Row],
    candidates: RangeInclusive<usize>,
    expected: Option<usize>,
) -> Option<usize> {
    let telling = telling(needle);
    let found = candidates.filter_map(|offset| {
        let score = score(hay, needle, &telling, offset);
        convincing(score, OFFSET_MATCH).then_some((offset, score.1))
    });
    match expected {
        Some(expected) => found
            .min_by_key(|&(offset, matched)| (offset.abs_diff(expected), usize::MAX - matched))
            .map(|(offset, _)| offset),
        None => found
            .max_by_key(|&(offset, matched)| (matched, usize::MAX - offset))
            .map(|(offset, _)| offset),
    }
}

/// Whether `b` shows the same as `a`: equal, or the same rows in place but for small changes such
/// as a blinking caret.
pub fn still(a: &[Row], b: &[Row]) -> bool {
    a == b || convincing(score(a, b, &telling(b), 0), STILL_MATCH)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scroll::fixtures::{Page, image, repeated, text};

    fn band(page: &Page, offset: usize) -> Vec<Row> {
        let rows = rows(&page.frame(offset));
        rows[page.header..page.header + page.band].to_vec()
    }

    #[test]
    fn a_scrolled_band_is_found_at_its_shift() {
        let page = Page::new(text(300));
        let shift = locate(&band(&page, 10), &band(&page, 33), 1..=50, None);
        assert_eq!(shift, Some(23));
    }

    #[test]
    fn no_overlap_and_too_little_overlap_find_nothing() {
        let page = Page::new(text(300));
        assert_eq!(
            locate(&band(&page, 0), &band(&page, 100), 1..=59, None),
            None
        );
        assert_eq!(
            locate(&band(&page, 0), &band(&page, 58), 1..=59, None),
            None
        );
    }

    #[test]
    fn a_shift_beyond_the_candidates_is_not_taken() {
        let page = Page::new(text(300));
        assert_eq!(
            locate(&band(&page, 0), &band(&page, 30), 1..=20, None),
            None
        );
    }

    #[test]
    fn repeated_content_takes_the_offset_nearest_the_expected_one() {
        let page = rows(&image(&repeated(300)));
        let needle = &page[100..160];
        assert_eq!(locate(&page, needle, 0..=240, Some(95)), Some(100));
        assert_eq!(locate(&page, needle, 0..=240, Some(160)), Some(170));
        assert_eq!(locate(&page, needle, 0..=240, None), Some(30));
    }

    #[test]
    fn a_small_change_in_a_few_rows_still_lines_up() {
        let page = Page::new(text(300));
        let mut lines: Vec<Vec<u8>> = page
            .frame(20)
            .rgb()
            .chunks(192)
            .map(<[u8]>::to_vec)
            .collect();
        for line in lines.iter_mut().skip(page.header + 10).take(3) {
            line[0] ^= 0xff;
            line[100] ^= 0xff;
        }
        let changed = rows(&image(&lines));
        let shift = locate(
            &band(&page, 5),
            &changed[page.header..page.header + page.band],
            1..=50,
            None,
        );
        assert_eq!(shift, Some(15));
        assert!(still(&rows(&page.frame(20)), &changed));
        assert!(!still(&rows(&page.frame(20)), &rows(&page.frame(21))));
    }

    #[test]
    fn fixed_rows_are_counted_from_each_end() {
        let page = Page::new(text(300));
        let (a, b) = (rows(&page.frame(0)), rows(&page.frame(7)));
        assert_eq!(same_top(&a, &b), page.header);
        assert_eq!(same_bottom(&a, &b), page.footer);
    }

    #[test]
    fn a_segment_is_compared_and_judged_colourful_on_its_own() {
        let mut line = vec![255; 3 * 128];
        line[3 * 8] = 0;
        let row = Row::of(&line);
        let blank = Row::of(&[255; 3 * 128]);
        assert!(row.colourful(1) && !row.colourful(0) && !row.colourful(2));
        assert!(row.same_segment(&blank, 0) && !row.same_segment(&blank, 1));
        assert_eq!(blank.matches(&blank), None);
        assert_eq!(row.matches(&blank), Some(false));
    }

    #[test]
    fn rows_match_when_three_quarters_of_their_colourful_segments_are_equal() {
        let line = |changed: usize| {
            let mut line: Vec<u8> = (0..3 * 128).map(|i| (i * 7 % 251) as u8).collect();
            for k in 0..changed {
                line[3 * 8 * k] ^= 0xff;
            }
            Row::of(&line)
        };
        assert_eq!(line(0).matches(&line(4)), Some(true), "12 of 16");
        assert_eq!(line(0).matches(&line(5)), Some(false), "11 of 16");
    }

    #[test]
    fn only_colourful_rows_no_other_row_repeats_tell() {
        let blank = vec![255; 3 * 64];
        let red = [200, 0, 0].repeat(64);
        let a: Vec<u8> = (0..3 * 64).map(|i| i as u8).collect();
        let b: Vec<u8> = (0..3 * 64).map(|i| (i * 3) as u8).collect();
        let needle: Vec<Row> = [&blank, &blank, &a, &a, &b, &red]
            .iter()
            .map(|line| Row::of(line))
            .collect();
        assert_eq!(telling(&needle), [4]);
    }

    #[test]
    fn a_needle_at_the_start_of_the_hay_is_found_there() {
        let page = rows(&image(&text(200)));
        assert_eq!(locate(&page, &page[..60], 0..=140, None), Some(0));
    }

    #[test]
    fn a_narrow_row_has_fewer_segments_of_eight_pixels_or_more() {
        let mut line = vec![255; 3 * 20];
        line[3 * 12] = 0;
        let row = Row::of(&line);
        assert!(!row.colourful(0) && row.colourful(1) && !row.colourful(2));
        let tiny = Row::of(&[0, 0, 0, 9, 9, 9]);
        assert!(tiny.colourful(0) && !tiny.colourful(1));
    }
}
