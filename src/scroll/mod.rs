//! Scrolling capture: the user clicks a window, pv_scatto turns its wheel through KWin fake input
//! and stitches what it shows into one tall image.
//!
//! The click picks the window and leaves the pointer over the part to scroll, so the wheel goes
//! there; the frames come from KWin by the window's id, so nothing on top spoils them. The
//! capture stops by itself at the end of the content or at the height limit, or early when a line
//! arrives on stdin: the tray sends one when the hotkey is pressed again, and in a terminal Enter
//! does it. When it loses track of the content it keeps what it has and says so in a
//! notification.

#[cfg(test)]
mod fixtures;
mod rows;
mod session;
mod stitch;

use std::io::{BufRead, BufReader};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::Result;

use crate::fake_input::FakeInput;
use crate::image::RgbImage;
use crate::kwin;
use crate::launcher::show_failure;
use crate::mode::Scroll;
use session::{End, Window};

/// The wait after turning the wheel, for the app to start redrawing.
const AFTER_TURN: Duration = Duration::from_millis(100);
/// The extra wait before an unchanged frame counts as the end of the content.
const BEFORE_END: Duration = Duration::from_millis(400);

/// Sets the returned flag once a line, even an empty one, comes from `input`; the end of the
/// input sets nothing, so a capture with no input runs to its end.
fn listen(input: impl BufRead + Send + 'static) -> (Arc<AtomicBool>, JoinHandle<()>) {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let listener = std::thread::spawn(move || match input.lines().next() {
        Some(Ok(_)) => flag.store(true, Ordering::Relaxed),
        Some(Err(error)) => eprintln!("pv_scatto: cannot read the stop request: {error}"),
        None => {}
    });
    (stop, listener)
}

/// The window the user picked, scrolled through fake input.
struct Picked {
    id: String,
    wheel: FakeInput,
    stop: Arc<AtomicBool>,
}

impl Window for Picked {
    fn capture(&mut self) -> Result<RgbImage> {
        kwin::capture_window(&self.id)
    }

    fn scroll(&mut self, clicks: i32) -> Result<()> {
        self.wheel.scroll(clicks)?;
        std::thread::sleep(AFTER_TURN);
        Ok(())
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn wait(&mut self) {
        std::thread::sleep(BEFORE_END);
    }
}

/// Lets the user pick a window and captures it scrolling from `from`, at most `max_height` rows
/// high; none when the user cancels the pick.
pub fn run(from: Scroll, max_height: u32) -> Result<Option<RgbImage>> {
    let (stop, _listener) = listen(BufReader::new(std::io::stdin()));
    let Some(id) = kwin::pick_window_id()? else {
        return Ok(None);
    };
    let mut window = Picked {
        id,
        wheel: FakeInput::connect()?,
        stop,
    };
    let captured = session::capture(&mut window, from, max_height)?;
    if let Some((what, why)) = warning(captured.end) {
        show_failure(what, why);
    }
    Ok(Some(captured.image))
}

/// What to tell the user when a capture ended as `end`: only losing the content is news.
fn warning(end: End) -> Option<(&'static str, &'static str)> {
    (end == End::Lost).then_some((
        "The scrolling capture ended early",
        "pv_scatto could not follow the content any further; the image holds what it captured",
    ))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn heard(input: &'static [u8]) -> Result<bool> {
        let (stop, listener) = listen(Cursor::new(input));
        listener
            .join()
            .map_err(|_| anyhow::anyhow!("the listener panicked"))?;
        Ok(stop.load(Ordering::Relaxed))
    }

    #[test]
    fn only_a_capture_that_lost_the_content_warns() {
        assert!(warning(End::Lost).is_some());
        for end in [End::Bottom, End::Stopped, End::Limit] {
            assert_eq!(warning(end), None);
        }
    }

    #[test]
    fn a_line_on_stdin_stops_the_capture_and_its_end_does_not() -> Result<()> {
        assert!(heard(b"stop\n")?);
        assert!(heard(b"\n")?);
        assert!(!heard(b"")?);
        Ok(())
    }
}
