//! Frame pacing: the video is written at a constant frame rate, so each grabbed frame is written
//! as many times as the time it stands for needs; time spent paused does not count, and a stall
//! longer than [`MAX_GAP`] (a suspend, a hung compositor) shows for that long only.

use std::time::{Duration, Instant};

/// The longest stretch of video one grabbed frame fills, in seconds.
const MAX_GAP: u64 = 2;

/// How many frames of a constant-rate video are written so far, and how many frame times a
/// stall skipped.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    fps: u32,
    written: u64,
    skipped: u64,
}

impl Pace {
    /// A video of `fps` frames a second, nothing written yet.
    pub fn new(fps: u32) -> Self {
        Self {
            fps,
            written: 0,
            skipped: 0,
        }
    }

    /// How many times to write a frame grabbed `at` this much recording time: enough to fill
    /// the video up to and including the frame that time falls in, at most [`MAX_GAP`] seconds
    /// of it; none when it is already written. Counts them as written.
    pub fn copies(&mut self, at: Duration) -> u64 {
        let frame = at.as_nanos() * u128::from(self.fps) / NANOS_PER_SECOND;
        let wanted = u64::try_from(frame).unwrap_or(u64::MAX).saturating_add(1);
        let gap = wanted.saturating_sub(self.written + self.skipped);
        let copies = gap.min(MAX_GAP * u64::from(self.fps));
        self.skipped += gap - copies;
        self.written += copies;
        copies
    }

    /// The recording time at which the next frame is due.
    pub fn due(&self) -> Duration {
        let frames = self.written + self.skipped;
        let nanos = u128::from(frames) * NANOS_PER_SECOND / u128::from(self.fps);
        Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
    }
}

const NANOS_PER_SECOND: u128 = 1_000_000_000;

/// Recording time: the time since the start, less the time spent paused.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    start: Instant,
    paused: Duration,
    paused_since: Option<Instant>,
}

impl Clock {
    pub fn new(start: Instant) -> Self {
        Self {
            start,
            paused: Duration::ZERO,
            paused_since: None,
        }
    }

    /// The recording time at `now`; it stands still while paused.
    pub fn active(&self, now: Instant) -> Duration {
        let end = self.paused_since.unwrap_or(now);
        end.saturating_duration_since(self.start)
            .saturating_sub(self.paused)
    }

    /// Pauses, or resumes when paused, at `now`; returns whether it is paused now.
    pub fn toggle(&mut self, now: Instant) -> bool {
        match self.paused_since.take() {
            Some(since) => self.paused += now.saturating_duration_since(since),
            None => self.paused_since = Some(now),
        }
        self.paused()
    }

    pub fn paused(&self) -> bool {
        self.paused_since.is_some()
    }

    /// The instant the recording time reaches `active`, if it runs on without a pause.
    pub fn at(&self, active: Duration) -> Instant {
        self.start + self.paused + active
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn a_frame_grabbed_on_time_is_written_once_and_a_late_one_fills_the_gap() {
        let mut pace = Pace::new(10);
        assert_eq!(pace.copies(ms(0)), 1);
        assert_eq!(pace.due(), ms(100));
        assert_eq!(pace.copies(ms(105)), 1);
        assert_eq!(pace.copies(ms(450)), 3, "frames 2, 3 and 4 show this one");
        assert_eq!(pace.due(), ms(500));
    }

    #[test]
    fn a_long_stall_such_as_a_suspend_shows_for_two_seconds_only() {
        let mut pace = Pace::new(10);
        assert_eq!(pace.copies(ms(0)), 1);
        assert_eq!(pace.copies(ms(60_000)), 20);
        assert_eq!(pace.due(), ms(60_100));
        assert_eq!(pace.copies(ms(60_100)), 1);
    }

    #[test]
    fn a_frame_grabbed_early_is_not_written() {
        let mut pace = Pace::new(30);
        assert_eq!(pace.copies(ms(0)), 1);
        assert_eq!(pace.copies(ms(10)), 0);
        assert_eq!(pace.copies(ms(34)), 1);
    }

    #[test]
    fn paused_time_does_not_count() {
        let start = Instant::now();
        let mut clock = Clock::new(start);
        assert_eq!(clock.active(start + ms(300)), ms(300));
        assert!(clock.toggle(start + ms(300)), "now paused");
        assert!(clock.paused());
        assert_eq!(clock.active(start + ms(900)), ms(300));
        assert!(!clock.toggle(start + ms(1000)), "running again");
        assert!(!clock.paused());
        assert_eq!(clock.active(start + ms(1200)), ms(500));
        assert_eq!(clock.at(ms(600)), start + ms(1300));
    }
}
