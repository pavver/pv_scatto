//! The last capture, kept in the XDG state folder so `pv_scatto repeat` can take it again.
//!
//! The file holds one line: `area LEFT TOP WIDTH HEIGHT` in device pixels of the monitor, or the
//! word of a whole capture (`full`, `window`, `pick`).

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};

use crate::geometry::{Pixel, PixelRect};
use crate::mode::{Mode, Whole};
use crate::save::replace;

/// What `repeat` takes again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Last {
    /// This rectangle of the active monitor, without a selection.
    Area(PixelRect),
    Whole(Whole),
}

impl Last {
    /// The line that stands for this capture in the state file.
    fn to_line(self) -> String {
        match self {
            Self::Area(rect) => format!(
                "area {} {} {} {}",
                rect.left(),
                rect.top(),
                rect.width(),
                rect.height()
            ),
            Self::Whole(whole) => Mode::Whole(whole).args().join(" "),
        }
    }

    /// Reads the line [`Last::to_line`] wrote.
    fn parse(line: &str) -> Result<Self> {
        let words: Vec<&str> = line.split_whitespace().collect();
        if let ["area", numbers @ ..] = words.as_slice() {
            return area(numbers).map(Self::Area);
        }
        [Whole::Screen, Whole::Window, Whole::Pick]
            .into_iter()
            .find(|&whole| Mode::Whole(whole).args() == words)
            .map(Self::Whole)
            .ok_or_else(|| anyhow!("unknown last capture `{line}`"))
    }
}

/// The rectangle of `LEFT TOP WIDTH HEIGHT`, with a width and height of at least one pixel.
fn area(numbers: &[&str]) -> Result<PixelRect> {
    let numbers = numbers
        .iter()
        .map(|number| number.parse::<u32>())
        .collect::<Result<Vec<u32>, _>>()
        .context("the last area holds a word that is not a pixel count")?;
    let &[left, top, width, height] = numbers.as_slice() else {
        bail!("the last area needs a left, top, width and height");
    };
    let last = |start: u32, length: u32| {
        length
            .checked_sub(1)
            .and_then(|span| start.checked_add(span))
            .ok_or_else(|| anyhow!("the last area is empty or too large"))
    };
    let corner = Pixel {
        x: last(left, width)?,
        y: last(top, height)?,
    };
    Ok(PixelRect::spanning(Pixel { x: left, y: top }, corner))
}

/// The state file in the XDG state folder (`~/.local/state/pv_scatto/last`).
pub fn state_file() -> Result<PathBuf> {
    let dir = dirs::state_dir().context("cannot find the XDG state folder")?;
    Ok(dir.join("pv_scatto").join("last"))
}

/// The last capture in `file`; none when no capture was taken yet.
pub fn load(file: &Path) -> Result<Option<Last>> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| format!("cannot read {}", file.display()));
        }
    };
    Last::parse(text.trim())
        .with_context(|| format!("{} is damaged", file.display()))
        .map(Some)
}

/// Writes `last` to `file` whole.
pub fn save(file: &Path, last: Last) -> Result<()> {
    replace(file, (last.to_line() + "\n").as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{rect, scratch};

    #[test]
    fn every_last_capture_survives_the_file() -> Result<()> {
        let dir = scratch("state-round-trip")?;
        let file = dir.join("nested").join("last");
        let cases = [
            Last::Area(rect((10, 20), (49, 29))),
            Last::Area(rect((0, 0), (0, 0))),
            Last::Whole(Whole::Screen),
            Last::Whole(Whole::Window),
            Last::Whole(Whole::Pick),
        ];
        for last in cases {
            save(&file, last)?;
            assert_eq!(load(&file)?, Some(last));
        }
        assert_eq!(fs::read_to_string(&file)?, "pick\n");
        assert_eq!(
            fs::read_dir(file.parent().context("no folder")?)?.count(),
            1
        );
        fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn an_area_is_written_as_left_top_width_height() {
        assert_eq!(
            Last::Area(rect((10, 20), (49, 29))).to_line(),
            "area 10 20 40 10"
        );
    }

    #[test]
    fn no_file_means_no_last_capture() -> Result<()> {
        let dir = scratch("state-missing")?;
        std::fs::create_dir_all(&dir)?;
        assert_eq!(load(&dir.join("last"))?, None);
        fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_damaged_file_is_named() -> Result<()> {
        let dir = scratch("state-damaged")?;
        std::fs::create_dir_all(&dir)?;
        let file = dir.join("last");
        let cases = [
            ("circle 1 2", "unknown last capture `circle 1 2`"),
            (
                "area 1 2 3",
                "the last area needs a left, top, width and height",
            ),
            ("area 1 2 0 4", "the last area is empty or too large"),
            (
                "area 4294967295 0 2 1",
                "the last area is empty or too large",
            ),
            (
                "area 1 x 3 4",
                "the last area holds a word that is not a pixel count",
            ),
        ];
        for (text, cause) in cases {
            fs::write(&file, text)?;
            let error = load(&file).err().map(|e| format!("{e:#}"));
            let want = format!("{} is damaged: {cause}", file.display());
            assert!(
                error.as_deref().is_some_and(|e| e.starts_with(&want)),
                "{error:?}"
            );
        }
        fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn an_unreadable_file_is_named() -> Result<()> {
        let dir = scratch("state-unreadable")?;
        std::fs::create_dir_all(&dir)?;
        let error = load(&dir).err().map(|e| e.to_string());
        assert_eq!(error, Some(format!("cannot read {}", dir.display())));
        fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
