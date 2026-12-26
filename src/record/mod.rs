//! Screen recording: choose what to record, then grab frames from KWin and write them to ffmpeg
//! at the frame rate the user chose, until asked to stop on stdin; a line `pause` pauses or
//! resumes. The video goes to the Videos folder, and a notification names it.

pub mod encoder;
mod frames;
mod marks;
mod pace;
mod pointer;
mod requests;
mod source;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};

use anyhow::{Context, Result, anyhow};
use chrono::Local;

use crate::geometry::PixelRect;
use crate::image::RgbImage;
use crate::kwin;
use crate::mode::Record;
use crate::notify;
use crate::overlay::{self, Outcome, selection::Start};
use crate::save;
use crate::settings::{self, Settings};
use encoder::Encoder;
use frames::{End, frames};
use marks::Highlight;
use requests::Request;
use source::{Source, Target};

/// The extension of a saved recording.
const VIDEO: &str = "mp4";

/// Records what `record` names after `delay` seconds, as the settings in `settings_file` say,
/// until asked to stop on stdin, and prints the saved video. Nothing is recorded when the user
/// cancels choosing what to record, or asks to stop before the first frame.
pub fn run(record: Record, delay: u32, settings_file: &Path) -> Result<()> {
    let settings = settings::load(settings_file)?;
    let requests = requests::listen();
    let Some(target) = choose(record, settings)? else {
        return Ok(());
    };
    notify::countdown(delay)?;
    if stopped_already(&requests) {
        return Ok(());
    }
    let (path, end) = record_into_file(target, settings, &requests)?;
    println!("{}", path.display());
    notify::info("Recording saved", &saved_body(&path, &end))
        .with_context(|| format!("saved {}, but cannot say so", path.display()))
}

/// Whether `requests` already asked to stop, before anything was recorded; a pause asked then
/// has nothing to pause and is dropped.
fn stopped_already(requests: &Receiver<Request>) -> bool {
    loop {
        match requests.try_recv() {
            Ok(Request::Pause) => {}
            Ok(Request::Stop) | Err(TryRecvError::Disconnected) => return true,
            Err(TryRecvError::Empty) => return false,
        }
    }
}

/// What the notification of a saved video says.
fn saved_body(path: &Path, end: &End) -> String {
    match end {
        End::Stopped => path.display().to_string(),
        End::Lost(reason) => format!("{}\nIt ended early: {reason:#}", path.display()),
    }
}

/// What to record: a region the user draws on the frozen active monitor, a window they click,
/// or the whole active monitor; none when they cancel.
fn choose(record: Record, settings: Settings) -> Result<Option<Target>> {
    match record {
        Record::Region => choose_region(settings),
        Record::Screen => {
            let (image, screen) = kwin::capture_active_screen_named()?;
            let area = PixelRect::covering(image.size());
            Ok(Some(Target::Monitor { screen, area }))
        }
        Record::Window => Ok(kwin::pick_window_id()?.map(Target::Window)),
    }
}

/// A region the user draws on the frozen active monitor, as the settings say a selection ends;
/// none when they cancel.
fn choose_region(settings: Settings) -> Result<Option<Target>> {
    let (image, screen) = kwin::capture_active_screen_named()?;
    let start = Start::Draw(settings.region);
    let chosen = overlay::select(image, start, settings.guides, |_, _| Ok(()))?;
    Ok(match chosen {
        Outcome::Taken { area, .. } => Some(Target::Monitor { screen, area }),
        Outcome::Cancelled => None,
    })
}

/// Records `target` into a new video in the Videos folder until asked to stop; a video that
/// fails is removed.
fn record_into_file(
    target: Target,
    settings: Settings,
    requests: &Receiver<Request>,
) -> Result<(PathBuf, End)> {
    let source = Source::open(target)?;
    let stamp = save::stamp(Local::now().naive_local());
    let path = save::claim(&save::video_dir()?, &stamp, VIDEO)?;
    match record(&source, settings, &path, requests) {
        Ok(end) => Ok((path, end)),
        Err(error) => {
            let removed = std::fs::remove_file(&path)
                .with_context(|| format!("cannot remove the unfinished {}", path.display()));
            together(Err(error), removed)
        }
    }
}

/// Records `source` into the video at `path` until asked to stop, with the pointer highlight
/// when the settings ask for it.
fn record(
    source: &Source,
    settings: Settings,
    path: &Path,
    requests: &Receiver<Request>,
) -> Result<End> {
    if !settings.record_highlight {
        return encode(source, settings, path, None, requests);
    }
    let highlight = Highlight::start(&source.frame())?;
    let encoded = encode(source, settings, path, Some(&highlight), requests);
    together(encoded, highlight.stop())
}

/// Encodes frames of `source`, with `highlight` drawn over them, into `path`.
fn encode(
    source: &Source,
    settings: Settings,
    path: &Path,
    highlight: Option<&Highlight>,
    requests: &Receiver<Request>,
) -> Result<End> {
    let fps = settings.record_fps;
    let mut encoder = Encoder::start(source.size(), fps, settings.record_codec, path)?;
    let write = |frame: &mut RgbImage, copies| {
        if let Some(highlight) = highlight {
            highlight.draw(frame, source)?;
        }
        encoder.write(frame, copies)
    };
    let end = frames(|| source.grab(), write, requests, fps);
    together(end, encoder.finish())
}

/// The result of `first`, which failing is the main error, after `then` cleaned up.
pub(super) fn together<T>(first: Result<T>, then: Result<()>) -> Result<T> {
    match (first, then) {
        (Ok(value), Ok(())) => Ok(value),
        (Ok(_), Err(error)) | (Err(error), Ok(())) => Err(error),
        (Err(error), Err(cleanup)) => Err(anyhow!("{error:#}; then {cleanup:#}")),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    #[test]
    fn a_stop_asked_before_the_first_frame_cancels_and_a_pause_then_is_dropped() -> Result<()> {
        let (send, requests) = channel();
        assert!(!stopped_already(&requests), "nothing asked yet");
        send.send(Request::Pause)?;
        assert!(!stopped_already(&requests), "a pause alone does not cancel");
        send.send(Request::Pause)?;
        send.send(Request::Stop)?;
        assert!(stopped_already(&requests));
        drop(send);
        assert!(stopped_already(&requests), "nobody left to ask means stop");
        Ok(())
    }

    #[test]
    fn a_failed_clean_up_is_told_after_the_failure_it_follows() {
        let said = |first: Result<u8>, then: Result<()>| {
            together(first, then).map_err(|e| format!("{e:#}"))
        };
        assert_eq!(said(Ok(1), Ok(())), Ok(1));
        assert_eq!(said(Ok(1), Err(anyhow!("b"))), Err("b".to_owned()));
        assert_eq!(said(Err(anyhow!("a")), Ok(())), Err("a".to_owned()));
        assert_eq!(
            said(Err(anyhow!("a")), Err(anyhow!("b"))),
            Err("a; then b".to_owned())
        );
    }

    #[test]
    fn the_notification_names_the_video_and_why_it_ended_early() {
        let path = Path::new("/v/pv_scatto_x.mp4");
        assert_eq!(saved_body(path, &End::Stopped), "/v/pv_scatto_x.mp4");
        assert_eq!(
            saved_body(path, &End::Lost(anyhow!("the window closed"))),
            "/v/pv_scatto_x.mp4\nIt ended early: the window closed"
        );
    }
}
