//! Stitching the frames of a scrolling window into one tall image.
//!
//! The first two frames that differ decide the fixed parts: rows equal at the top (a sticky
//! header, a chat title) and at the bottom (a footer, an input box). They are kept once: the top
//! from the first frame, the bottom from the last. Between them lies the moving band; each new
//! frame is matched to the previous one by the shift of that band, and the content the previous
//! frame showed below what is already kept is added.
//!
//! Content is added one frame late, once the next frame has shown which rows a floating patch
//! (a "back to top" button) covers: column segments that stay put while the content under them
//! moves. Rows from such a patch down wait for a later frame, where that content has moved above
//! it, as long as the next step keeps a third of the band as room. The last frame is added whole,
//! so a floating patch and the footer appear there once (and in the first frame, if it shows
//! there).

use std::cmp::Ordering;
use std::ops::Range;

use anyhow::{Context, Result};

use super::rows::{Row, SEGMENTS, locate, rows, rows_within, same_bottom, same_top, still};
use crate::geometry::Size;
use crate::image::RgbImage;

/// The fewest rows in a row a floating patch covers.
const MIN_PATCH: usize = 8;
/// The fewest band rows that must overlap between two frames.
const MIN_OVERLAP: usize = 8;
/// The percentage of the band a step aims to scroll, keeping the rest as overlap.
const STEP_PERCENT: usize = 45;
/// The percentage of the room left below the kept content a step aims to use at most.
const ROOM_PERCENT: usize = 90;
/// The percentage of a frame below which a change is too small to be a scroll.
const SMALL_CHANGE_PERCENT: usize = 1;

/// A captured frame and its row signatures.
#[derive(Clone, Debug)]
pub struct Frame {
    image: RgbImage,
    rows: Vec<Row>,
}

impl Frame {
    pub fn new(image: RgbImage) -> Self {
        let rows = rows(&image);
        Self { image, rows }
    }

    /// Whether `other` shows the same as this frame, but for small changes: what differs covers
    /// a small part of the frame (a caret, a spinner), or lines up in place. Only the part that
    /// differs is compared, so a pane beside a scrolled one does not make them alike.
    pub fn alike(&self, other: &Self) -> bool {
        if self.image.size() != other.image.size() {
            return false;
        }
        if self.rows == other.rows {
            return true;
        }
        let band = Band::between(self, other);
        let changed = band.len() * (band.right - band.left);
        let area = self.height() * self.image.size().width() as usize;
        100 * changed < SMALL_CHANGE_PERCENT * area
            || still(
                &band.signatures(&self.image)[band.rows()],
                &band.signatures(&other.image)[band.rows()],
            )
    }

    fn height(&self) -> usize {
        self.rows.len()
    }

    /// The bytes of one row.
    fn stride(&self) -> usize {
        3 * self.image.size().width() as usize
    }

    /// The RGB bytes of `rows`.
    fn bytes(&self, rows: Range<usize>) -> &[u8] {
        &self.image.rgb()[rows.start * self.stride()..rows.end * self.stride()]
    }
}

/// What a new frame showed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Push {
    /// The same as before: the window did not scroll, so its end is reached.
    Still,
    /// The content moved up by this many rows.
    Moved(usize),
    /// No shift within reach lines the frames up: the step was too long, or the window changed.
    Lost,
}

/// The part of the window that scrolls: the rows between the fixed header and footer, and the
/// columns between the side panels and margins that stay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Band {
    top: usize,
    end: usize,
    left: usize,
    right: usize,
}

impl Band {
    /// The band two frames of a scroll show: everything but the rows equal at either end, and
    /// the columns equal at either side.
    fn between(a: &Frame, b: &Frame) -> Self {
        let top = same_top(&a.rows, &b.rows);
        let end = a.height() - same_bottom(&a.rows[top..], &b.rows[top..]);
        let (left, right) = moving_columns(a, b, top..end);
        Self {
            top,
            end,
            left,
            right,
        }
    }

    fn len(self) -> usize {
        self.end - self.top
    }

    fn rows(self) -> Range<usize> {
        self.top..self.end
    }

    /// The row signatures of `image` over the band's columns, for every row of the image.
    fn signatures(self, image: &RgbImage) -> Vec<Row> {
        rows_within(image, self.left..self.right)
    }
}

/// The first and past-the-last column in which `a` and `b` differ in any of `rows`.
fn moving_columns(a: &Frame, b: &Frame, rows: Range<usize>) -> (usize, usize) {
    let width = a.image.size().width() as usize;
    let (pixels_a, pixels_b) = (a.bytes(rows.clone()), b.bytes(rows));
    let (pixels_a, _) = pixels_a.as_chunks::<3>();
    let (pixels_b, _) = pixels_b.as_chunks::<3>();
    let differ = |x: usize| {
        (x..pixels_a.len())
            .step_by(width)
            .any(|at| pixels_a[at] != pixels_b[at])
    };
    let left = (0..width).find(|&x| differ(x)).unwrap_or(0);
    let right = (left..width)
        .rev()
        .find(|&x| differ(x))
        .map_or(width, |x| x + 1);
    (left, right)
}

/// The rows of `band` in which a floating patch covers the content, given the content moved by
/// `shift` from `prev` to `next`: a colourful column segment that is the same in both frames
/// although the content under it moved, over at least [`MIN_PATCH`] rows in a row, as glyph
/// rows alike by chance are shorter. A segment column that stays the same in most rows is a
/// side panel or scroll bar that does not scroll, not a patch, and is left out.
fn floating_rows(prev: &[Row], next: &[Row], shift: usize, band: Band) -> Vec<usize> {
    let stays = |i: usize, k: usize| next[i].colourful(k) && next[i].same_segment(&prev[i], k);
    let panel: Vec<bool> = (0..SEGMENTS)
        .map(|k| 2 * band.rows().filter(|&i| stays(i, k)).count() > band.len())
        .collect();
    let floats = |i: usize, k: usize| {
        !panel[k]
            && stays(i, k)
            && (i + shift >= band.end || !next[i].same_segment(&prev[i + shift], k))
    };
    let mut rows: Vec<usize> = (0..SEGMENTS)
        .flat_map(|k| long_runs(band.rows(), |i| floats(i, k)))
        .collect();
    rows.sort_unstable();
    rows.dedup();
    rows
}

/// The rows of `rows` that lie in runs of at least [`MIN_PATCH`] rows in a row where `hit` holds.
fn long_runs(rows: Range<usize>, hit: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut found = Vec::new();
    let mut run = rows.start..rows.start;
    for i in rows.clone() {
        if !hit(i) {
            run.start = i + 1;
            continue;
        }
        run.end = i + 1;
        match run.len().cmp(&MIN_PATCH) {
            Ordering::Less => {}
            Ordering::Equal => found.extend(run.clone()),
            Ordering::Greater => found.push(i),
        }
    }
    found
}

/// Builds the tall image from frame after frame.
pub struct Stitcher {
    /// The content kept so far, as RGB rows.
    kept: Vec<u8>,
    /// The last frame taken.
    prev: Frame,
    /// The band, decided by the first two frames that differ.
    band: Option<Band>,
    /// The row of `prev` down to which `kept` holds its content.
    cut: usize,
    /// The row of the image that row 0 of `prev` lands on.
    origin: usize,
}

impl Stitcher {
    pub fn new(first: Frame) -> Self {
        Self {
            kept: Vec::new(),
            prev: first,
            band: None,
            cut: 0,
            origin: 0,
        }
    }

    /// Takes the next frame: when the content moved, keeps what the last frame added.
    pub fn push(&mut self, next: Frame, expected: Option<usize>) -> Push {
        if next.image.size() != self.prev.image.size() {
            return Push::Lost;
        }
        if self.prev.alike(&next) {
            return Push::Still;
        }
        let band = self
            .band
            .unwrap_or_else(|| Band::between(&self.prev, &next));
        let reach = match self.band {
            Some(_) => self.cut - band.top,
            None => band.len().saturating_sub(MIN_OVERLAP),
        };
        let (prev, moved) = (
            band.signatures(&self.prev.image),
            band.signatures(&next.image),
        );
        let Some(shift) = locate(&prev[band.rows()], &moved[band.rows()], 1..=reach, expected)
        else {
            return Push::Lost;
        };
        let patch = floating_rows(&prev, &moved, shift, band)
            .into_iter()
            .find(|&row| row >= self.cut)
            .unwrap_or(band.end);
        // A patch never takes the room of the next step below a third of the band: kept back
        // further, the next step could be shorter than one wheel click.
        let room = band.top + shift + band.len() / 3;
        let clean = patch.max(room).max(self.cut).min(band.end);
        self.kept
            .extend_from_slice(self.prev.bytes(self.cut..clean));
        self.cut = clean - shift;
        self.origin += shift;
        self.band = Some(band);
        self.prev = next;
        Push::Moved(shift)
    }

    /// The shift the next step should aim for: most of the band, but no more than the content
    /// kept so far can follow; none before the first move, when the band is not known yet.
    pub fn aim(&self) -> Option<usize> {
        let band = self.band?;
        let step = STEP_PERCENT * band.len() / 100;
        Some(step.min(ROOM_PERCENT * (self.cut - band.top) / 100))
    }

    /// The height the image has when finished now.
    pub fn height(&self) -> usize {
        self.kept.len() / self.prev.stride() + self.prev.height() - self.cut
    }

    /// The tall image: what is kept, then the rest of the last frame.
    pub fn finish(mut self) -> Result<Stitched> {
        self.kept
            .extend_from_slice(self.prev.bytes(self.cut..self.prev.height()));
        let height = u32::try_from(self.kept.len() / self.prev.stride())?;
        let size = Size::new(self.prev.image.size().width(), height)
            .context("the stitched image has no rows")?;
        Ok(Stitched {
            image: RgbImage::new(size, self.kept)?,
            origin: self.origin,
            band: self.band,
        })
    }
}

/// A finished tall image, and where the frames lie in it.
pub struct Stitched {
    pub image: RgbImage,
    /// The row of the image that row 0 of the last frame lands on.
    pub origin: usize,
    band: Option<Band>,
}

impl Stitched {
    /// The row of the image that row 0 of `frame` lands on, found by its band; none before any
    /// move, or when the band is not found.
    pub fn origin_of(&self, frame: &Frame) -> Option<usize> {
        let band = self.band?;
        let rows = band.signatures(&self.image);
        let last = rows.len().checked_sub(band.len())?;
        let found = locate(
            &rows,
            &band.signatures(&frame.image)[band.rows()],
            0..=last,
            None,
        )?;
        found.checked_sub(band.top)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scroll::fixtures::{Button, Page, WIDTH, repeated, short_text, text};
    use crate::test_support::rect;

    /// Stitches the frames of `page` at `offsets`, each step expecting the shift it makes.
    fn stitch(page: &Page, offsets: &[usize]) -> Result<(Stitched, Vec<Push>)> {
        let mut stitcher = Stitcher::new(Frame::new(page.frame(offsets[0])));
        let pushes = offsets
            .windows(2)
            .map(|pair| stitcher.push(Frame::new(page.frame(pair[1])), Some(pair[1] - pair[0])))
            .collect();
        Ok((stitcher.finish()?, pushes))
    }

    /// Stitches like [`stitch`], checking that every frame after the first moved.
    fn stitch_moving(page: &Page, offsets: &[usize]) -> Result<Stitched> {
        let (stitched, pushes) = stitch(page, offsets)?;
        assert!(
            pushes.iter().all(|push| matches!(push, Push::Moved(_))),
            "{pushes:?}"
        );
        Ok(stitched)
    }

    fn steps(from: usize, to: usize, step: usize) -> Vec<usize> {
        let mut offsets: Vec<usize> = (from..to).step_by(step).collect();
        offsets.push(to);
        offsets
    }

    #[test]
    fn scrolled_content_comes_out_whole_with_header_and_footer_once() -> Result<()> {
        let page = Page::new(text(400));
        let offsets = steps(0, page.bottom(), 25);
        let stitched = stitch_moving(&page, &offsets)?;
        assert_eq!(stitched.image, page.stitched(0, page.bottom()));
        assert_eq!(stitched.origin, page.bottom());
        Ok(())
    }

    #[test]
    fn a_capture_from_the_middle_starts_there() -> Result<()> {
        let page = Page::new(text(400));
        let (stitched, _) = stitch(&page, &steps(120, 300, 20))?;
        assert_eq!(stitched.image, page.stitched(120, 300));
        Ok(())
    }

    #[test]
    fn a_floating_button_appears_once_at_the_end() -> Result<()> {
        let mut page = Page::new(text(400));
        page.button = Some(Button { row: 44, rows: 8 });
        let stitched = stitch_moving(&page, &steps(0, page.bottom(), 15))?;
        assert_eq!(stitched.image, page.stitched(0, page.bottom()));
        Ok(())
    }

    /// The part of `image` right of the first `columns` columns.
    fn right_of(image: &RgbImage, columns: u32) -> Result<RgbImage> {
        let size = image.size();
        image.crop(rect((columns, 0), (size.width() - 1, size.height() - 1)))
    }

    #[test]
    fn a_side_panel_that_stays_is_left_out_of_the_matching() -> Result<()> {
        let mut page = Page::new(short_text(400));
        page.panel = 6;
        let stitched = stitch_moving(&page, &steps(0, page.bottom(), 25))?;
        let want = page.stitched(0, page.bottom());
        assert_eq!(stitched.image.size(), want.size());
        assert_eq!(right_of(&stitched.image, 6)?, right_of(&want, 6)?);
        Ok(())
    }

    /// Content rows `from..from + 60` of `content`, with a patch drawn over the right quarter of
    /// band rows `rows`, and the last 8 pixels a static two-coloured column in band rows `column`.
    fn patched(
        content: &[Vec<u8>],
        from: usize,
        rows: Range<usize>,
        column: Range<usize>,
    ) -> Frame {
        let mut lines = content[from..from + 60].to_vec();
        for (y, line) in lines.iter_mut().enumerate() {
            if rows.contains(&y) {
                line[3 * 48..].fill(40);
                line[3 * 50] = 200;
            }
            if column.contains(&y) {
                line[3 * 56..].fill(90);
                line[3 * 60] = 10;
            }
        }
        Frame::new(crate::scroll::fixtures::image(&lines))
    }

    fn floating(rows: Range<usize>, column: Range<usize>) -> Vec<usize> {
        let content = text(200);
        let band = Band {
            top: 0,
            end: 60,
            left: 0,
            right: WIDTH,
        };
        let (prev, next) = (
            patched(&content, 0, rows.clone(), column.clone()),
            patched(&content, 20, rows, column),
        );
        floating_rows(
            &band.signatures(&prev.image),
            &band.signatures(&next.image),
            20,
            band,
        )
    }

    #[test]
    fn a_patch_that_stays_while_the_content_moves_floats_unless_short_or_a_column() {
        assert_eq!(floating(44..52, 0..0), (44..52).collect::<Vec<_>>());
        assert_eq!(floating(10..18, 0..0), (10..18).collect::<Vec<_>>());
        assert_eq!(floating(44..51, 0..0), Vec::<usize>::new());
        assert_eq!(floating(0..0, 0..60), Vec::<usize>::new());
        assert_eq!(
            floating(0..0, 0..45),
            Vec::<usize>::new(),
            "a column in most rows"
        );
        assert_eq!(floating(40..52, 0..0), (40..52).collect::<Vec<_>>());
    }

    #[test]
    fn a_column_in_half_the_rows_floats_where_the_content_under_it_moved() {
        assert_eq!(floating(0..0, 0..30), (10..30).collect::<Vec<_>>());
    }

    #[test]
    fn repeated_content_stitches_by_the_expected_shift() -> Result<()> {
        let page = Page::new(repeated(400));
        let (stitched, _) = stitch(&page, &steps(0, page.bottom(), 21))?;
        assert_eq!(stitched.image, page.stitched(0, page.bottom()));
        Ok(())
    }

    #[test]
    fn a_frame_that_did_not_move_is_still_and_one_out_of_reach_is_lost() -> Result<()> {
        let page = Page::new(text(400));
        let mut stitcher = Stitcher::new(Frame::new(page.frame(0)));
        assert_eq!(stitcher.push(Frame::new(page.frame(0)), None), Push::Still);
        assert_eq!(stitcher.push(Frame::new(page.frame(100)), None), Push::Lost);
        assert_eq!(stitcher.aim(), None);
        assert_eq!(
            stitcher.push(Frame::new(page.frame(25)), None),
            Push::Moved(25)
        );
        assert_eq!(stitcher.aim(), Some(27));
        assert_eq!(
            stitcher.height(),
            25 + page.frame(0).size().height() as usize
        );
        assert_eq!(stitcher.push(Frame::new(page.frame(65)), None), Push::Lost);
        let stitched = stitcher.finish()?;
        assert_eq!(stitched.image, page.stitched(0, 25));
        Ok(())
    }

    #[test]
    fn a_narrow_pane_beside_a_wide_still_one_is_seen_to_scroll_and_a_caret_is_not() {
        let mut page = Page::new(text(400));
        page.panel = 52;
        let frame = |offset| Frame::new(page.frame(offset));
        assert!(!frame(0).alike(&frame(10)));
        let mut lines: Vec<Vec<u8>> = page
            .frame(0)
            .rgb()
            .chunks(3 * WIDTH)
            .map(<[u8]>::to_vec)
            .collect();
        lines[20][3 * 60] ^= 0xff;
        let caret = Frame::new(crate::scroll::fixtures::image(&lines));
        assert!(frame(0).alike(&caret));
    }

    /// The aims of the stitcher after each frame of `page` at `offsets`.
    fn aims(page: &Page, offsets: &[usize]) -> Vec<Option<usize>> {
        let mut stitcher = Stitcher::new(Frame::new(page.frame(offsets[0])));
        offsets[1..]
            .iter()
            .map(|&offset| {
                stitcher.push(Frame::new(page.frame(offset)), None);
                stitcher.aim()
            })
            .collect()
    }

    #[test]
    fn a_patch_low_in_the_band_shortens_the_next_step_and_one_high_up_does_not() {
        let offsets = [0, 25, 50];
        let plain = Page::new(text(400));
        assert_eq!(aims(&plain, &offsets), [Some(27), Some(27)]);
        let mut high = Page::new(text(400));
        high.button = Some(Button { row: 10, rows: 8 });
        assert_eq!(aims(&high, &offsets), [Some(27), Some(27)]);
        let mut low = Page::new(text(400));
        low.button = Some(Button { row: 44, rows: 8 });
        assert_eq!(aims(&low, &offsets), [Some(27), Some(18)]);
    }

    #[test]
    fn a_change_of_one_percent_of_the_frame_or_more_is_no_small_change() {
        let mut page = Page::new(text(400));
        page.band = 64;
        let frame = page.frame(0);
        let changed = |rows: Range<usize>, columns: Range<usize>| {
            let mut rgb = frame.rgb().to_vec();
            for y in rows {
                for x in columns.clone() {
                    rgb[3 * (y * WIDTH + x)] ^= 0x5a_u8.wrapping_add((x * y) as u8);
                }
            }
            Frame::new(RgbImage::new(frame.size(), rgb).unwrap_or_else(|e| panic!("{e}")))
        };
        let original = Frame::new(frame.clone());
        assert!(original.alike(&changed(20..25, 10..14)), "0.4 %");
        assert!(!original.alike(&changed(20..28, 10..16)), "exactly 1 %");
        assert!(!original.alike(&changed(20..30, 10..20)), "2 %");
    }

    #[test]
    fn a_window_of_another_size_is_lost() {
        let page = Page::new(text(400));
        let mut small = Page::new(text(400));
        small.band = 40;
        let mut stitcher = Stitcher::new(Frame::new(page.frame(0)));
        assert_eq!(stitcher.push(Frame::new(small.frame(10)), None), Push::Lost);
    }

    #[test]
    fn a_frame_seen_before_is_found_in_the_image() -> Result<()> {
        let page = Page::new(text(400));
        let (stitched, _) = stitch(&page, &steps(0, page.bottom(), 25))?;
        assert_eq!(stitched.origin_of(&Frame::new(page.frame(137))), Some(137));
        let (unmoved, _) = stitch(&page, &[50])?;
        assert_eq!(unmoved.origin_of(&Frame::new(page.frame(50))), None);
        assert_eq!(unmoved.image, page.frame(50));
        Ok(())
    }
}
