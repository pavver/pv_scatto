//! Putting a PNG, or a line of text such as a picked colour, on the Wayland clipboard so it can
//! still be pasted after pv_scatto closes.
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
/// The flag of [`SERVE_COMMAND`] that serves text instead of a PNG.
pub const TEXT_FLAG: &str = "--text";
/// The MIME type the PNG is offered as.
const PNG_MIME: &str = "image/png";

/// What the clipboard is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Png,
    /// UTF-8 text, offered as every text type.
    Text,
}

impl Kind {
    /// The `pv_scatto` arguments of the child that serves this kind.
    fn serve_args(self) -> &'static [&'static str] {
        match self {
            Self::Png => &[SERVE_COMMAND],
            Self::Text => &[SERVE_COMMAND, TEXT_FLAG],
        }
    }

    fn offered(self) -> MimeType {
        match self {
            Self::Png => MimeType::Specific(PNG_MIME.to_owned()),
            Self::Text => MimeType::Text,
        }
    }

    fn asked(self) -> paste::MimeType<'static> {
        match self {
            Self::Png => paste::MimeType::Specific(PNG_MIME),
            Self::Text => paste::MimeType::Text,
        }
    }
}
/// How long the child waits for what it serves to be pasteable before it gives up.
const OFFER_PATIENCE: Duration = Duration::from_secs(2);

/// Offers `png` on the clipboard from a detached child process running `server` (pv_scatto
/// itself) and returns once the child owns the clipboard.
pub fn hand_off(server: &Path, png: &[u8]) -> Result<()> {
    handoff::hand_off(server, Kind::Png.serve_args(), "clipboard", png)
}

/// Offers `text` on the clipboard as [`hand_off`] offers a PNG.
pub fn hand_off_text(server: &Path, text: &str) -> Result<()> {
    handoff::hand_off(
        server,
        Kind::Text.serve_args(),
        "clipboard",
        text.as_bytes(),
    )
}

/// The child side: reads the bytes of `kind` from stdin, takes the clipboard, says on stdout once
/// the compositor offers them, then serves paste requests until another client takes the
/// clipboard.
pub fn serve_from_stdin(kind: Kind) -> Result<()> {
    let bytes = handoff::read_input(std::io::stdin())?;
    let serving = offer(kind, bytes);
    handoff::reply(&serving)?;
    match serving?.join() {
        Ok(served) => served.context("serving the clipboard failed"),
        Err(_) => bail!("the clipboard thread panicked"),
    }
}

/// Takes the clipboard for `bytes` of `kind`, serves them on a thread, and returns that thread
/// once a paste from another connection gets the same bytes back, so the selection has reached
/// the compositor.
fn offer(kind: Kind, bytes: Vec<u8>) -> Result<JoinHandle<Result<(), CopyError>>> {
    let mut options = Options::new();
    options.foreground(true);
    let copy = options
        .prepare_copy(
            Source::Bytes(bytes.clone().into_boxed_slice()),
            kind.offered(),
        )
        .context("cannot take the Wayland clipboard")?;
    let serving = std::thread::spawn(move || copy.serve());
    let waiting = Waiting {
        stopped: &|| serving.is_finished(),
        paste: &|| pasted(kind),
        patience: OFFER_PATIENCE,
    };
    wait_pasteable(&waiting, &bytes)?;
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

/// The clipboard's bytes of `kind`, read on a connection of its own; `None` while there are none.
fn pasted(kind: Kind) -> Option<Vec<u8>> {
    let (mut pipe, _) =
        get_contents(ClipboardType::Regular, Seat::Unspecified, kind.asked()).ok()?;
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

    #[test]
    fn text_goes_to_the_server_and_its_failure_comes_back() -> Result<()> {
        hand_off_text(
            &stub_server(Stub::Exact)?,
            &String::from_utf8_lossy(STUB_INPUT),
        )?;
        let error = hand_off_text(&stub_server(Stub::Fails)?, "#0AABFF").err();
        assert_eq!(error.map(|e| e.to_string()), Some("boom".to_owned()));
        Ok(())
    }

    #[test]
    fn text_is_served_by_a_child_told_it_is_text() {
        assert_eq!(Kind::Png.serve_args(), [SERVE_COMMAND]);
        assert_eq!(Kind::Text.serve_args(), [SERVE_COMMAND, "--text"]);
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
