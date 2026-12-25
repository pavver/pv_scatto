//! The capture modes: what a user asks for, from the command line, the tray menu or a hotkey.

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

/// What the user asks to capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// A rectangle drawn on the frozen screen.
    Region,
    /// A frame of this size, positioned on the frozen screen.
    Fixed(Size),
    Whole(Whole),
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
            Self::Repeat => "Repeat the last capture".to_owned(),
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
            (Mode::Repeat, vec!["repeat"]),
        ];
        for (mode, args) in cases {
            assert_eq!(mode.args(), args, "{mode:?}");
        }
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
