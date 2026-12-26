//! The requests a running recording takes on its stdin, one a line: `pause` pauses or resumes,
//! any other line or the end of the input stops it.

use std::io::BufRead;
use std::sync::mpsc::{Receiver, Sender, channel};

/// A request a running recording takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// Stop and save the video.
    Stop,
    /// Pause, or resume when paused.
    Pause,
}

/// The request a line stands for; none, the end of the input, stops.
fn request(line: Option<&str>) -> Request {
    match line.map(str::trim) {
        Some("pause") => Request::Pause,
        _ => Request::Stop,
    }
}

/// Sends the request each of `lines` stands for to `send`, up to the first stop: a line that
/// says stop, the end of the lines, or a line that cannot be read (said on stderr), or until
/// nobody listens.
fn forward(lines: impl Iterator<Item = std::io::Result<String>>, send: &Sender<Request>) {
    for line in lines.map(Some).chain([None]) {
        let asked = match line.transpose() {
            Ok(line) => request(line.as_deref()),
            Err(error) => {
                eprintln!("pv_scatto: cannot read requests, so the recording stops: {error}");
                Request::Stop
            }
        };
        if send.send(asked).is_err() || asked == Request::Stop {
            return;
        }
    }
}

/// The requests that arrive on stdin, read in a thread of their own.
pub fn listen() -> Receiver<Request> {
    let (send, receive) = channel();
    std::thread::spawn(move || forward(std::io::stdin().lock().lines(), &send));
    receive
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_toggles_and_any_other_line_or_the_end_of_input_stops() {
        assert_eq!(request(Some("pause\n")), Request::Pause);
        assert_eq!(request(Some("stop")), Request::Stop);
        assert_eq!(request(Some("")), Request::Stop);
        assert_eq!(request(None), Request::Stop);
    }

    /// The requests `lines` forward.
    fn forwarded(lines: Vec<std::io::Result<String>>) -> Vec<Request> {
        let (send, receive) = channel();
        forward(lines.into_iter(), &send);
        drop(send);
        receive.iter().collect()
    }

    #[test]
    fn requests_are_forwarded_up_to_the_first_stop() {
        let line = |text: &str| Ok(text.to_owned());
        assert_eq!(
            forwarded(vec![line("pause"), line("pause"), line(""), line("pause")]),
            [Request::Pause, Request::Pause, Request::Stop]
        );
        assert_eq!(
            forwarded(vec![line("pause")]),
            [Request::Pause, Request::Stop]
        );
        let broken = std::io::Error::other("gone");
        assert_eq!(forwarded(vec![Err(broken), line("pause")]), [Request::Stop]);
    }

    #[test]
    fn forwarding_ends_when_nobody_listens() {
        let (send, receive) = channel();
        drop(receive);
        forward([Ok("pause".to_owned())].into_iter(), &send);
    }
}
