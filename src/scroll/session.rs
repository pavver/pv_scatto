//! One scrolling capture over a window: scroll to the top for a page, then step down frame by
//! frame until the end, the height limit or a stop, and scroll back to where the user was.
//!
//! Each step turns the wheel by as many clicks as move the content by the stitcher's aim, learnt
//! from the steps before; the first step is one click. A step whose frame cannot be lined up is
//! turned back and halved; when even one click cannot be lined up, the capture ends there, lost.
//! Every frame is taken once the window has stopped changing, since apps animate their scrolling,
//! and an unchanged frame is looked at once more after a wait before it counts as the end.

use std::ops::ControlFlow;

use anyhow::{Context, Result};

use super::stitch::{Frame, Push, Stitched, Stitcher};
use crate::geometry::{PixelRect, Size};
use crate::image::RgbImage;
use crate::mode::Scroll;

/// Wheel clicks of one burst on the way up to the top of a page.
const UP_BURST: i32 = 15;
/// The most bursts on the way up: a feed that keeps loading at the top starts where they end.
const MAX_UP_BURSTS: usize = 40;
/// The most wheel clicks of one step down.
const MAX_CLICKS: i32 = 40;
/// The most captures to wait for a frame to stop changing.
const SETTLE_TRIES: usize = 10;

/// A window the capture scrolls and looks at.
pub trait Window {
    /// What the window shows now.
    fn capture(&mut self) -> Result<RgbImage>;
    /// Turns the wheel over the window by `clicks`; a positive number scrolls down.
    fn scroll(&mut self, clicks: i32) -> Result<()>;
    /// Whether the user asked to stop and keep what is captured.
    fn stopped(&self) -> bool;
    /// Gives a slow app time to redraw before an unchanged frame counts as the end.
    fn wait(&mut self);
}

/// Why a capture ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The content stopped moving: its end is reached.
    Bottom,
    /// The user asked to stop.
    Stopped,
    /// The image reached the height limit.
    Limit,
    /// Even one wheel click moved the content too far, or the window changed, to line up the
    /// frames.
    Lost,
}

/// A finished capture: the image and why it ended.
#[derive(Debug, PartialEq, Eq)]
pub struct Captured {
    pub image: RgbImage,
    pub end: End,
}

/// The window's frame once it has stopped changing, or the last one after a few tries.
fn settled(window: &mut impl Window) -> Result<Frame> {
    let mut frame = Frame::new(window.capture()?);
    for _ in 0..SETTLE_TRIES {
        let next = Frame::new(window.capture()?);
        if next.alike(&frame) {
            return Ok(next);
        }
        frame = next;
    }
    Ok(frame)
}

/// Scrolls up in bursts until the frame stops changing; returns the frame at the top.
fn to_top(window: &mut impl Window, mut frame: Frame) -> Result<Frame> {
    for _ in 0..MAX_UP_BURSTS {
        if window.stopped() {
            break;
        }
        window.scroll(-UP_BURST)?;
        let next = settled(window)?;
        if next.alike(&frame) {
            break;
        }
        frame = next;
    }
    Ok(frame)
}

/// How far the content moves per wheel click, learnt from the steps so far.
#[derive(Debug, Default)]
struct Pace {
    rows: usize,
    clicks: i32,
    /// The last move learnt: its rows and clicks.
    last: Option<(usize, i32)>,
}

impl Pace {
    fn learn(&mut self, rows: usize, clicks: i32) {
        self.rows += rows;
        self.clicks += clicks;
        self.last = Some((rows, clicks));
    }

    /// Takes back the last move learnt, unless it was the only one: at the end of the content it
    /// was likely cut short, so it says little of the pace.
    fn forget_last(&mut self) {
        if let Some((rows, clicks)) = self.last.take()
            && self.clicks > clicks
        {
            self.rows -= rows;
            self.clicks -= clicks;
        }
    }

    /// Rows per click; none before the first move.
    fn per_click(&self) -> Option<f64> {
        (self.clicks > 0).then(|| self.rows as f64 / f64::from(self.clicks))
    }

    /// The rows `clicks` should move the content by; none before the first move.
    fn rows_for(&self, clicks: i32) -> Option<usize> {
        self.per_click()
            .map(|rows| (rows * f64::from(clicks)) as usize)
    }

    /// The clicks that move the content by about `rows`: one before the first move.
    fn clicks_for(&self, rows: Option<usize>) -> i32 {
        match (rows, self.per_click()) {
            (Some(rows), Some(per_click)) => {
                ((rows as f64 / per_click) as i32).clamp(1, MAX_CLICKS)
            }
            _ => 1,
        }
    }

    /// The clicks that move the content back by `rows`.
    fn clicks_back(&self, rows: usize) -> Option<i32> {
        self.per_click()
            .map(|per_click| (rows as f64 / per_click).round() as i32)
    }
}

/// Captures `window` from the top of the page or from where it is, down to its end or until the
/// image is `max_height` rows high, then scrolls it back to where the user had it.
pub fn capture(window: &mut impl Window, from: Scroll, max_height: u32) -> Result<Captured> {
    let user = settled(window)?;
    let first = match from {
        Scroll::Page => to_top(window, user.clone())?,
        Scroll::Here => user.clone(),
    };
    let mut stitcher = Stitcher::new(first);
    let (pace, end) = step_down(window, &mut stitcher, max_height)?;
    let stitched = stitcher.finish()?;
    let back = rows_back(from, &stitched, &user);
    scroll_back(window, back.and_then(|rows| pace.clicks_back(rows)))?;
    Ok(Captured {
        image: limited(stitched.image, max_height)?,
        end,
    })
}

/// How far the content lies below where the user had it: all of the capture from here, and for a
/// page from where the user's frame is found in the image.
fn rows_back(from: Scroll, stitched: &Stitched, user: &Frame) -> Option<usize> {
    match from {
        Scroll::Here => Some(stitched.origin),
        Scroll::Page => stitched
            .origin_of(user)
            .map(|origin| stitched.origin.saturating_sub(origin)),
    }
}

/// Turns a step of `clicks` that lost the content back; returns the halved step to try next, or
/// none when one click was already too far.
fn turn_back(window: &mut impl Window, clicks: i32) -> Result<Option<i32>> {
    window.scroll(-clicks)?;
    if clicks == 1 {
        return Ok(None);
    }
    settled(window)?;
    Ok(Some(clicks / 2))
}

/// Turns the wheel of `window` up by `clicks`, if any.
fn scroll_back(window: &mut impl Window, clicks: Option<i32>) -> Result<()> {
    match clicks {
        Some(clicks) if clicks > 0 => window.scroll(-clicks),
        _ => Ok(()),
    }
}

/// The next settled frame of `window` pushed to `stitcher`; an unchanged one is looked at once
/// more after a wait, for an app slow to redraw.
fn push_next(
    window: &mut impl Window,
    stitcher: &mut Stitcher,
    expected: Option<usize>,
) -> Result<Push> {
    let push = stitcher.push(settled(window)?, expected);
    if push != Push::Still {
        return Ok(push);
    }
    window.wait();
    Ok(stitcher.push(settled(window)?, expected))
}

/// Steps `window` down, feeding each frame to `stitcher`, until the capture ends; returns the
/// pace learnt on the way and why it ended.
fn step_down(
    window: &mut impl Window,
    stitcher: &mut Stitcher,
    max_height: u32,
) -> Result<(Pace, End)> {
    let mut pace = Pace::default();
    let mut clicks = 1;
    loop {
        if window.stopped() {
            return Ok((pace, End::Stopped));
        }
        if stitcher.height() >= max_height as usize {
            return Ok((pace, End::Limit));
        }
        window.scroll(clicks)?;
        let push = push_next(window, stitcher, pace.rows_for(clicks))?;
        match follow(window, stitcher, &mut pace, push, clicks)? {
            ControlFlow::Continue(next) => clicks = next,
            ControlFlow::Break(end) => return Ok((pace, end)),
        }
    }
}

/// What a step of `clicks` that ended in `push` leads to: the clicks of the next step, or the end.
fn follow(
    window: &mut impl Window,
    stitcher: &Stitcher,
    pace: &mut Pace,
    push: Push,
    clicks: i32,
) -> Result<ControlFlow<End, i32>> {
    Ok(match push {
        Push::Still => {
            pace.forget_last();
            ControlFlow::Break(End::Bottom)
        }
        Push::Moved(rows) => {
            pace.learn(rows, clicks);
            ControlFlow::Continue(pace.clicks_for(stitcher.aim()))
        }
        Push::Lost => match turn_back(window, clicks)? {
            Some(halved) => ControlFlow::Continue(halved),
            None => ControlFlow::Break(End::Lost),
        },
    })
}

/// The top `max_height` rows of `image`.
fn limited(image: RgbImage, max_height: u32) -> Result<RgbImage> {
    if image.size().height() <= max_height {
        return Ok(image);
    }
    let size = Size::new(image.size().width(), max_height).context("the height limit is zero")?;
    image.crop(PixelRect::covering(size))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scroll::fixtures::{Button, FakeWindow, Page, repeated, text};

    const HIGH: u32 = 100_000;

    /// Captures `window` and checks why it ended.
    fn captured(window: &mut FakeWindow, from: Scroll, max: u32, end: End) -> Result<RgbImage> {
        let captured = capture(window, from, max)?;
        assert_eq!(captured.end, end);
        Ok(captured.image)
    }

    #[test]
    fn a_page_is_captured_from_its_top_and_scrolled_back_to_the_user() -> Result<()> {
        let mut page = Page::new(text(500));
        page.button = Some(Button { row: 44, rows: 8 });
        let want = page.stitched(0, page.bottom());
        let mut window = FakeWindow::new(page, 203, 4);
        let image = captured(&mut window, Scroll::Page, HIGH, End::Bottom)?;
        assert_eq!(image, want);
        assert!(
            window.offset.abs_diff(203) <= 2,
            "back at {}",
            window.offset
        );
        assert!(window.turns.len() < 60, "{:?}", window.turns);
        Ok(())
    }

    #[test]
    fn from_here_starts_where_the_window_is_and_comes_back_there() -> Result<()> {
        let page = Page::new(repeated(500));
        let want = page.stitched(120, page.bottom());
        let mut window = FakeWindow::new(page, 120, 3);
        let image = captured(&mut window, Scroll::Here, HIGH, End::Bottom)?;
        assert_eq!(image, want);
        assert!(
            window.offset.abs_diff(120) <= 2,
            "back at {}",
            window.offset
        );
        assert!(window.turns.iter().all(|&clicks| clicks != -UP_BURST));
        Ok(())
    }

    #[test]
    fn a_stop_keeps_what_is_captured() -> Result<()> {
        let mut window = FakeWindow::new(Page::new(text(500)), 0, 4);
        window.stop_after = Some(3);
        let image = captured(&mut window, Scroll::Here, HIGH, End::Stopped)?;
        let last = 4 * window.turns[..3].iter().sum::<i32>() as usize;
        assert!(last > 0 && last < window.page.bottom());
        assert_eq!(image, window.page.stitched(0, last));
        assert_eq!(window.offset, 0);
        Ok(())
    }

    #[test]
    fn the_image_stops_at_the_height_limit() -> Result<()> {
        let page = Page::new(text(500));
        let full = page.stitched(0, page.bottom());
        let mut window = FakeWindow::new(page, 0, 4);
        let image = captured(&mut window, Scroll::Here, 150, End::Limit)?;
        assert_eq!(image.size().height(), 150);
        assert_eq!(image.rgb(), &full.rgb()[..image.rgb().len()]);
        assert!(window.turns.len() < 10, "{:?}", window.turns);
        Ok(())
    }

    #[test]
    fn a_click_that_scrolls_past_the_overlap_is_turned_back_and_ends_the_capture() -> Result<()> {
        let mut window = FakeWindow::new(Page::new(text(500)), 0, 70);
        let image = captured(&mut window, Scroll::Here, HIGH, End::Lost)?;
        assert_eq!(image, window.page.frame(0));
        assert_eq!(window.turns, [1, -1]);
        Ok(())
    }

    #[test]
    fn a_step_that_goes_too_far_is_turned_back_and_halved() -> Result<()> {
        let page = Page::new(text(500));
        let want = page.stitched(0, page.bottom());
        let mut window = FakeWindow::new(page, 0, 4);
        window.later_per_click = Some(12);
        assert_eq!(
            captured(&mut window, Scroll::Here, HIGH, End::Bottom)?,
            want
        );
        assert_eq!(window.turns[..4], [1, 6, -6, 3]);
        Ok(())
    }

    #[test]
    fn a_page_that_fits_is_one_frame() -> Result<()> {
        let page = Page::new(text(60));
        let want = page.frame(0);
        let mut window = FakeWindow::new(page, 0, 4);
        assert_eq!(
            captured(&mut window, Scroll::Page, HIGH, End::Bottom)?,
            want
        );
        assert_eq!(window.turns, [-UP_BURST, 1]);
        Ok(())
    }

    #[test]
    fn a_page_captured_from_its_end_stays_there() -> Result<()> {
        let page = Page::new(text(300));
        let (want, bottom) = (page.stitched(0, page.bottom()), page.bottom());
        let mut window = FakeWindow::new(page, bottom, 4);
        assert_eq!(
            captured(&mut window, Scroll::Page, HIGH, End::Bottom)?,
            want
        );
        assert_eq!(window.offset, bottom);
        assert!(!window.turns.contains(&0), "{:?}", window.turns);
        Ok(())
    }

    #[test]
    fn an_app_slow_to_redraw_is_waited_for_before_its_frame_counts_as_the_end() -> Result<()> {
        let page = Page::new(text(300));
        let want = page.stitched(0, page.bottom());
        let mut window = FakeWindow::new(page, 0, 4);
        window.lag = 3;
        assert_eq!(
            captured(&mut window, Scroll::Here, HIGH, End::Bottom)?,
            want
        );
        Ok(())
    }

    #[test]
    fn a_patch_in_the_middle_of_the_band_does_not_shrink_the_steps_below_a_click() -> Result<()> {
        let mut page = Page::new(text(600));
        page.button = Some(Button { row: 31, rows: 10 });
        let height = page.stitched(0, page.bottom()).size();
        let mut window = FakeWindow::new(page, 0, 9);
        let image = captured(&mut window, Scroll::Here, HIGH, End::Bottom)?;
        assert_eq!(image.size(), height);
        assert!(window.offset <= 4, "back at {}", window.offset);
        Ok(())
    }

    #[test]
    fn the_pace_turns_rows_into_clicks() {
        let mut pace = Pace::default();
        assert_eq!(pace.clicks_for(Some(30)), 1);
        assert_eq!(pace.clicks_back(30), None);
        pace.learn(12, 2);
        assert_eq!(pace.clicks_for(Some(30)), 5);
        assert_eq!(pace.clicks_for(Some(1000)), MAX_CLICKS);
        assert_eq!(pace.clicks_for(Some(2)), 1);
        assert_eq!(pace.clicks_back(33), Some(6));
        assert_eq!(pace.rows_for(5), Some(30));
        pace.forget_last();
        assert_eq!(pace.clicks_back(33), Some(6), "the only move is kept");
        pace.learn(3, 3);
        pace.forget_last();
        assert_eq!(pace.clicks_back(33), Some(6));
        assert_eq!(Pace::default().rows_for(5), None);
    }
}
