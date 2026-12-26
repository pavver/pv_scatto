//! Putting a PNG on the Wayland clipboard so it can still be pasted after pv_scatto closes.
//!
//! On Wayland the owner of the clipboard serves its data on request, so the data dies with the
//! process. [`hand_off`] starts pv_scatto again as a detached `serve-clipboard` child (see
//! [`handoff`]), gives it the PNG on stdin and waits until a paste of the PNG works; the child
//! serves the PNG until another client takes the clipboard over.

use std::io::Read;
use std::path::Path;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use wl_clipboard_rs::copy::{Error as CopyError, MimeType, Options, Source};
use wl_clipboard_rs::paste::{self, ClipboardType, Seat, get_contents};

use crate::handoff;

/// The hidden subcommand that runs [`serve_from_stdin`].
pub const SERVE_COMMAND: &str = "serve-clipboard";
/// The MIME type the PNG is offered as.
const PNG_MIME: &str = "image/png";
/// How long the child waits for its PNG to be pasteable before it gives up.
const OFFER_PATIENCE: Duration = Duration::from_secs(2);

/// Offers `png` on the clipboard from a detached child process running `server` (pv_scatto
/// itself) and returns once the child owns the clipboard.
pub fn hand_off(server: &Path, png: &[u8]) -> Result<()> {
    handoff::hand_off(server, &[SERVE_COMMAND], "clipboard", png)
}

/// The child side: reads a PNG from stdin, takes the clipboard, says on stdout once the
/// compositor offers the PNG, then serves paste requests until another client takes the clipboard.
pub fn serve_from_stdin() -> Result<()> {
    let png = handoff::read_input(std::io::stdin())?;
    let serving = offer(png);
    handoff::reply(&serving)?;
    match serving?.join() {
        Ok(served) => served.context("serving the clipboard failed"),
        Err(_) => bail!("the clipboard thread panicked"),
    }
}

/// Takes the clipboard for `png`, serves it on a thread, and returns that thread once a paste
/// from another connection gets the same bytes back, so the selection has reached the compositor.
fn offer(png: Vec<u8>) -> Result<JoinHandle<Result<(), CopyError>>> {
    let mut options = Options::new();
    options.foreground(true);
    let copy = options
        .prepare_copy(
            Source::Bytes(png.clone().into_boxed_slice()),
            MimeType::Specific(PNG_MIME.to_owned()),
        )
        .context("cannot take the Wayland clipboard")?;
    let serving = std::thread::spawn(move || copy.serve());
    let waiting = Waiting {
        stopped: &|| serving.is_finished(),
        paste: &pasted,
        patience: OFFER_PATIENCE,
    };
    wait_pasteable(&waiting, &png)?;
    Ok(serving)
}

/// What [`wait_pasteable`] watches.
struct Waiting<'a> {
    /// Whether serving the clipboard has stopped.
    stopped: &'a dyn Fn() -> bool,
    /// The clipboard's PNG as another client gets it, if any.
    paste: &'a dyn Fn() -> Option<Vec<u8>>,
    /// How long to try.
    patience: Duration,
}

/// Returns once a paste gets `png` back, while the clipboard is still served.
fn wait_pasteable(waiting: &Waiting<'_>, png: &[u8]) -> Result<()> {
    let started = Instant::now();
    loop {
        ensure!(
            !(waiting.stopped)(),
            "the clipboard was taken over before the image could be pasted"
        );
        if (waiting.paste)().as_deref() == Some(png) {
            return Ok(());
        }
        ensure!(
            started.elapsed() < waiting.patience,
            "the compositor did not offer the image within {:?}",
            waiting.patience
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The clipboard's `image/png` bytes, read on a connection of its own; `None` while there are none.
fn pasted() -> Option<Vec<u8>> {
    let (mut pipe, _) = get_contents(
        ClipboardType::Regular,
        Seat::Unspecified,
        paste::MimeType::Specific(PNG_MIME),
    )
    .ok()?;
    let mut bytes = Vec::new();
    pipe.read_to_end(&mut bytes).ok().map(|_| bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::test_support::{STUB_INPUT, Stub, stub_server};

    #[test]
    fn hand_off_returns_once_the_server_has_the_image() -> Result<()> {
        hand_off(&stub_server(Stub::Exact)?, STUB_INPUT)
    }

    fn waiting<'a>(
        stopped: &'a dyn Fn() -> bool,
        paste: &'a dyn Fn() -> Option<Vec<u8>>,
    ) -> Waiting<'a> {
        Waiting {
            stopped,
            paste,
            patience: Duration::from_millis(50),
        }
    }

    #[test]
    fn waiting_ends_when_a_paste_gets_the_png_back() -> Result<()> {
        let tries = std::cell::Cell::new(0);
        let paste = || {
            tries.set(tries.get() + 1);
            (tries.get() >= 3).then(|| b"png".to_vec())
        };
        wait_pasteable(&waiting(&|| false, &paste), b"png")?;
        assert_eq!(tries.get(), 3);
        Ok(())
    }

    #[test]
    fn waiting_fails_when_serving_stopped_or_time_ran_out() {
        let message = |result: Result<()>| result.err().map(|e| e.to_string());
        let png = || Some(b"png".to_vec());
        assert_eq!(
            message(wait_pasteable(&waiting(&|| true, &png), b"png")),
            Some("the clipboard was taken over before the image could be pasted".to_owned())
        );
        let other = || Some(b"other".to_vec());
        assert_eq!(
            message(wait_pasteable(&waiting(&|| false, &other), b"png")),
            Some("the compositor did not offer the image within 50ms".to_owned())
        );
    }
}
