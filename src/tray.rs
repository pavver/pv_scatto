//! The resident tray app: a StatusNotifierItem with a menu of every capture mode, a delay and the
//! screenshot folder, plus the global shortcuts. Only one runs per session.
//!
//! Each capture runs as a child `pv_scatto <mode>` process: winit lets a process open its event
//! loop only once, so the overlay cannot run twice inside the tray, and a crashed capture leaves
//! the tray running. One capture runs at a time; a request while one runs is ignored.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use anyhow::{Context, Result, anyhow};
use ksni::MenuItem;
use ksni::blocking::TrayMethods;
use ksni::menu::{RadioGroup, RadioItem, StandardItem, Submenu};
use zbus::fdo::{RequestNameFlags, RequestNameReply};

use crate::geometry::Size;
use crate::install::{APP_ID, ICON};
use crate::mode::{FIXED_SIZE, Mode, Whole};
use crate::{notify, shortcuts};

/// The delays the menu offers, in seconds; the first is no delay.
const DELAYS: [u32; 4] = [0, 3, 5, 10];
/// The fixed region sizes the menu offers after the shortcut's [`FIXED_SIZE`].
const FIXED_SIZES: [(u32, u32); 4] = [(800, 600), (1024, 768), (1280, 720), (1920, 1080)];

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

/// The delay for the next captures and whether one is running.
#[derive(Debug, Default)]
struct Launch {
    delay: u32,
    running: bool,
}

impl Launch {
    /// The arguments of a capture of `mode`, which now counts as running; none while another runs.
    fn begin(&mut self, mode: Mode) -> Option<Vec<String>> {
        if self.running {
            return None;
        }
        self.running = true;
        Some(capture_args(mode, self.delay))
    }
}

/// Starts capture processes of the pv_scatto executable, one at a time. The menu and the
/// shortcuts share it.
pub struct Launcher {
    exe: PathBuf,
    launch: Mutex<Launch>,
}

impl Launcher {
    pub fn new(exe: PathBuf) -> Self {
        Self {
            exe,
            launch: Mutex::default(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Launch> {
        // A panic while holding the lock left plain data, still valid.
        self.launch.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn delay(&self) -> u32 {
        self.lock().delay
    }

    fn set_delay(&self, delay: u32) {
        self.lock().delay = delay;
    }

    /// Starts a capture of `mode` unless one is running; a failure is shown as a notification.
    /// Returns the thread that waits for the capture.
    pub fn start(self: &Arc<Self>, mode: Mode) -> Option<JoinHandle<()>> {
        let args = self.lock().begin(mode)?;
        let launcher = Arc::clone(self);
        Some(std::thread::spawn(move || {
            let result = launcher.capture(&args);
            launcher.lock().running = false;
            if let Err(error) = result {
                show_failure("Capture failed", &format!("{error:#}"));
            }
        }))
    }

    /// Runs one capture process to its end.
    fn capture(&self, args: &[String]) -> Result<()> {
        let output = Command::new(&self.exe)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .with_context(|| format!("cannot start {}", self.exe.display()))?;
        if output.status.success() {
            return Ok(());
        }
        Err(anyhow!(failure_reason(output.status, &output.stderr)))
    }
}

/// Shows that `what` failed and why as a notification, or on stderr when even that fails.
fn show_failure(what: &str, reason: &str) {
    if let Err(error) = notify::failure(what, reason) {
        eprintln!("pv_scatto: {what}: {reason} (and the notification failed: {error:#})");
    }
}

/// The tray icon and its menu.
struct Tray {
    launcher: Arc<Launcher>,
    folder: PathBuf,
    quit: Sender<()>,
}

impl Tray {
    fn capture_item(mode: Mode) -> MenuItem<Self> {
        StandardItem {
            label: mode.label(),
            activate: Box::new(move |tray: &mut Self, _| {
                tray.launcher.start(mode);
            }),
            ..Default::default()
        }
        .into()
    }

    /// A function that is planned but not built yet, shown greyed out.
    fn planned_item(label: &str) -> MenuItem<Self> {
        StandardItem {
            label: format!("{label} (planned)"),
            enabled: false,
            ..Default::default()
        }
        .into()
    }

    fn fixed_menu() -> MenuItem<Self> {
        Submenu {
            label: "Capture a fixed-size region".to_owned(),
            submenu: std::iter::once(FIXED_SIZE)
                .chain(
                    FIXED_SIZES
                        .iter()
                        .filter_map(|&(width, height)| Size::new(width, height)),
                )
                .map(|size| Self::capture_item(Mode::Fixed(size)))
                .collect(),
            ..Default::default()
        }
        .into()
    }

    fn delay_menu(&self) -> MenuItem<Self> {
        let delay = self.launcher.delay();
        let options = DELAYS.iter().map(|&seconds| RadioItem {
            label: match seconds {
                0 => "No delay".to_owned(),
                s => format!("{s} seconds"),
            },
            ..Default::default()
        });
        Submenu {
            label: "Delay".to_owned(),
            submenu: vec![
                RadioGroup {
                    selected: DELAYS.iter().position(|&s| s == delay).unwrap_or(0),
                    select: Box::new(|tray: &mut Self, index, _| {
                        if let Some(&seconds) = DELAYS.get(index) {
                            tray.launcher.set_delay(seconds);
                        }
                    }),
                    options: options.collect(),
                }
                .into(),
            ],
            ..Default::default()
        }
        .into()
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        APP_ID.to_owned()
    }

    fn title(&self) -> String {
        APP_ID.to_owned()
    }

    fn icon_name(&self) -> String {
        ICON.to_owned()
    }

    /// A left click captures a region.
    fn activate(&mut self, _x: i32, _y: i32, _token: Option<String>) {
        self.launcher.start(Mode::Region);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            Self::capture_item(Mode::Whole(Whole::Window)),
            Self::capture_item(Mode::Whole(Whole::Pick)),
            Self::capture_item(Mode::Region),
            Self::planned_item("Capture a freehand region"),
            Self::capture_item(Mode::Whole(Whole::Screen)),
            Self::planned_item("Capture a scrolling window"),
            Self::fixed_menu(),
            Self::capture_item(Mode::Repeat),
            Self::planned_item("Record the screen"),
            MenuItem::Separator,
            self.delay_menu(),
            StandardItem {
                label: "Open the screenshot folder".to_owned(),
                activate: Box::new(|tray: &mut Self, _| open_folder(&tray.folder)),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit".to_owned(),
                activate: Box::new(|tray: &mut Self, _| {
                    // The receiver lives as long as the tray runs, so this cannot fail.
                    if tray.quit.send(()).is_err() {
                        std::process::exit(0);
                    }
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// Opens `folder` in the file manager, creating it first.
fn open_folder(folder: &Path) {
    let opened = std::fs::create_dir_all(folder)
        .with_context(|| format!("cannot create {}", folder.display()))
        .and_then(|()| {
            Command::new("xdg-open")
                .arg(folder)
                .spawn()
                .context("cannot run xdg-open")
        });
    match opened {
        // Reap it so it does not stay a zombie.
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(error) => show_failure("Cannot open the screenshot folder", &format!("{error:#}")),
    }
}

/// The D-Bus name the running tray holds, so a second one knows it is there.
const BUS_NAME: &str = "io.github.pavver.pv_scatto";

/// Runs the tray until Quit; `exe` is the pv_scatto executable and `folder` the screenshot
/// folder. When a tray already runs in this session, says so and returns.
pub fn run(exe: PathBuf, folder: PathBuf) -> Result<()> {
    let connection = zbus::block_on(zbus::Connection::session())
        .context("cannot connect to the D-Bus session bus")?;
    // Neither replace a running tray nor wait in line behind it.
    let flags = RequestNameFlags::DO_NOT_QUEUE;
    match zbus::block_on(connection.request_name_with_flags(BUS_NAME, flags)) {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {}
        Ok(RequestNameReply::InQueue | RequestNameReply::Exists) | Err(zbus::Error::NameTaken) => {
            println!("pv_scatto is already running in the tray");
            return Ok(());
        }
        Err(error) => return Err(error).context("cannot take the pv_scatto D-Bus name"),
    }
    let launcher = Arc::new(Launcher::new(exe));
    let (quit, quitting) = channel();
    let tray = Tray {
        launcher: Arc::clone(&launcher),
        folder,
        quit,
    };
    let _handle = tray.spawn().context("cannot show the tray icon")?;
    std::thread::spawn(move || {
        if let Err(error) = shortcuts::listen(&launcher) {
            show_failure("Global shortcuts are off", &format!("{error:#}"));
        }
    });
    quitting
        .recv()
        .context("the tray menu stopped without a quit")
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;

    use super::*;
    use crate::test_support::{scratch, size};

    #[test]
    fn a_capture_passes_its_delay_only_when_there_is_one() {
        assert_eq!(capture_args(Mode::Region, 0), ["region"]);
        assert_eq!(
            capture_args(Mode::Fixed(size(640, 480)), 5),
            ["fixed", "640", "480", "--delay", "5"]
        );
    }

    #[test]
    fn a_second_capture_waits_for_the_first_to_end() {
        let mut launch = Launch {
            delay: 3,
            running: false,
        };
        assert_eq!(
            launch.begin(Mode::Whole(Whole::Screen)),
            Some(vec![
                "full".to_owned(),
                "--delay".to_owned(),
                "3".to_owned()
            ])
        );
        assert_eq!(launch.begin(Mode::Region), None);
        launch.running = false;
        assert!(launch.begin(Mode::Region).is_some());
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

    /// A launcher whose executable writes its arguments to `args` in `dir`.
    fn recording_launcher(dir: &Path) -> Result<Arc<Launcher>> {
        use std::os::unix::fs::PermissionsExt;
        let exe = dir.join("fake_pv_scatto");
        let script = format!("#!/bin/sh\necho \"$@\" > {}\n", dir.join("args").display());
        std::fs::write(&exe, script)?;
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755))?;
        Ok(Arc::new(Launcher::new(exe)))
    }

    /// One line per menu entry: `-` for a separator, `~` before a greyed-out entry, a submenu's
    /// entries after `>`, and a radio group's options with `*` after the selected one.
    fn describe(items: &[MenuItem<Tray>]) -> Vec<String> {
        items
            .iter()
            .map(|item| match item {
                MenuItem::Standard(item) if item.enabled => item.label.clone(),
                MenuItem::Standard(item) => format!("~{}", item.label),
                MenuItem::Separator => "-".to_owned(),
                MenuItem::Submenu(menu) => {
                    format!("{} > {}", menu.label, describe(&menu.submenu).join(" | "))
                }
                MenuItem::RadioGroup(group) => group
                    .options
                    .iter()
                    .enumerate()
                    .map(|(i, option)| {
                        let mark = if i == group.selected { "*" } else { "" };
                        format!("{}{mark}", option.label)
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
                MenuItem::Checkmark(item) => item.label.clone(),
            })
            .collect()
    }

    fn tray(launcher: &Arc<Launcher>, dir: &Path) -> Tray {
        let (quit, _quitting) = channel();
        Tray {
            launcher: Arc::clone(launcher),
            folder: dir.to_owned(),
            quit,
        }
    }

    #[test]
    fn the_menu_lists_every_function_and_greys_out_the_planned_ones() -> Result<()> {
        let dir = scratch("tray-menu")?;
        std::fs::create_dir_all(&dir)?;
        let launcher = recording_launcher(&dir)?;
        launcher.set_delay(5);
        let tray = tray(&launcher, &dir);
        let fixed = "Capture a fixed 640 \u{d7} 480 region | Capture a fixed 800 \u{d7} 600 region \
                     | Capture a fixed 1024 \u{d7} 768 region | Capture a fixed 1280 \u{d7} 720 region \
                     | Capture a fixed 1920 \u{d7} 1080 region";
        let want = [
            "Capture the active window".to_owned(),
            "Pick a window to capture".to_owned(),
            "Capture a region".to_owned(),
            "~Capture a freehand region (planned)".to_owned(),
            "Capture the active monitor".to_owned(),
            "~Capture a scrolling window (planned)".to_owned(),
            format!("Capture a fixed-size region > {fixed}"),
            "Repeat the last capture".to_owned(),
            "~Record the screen (planned)".to_owned(),
            "-".to_owned(),
            "Delay > No delay, 3 seconds, 5 seconds*, 10 seconds".to_owned(),
            "Open the screenshot folder".to_owned(),
            "-".to_owned(),
            "Quit".to_owned(),
        ];
        assert_eq!(describe(&ksni::Tray::menu(&tray)), want);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_menu_entry_starts_its_capture() -> Result<()> {
        let dir = scratch("tray-entry")?;
        std::fs::create_dir_all(&dir)?;
        let launcher = recording_launcher(&dir)?;
        let mut tray = tray(&launcher, &dir);
        let menu = ksni::Tray::menu(&tray);
        let Some(MenuItem::Submenu(fixed)) = menu.get(6) else {
            return Err(anyhow!("no fixed-size submenu"));
        };
        let Some(MenuItem::Standard(item)) = fixed.submenu.get(1) else {
            return Err(anyhow!("no second fixed size"));
        };
        (item.activate)(&mut tray, None);
        for _ in 0..500 {
            if !launcher.lock().running {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let recorded = std::fs::read_to_string(dir.join("args"))?;
        assert_eq!(recorded, "fixed 800 600\n");
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_left_click_captures_a_region_and_the_icon_names_pv_scatto() -> Result<()> {
        let dir = scratch("tray-click")?;
        std::fs::create_dir_all(&dir)?;
        let launcher = recording_launcher(&dir)?;
        let mut tray = tray(&launcher, &dir);
        assert_eq!(ksni::Tray::id(&tray), "pv_scatto");
        assert_eq!(ksni::Tray::title(&tray), "pv_scatto");
        assert_eq!(ksni::Tray::icon_name(&tray), "applets-screenshooter");
        ksni::Tray::activate(&mut tray, 0, 0, None);
        for _ in 0..500 {
            if !launcher.lock().running {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(std::fs::read_to_string(dir.join("args"))?, "region\n");
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn the_delay_menu_sets_the_delay_of_the_next_capture() -> Result<()> {
        let dir = scratch("tray-delay")?;
        std::fs::create_dir_all(&dir)?;
        let launcher = recording_launcher(&dir)?;
        let (quit, _quitting) = channel();
        let mut tray = Tray {
            launcher: Arc::clone(&launcher),
            folder: dir.clone(),
            quit,
        };
        let MenuItem::Submenu(delay) = tray.delay_menu() else {
            return Err(anyhow!("the delay menu is not a submenu"));
        };
        let Some(MenuItem::RadioGroup(group)) = delay.submenu.first() else {
            return Err(anyhow!("the delay menu holds no radio group"));
        };
        (group.select)(&mut tray, 2, None);
        let waiter = launcher.start(Mode::Whole(Whole::Window));
        waiter
            .context("the capture did not start")?
            .join()
            .map_err(|_| anyhow!("the waiter panicked"))?;
        assert_eq!(
            std::fs::read_to_string(dir.join("args"))?,
            "window --delay 5\n"
        );
        let again = launcher
            .start(Mode::Region)
            .context("the launcher is not free again")?;
        again.join().map_err(|_| anyhow!("the waiter panicked"))?;
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
