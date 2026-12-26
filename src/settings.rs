//! The user's settings, kept in `~/.config/pv_scatto/settings.conf` until there is a settings
//! window; the tray's Settings menu writes them.
//!
//! The file holds `key = value` lines; blank lines and lines starting with `#` are skipped:
//! * `region`: `instant` takes a region when the button is released after drawing it, `adjust`
//!   leaves it to adjust and confirm with Enter;
//! * `guides`: how the guide lines through the pointer contrast with the screen, `lightness`
//!   (the same hue, lighter or darker) or `hue` (another hue);
//! * `after_capture`: `editor` opens every capture in the editor window, `save` saves it to the
//!   screenshot folder and copies it to the clipboard at once;
//! * `scroll_max_height`: the most rows of pixels a scrolling capture takes, from
//!   [`MIN_SCROLL_HEIGHT`] to [`MAX_SCROLL_HEIGHT`], so an endless feed does not run away.
//!
//! A missing file or key means the default: the first word of each, and [`SCROLL_HEIGHT`] rows.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};

use crate::export::AfterCapture;
use crate::overlay::guides::Tint;
use crate::overlay::selection::OnRelease;
use crate::save::{read_if_present, replace};

/// The default height limit of a scrolling capture, in rows of pixels.
pub const SCROLL_HEIGHT: u32 = 30_000;
/// The lowest height limit a user can set.
pub const MIN_SCROLL_HEIGHT: u32 = 100;
/// The highest height limit a user can set: about a gigabyte at 4K width.
pub const MAX_SCROLL_HEIGHT: u32 = 100_000;

/// Every setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// What releasing the button after drawing a region does.
    pub region: OnRelease,
    /// How the guide lines get their colours.
    pub guides: Tint,
    /// What happens to a capture once it is taken.
    pub after_capture: AfterCapture,
    /// The most rows a scrolling capture takes.
    pub scroll_max_height: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            region: OnRelease::default(),
            guides: Tint::default(),
            after_capture: AfterCapture::default(),
            scroll_max_height: SCROLL_HEIGHT,
        }
    }
}

/// The word of an after-capture choice in the file.
fn after_word(after: AfterCapture) -> &'static str {
    match after {
        AfterCapture::Editor => "editor",
        AfterCapture::Save => "save",
    }
}

/// The word of a guide tint in the file.
fn guides_word(tint: Tint) -> &'static str {
    match tint {
        Tint::Lightness => "lightness",
        Tint::Hue => "hue",
    }
}

/// The word of a region choice in the file.
fn region_word(choice: OnRelease) -> &'static str {
    match choice {
        OnRelease::Capture => "instant",
        OnRelease::Adjust => "adjust",
    }
}

impl Settings {
    /// The text of the settings file.
    fn to_text(self) -> String {
        format!(
            "# pv_scatto settings\nregion = {}\nguides = {}\nafter_capture = {}\n\
             scroll_max_height = {}\n",
            region_word(self.region),
            guides_word(self.guides),
            after_word(self.after_capture),
            self.scroll_max_height
        )
    }

    /// Reads the text [`Settings::to_text`] wrote, or one a user edited.
    fn parse(text: &str) -> Result<Self> {
        let mut settings = Self::default();
        for (number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                bail!("line {} is no `key = value`: `{line}`", number + 1);
            };
            match (key.trim(), value.trim()) {
                ("region", value) => settings.region = region(value)?,
                ("guides", value) => settings.guides = guides(value)?,
                ("after_capture", value) => settings.after_capture = after(value)?,
                ("scroll_max_height", value) => settings.scroll_max_height = height(value)?,
                (key, _) => bail!("unknown setting `{key}` on line {}", number + 1),
            }
        }
        Ok(settings)
    }
}

/// The region choice `word` stands for.
fn region(word: &str) -> Result<OnRelease> {
    [OnRelease::Capture, OnRelease::Adjust]
        .into_iter()
        .find(|&choice| region_word(choice) == word)
        .ok_or_else(|| anyhow!("`region` is `instant` or `adjust`, not `{word}`"))
}

/// The guide tint `word` stands for.
fn guides(word: &str) -> Result<Tint> {
    [Tint::Lightness, Tint::Hue]
        .into_iter()
        .find(|&tint| guides_word(tint) == word)
        .ok_or_else(|| anyhow!("`guides` is `lightness` or `hue`, not `{word}`"))
}

/// The after-capture choice `word` stands for.
fn after(word: &str) -> Result<AfterCapture> {
    [AfterCapture::Editor, AfterCapture::Save]
        .into_iter()
        .find(|&after| after_word(after) == word)
        .ok_or_else(|| anyhow!("`after_capture` is `editor` or `save`, not `{word}`"))
}

/// The scrolling height limit `word` stands for.
fn height(word: &str) -> Result<u32> {
    word.parse()
        .ok()
        .filter(|rows| (MIN_SCROLL_HEIGHT..=MAX_SCROLL_HEIGHT).contains(rows))
        .ok_or_else(|| {
            anyhow!(
                "`scroll_max_height` is a number of pixels from {MIN_SCROLL_HEIGHT} to \
                 {MAX_SCROLL_HEIGHT}, not `{word}`"
            )
        })
}

/// The settings file in the XDG config folder.
pub fn settings_file() -> Result<PathBuf> {
    let dir = dirs::config_dir().context("cannot find the XDG config folder")?;
    Ok(dir.join("pv_scatto").join("settings.conf"))
}

/// The settings in `file`; the defaults when there is no file.
pub fn load(file: &Path) -> Result<Settings> {
    let Some(text) = read_if_present(file)? else {
        return Ok(Settings::default());
    };
    Settings::parse(&text).with_context(|| format!("{} is damaged", file.display()))
}

/// Writes `settings` to `file` whole.
pub fn save(file: &Path, settings: Settings) -> Result<()> {
    replace(file, settings.to_text().as_bytes())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::test_support::scratch;

    fn adjust() -> Settings {
        Settings {
            region: OnRelease::Adjust,
            ..Settings::default()
        }
    }

    #[test]
    fn by_default_a_region_is_taken_on_release_guides_keep_their_hue_and_the_editor_opens() {
        assert_eq!(Settings::default().region, OnRelease::Capture);
        assert_eq!(Settings::default().guides, Tint::Lightness);
        assert_eq!(Settings::default().after_capture, AfterCapture::Editor);
        assert_eq!(Settings::default().scroll_max_height, 30_000);
        assert_eq!(Settings::parse("").ok(), Some(Settings::default()));
    }

    #[test]
    fn each_setting_reads_back_from_its_own_text() -> Result<()> {
        let hue = Settings {
            guides: Tint::Hue,
            ..adjust()
        };
        let save = Settings {
            after_capture: AfterCapture::Save,
            ..Settings::default()
        };
        let short = Settings {
            scroll_max_height: 5000,
            ..Settings::default()
        };
        for settings in [Settings::default(), adjust(), hue, save, short] {
            assert_eq!(Settings::parse(&settings.to_text())?, settings);
        }
        assert_eq!(
            hue.to_text(),
            "# pv_scatto settings\nregion = adjust\nguides = hue\nafter_capture = editor\n\
             scroll_max_height = 30000\n"
        );
        Ok(())
    }

    #[test]
    fn a_hand_edited_file_may_space_and_comment_its_lines() -> Result<()> {
        let text = "\n# mine\n  region=adjust  \n";
        assert_eq!(Settings::parse(text)?, adjust());
        Ok(())
    }

    #[test]
    fn an_unknown_key_value_or_line_names_what_is_wrong() {
        let error = |text: &str| Settings::parse(text).err().map(|e| e.to_string());
        assert_eq!(
            error("region = later"),
            Some("`region` is `instant` or `adjust`, not `later`".to_owned())
        );
        assert_eq!(
            error("guides = rainbow"),
            Some("`guides` is `lightness` or `hue`, not `rainbow`".to_owned())
        );
        assert_eq!(
            error("after_capture = print"),
            Some("`after_capture` is `editor` or `save`, not `print`".to_owned())
        );
        for word in ["99", "100001", "tall", "-5"] {
            assert_eq!(
                error(&format!("scroll_max_height = {word}")),
                Some(format!(
                    "`scroll_max_height` is a number of pixels from 100 to 100000, not `{word}`"
                ))
            );
        }
        assert_eq!(
            Settings::parse("scroll_max_height = 100")
                .map(|s| s.scroll_max_height)
                .ok(),
            Some(100)
        );
        assert_eq!(
            Settings::parse("scroll_max_height = 100000")
                .map(|s| s.scroll_max_height)
                .ok(),
            Some(100_000)
        );
        assert_eq!(
            error("# a\nzoom = 2"),
            Some("unknown setting `zoom` on line 2".to_owned())
        );
        assert_eq!(
            error("region"),
            Some("line 1 is no `key = value`: `region`".to_owned())
        );
    }

    #[test]
    fn the_settings_live_in_the_pv_scatto_config_folder() -> Result<()> {
        let file = settings_file()?;
        assert!(
            file.ends_with("pv_scatto/settings.conf"),
            "{}",
            file.display()
        );
        assert!(file.is_absolute());
        Ok(())
    }

    #[test]
    fn the_file_is_the_defaults_until_saved_and_then_what_was_saved() -> Result<()> {
        let dir = scratch("settings")?;
        let file = dir.join("pv_scatto").join("settings.conf");
        assert_eq!(load(&file)?, Settings::default());
        save(&file, adjust())?;
        assert_eq!(load(&file)?, adjust());
        fs::write(&file, "region = never\n")?;
        let error = load(&file).err().map(|e| format!("{e:#}"));
        let want = format!(
            "{} is damaged: `region` is `instant` or `adjust`, not `never`",
            file.display()
        );
        assert_eq!(error, Some(want));
        fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
