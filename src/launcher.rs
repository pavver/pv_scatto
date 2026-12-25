//! The launcher of capture processes, which the tray menu and the global shortcuts share.
//!
//! Each capture runs as a child `pv_scatto <mode>` process: winit lets a process open its event
//! loop only once, so the overlay cannot run twice inside the tray, and a crashed capture leaves
//! the tray running. One capture runs at a time: a new request stops the running one and starts.
//!
//! The stop is a kill (std's only signal, SIGKILL): a capture keeps nothing to clean up, since a
//! saved file is replaced whole and the clipboard is served by its own process. A request that
//! reaches the tray also shows that KWin is not picking a window: while it is, its window
//! selector swallows every key and click before the global shortcuts, and as it has no cancel
//! call and ignores the caller going away, only Esc, a right click or a click ends it.

use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use anyhow::{Context, Result, anyhow};

use crate::mode::Mode;
use crate::notify;

/// The `pv_scatto` arguments of a capture of `mode` after `delay` seconds.
fn capture_args(mode: Mode, delay: u32) -> Vec<String> {
    let mut args = mode.args();
    if delay > 0 {
        args.extend(["--delay".to_owned(), delay.to_string()]);
    }
    args
}

/// What the user sees when a capture process failed: its last line of error output.
fn failure_reason(status: ExitStatus, stderr: &[u8]) -> String {
    let stderr = String::from_utf8_lossy(stderr);
    stderr
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map_or_else(|| format!("pv_scatto ended with {status}"), str::to_owned)
}

/// Shows that `what` failed and why as a notification, or on stderr when even that fails.
pub fn show_failure(what: &str, reason: &str) {
    if let Err(error) = notify::failure(what, reason) {
        eprintln!("pv_scatto: {what}: {reason} (and the notification failed: {error:#})");
    }
}

/// A capture to start: its number, its arguments, and the running capture it replaces.
#[derive(Debug, PartialEq, Eq)]
struct Plan {
    id: u64,
    args: Vec<String>,
    replaces: Option<u64>,
}

/// The delay for the next captures, the number of the running one, and whether captures are
/// closed for good (the tray is about to restart).
#[derive(Debug, Default)]
struct Launch {
    delay: u32,
    running: Option<u64>,
    last_id: u64,
    closed: bool,
}

impl Launch {
    /// Plans a capture of `mode`, which now counts as the running one, replacing any other;
    /// none once closed.
    fn begin(&mut self, mode: Mode) -> Option<Plan> {
        if self.closed {
            return None;
        }
        self.last_id += 1;
        Some(Plan {
            id: self.last_id,
            args: capture_args(mode, self.delay),
            replaces: self.running.replace(self.last_id),
        })
    }

    /// Closes captures for good when none runs; returns whether it did.
    fn close(&mut self) -> bool {
        self.closed = self.closed || self.running.is_none();
        self.closed
    }

    /// Capture `id` ended; returns whether it was still the running one, so its failure counts.
    fn end(&mut self, id: u64) -> bool {
        let current = self.running == Some(id);
        if current {
            self.running = None;
        }
        current
    }
}

/// Starts capture processes of the pv_scatto executable, one at a time.
pub struct Launcher {
    exe: PathBuf,
    launch: Mutex<Launch>,
    /// The capture processes not reaped yet, by number.
    children: Mutex<HashMap<u64, Child>>,
}

/// Locks `mutex`; a panic while it was held left plain data, still valid.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Launcher {
    pub fn new(exe: PathBuf) -> Self {
        Self {
            exe,
            launch: Mutex::default(),
            children: Mutex::default(),
        }
    }

    pub fn delay(&self) -> u32 {
        lock(&self.launch).delay
    }

    pub fn set_delay(&self, delay: u32) {
        lock(&self.launch).delay = delay;
    }

    /// Whether a capture runs now.
    pub fn busy(&self) -> bool {
        lock(&self.launch).running.is_some()
    }

    /// Refuses every capture from now on, if none runs, so a restart cuts none off; returns
    /// whether it did.
    pub fn close(&self) -> bool {
        lock(&self.launch).close()
    }

    /// Stops the running capture, if any, and starts one of `mode`; a failure is shown as a
    /// notification, unless a newer capture replaced this one. Returns the thread that waits
    /// for the capture; none once the launcher is closed.
    pub fn start(self: &Arc<Self>, mode: Mode) -> Option<JoinHandle<()>> {
        // Planning and stopping under one lock: a replaced capture whose process is not
        // started yet sees it is replaced when it registers, and stops itself.
        let (plan, stopped) = {
            let mut launch = lock(&self.launch);
            let plan = launch.begin(mode)?;
            let stopped = plan.replaces.map_or(Ok(()), |old| self.stop(old));
            (plan, stopped)
        };
        if let Err(error) = stopped {
            show_failure("Cannot stop the running capture", &format!("{error:#}"));
        }
        let launcher = Arc::clone(self);
        Some(std::thread::spawn(move || {
            let result = launcher.capture(plan.id, &plan.args);
            let current = lock(&launcher.launch).end(plan.id);
            if let Err(error) = result
                && current
            {
                show_failure("Capture failed", &format!("{error:#}"));
            }
        }))
    }

    /// Kills capture `id` if its process is still there.
    fn stop(&self, id: u64) -> Result<()> {
        match lock(&self.children).get_mut(&id) {
            Some(child) => child.kill().context("cannot stop the running capture"),
            None => Ok(()),
        }
    }

    /// Runs capture process `id` to its end.
    fn capture(&self, id: u64, args: &[String]) -> Result<()> {
        let mut child = Command::new(&self.exe)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("cannot start {}", self.exe.display()))?;
        let stderr = child.stderr.take();
        let replaced = {
            let launch = lock(&self.launch);
            lock(&self.children).insert(id, child);
            launch.running != Some(id)
        };
        let stopped = if replaced { self.stop(id) } else { Ok(()) };
        let mut output = Vec::new();
        let read = stderr.map_or(Ok(0), |mut pipe| pipe.read_to_end(&mut output));
        let child = lock(&self.children).remove(&id);
        let status = child
            .context("the capture process went missing")?
            .wait()
            .context("cannot wait for the capture process")?;
        stopped?;
        read.context("cannot read the capture's error output")?;
        if status.success() {
            return Ok(());
        }
        Err(anyhow!(failure_reason(status, &output)))
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;
    use std::path::Path;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::mode::Whole;
    use crate::test_support::{fake_pv_scatto, scratch, size};

    #[test]
    fn a_capture_passes_its_delay_only_when_there_is_one() {
        assert_eq!(capture_args(Mode::Region, 0), ["region"]);
        assert_eq!(
            capture_args(Mode::Fixed(size(640, 480)), 5),
            ["fixed", "640", "480", "--delay", "5"]
        );
    }

    #[test]
    fn a_new_capture_replaces_the_running_one_and_only_the_last_one_counts() -> Result<()> {
        let mut launch = Launch {
            delay: 3,
            ..Launch::default()
        };
        let first = launch.begin(Mode::Whole(Whole::Pick)).context("open")?;
        assert_eq!(
            first,
            Plan {
                id: 1,
                args: vec!["pick".to_owned(), "--delay".to_owned(), "3".to_owned()],
                replaces: None,
            }
        );
        let second = launch.begin(Mode::Region).context("open")?;
        assert_eq!(second.replaces, Some(first.id));
        assert!(!launch.end(first.id), "the replaced capture does not count");
        assert_eq!(launch.running, Some(second.id));
        assert!(launch.end(second.id));
        assert_eq!(launch.running, None);
        let third = launch.begin(Mode::Region).context("open")?;
        assert_eq!(third.replaces, None);
        Ok(())
    }

    #[test]
    fn closing_waits_for_the_running_capture_and_then_refuses_new_ones() -> Result<()> {
        let mut launch = Launch::default();
        let running = launch.begin(Mode::Region).context("open")?;
        assert!(!launch.close(), "a capture runs");
        assert!(launch.end(running.id));
        assert!(launch.close());
        assert!(launch.close(), "closed stays closed");
        assert_eq!(launch.begin(Mode::Region), None);
        Ok(())
    }

    #[test]
    fn a_failure_shows_the_last_error_line() {
        let status = ExitStatus::from_raw(1 << 8);
        assert_eq!(
            failure_reason(status, b"warning\npv_scatto: no KWin\n\n"),
            "pv_scatto: no KWin"
        );
        assert_eq!(
            failure_reason(status, b""),
            "pv_scatto ended with exit status: 1"
        );
    }

    fn recording_launcher(dir: &Path) -> Result<Arc<Launcher>> {
        Ok(Arc::new(Launcher::new(fake_pv_scatto(dir)?)))
    }

    fn join(waiter: Option<JoinHandle<()>>) -> Result<()> {
        waiter
            .context("the capture did not start")?
            .join()
            .map_err(|_| anyhow!("the waiter panicked"))
    }

    #[test]
    fn a_capture_runs_with_the_delay_set_and_frees_the_launcher() -> Result<()> {
        let dir = scratch("launcher-delay")?;
        std::fs::create_dir_all(&dir)?;
        let launcher = recording_launcher(&dir)?;
        launcher.set_delay(5);
        assert_eq!(launcher.delay(), 5);
        join(launcher.start(Mode::Whole(Whole::Window)))?;
        assert!(!launcher.busy());
        assert_eq!(
            std::fs::read_to_string(dir.join("args"))?,
            "window --delay 5\n"
        );
        assert!(launcher.close());
        assert!(launcher.start(Mode::Region).is_none());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_new_request_stops_a_pick_nobody_answers() -> Result<()> {
        let dir = scratch("launcher-replace")?;
        std::fs::create_dir_all(&dir)?;
        let launcher = recording_launcher(&dir)?;
        let pick = launcher.start(Mode::Whole(Whole::Pick));
        let begun = Instant::now();
        while !std::fs::read_to_string(dir.join("args")).is_ok_and(|args| args == "pick\n") {
            assert!(
                begun.elapsed() < Duration::from_secs(5),
                "the pick did not start"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(launcher.busy());
        let full = launcher.start(Mode::Whole(Whole::Screen));
        join(pick)?;
        join(full)?;
        assert!(
            begun.elapsed() < Duration::from_secs(30),
            "the pick was not stopped"
        );
        assert!(!launcher.busy());
        assert_eq!(std::fs::read_to_string(dir.join("args"))?, "pick\nfull\n");
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
