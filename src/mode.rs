//! The capture modes, screen tools and recording sources: what a user asks for, from the command
//! line, the tray menu or a hotkey.

use crate::geometry::Size;

/// The fixed region size the global shortcut takes, until there are settings to choose it.
pub const FIXED_SIZE: Size = match Size::new(640, 480) {
    Some(size) => size,
    None => panic!("640 x 480 is not empty"),
};

/// A capture taken whole, without a selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whole {
    /// The active monitor.
    Screen,
    /// The active window.
    Window,
    /// The window the user clicks.
    Pick,
}

/// Where a scrolling capture starts; both go down to the end of the window's content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scroll {
    /// The top of the page: the window is scrolled up first.
    Page,
    /// Where the window is scrolled now.
    Here,
}

/// What the user asks to capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// A rectangle drawn on the frozen screen.
    Region,
    /// A frame of this size, positioned on the frozen screen.
    Fixed(Size),
    Whole(Whole),
    /// A window the user picks, scrolled down and stitched into one tall image.
    Scroll(Scroll),
    /// The last capture again: the same area, or the same whole capture.
    Repeat,
}

impl Mode {
    /// The `pv_scatto` subcommand words that run this mode.
    pub fn args(self) -> Vec<String> {
        let word = |word: &str| vec![word.to_owned()];
        match self {
            Self::Region => word("region"),
            Self::Fixed(size) => vec![
                "fixed".to_owned(),
                size.width().to_string(),
                size.height().to_string(),
            ],
            Self::Whole(Whole::Screen) => word("full"),
            Self::Whole(Whole::Window) => word("window"),
            Self::Whole(Whole::Pick) => word("pick"),
            Self::Scroll(Scroll::Page) => word("scroll-page"),
            Self::Scroll(Scroll::Here) => word("scroll-here"),
            Self::Repeat => word("repeat"),
        }
    }

    /// The name of the mode in menus and shortcut settings.
    pub fn label(self) -> String {
        match self {
            Self::Region => "Capture a region".to_owned(),
            Self::Fixed(size) => format!(
                "Capture a fixed {} \u{d7} {} region",
                size.width(),
                size.height()
            ),
            Self::Whole(Whole::Screen) => "Capture the active monitor".to_owned(),
            Self::Whole(Whole::Window) => "Capture the active window".to_owned(),
            Self::Whole(Whole::Pick) => "Pick a window to capture".to_owned(),
            Self::Scroll(Scroll::Page) => "Capture a scrolling window from the top".to_owned(),
            Self::Scroll(Scroll::Here) => "Capture a scrolling window from here".to_owned(),
            Self::Repeat => "Repeat the last capture".to_owned(),
        }
    }
}

/// A screen tool over the frozen active monitor, run one at a time with the captures; as a
/// subcommand, its documentation is the command's help.
#[derive(clap::Subcommand, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Freeze the active monitor and click a pixel to copy its colour; H, R, L or Tab choose
    /// HEX, RGB or HSL first.
    PickColor,
    /// Freeze the active monitor and drag to measure; Shift keeps the line level or upright.
    Ruler,
    /// Freeze the active monitor and look at it zoomed in; the wheel or + and - zoom.
    Magnify,
}

impl Tool {
    /// Every tool, in menu order.
    pub const ALL: [Self; 3] = [Self::PickColor, Self::Ruler, Self::Magnify];

    /// The `pv_scatto` subcommand that runs this tool.
    pub fn word(self) -> &'static str {
        match self {
            Self::PickColor => "pick-color",
            Self::Ruler => "ruler",
            Self::Magnify => "magnify",
        }
    }

    /// The name of the tool in menus and shortcut settings.
    pub fn label(self) -> &'static str {
        match self {
            Self::PickColor => "Pick a screen colour",
            Self::Ruler => "Measure on the screen",
            Self::Magnify => "Magnify the screen",
        }
    }
}

/// What a screen recording shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Record {
    /// A rectangle drawn on the frozen active monitor.
    Region,
    /// A window the user clicks.
    Window,
    /// The active monitor.
    Screen,
}

impl Record {
    /// Every source, in menu order.
    pub const ALL: [Self; 3] = [Self::Region, Self::Window, Self::Screen];

    /// The `pv_scatto` subcommand that records this source.
    pub fn word(self) -> &'static str {
        match self {
            Self::Region => "record-region",
            Self::Window => "record-window",
            Self::Screen => "record-screen",
        }
    }

    /// The name of the recording in menus and shortcut settings.
    pub fn label(self) -> &'static str {
        match self {
            Self::Region => "Record a region",
            Self::Window => "Record a window",
            Self::Screen => "Record the active monitor",
        }
    }
}

/// What the launcher runs: a capture, a screen tool or a screen recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    Capture(Mode),
    Tool(Tool),
    Record(Record),
}

impl From<Mode> for Task {
    fn from(mode: Mode) -> Self {
        Self::Capture(mode)
    }
}

impl From<Tool> for Task {
    fn from(tool: Tool) -> Self {
        Self::Tool(tool)
    }
}

impl From<Record> for Task {
    fn from(record: Record) -> Self {
        Self::Record(record)
    }
}

impl Task {
    /// The `pv_scatto` subcommand words that run this task.
    pub fn args(self) -> Vec<String> {
        match self {
            Self::Capture(mode) => mode.args(),
            Self::Tool(tool) => vec![tool.word().to_owned()],
            Self::Record(record) => vec![record.word().to_owned()],
        }
    }

    /// The name of the task in menus and shortcut settings.
    pub fn label(self) -> String {
        match self {
            Self::Capture(mode) => mode.label(),
            Self::Tool(tool) => tool.label().to_owned(),
            Self::Record(record) => record.label().to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::size;

    #[test]
    fn each_mode_runs_its_own_subcommand() {
        let cases = [
            (Mode::Region, vec!["region"]),
            (Mode::Fixed(size(640, 480)), vec!["fixed", "640", "480"]),
            (Mode::Whole(Whole::Screen), vec!["full"]),
            (Mode::Whole(Whole::Window), vec!["window"]),
            (Mode::Whole(Whole::Pick), vec!["pick"]),
            (Mode::Scroll(Scroll::Page), vec!["scroll-page"]),
            (Mode::Scroll(Scroll::Here), vec!["scroll-here"]),
            (Mode::Repeat, vec!["repeat"]),
        ];
        for (mode, args) in cases {
            assert_eq!(mode.args(), args, "{mode:?}");
        }
    }

    #[test]
    fn a_task_runs_the_subcommand_of_its_capture_or_tool() {
        assert_eq!(Task::from(Mode::Region).args(), ["region"]);
        assert_eq!(Task::from(Mode::Region).label(), "Capture a region");
        let words: Vec<_> = Tool::ALL.map(|tool| Task::from(tool).args()).concat();
        assert_eq!(words, ["pick-color", "ruler", "magnify"]);
        assert_eq!(Task::from(Tool::Ruler).label(), "Measure on the screen");
    }

    #[test]
    fn a_recording_task_runs_the_subcommand_of_its_source() {
        let words: Vec<_> = Record::ALL.map(|record| Task::from(record).args()).concat();
        assert_eq!(words, ["record-region", "record-window", "record-screen"]);
        let labels = Record::ALL.map(|record| Task::from(record).label());
        assert_eq!(
            labels,
            [
                "Record a region",
                "Record a window",
                "Record the active monitor"
            ]
        );
    }

    #[test]
    fn a_fixed_label_names_its_size() {
        assert_eq!(
            Mode::Fixed(size(800, 600)).label(),
            "Capture a fixed 800 \u{d7} 600 region"
        );
        assert_eq!(Mode::Region.label(), "Capture a region");
    }
}
