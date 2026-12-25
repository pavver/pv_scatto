//! Putting a PNG on the Wayland clipboard so it can still be pasted after pv_scatto closes.
//!
//! On Wayland the owner of the clipboard serves its data on request, so the data dies with the
//! process. [`hand_off`] starts pv_scatto again as a detached `serve-clipboard` child, gives it
//! the PNG on stdin and waits until a paste of the PNG works; the child serves the PNG until
//! another client takes the clipboard over.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use anyhow::{Context, Result, bail, ensure};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wl_clipboard_rs::copy::{Error as CopyError, MimeType, Options, Source};
use wl_clipboard_rs::paste::{self, ClipboardType, Seat, get_contents};

/// The hidden subcommand that runs [`serve_from_stdin`].
pub const SERVE_COMMAND: &str = "serve-clipboard";
/// The MIME type the PNG is offered as.
const PNG_MIME: &str = "image/png";
/// The line the child prints once it owns the clipboard.
const READY: &str = "ready";
/// The start of the line the child prints when it cannot take the clipboard.
const FAILED: &str = "error: ";
/// How long the child waits for its PNG to be pasteable before it gives up.
const OFFER_PATIENCE: Duration = Duration::from_secs(2);

/// Offers `png` on the clipboard from a detached child process running `server` (pv_scatto
/// itself) and returns once the child owns the clipboard.
pub fn hand_off(server: &Path, png: &[u8]) -> Result<()> {
    let mut child = Command::new(server)
        .arg(SERVE_COMMAND)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // Its own process group, so the clipboard outlives whatever started pv_scatto.
        .process_group(0)
        // It may live long; it should keep no folder of the caller busy.
        .current_dir("/")
        .spawn()
        .with_context(|| format!("cannot start the clipboard process {}", server.display()))?;
    let answer = exchange(&mut child, png).and_then(|line| parse_reply(&line));
    if let Err(error) = &answer
        && let Err(wait) = child.wait()
    {
        bail!("{error:#} (and cannot wait for the clipboard process: {wait})");
    }
    answer
}

/// Gives the child the PNG and reads its first line.
fn exchange(child: &mut Child, png: &[u8]) -> Result<String> {
    let mut stdin = child
        .stdin
        .take()
        .context("the clipboard process has no stdin")?;
    stdin
        .write_all(png)
        .context("cannot pass the image to the clipboard process")?;
    drop(stdin);
    let stdout = child
        .stdout
        .take()
        .context("the clipboard process has no stdout")?;
    let mut line = String::new();
    BufReader::new(stdout)
        .read_line(&mut line)
        .context("cannot read the answer of the clipboard process")?;
    Ok(line)
}

/// What the child's first line says: owned, or the reason it is not.
fn parse_reply(line: &str) -> Result<()> {
    let line = line.trim_end();
    if line == READY {
        return Ok(());
    }
    if let Some(reason) = line.strip_prefix(FAILED) {
        bail!("{reason}");
    }
    if line.is_empty() {
        bail!("the clipboard process exited without taking the clipboard");
    }
    bail!("the clipboard process answered `{line}`")
}

/// The child side: reads a PNG from stdin, takes the clipboard, says on stdout once the
/// compositor offers the PNG, then serves paste requests until another client takes the clipboard.
pub fn serve_from_stdin() -> Result<()> {
    let png = read_png(std::io::stdin())?;
    let serving = offer(png);
    let mut stdout = std::io::stdout();
    writeln!(stdout, "{}", reply_line(&serving)).context("cannot report to pv_scatto")?;
    stdout.flush().context("cannot report to pv_scatto")?;
    match serving?.join() {
        Ok(served) => served.context("serving the clipboard failed"),
        Err(_) => bail!("the clipboard thread panicked"),
    }
}

/// All of `input`, which must not be empty.
fn read_png(mut input: impl Read) -> Result<Vec<u8>> {
    let mut png = Vec::new();
    input
        .read_to_end(&mut png)
        .context("cannot read the image from stdin")?;
    ensure!(!png.is_empty(), "no image on stdin");
    Ok(png)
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

/// The line that tells pv_scatto how taking the clipboard went.
fn reply_line<T>(result: &Result<T>) -> String {
    match result {
        Ok(_) => READY.to_owned(),
        Err(error) => format!("{FAILED}{error:#}"),
    }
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
    fn hand_off_passes_the_exact_bytes() -> Result<()> {
        let error = hand_off(&stub_server(Stub::Exact)?, b"other").err();
        assert_eq!(error.map(|e| e.to_string()), Some("wrong input".to_owned()));
        Ok(())
    }

    #[test]
    fn hand_off_reports_the_reason_the_server_gives() -> Result<()> {
        let error = hand_off(&stub_server(Stub::Fails)?, STUB_INPUT).err();
        assert_eq!(error.map(|e| e.to_string()), Some("boom".to_owned()));
        Ok(())
    }

    #[test]
    fn hand_off_reports_a_server_that_says_nothing() -> Result<()> {
        assert!(hand_off(&stub_server(Stub::Silent)?, STUB_INPUT).is_err());
        Ok(())
    }

    #[test]
    fn hand_off_reports_a_server_that_cannot_start() {
        let missing = Path::new("/nonexistent/pv_scatto");
        let error = hand_off(missing, STUB_INPUT).err();
        assert_eq!(
            error.map(|e| e.to_string()),
            Some("cannot start the clipboard process /nonexistent/pv_scatto".to_owned())
        );
    }

    #[test]
    fn read_png_needs_some_bytes() -> Result<()> {
        assert_eq!(read_png(&b"abc"[..])?, b"abc");
        let error = read_png(&b""[..]).err();
        assert_eq!(
            error.map(|e| e.to_string()),
            Some("no image on stdin".to_owned())
        );
        Ok(())
    }

    #[test]
    fn the_reply_line_is_what_parse_reply_reads() {
        assert_eq!(reply_line(&Ok(())), "ready");
        let failed: Result<()> = Err(anyhow::anyhow!("no seat"));
        assert_eq!(reply_line(&failed), "error: no seat");
        assert!(parse_reply(&reply_line(&Ok(()))).is_ok());
        let reason = parse_reply(&reply_line(&failed)).err();
        assert_eq!(reason.map(|e| e.to_string()), Some("no seat".to_owned()));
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

    #[test]
    fn ready_means_owned() {
        assert!(parse_reply("ready\n").is_ok());
    }

    #[test]
    fn an_error_line_gives_its_reason() {
        let error = parse_reply("error: no data-control protocol\n").err();
        assert_eq!(
            error.map(|e| e.to_string()),
            Some("no data-control protocol".to_owned())
        );
    }

    #[test]
    fn silence_is_an_error() {
        let error = parse_reply("").err();
        assert_eq!(
            error.map(|e| e.to_string()),
            Some("the clipboard process exited without taking the clipboard".to_owned())
        );
        assert!(parse_reply("garbage\n").is_err());
    }
}
