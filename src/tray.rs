//! The resident tray app: a StatusNotifierItem with a menu of every capture mode, a delay, the
//! settings and the screenshot folder, plus the global shortcuts. Only one runs per session, and
//! it restarts itself when its executable is upgraded. Captures and recordings run through the
//! [`Launchers`]; while a recording runs, the icon turns into a record mark and the menu offers to
//! stop or pause it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use anyhow::{Context, Result};
use ksni::blocking::TrayMethods;
use ksni::menu::{RadioGroup, RadioItem, StandardItem, Submenu};
use ksni::{Icon, MenuItem};
use zbus::fdo::{RequestNameFlags, RequestNameReply};

use crate::detached;
use crate::export::{AfterCapture, EDIT_STDIN};
use crate::geometry::Size;
use crate::icon::{self, TRAY_ICON};
use crate::install::APP_ID;
use crate::launcher::{Launchers, show_failure};
use crate::mode::{FIXED_SIZE, Mode, Record, Scroll, Task, Tool, Whole};
use crate::output::format::{Format, Quality};
use crate::overlay::guides::Tint;
use crate::overlay::selection::OnRelease;
use crate::record::encoder::Codec;
use crate::settings::{self, Settings};
use crate::shortcuts;
use crate::tools::{history, pin};
use crate::upgrade;

/// The delays the menu offers, in seconds; the first is no delay.
const DELAYS: [u32; 4] = [0, 3, 5, 10];
/// The fixed region sizes the menu offers after the shortcut's [`FIXED_SIZE`].
const FIXED_SIZES: [(u32, u32); 4] = [(800, 600), (1024, 768), (1280, 720), (1920, 1080)];

/// The icon while a recording runs, from the icon theme.
const RECORDING_ICON: &str = "media-record";
/// How often the tray looks whether a recording started or ended, to change its icon and menu.
const RECORDING_POLL: Duration = Duration::from_millis(500);

/// The tray icon and its menu.
struct Tray {
    launchers: Arc<Launchers>,
    /// The pv_scatto executable, which opens the editor on a chosen image.
    exe: PathBuf,
    folder: PathBuf,
    quit: Sender<()>,
    /// The icon for a panel that cannot find [`TRAY_ICON`] in the icon theme.
    pixmaps: Vec<Icon>,
    /// Where the settings the Settings menu changes are kept.
    settings_file: PathBuf,
    /// The settings as in the file; none when it could not be read.
    settings: Option<Settings>,
}

impl Tray {
    fn capture_item(task: impl Into<Task>) -> MenuItem<Self> {
        let task = task.into();
        StandardItem {
            label: task.label(),
            activate: Box::new(move |tray: &mut Self, _| {
                tray.launchers.start(task);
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

    /// The screen tools: the frozen-screen ones run like a capture, a pin and the history open
    /// windows of their own.
    fn tools_menu() -> MenuItem<Self> {
        let window = |label: &str, open: fn(&Self)| -> MenuItem<Self> {
            StandardItem {
                label: label.to_owned(),
                activate: Box::new(move |tray: &mut Self, _| open(tray)),
                ..Default::default()
            }
            .into()
        };
        let tools = Tool::ALL.map(Self::capture_item);
        Submenu {
            label: "Screen tools".to_owned(),
            submenu: tools
                .into_iter()
                .chain([
                    window("Pin an image to the screen...", |tray| {
                        detached::open_chosen(
                            tray.exe.clone(),
                            pin::WORD,
                            "Pin an image to the screen",
                        );
                    }),
                    window("Capture history", |tray| {
                        detached::launch(&tray.exe, &[history::WORD], "the capture history");
                    }),
                ])
                .collect(),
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

    /// What to record; while a recording runs, stopping or pausing it instead.
    fn record_menu(&self) -> MenuItem<Self> {
        if !self.launchers.recordings.busy() {
            return Submenu {
                label: "Record the screen".to_owned(),
                submenu: Record::ALL.map(Self::capture_item).into(),
                ..Default::default()
            }
            .into();
        }
        let ask = |label: &str, what: &'static str, ask: fn(&Self) -> Result<()>| {
            StandardItem {
                label: label.to_owned(),
                activate: Box::new(move |tray: &mut Self, _| {
                    if let Err(error) = ask(tray) {
                        show_failure(what, &format!("{error:#}"));
                    }
                }),
                ..Default::default()
            }
            .into()
        };
        Submenu {
            label: "Recording".to_owned(),
            submenu: vec![
                ask(
                    "Stop and save the recording",
                    "Cannot stop the recording",
                    |tray| tray.launchers.recordings.stop_recording(),
                ),
                ask(
                    "Pause or resume the recording",
                    "Cannot pause the recording",
                    |tray| tray.launchers.recordings.pause(),
                ),
            ],
            ..Default::default()
        }
        .into()
    }

    fn delay_menu(&self) -> MenuItem<Self> {
        let delay = self.launchers.delay();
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
                            tray.launchers.set_delay(seconds);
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

/// The save formats the Settings menu offers, with their labels.
const FORMAT_CHOICES: [(Format, &str); 6] = [
    (Format::Png, "Save as PNG"),
    (Format::Jpeg, "Save as JPEG"),
    (Format::WebP, "Save as WebP"),
    (Format::Bmp, "Save as BMP"),
    (Format::Gif, "Save as GIF"),
    (Format::Tiff, "Save as TIFF"),
];

/// The JPEG qualities the Settings menu offers, with their labels; the settings file takes any
/// from 1 to 100.
const QUALITY_CHOICES: [(Quality, &str); 5] = [
    (quality(70), "JPEG quality 70"),
    (quality(80), "JPEG quality 80"),
    (quality(90), "JPEG quality 90"),
    (quality(95), "JPEG quality 95"),
    (quality(100), "JPEG quality 100"),
];

/// The JPEG quality `value`, checked when the program is compiled.
const fn quality(value: u8) -> Quality {
    match Quality::new(value) {
        Some(quality) => quality,
        None => panic!("a JPEG quality is 1 to 100"),
    }
}

/// The region choices the Settings menu offers, with their labels.
const REGION_CHOICES: [(OnRelease, &str); 2] = [
    (OnRelease::Capture, "Region: capture on release"),
    (OnRelease::Adjust, "Region: adjust before capture"),
];

/// The after-capture choices the Settings menu offers, with their labels.
const AFTER_CHOICES: [(AfterCapture, &str); 2] = [
    (AfterCapture::Editor, "After capture: open the editor"),
    (AfterCapture::Save, "After capture: save and copy"),
];

/// The guide line choices the Settings menu offers, with their labels.
const GUIDE_CHOICES: [(Tint, &str); 2] = [
    (Tint::Lightness, "Guide lines: lightness"),
    (Tint::Hue, "Guide lines: hue"),
];

/// The recording frame rates the Settings menu offers, with their labels; the settings file
/// takes any from 1 to 60.
const FPS_CHOICES: [(u32, &str); 5] = [
    (10, "Recording: 10 frames a second"),
    (15, "Recording: 15 frames a second"),
    (24, "Recording: 24 frames a second"),
    (30, "Recording: 30 frames a second"),
    (60, "Recording: 60 frames a second"),
];

/// The recording codecs the Settings menu offers, with their labels.
const CODEC_CHOICES: [(Codec, &str); 2] = [
    (Codec::Av1, "Recording: AV1, the smallest files"),
    (Codec::H264, "Recording: H.264, plays everywhere"),
];

/// The pointer highlight choices the Settings menu offers, with their labels.
const HIGHLIGHT_CHOICES: [(bool, &str); 2] = [
    (true, "Recording: highlight the pointer and clicks"),
    (false, "Recording: plain pointer"),
];

impl Tray {
    /// The settings in `file`; none, after saying why, when they cannot be read.
    fn read_settings(file: &Path) -> Option<Settings> {
        match settings::load(file) {
            Ok(settings) => Some(settings),
            Err(error) => {
                show_failure("Cannot read the settings", &format!("{error:#}"));
                None
            }
        }
    }

    /// A radio group of `choices` with `now` checked, whose pick `set`s that choice in the
    /// settings file. Without settings (`now` is none) its entries are greyed out and none is
    /// checked.
    fn choice<T: PartialEq + Copy + Send + Sync + 'static>(
        choices: &'static [(T, &'static str)],
        now: Option<T>,
        set: fn(&mut Settings, T),
    ) -> MenuItem<Self> {
        let options = choices.iter().map(|(_, label)| RadioItem {
            label: (*label).to_owned(),
            enabled: now.is_some(),
            ..Default::default()
        });
        RadioGroup {
            selected: choices
                .iter()
                .position(|(choice, _)| Some(*choice) == now)
                // An index past the options checks none of them.
                .unwrap_or(choices.len()),
            select: Box::new(move |tray: &mut Self, index, _| {
                if let Some(&(choice, _)) = choices.get(index) {
                    tray.change(|settings| set(settings, choice));
                }
            }),
            options: options.collect(),
        }
        .into()
    }

    /// The Settings submenu: what follows a capture, the region choice and the guide line choice.
    fn settings_menu(&self) -> MenuItem<Self> {
        let now = self.settings;
        Submenu {
            label: "Settings".to_owned(),
            submenu: vec![
                Self::choice(&AFTER_CHOICES, now.map(|s| s.after_capture), |s, after| {
                    s.after_capture = after;
                }),
                MenuItem::Separator,
                Self::choice(
                    &FORMAT_CHOICES,
                    now.map(|s| s.encoding.format),
                    |s, format| {
                        s.encoding.format = format;
                    },
                ),
                Self::choice(
                    &QUALITY_CHOICES,
                    now.map(|s| s.encoding.jpeg_quality),
                    |s, quality| s.encoding.jpeg_quality = quality,
                ),
                MenuItem::Separator,
                Self::choice(&REGION_CHOICES, now.map(|s| s.region), |s, region| {
                    s.region = region;
                }),
                MenuItem::Separator,
                Self::choice(&GUIDE_CHOICES, now.map(|s| s.guides), |s, guides| {
                    s.guides = guides;
                }),
                MenuItem::Separator,
                Self::choice(&FPS_CHOICES, now.map(|s| s.record_fps), |s, fps| {
                    s.record_fps = fps;
                }),
                MenuItem::Separator,
                Self::choice(&CODEC_CHOICES, now.map(|s| s.record_codec), |s, codec| {
                    s.record_codec = codec;
                }),
                MenuItem::Separator,
                Self::choice(
                    &HIGHLIGHT_CHOICES,
                    now.map(|s| s.record_highlight),
                    |s, on| {
                        s.record_highlight = on;
                    },
                ),
            ],
            ..Default::default()
        }
        .into()
    }

    /// Applies `edit` to the settings file, keeping the other settings.
    fn change(&mut self, edit: impl FnOnce(&mut Settings)) {
        let saved = settings::load(&self.settings_file).and_then(|mut settings| {
            edit(&mut settings);
            settings::save(&self.settings_file, settings).map(|()| settings)
        });
        match saved {
            Ok(settings) => self.settings = Some(settings),
            Err(error) => show_failure("Cannot save the settings", &format!("{error:#}")),
        }
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        APP_ID.to_owned()
    }

    fn title(&self) -> String {
        match self.launchers.recordings.busy() {
            true => format!("{APP_ID}: recording"),
            false => APP_ID.to_owned(),
        }
    }

    fn icon_name(&self) -> String {
        match self.launchers.recordings.busy() {
            true => RECORDING_ICON.to_owned(),
            false => TRAY_ICON.to_owned(),
        }
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        self.pixmaps.clone()
    }

    /// A left click captures a region.
    fn activate(&mut self, _x: i32, _y: i32, _token: Option<String>) {
        self.launchers.start(Mode::Region);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            Self::capture_item(Mode::Whole(Whole::Window)),
            Self::capture_item(Mode::Whole(Whole::Pick)),
            Self::capture_item(Mode::Region),
            Self::planned_item("Capture a freehand region"),
            Self::capture_item(Mode::Whole(Whole::Screen)),
            Self::capture_item(Mode::Scroll(Scroll::Page)),
            Self::capture_item(Mode::Scroll(Scroll::Here)),
            Self::fixed_menu(),
            Self::capture_item(Mode::Repeat),
            self.record_menu(),
            Self::tools_menu(),
            MenuItem::Separator,
            self.delay_menu(),
            self.settings_menu(),
            StandardItem {
                label: "Open an image in the editor...".to_owned(),
                activate: Box::new(|tray: &mut Self, _| {
                    detached::open_chosen(
                        tray.exe.clone(),
                        EDIT_STDIN[0],
                        "Open an image in the editor",
                    );
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Open the screenshot folder".to_owned(),
                activate: Box::new(|tray: &mut Self, _| detached::open_folder(&tray.folder)),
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

/// The D-Bus name the running tray holds, so a second one knows it is there.
const BUS_NAME: &str = "io.github.pavver.pv_scatto";

/// Runs the tray until Quit; `exe` is the pv_scatto executable, `folder` the screenshot folder
/// and `settings_file` the settings the Settings menu changes. When a tray already runs in this
/// session, says so and returns. When the executable is replaced on disk, gives up the bus name
/// and runs the new one in this process.
pub fn run(exe: PathBuf, folder: PathBuf, settings_file: PathBuf) -> Result<()> {
    let connection = zbus::block_on(zbus::Connection::session())
        .context("cannot connect to the D-Bus session bus")?;
    if !claim_name(&connection)? {
        println!("pv_scatto is already running in the tray");
        return Ok(());
    }
    let launchers = Arc::new(Launchers::new(exe.clone()));
    let (quit, quitting) = channel();
    let tray = Tray {
        launchers: Arc::clone(&launchers),
        exe,
        folder,
        quit,
        pixmaps: icon::pixmaps()?,
        settings: Tray::read_settings(&settings_file),
        settings_file,
    };
    let handle = tray.spawn().context("cannot show the tray icon")?;
    let watched = Arc::clone(&launchers);
    std::thread::spawn(move || follow_recording(&watched, &handle));
    let listener = Arc::clone(&launchers);
    std::thread::spawn(move || {
        if let Err(error) = shortcuts::listen(&listener) {
            show_failure("Global shortcuts are off", &format!("{error:#}"));
        }
    });
    let link = Path::new(upgrade::SELF_EXE);
    match upgrade::until_quit_or_replaced(&quitting, upgrade::POLL, link, || launchers.close())? {
        None => Ok(()),
        Some(exe) => Err(restart(&connection, &exe)),
    }
}

/// Refreshes the icon and menu of the tray `handle` shows whenever a recording starts or ends,
/// until the tray service is gone.
fn follow_recording(launchers: &Launchers, handle: &ksni::blocking::Handle<Tray>) {
    let mut recording = false;
    loop {
        std::thread::sleep(RECORDING_POLL);
        let now = launchers.recordings.busy();
        if now != recording {
            recording = now;
            if handle.update(|_| ()).is_none() {
                return;
            }
        }
    }
}

/// Takes the tray's bus name; false when another tray holds it.
fn claim_name(connection: &zbus::Connection) -> Result<bool> {
    // Neither replace a running tray nor wait in line behind it.
    let flags = RequestNameFlags::DO_NOT_QUEUE;
    match zbus::block_on(connection.request_name_with_flags(BUS_NAME, flags)) {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => Ok(true),
        Ok(RequestNameReply::InQueue | RequestNameReply::Exists) | Err(zbus::Error::NameTaken) => {
            Ok(false)
        }
        Err(error) => Err(error).context("cannot take the pv_scatto D-Bus name"),
    }
}

/// Gives up the bus name, so the new tray can take it, and runs `exe` in this process; returns
/// only why that failed.
fn restart(connection: &zbus::Connection, exe: &Path) -> anyhow::Error {
    if let Err(error) = zbus::block_on(connection.release_name(BUS_NAME)) {
        return anyhow::Error::new(error).context("cannot give up the pv_scatto D-Bus name");
    }
    let error = upgrade::reexec(exe);
    show_failure("pv_scatto was upgraded", &format!("{error:#}"));
    error
}

#[cfg(test)]
mod tests {
    use anyhow::anyhow;

    use super::*;
    use crate::test_support::{fake_pv_scatto, scratch, wait_for_args, wait_until};

    fn recording_launcher(dir: &Path) -> Result<Arc<Launchers>> {
        Ok(Arc::new(Launchers::new(fake_pv_scatto(dir)?)))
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

    fn tray(launcher: &Arc<Launchers>, dir: &Path) -> Tray {
        let (quit, _quitting) = channel();
        Tray {
            launchers: Arc::clone(launcher),
            exe: dir.join("fake_pv_scatto"),
            folder: dir.to_owned(),
            quit,
            pixmaps: Vec::new(),
            settings_file: dir.join("settings.conf"),
            settings: Some(Settings::default()),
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
            "Capture a scrolling window from the top".to_owned(),
            "Capture a scrolling window from here".to_owned(),
            format!("Capture a fixed-size region > {fixed}"),
            "Repeat the last capture".to_owned(),
            "Record the screen > Record a region | Record a window | Record the active monitor"
                .to_owned(),
            "Screen tools > Pick a screen colour | Measure on the screen | Magnify the screen \
             | Pin an image to the screen... | Capture history"
                .to_owned(),
            "-".to_owned(),
            "Delay > No delay, 3 seconds, 5 seconds*, 10 seconds".to_owned(),
            format!("Settings > {SETTINGS_DEFAULT}"),
            "Open an image in the editor...".to_owned(),
            "Open the screenshot folder".to_owned(),
            "-".to_owned(),
            "Quit".to_owned(),
        ];
        assert_eq!(describe(&ksni::Tray::menu(&tray)), want);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    /// The Settings submenu with the default settings.
    const SETTINGS_DEFAULT: &str = "After capture: open the editor*, After capture: save and copy \
        | - | Save as PNG*, Save as JPEG, Save as WebP, Save as BMP, Save as GIF, Save as TIFF \
        | JPEG quality 70, JPEG quality 80, JPEG quality 90*, JPEG quality 95, JPEG quality 100 \
        | - | Region: capture on release*, Region: adjust before capture | - \
        | Guide lines: lightness*, Guide lines: hue | - \
        | Recording: 10 frames a second, Recording: 15 frames a second, \
        Recording: 24 frames a second, Recording: 30 frames a second*, \
        Recording: 60 frames a second | - \
        | Recording: AV1, the smallest files*, Recording: H.264, plays everywhere | - \
        | Recording: highlight the pointer and clicks*, Recording: plain pointer";

    #[test]
    fn a_running_recording_turns_the_icon_red_and_the_menu_stops_it() -> Result<()> {
        let dir = scratch("tray-recording")?;
        std::fs::create_dir_all(&dir)?;
        let launchers = recording_launcher(&dir)?;
        let mut tray = tray(&launchers, &dir);
        let menu = ksni::Tray::menu(&tray);
        let Some(MenuItem::Submenu(record)) = menu.get(9) else {
            return Err(anyhow!("no record submenu"));
        };
        let Some(MenuItem::Standard(window)) = record.submenu.get(1) else {
            return Err(anyhow!("no window recording entry"));
        };
        (window.activate)(&mut tray, None);
        wait_for_args(&dir, "record-window\n");
        assert_eq!(ksni::Tray::icon_name(&tray), "media-record");
        assert_eq!(ksni::Tray::title(&tray), "pv_scatto: recording");
        let MenuItem::Submenu(running) = tray.record_menu() else {
            return Err(anyhow!("the recording menu is not a submenu"));
        };
        assert_eq!(running.label, "Recording");
        assert_eq!(
            describe(&running.submenu),
            [
                "Stop and save the recording",
                "Pause or resume the recording"
            ]
        );
        let [MenuItem::Standard(stop), MenuItem::Standard(pause)] = &running.submenu[..] else {
            return Err(anyhow!("not two entries"));
        };
        (pause.activate)(&mut tray, None);
        (stop.activate)(&mut tray, None);
        assert!(wait_until(|| !launchers.recordings.busy()));
        assert_eq!(
            std::fs::read_to_string(dir.join("args"))?,
            "record-window\ngot pause\ngot stop\n"
        );
        assert_eq!(ksni::Tray::icon_name(&tray), "pv_scatto-symbolic");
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
        let Some(MenuItem::Submenu(fixed)) = menu.get(7) else {
            return Err(anyhow!("no fixed-size submenu"));
        };
        let Some(MenuItem::Standard(item)) = fixed.submenu.get(1) else {
            return Err(anyhow!("no second fixed size"));
        };
        (item.activate)(&mut tray, None);
        assert!(wait_until(|| !launcher.captures.busy()));
        let recorded = std::fs::read_to_string(dir.join("args"))?;
        assert_eq!(recorded, "fixed 800 600\n");
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_screen_tool_entry_starts_its_tool() -> Result<()> {
        let dir = scratch("tray-tool")?;
        std::fs::create_dir_all(&dir)?;
        let launcher = recording_launcher(&dir)?;
        launcher.set_delay(3);
        let mut tray = tray(&launcher, &dir);
        let menu = ksni::Tray::menu(&tray);
        let Some(MenuItem::Submenu(tools)) = menu.get(10) else {
            return Err(anyhow!("no screen tools submenu"));
        };
        let Some(MenuItem::Standard(item)) = tools.submenu.get(1) else {
            return Err(anyhow!("no ruler entry"));
        };
        (item.activate)(&mut tray, None);
        assert!(wait_until(|| !launcher.captures.busy()));
        assert_eq!(std::fs::read_to_string(dir.join("args"))?, "ruler\n");
        std::fs::remove_file(dir.join("args"))?;
        let Some(MenuItem::Standard(history)) = tools.submenu.get(4) else {
            return Err(anyhow!("no history entry"));
        };
        (history.activate)(&mut tray, None);
        wait_for_args(&dir, "history\n");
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
        assert_eq!(ksni::Tray::icon_name(&tray), "pv_scatto-symbolic");
        ksni::Tray::activate(&mut tray, 0, 0, None);
        assert!(wait_until(|| !launcher.captures.busy()));
        assert_eq!(std::fs::read_to_string(dir.join("args"))?, "region\n");
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn the_tray_carries_the_icon_for_a_panel_without_the_theme_icon() -> Result<()> {
        let dir = scratch("tray-pixmap")?;
        std::fs::create_dir_all(&dir)?;
        let mut tray = tray(&recording_launcher(&dir)?, &dir);
        tray.pixmaps = icon::pixmaps()?;
        let sizes: Vec<_> = ksni::Tray::icon_pixmap(&tray)
            .iter()
            .map(|icon| icon.width)
            .collect();
        assert_eq!(sizes, [16, 22, 32, 48]);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    /// The radio groups of the Settings menu of `tray`.
    fn settings_groups(tray: &Tray) -> Result<Vec<RadioGroup<Tray>>> {
        let MenuItem::Submenu(menu) = tray.settings_menu() else {
            return Err(anyhow!("the settings menu is not a submenu"));
        };
        Ok(menu
            .submenu
            .into_iter()
            .filter_map(|item| match item {
                MenuItem::RadioGroup(group) => Some(group),
                _ => None,
            })
            .collect())
    }

    #[test]
    fn the_settings_menu_writes_each_choice_and_shows_it() -> Result<()> {
        let dir = scratch("tray-settings")?;
        std::fs::create_dir_all(&dir)?;
        let mut tray = tray(&recording_launcher(&dir)?, &dir);
        let [
            after,
            format,
            quality,
            region,
            guides,
            fps,
            codec,
            highlight,
        ] = <[_; 8]>::try_from(settings_groups(&tray)?)
            .map_err(|_| anyhow!("the settings menu holds not eight radio groups"))?;
        (format.select)(&mut tray, 1, None);
        (quality.select)(&mut tray, 0, None);
        (after.select)(&mut tray, 1, None);
        (region.select)(&mut tray, 1, None);
        (guides.select)(&mut tray, 1, None);
        (fps.select)(&mut tray, 1, None);
        (codec.select)(&mut tray, 1, None);
        (highlight.select)(&mut tray, 1, None);
        let saved = settings::load(&tray.settings_file)?;
        assert_eq!((saved.region, saved.guides), (OnRelease::Adjust, Tint::Hue));
        assert_eq!(saved.after_capture, AfterCapture::Save);
        assert_eq!(saved.record_fps, 15);
        assert_eq!(saved.record_codec, Codec::H264);
        assert!(!saved.record_highlight);
        assert_eq!(saved.encoding.format, crate::output::format::Format::Jpeg);
        assert_eq!(saved.encoding.jpeg_quality.get(), 70);
        assert_eq!(
            describe(&[tray.settings_menu()]),
            [
                "Settings > After capture: open the editor, After capture: save and copy* | - \
              | Save as PNG, Save as JPEG*, Save as WebP, Save as BMP, Save as GIF, Save as TIFF \
              | JPEG quality 70*, JPEG quality 80, JPEG quality 90, JPEG quality 95, \
              JPEG quality 100 | - \
              | Region: capture on release, Region: adjust before capture* | - \
              | Guide lines: lightness, Guide lines: hue* | - \
              | Recording: 10 frames a second, Recording: 15 frames a second*, \
              Recording: 24 frames a second, Recording: 30 frames a second, \
              Recording: 60 frames a second | - \
              | Recording: AV1, the smallest files, Recording: H.264, plays everywhere* | - \
              | Recording: highlight the pointer and clicks, Recording: plain pointer*"
            ]
        );
        (region.select)(&mut tray, 0, None);
        let saved = settings::load(&tray.settings_file)?;
        assert_eq!(
            (saved.region, saved.guides),
            (OnRelease::Capture, Tint::Hue)
        );
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn the_tray_starts_with_the_settings_in_the_file() -> Result<()> {
        let dir = scratch("tray-read-settings")?;
        let file = dir.join("settings.conf");
        assert_eq!(Tray::read_settings(&file), Some(Settings::default()));
        let mine = Settings {
            region: OnRelease::Adjust,
            guides: Tint::Hue,
            after_capture: AfterCapture::Save,
            scroll_max_height: 4000,
            ..Settings::default()
        };
        settings::save(&file, mine)?;
        assert_eq!(Tray::read_settings(&file), Some(mine));
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn unreadable_settings_grey_out_the_choices_and_check_none() -> Result<()> {
        let dir = scratch("tray-settings-unread")?;
        std::fs::create_dir_all(&dir)?;
        let mut tray = tray(&recording_launcher(&dir)?, &dir);
        tray.settings = None;
        for group in settings_groups(&tray)? {
            assert!(group.options.iter().all(|option| !option.enabled));
            assert!(group.selected >= group.options.len());
        }
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn the_delay_menu_sets_the_delay_of_the_next_capture() -> Result<()> {
        let dir = scratch("tray-delay")?;
        std::fs::create_dir_all(&dir)?;
        let launcher = recording_launcher(&dir)?;
        let mut tray = tray(&launcher, &dir);
        let MenuItem::Submenu(delay) = tray.delay_menu() else {
            return Err(anyhow!("the delay menu is not a submenu"));
        };
        let Some(MenuItem::RadioGroup(group)) = delay.submenu.first() else {
            return Err(anyhow!("the delay menu holds no radio group"));
        };
        (group.select)(&mut tray, 2, None);
        assert_eq!(launcher.delay(), 5);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
