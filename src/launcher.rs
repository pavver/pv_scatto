//! The launcher of capture processes, which the tray menu and the global shortcuts share; the
//! screen tools over the frozen monitor (colour picker, ruler, magnifier) run the same way and
//! count as captures here.
//!
//! Each capture runs as a child `pv_scatto <mode>` (or `<tool>`) process: winit lets a process open its event
//! loop only once, so the overlay cannot run twice inside the tray, and a crashed capture leaves
//! the tray running. One capture runs at a time: a new request stops the running one and starts.
//!
//! The stop is a kill (std's only signal, SIGKILL): a capture keeps nothing to clean up, since a
//! saved file is replaced whole and the clipboard is served by its own process. A scrolling
//! capture is the exception: another scrolling request asks it on its stdin to finish early and
//! deliver what it has, and starts nothing. A recording runs on a launcher of its own beside the
//! captures ([`Launchers`]), so a capture taken while recording does not stop it; another
//! recording request asks it to stop and save, and a pause request asks it to pause or resume.
//! A request that
//! reaches the tray also shows that KWin is not picking a window: while it is, its window
//! selector swallows every key and click before the global shortcuts, and as it has no cancel
//! call and ignores the caller going away, only Esc, a right click or a click ends it.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use anyhow::{Context, Result, anyhow};

use crate::mode::{Mode, Task};
use crate::notify;

/// The `pv_scatto` arguments of `task`, a capture or recording after `delay` seconds; a tool
/// takes no delay.
fn capture_args(task: Task, delay: u32) -> Vec<String> {
    let mut args = task.args();
    if delay > 0 && !matches!(task, Task::Tool(_)) {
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

/// The title of the notification that `task` failed.
fn failure_title(task: Task) -> &'static str {
    match task {
        Task::Capture(_) => "Capture failed",
        Task::Tool(_) => "The screen tool failed",
        Task::Record(_) => "Recording failed",
    }
}

/// Shows that `what` failed and why as a notification, or on stderr when even that fails.
pub fn show_failure(what: &str, reason: &str) {
    if let Err(error) = notify::failure(what, reason) {
        eprintln!("pv_scatto: {what}: {reason} (and the notification failed: {error:#})");
    }
}

/// The tasks that take requests on their stdin; a request for a task of the same family asks the
/// running one to finish early instead of replacing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    Scroll,
    Record,
}

/// The family of `task`, when it takes requests on its stdin.
fn family(task: Task) -> Option<Family> {
    match task {
        Task::Capture(Mode::Scroll(_)) => Some(Family::Scroll),
        Task::Record(_) => Some(Family::Record),
        Task::Capture(_) | Task::Tool(_) => None,
    }
}

/// Whether `task` takes requests to finish early on its stdin.
fn finishes_on_request(task: Task) -> bool {
    family(task).is_some()
}

/// A line a running task reads on its stdin.
const FINISH: &str = "stop";
/// The line that pauses or resumes a running recording.
const PAUSE: &str = "pause";

/// A capture to start: its number, its task, its arguments, and the running capture it replaces.
#[derive(Debug, PartialEq, Eq)]
struct Plan {
    id: u64,
    task: Task,
    args: Vec<String>,
    replaces: Option<u64>,
}

/// What a capture request does.
#[derive(Debug, PartialEq, Eq)]
enum Request {
    Start(Plan),
    /// Ask the running capture of this number to finish early.
    Finish(u64),
}

/// The running capture: its number and task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Running {
    id: u64,
    task: Task,
}

/// The delay for the next captures, the running one, and whether captures are closed for good
/// (the tray is about to restart).
#[derive(Debug, Default)]
struct Launch {
    delay: u32,
    running: Option<Running>,
    last_id: u64,
    closed: bool,
}

impl Launch {
    /// What a request for `task` does: finish a running scrolling capture or recording when it
    /// asks for another of its family, or else plan `task`, which now counts as the running one, replacing any other.
    /// None once closed.
    fn begin(&mut self, task: impl Into<Task>) -> Option<Request> {
        let task = task.into();
        if self.closed {
            return None;
        }
        if let Some(running) = self.running
            && finishes_on_request(running.task)
            && family(running.task) == family(task)
        {
            return Some(Request::Finish(running.id));
        }
        self.last_id += 1;
        let running = Running {
            id: self.last_id,
            task,
        };
        Some(Request::Start(Plan {
            id: self.last_id,
            task,
            args: capture_args(task, self.delay),
            replaces: self.running.replace(running).map(|old| old.id),
        }))
    }

    /// Closes captures for good when none runs; returns whether it did.
    fn close(&mut self) -> bool {
        self.closed = self.closed || self.running.is_none();
        self.closed
    }

    /// Capture `id` ended; returns whether it was still the running one, so its failure counts.
    fn end(&mut self, id: u64) -> bool {
        let current = self.running.is_some_and(|running| running.id == id);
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

    /// Stops the running capture, if any, and starts `task` (a capture, a screen tool or a
    /// recording); a failure is shown as a notification, unless a newer capture replaced this
    /// one. Returns the thread that waits for the capture; none once the launcher is closed, or
    /// when the request only asked a running scrolling capture or recording to finish.
    pub fn start(self: &Arc<Self>, task: impl Into<Task>) -> Option<JoinHandle<()>> {
        // Planning and stopping under one lock: a replaced capture whose process is not
        // started yet sees it is replaced when it registers, and stops itself.
        let (plan, stopped) = {
            let mut launch = lock(&self.launch);
            let plan = match launch.begin(task)? {
                Request::Start(plan) => plan,
                Request::Finish(id) => {
                    drop(launch);
                    if let Err(error) = self.finish(id) {
                        show_failure("Cannot stop the running capture", &format!("{error:#}"));
                    }
                    return None;
                }
            };
            let stopped = plan.replaces.map_or(Ok(()), |old| self.stop(old));
            (plan, stopped)
        };
        if let Err(error) = stopped {
            show_failure("Cannot stop the running capture", &format!("{error:#}"));
        }
        let launcher = Arc::clone(self);
        Some(std::thread::spawn(move || {
            let result = launcher.capture(&plan);
            let current = lock(&launcher.launch).end(plan.id);
            if let Err(error) = result
                && current
            {
                show_failure(failure_title(plan.task), &format!("{error:#}"));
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

    /// Asks capture `id` on its stdin to finish early. Fails when its process is not there: not
    /// started yet, or just ended.
    fn finish(&self, id: u64) -> Result<()> {
        self.tell(id, FINISH)
    }

    /// Asks the running recording to pause, or to resume when paused. Fails when no recording
    /// runs.
    pub fn pause(&self) -> Result<()> {
        self.tell_recording(PAUSE)
    }

    /// Asks the running recording to stop and save. Fails when no recording runs.
    pub fn stop_recording(&self) -> Result<()> {
        self.tell_recording(FINISH)
    }

    /// Writes `line` to the stdin of the running recording.
    fn tell_recording(&self, line: &str) -> Result<()> {
        let running = lock(&self.launch).running;
        match running {
            Some(Running {
                id,
                task: Task::Record(_),
            }) => self.tell(id, line),
            _ => Err(anyhow!("no recording runs")),
        }
    }

    /// Writes `line` to the stdin of capture `id`. Fails when its process is not there: not
    /// started yet, or just ended.
    fn tell(&self, id: u64, line: &str) -> Result<()> {
        let mut children = lock(&self.children);
        let child = children
            .get_mut(&id)
            .context("the capture is starting or ending; press again if it still runs")?;
        child
            .stdin
            .as_mut()
            .context("the capture takes no requests")?
            .write_all(format!("{line}\n").as_bytes())
            .context("cannot pass the request to the capture")
    }

    /// Runs the capture process `plan` describes to its end.
    fn capture(&self, plan: &Plan) -> Result<()> {
        let id = plan.id;
        let stdin = match finishes_on_request(plan.task) {
            true => Stdio::piped(),
            false => Stdio::null(),
        };
        let mut child = Command::new(&self.exe)
            .args(&plan.args)
            .stdin(stdin)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("cannot start {}", self.exe.display()))?;
        let stderr = child.stderr.take();
        let replaced = {
            let launch = lock(&self.launch);
            lock(&self.children).insert(id, child);
            !launch.running.is_some_and(|running| running.id == id)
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

/// The launchers the tray and the global shortcuts share: one for the captures and screen tools,
/// which run one at a time, and one for a recording beside them.
pub struct Launchers {
    pub captures: Arc<Launcher>,
    pub recordings: Arc<Launcher>,
}

impl Launchers {
    /// Launchers of the pv_scatto executable `exe`.
    pub fn new(exe: PathBuf) -> Self {
        Self {
            captures: Arc::new(Launcher::new(exe.clone())),
            recordings: Arc::new(Launcher::new(exe)),
        }
    }

    /// The launcher that runs `task`.
    fn of(&self, task: Task) -> &Arc<Launcher> {
        match task {
            Task::Record(_) => &self.recordings,
            Task::Capture(_) | Task::Tool(_) => &self.captures,
        }
    }

    /// Starts `task` on its launcher, as [`Launcher::start`] does.
    pub fn start(&self, task: impl Into<Task>) -> Option<JoinHandle<()>> {
        let task = task.into();
        self.of(task).start(task)
    }

    /// The delay of the next captures and recordings.
    pub fn delay(&self) -> u32 {
        self.captures.delay()
    }

    pub fn set_delay(&self, delay: u32) {
        self.captures.set_delay(delay);
        self.recordings.set_delay(delay);
    }

    /// Refuses every capture and recording from now on, if neither a capture nor a recording
    /// runs; returns whether it did. While one runs, both stay open.
    pub fn close(&self) -> bool {
        let mut recordings = lock(&self.recordings.launch);
        let mut captures = lock(&self.captures.launch);
        if recordings.running.is_some() || captures.running.is_some() {
            return false;
        }
        recordings.close() && captures.close()
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;
    use std::path::Path;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::mode::{Record, Scroll, Tool, Whole};
    use crate::test_support::{fake_pv_scatto, scratch, size, wait_for_args};

    #[test]
    fn a_capture_passes_its_delay_only_when_there_is_one() {
        assert_eq!(capture_args(Mode::Region.into(), 0), ["region"]);
        assert_eq!(
            capture_args(Mode::Fixed(size(640, 480)).into(), 5),
            ["fixed", "640", "480", "--delay", "5"]
        );
    }

    #[test]
    fn a_tool_takes_no_delay_and_replaces_the_running_capture() -> Result<()> {
        let mut launch = Launch {
            delay: 3,
            ..Launch::default()
        };
        let region = started(launch.begin(Mode::Region))?;
        let ruler = started(launch.begin(Tool::Ruler))?;
        assert_eq!(ruler.args, ["ruler"]);
        assert_eq!(ruler.replaces, Some(region.id));
        assert!(!finishes_on_request(Tool::Ruler.into()));
        assert_eq!(failure_title(Tool::Ruler.into()), "The screen tool failed");
        assert_eq!(failure_title(Mode::Region.into()), "Capture failed");
        Ok(())
    }

    /// The capture `request` starts.
    fn started(request: Option<Request>) -> Result<Plan> {
        match request {
            Some(Request::Start(plan)) => Ok(plan),
            other => Err(anyhow!("{other:?} starts nothing")),
        }
    }

    fn running_id(launch: &Launch) -> Option<u64> {
        launch.running.map(|running| running.id)
    }

    #[test]
    fn a_new_capture_replaces_the_running_one_and_only_the_last_one_counts() -> Result<()> {
        let mut launch = Launch {
            delay: 3,
            ..Launch::default()
        };
        let first = started(launch.begin(Mode::Whole(Whole::Pick)))?;
        assert_eq!(
            first,
            Plan {
                id: 1,
                task: Mode::Whole(Whole::Pick).into(),
                args: vec!["pick".to_owned(), "--delay".to_owned(), "3".to_owned()],
                replaces: None,
            }
        );
        let second = started(launch.begin(Mode::Region))?;
        assert_eq!(second.replaces, Some(first.id));
        assert!(!launch.end(first.id), "the replaced capture does not count");
        assert_eq!(running_id(&launch), Some(second.id));
        assert!(launch.end(second.id));
        assert_eq!(running_id(&launch), None);
        let third = started(launch.begin(Mode::Region))?;
        assert_eq!(third.replaces, None);
        Ok(())
    }

    #[test]
    fn only_a_scrolling_capture_takes_a_request_to_finish() {
        assert!(finishes_on_request(Mode::Scroll(Scroll::Page).into()));
        assert!(finishes_on_request(Mode::Scroll(Scroll::Here).into()));
        assert!(!finishes_on_request(Mode::Whole(Whole::Pick).into()));
        assert!(!finishes_on_request(Mode::Region.into()));
    }

    #[test]
    fn a_scrolling_request_finishes_a_running_scrolling_capture_and_others_replace_it() -> Result<()>
    {
        let mut launch = Launch::default();
        let page = started(launch.begin(Mode::Scroll(Scroll::Page)))?;
        assert_eq!(
            launch.begin(Mode::Scroll(Scroll::Here)),
            Some(Request::Finish(page.id))
        );
        assert_eq!(
            launch.begin(Mode::Scroll(Scroll::Page)),
            Some(Request::Finish(page.id))
        );
        let region = started(launch.begin(Mode::Region))?;
        assert_eq!(region.replaces, Some(page.id));
        let here = started(launch.begin(Mode::Scroll(Scroll::Here)))?;
        assert_eq!(here.replaces, Some(region.id));
        Ok(())
    }

    #[test]
    fn closing_waits_for_the_running_capture_and_then_refuses_new_ones() -> Result<()> {
        let mut launch = Launch::default();
        let running = started(launch.begin(Mode::Region))?;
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
    fn the_scrolling_hotkey_again_asks_the_capture_to_finish() -> Result<()> {
        let dir = scratch("launcher-finish")?;
        std::fs::create_dir_all(&dir)?;
        let launcher = recording_launcher(&dir)?;
        let scroll = launcher.start(Mode::Scroll(Scroll::Here));
        wait_for_args(&dir, "scroll-here\n");
        assert!(launcher.start(Mode::Scroll(Scroll::Here)).is_none());
        join(scroll)?;
        assert_eq!(
            std::fs::read_to_string(dir.join("args"))?,
            "scroll-here\nstopped stop\n"
        );
        assert!(!launcher.busy());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn asking_a_capture_that_is_not_running_to_finish_fails() -> Result<()> {
        let dir = scratch("launcher-finish-none")?;
        std::fs::create_dir_all(&dir)?;
        let launcher = recording_launcher(&dir)?;
        assert!(launcher.finish(42).is_err());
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
        wait_for_args(&dir, "pick\n");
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

    #[test]
    fn a_recording_request_stops_a_running_recording_and_does_not_finish_a_scroll() -> Result<()> {
        let mut launch = Launch {
            delay: 3,
            ..Launch::default()
        };
        let region = started(launch.begin(Record::Region))?;
        assert_eq!(region.args, ["record-region", "--delay", "3"]);
        assert_eq!(
            launch.begin(Record::Screen),
            Some(Request::Finish(region.id))
        );
        let scroll = started(launch.begin(Mode::Scroll(Scroll::Page)))?;
        assert_eq!(scroll.replaces, Some(region.id));
        let window = started(launch.begin(Record::Window))?;
        assert_eq!(window.replaces, Some(scroll.id));
        assert_eq!(failure_title(Record::Window.into()), "Recording failed");
        Ok(())
    }

    #[test]
    fn a_capture_taken_while_recording_leaves_the_recording_running() -> Result<()> {
        let dir = scratch("launchers-record")?;
        std::fs::create_dir_all(&dir)?;
        let launchers = Launchers::new(fake_pv_scatto(&dir)?);
        launchers.set_delay(2);
        assert_eq!(launchers.delay(), 2);
        launchers.set_delay(0);
        let recording = launchers.start(Record::Region);
        wait_for_args(&dir, "record-region\n");
        join(launchers.start(Mode::Whole(Whole::Window)))?;
        assert!(launchers.recordings.busy(), "the recording still runs");
        assert!(!launchers.close(), "a recording runs");
        launchers.recordings.pause()?;
        wait_for_args(&dir, "record-region\nwindow\ngot pause\n");
        assert!(launchers.start(Record::Screen).is_none());
        join(recording)?;
        assert_eq!(
            std::fs::read_to_string(dir.join("args"))?,
            "record-region\nwindow\ngot pause\ngot stop\n"
        );
        let again = launchers.start(Record::Window);
        wait_for_args(
            &dir,
            "record-region\nwindow\ngot pause\ngot stop\nrecord-window\n",
        );
        launchers.recordings.stop_recording()?;
        join(again)?;
        assert!(
            launchers.recordings.stop_recording().is_err(),
            "no recording runs"
        );
        assert!(launchers.recordings.pause().is_err(), "no recording runs");
        assert!(launchers.close());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_running_capture_keeps_recordings_open_too() -> Result<()> {
        let dir = scratch("launchers-close")?;
        std::fs::create_dir_all(&dir)?;
        let launchers = Launchers::new(fake_pv_scatto(&dir)?);
        let scroll = launchers.start(Mode::Scroll(Scroll::Page));
        wait_for_args(&dir, "scroll-page\n");
        assert!(!launchers.close(), "a capture runs");
        let recording = launchers.start(Record::Screen);
        assert!(recording.is_some(), "recordings stay open");
        wait_for_args(&dir, "scroll-page\nrecord-screen\n");
        launchers.recordings.stop_recording()?;
        join(recording)?;
        assert!(
            launchers.start(Mode::Scroll(Scroll::Page)).is_none(),
            "it finishes the scroll"
        );
        join(scroll)?;
        assert!(launchers.close());
        assert!(
            launchers.start(Record::Screen).is_none(),
            "recordings closed"
        );
        assert!(
            launchers.start(Mode::Whole(Whole::Window)).is_none(),
            "captures closed"
        );
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
