//! The frame loop of a recording: grab, write as often as the frame rate needs, wait for the
//! next frame or a request.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Instant;

use anyhow::Result;

use super::pace::{Clock, Pace};
use super::requests::Request;
use crate::image::RgbImage;

/// How the frames of a recording ended.
#[derive(Debug)]
pub enum End {
    /// The user stopped it.
    Stopped,
    /// What it recorded vanished, such as a closed window; the frames so far are kept.
    Lost(anyhow::Error),
}

/// Grabs frames with `grab` and writes each with `write` as many times as the time it stands
/// for at `fps` needs, until `requests` says stop; a pause writes nothing until resumed. A grab
/// that fails ends the recording as lost, or fails it before any frame is written; a write that
/// fails fails it.
pub fn frames(
    mut grab: impl FnMut() -> Result<RgbImage>,
    mut write: impl FnMut(&mut RgbImage, u64) -> Result<()>,
    requests: &Receiver<Request>,
    fps: u32,
) -> Result<End> {
    let mut clock = Clock::new(Instant::now());
    let mut pace = Pace::new(fps);
    let mut written = false;
    loop {
        let grabbed = Instant::now();
        let mut frame = match grab() {
            Ok(frame) => frame,
            Err(error) if written => return Ok(End::Lost(error)),
            Err(error) => return Err(error),
        };
        write(&mut frame, pace.copies(clock.active(grabbed)))?;
        written = true;
        if !wait(&mut clock, pace, requests) {
            return Ok(End::Stopped);
        }
    }
}

/// Waits until the next frame of `pace` is due, pausing and resuming `clock` as `requests` ask;
/// false when they ask to stop, or end.
fn wait(clock: &mut Clock, pace: Pace, requests: &Receiver<Request>) -> bool {
    loop {
        let asked = if clock.paused() {
            requests.recv().unwrap_or(Request::Stop)
        } else {
            let due = clock.at(pace.due());
            match requests.recv_timeout(due.saturating_duration_since(Instant::now())) {
                Ok(request) => request,
                Err(RecvTimeoutError::Timeout) => return true,
                Err(RecvTimeoutError::Disconnected) => Request::Stop,
            }
        };
        if asked == Request::Stop {
            return false;
        }
        clock.toggle(Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use anyhow::anyhow;

    use super::*;
    use crate::test_support::counting;

    /// The frame counts `frames` wrote, and how it ended, with `requests` already sent.
    fn run_with(
        requests: &[Request],
        mut grab: impl FnMut() -> Result<RgbImage>,
    ) -> (Vec<u64>, Result<End>) {
        let (send, receive) = channel();
        for &request in requests {
            send.send(request).unwrap_or_else(|e| panic!("{e}"));
        }
        let mut written = Vec::new();
        let end = frames(
            &mut grab,
            |_, copies| {
                written.push(copies);
                Ok(())
            },
            &receive,
            50,
        );
        (written, end)
    }

    #[test]
    fn a_stop_ends_after_the_frame_being_written() {
        let (written, end) = run_with(&[Request::Stop], || Ok(counting()));
        assert_eq!(written, [1]);
        assert!(matches!(end, Ok(End::Stopped)));
        let (written, end) = run_with(&[Request::Pause, Request::Stop], || Ok(counting()));
        assert_eq!(written, [1], "nothing is written while paused");
        assert!(matches!(end, Ok(End::Stopped)));
    }

    #[test]
    fn a_source_lost_after_the_first_frame_keeps_the_frames_and_before_it_fails() {
        let mut grabs = 0;
        let (written, end) = run_with(&[], || {
            grabs += 1;
            match grabs {
                1 => Ok(counting()),
                _ => Err(anyhow!("the window closed")),
            }
        });
        assert_eq!(written, [1]);
        assert!(matches!(end, Ok(End::Lost(error)) if error.to_string() == "the window closed"));
        let (written, end) = run_with(&[], || Err(anyhow!("no KWin")));
        assert!(written.is_empty());
        assert!(end.is_err());
    }

    #[test]
    fn a_write_failure_ends_the_recording() {
        let (_send, receive) = channel();
        let end = frames(
            || Ok(counting()),
            |_, _| Err(anyhow!("ffmpeg died")),
            &receive,
            50,
        );
        assert_eq!(
            end.err().map(|e| e.to_string()),
            Some("ffmpeg died".to_owned())
        );
    }

    #[test]
    fn the_end_of_the_requests_stops_the_recording() {
        let (send, receive) = channel::<Request>();
        drop(send);
        let end = frames(|| Ok(counting()), |_, _| Ok(()), &receive, 50);
        assert!(matches!(end, Ok(End::Stopped)));
    }

    #[test]
    fn a_resumed_recording_waits_for_the_next_frame_and_a_paused_one_for_a_request() {
        let (send, receive) = channel();
        let start = Instant::now();
        let mut clock = Clock::new(start);
        let mut pace = Pace::new(10);
        pace.copies(Duration::ZERO);
        send.send(Request::Pause).unwrap_or_else(|e| panic!("{e}"));
        send.send(Request::Pause).unwrap_or_else(|e| panic!("{e}"));
        assert!(wait(&mut clock, pace, &receive), "the next frame came due");
        assert!(!clock.paused());
        assert!(start.elapsed() >= Duration::from_millis(100));
        send.send(Request::Pause).unwrap_or_else(|e| panic!("{e}"));
        drop(send);
        assert!(!wait(&mut clock, pace, &receive), "the requests ended");
    }
}
