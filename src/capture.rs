//! One capture from request to delivery: wait out the delay, take the image from KWin, let the
//! user select when the mode needs it, deliver the result, and remember it for `repeat`. A
//! scrolling capture is delivered the same way but not remembered.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};

use crate::export::{Delivered, Export};
use crate::geometry::PixelRect;
use crate::image::RgbImage;
use crate::kwin;
use crate::mode::{Mode, Scroll, Whole};
use crate::notify;
use crate::overlay::guides::Tint;
use crate::overlay::{self, Outcome, selection::Start};
use crate::scroll;
use crate::settings::{self, Settings};
use crate::state::{self, Last};

/// What a capture does once the delay is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    /// Freeze the active monitor and let the user select on it, with guide lines of this tint.
    Select(Start, Tint),
    /// Take this rectangle of the active monitor as it is.
    Area(PixelRect),
    Whole(Whole),
    /// Scroll a window the user picks from here or its top, into an image this many rows high
    /// at most.
    Scroll(Scroll, u32),
}

/// The job `mode` stands for; `repeat` takes `last` again, and a region ends as `settings` say.
fn job(mode: Mode, last: Option<Last>, settings: Settings) -> Result<Job> {
    Ok(match mode {
        Mode::Region => Job::Select(Start::Draw(settings.region), settings.guides),
        Mode::Fixed(size) => Job::Select(Start::Fixed(size), settings.guides),
        Mode::Whole(whole) => Job::Whole(whole),
        Mode::Scroll(from) => Job::Scroll(from, settings.scroll_max_height),
        Mode::Repeat => match last.ok_or_else(|| anyhow!("there is no capture to repeat yet"))? {
            Last::Area(area) => Job::Area(area),
            Last::Whole(whole) => Job::Whole(whole),
        },
    })
}

/// The last capture from `state_file` when `mode` repeats it; only `repeat` reads the file, so a
/// damaged one stops no other mode.
fn last_for(mode: Mode, state_file: &Path) -> Result<Option<Last>> {
    match mode {
        Mode::Repeat => state::load(state_file),
        _ => Ok(None),
    }
}

/// What `repeat` takes after `job` saved `area`: a selection is repeated as its area; a
/// scrolling capture is not repeated, so it leaves the last one in place.
fn remembered(job: Job, area: PixelRect) -> Option<Last> {
    match job {
        Job::Select(..) | Job::Area(_) => Some(Last::Area(area)),
        Job::Whole(whole) => Some(Last::Whole(whole)),
        Job::Scroll(..) => None,
    }
}

/// The files a capture reads and writes.
pub struct Files {
    /// Keeps the last capture for `repeat`.
    pub state: PathBuf,
    /// The user's settings.
    pub settings: PathBuf,
}

impl Files {
    /// The user's files in the XDG folders.
    pub fn user() -> Result<Self> {
        Ok(Self {
            state: state::state_file()?,
            settings: settings::settings_file()?,
        })
    }
}

/// The job of `mode` as `settings` say, with the last capture from `files` for repeat.
fn job_for(mode: Mode, settings: Settings, files: &Files) -> Result<Job> {
    job(mode, last_for(mode, &files.state)?, settings)
}

/// Runs a capture of `mode` after `delay` seconds; `export` delivers it as the settings say:
/// to the editor, or saved and copied.
pub fn run(mode: Mode, delay: u32, export: Export, files: &Files) -> Result<Outcome> {
    let settings = settings::load(&files.settings)?;
    let job = job_for(mode, settings, files)?;
    notify::countdown(delay)?;
    let export = export
        .after(settings.after_capture)
        .encoding(settings.encoding);
    let outcome = take(job, export)?;
    if let Outcome::Taken { area, delivered } = &outcome
        && let Some(last) = remembered(job, *area)
    {
        state::save(&files.state, last).with_context(|| match delivered {
            Delivered::Saved(path) => format!(
                "saved {}, but cannot remember it for repeat",
                path.display()
            ),
            Delivered::Editing => "cannot remember the capture for repeat".to_owned(),
        })?;
    }
    Ok(outcome)
}

/// Takes the image `job` asks for and delivers it.
fn take(job: Job, mut export: Export) -> Result<Outcome> {
    match job {
        Job::Select(start, tint) => {
            overlay::run(kwin::capture_active_screen()?, start, tint, export)
        }
        Job::Area(area) => deliver(&mut export, &kwin::capture_active_screen()?, area),
        Job::Whole(Whole::Screen) => deliver_whole(&mut export, &kwin::capture_active_screen()?),
        Job::Whole(Whole::Window) => deliver_whole(&mut export, &kwin::capture_active_window()?),
        Job::Whole(Whole::Pick) => taken(&mut export, kwin::pick_window()?),
        Job::Scroll(from, max_height) => taken(&mut export, scroll::run(from, max_height)?),
    }
}

/// Delivers a picked capture whole; a cancelled pick delivers nothing.
fn taken(export: &mut Export, image: Option<RgbImage>) -> Result<Outcome> {
    match image {
        Some(image) => deliver_whole(export, &image),
        None => Ok(Outcome::Cancelled),
    }
}

fn deliver_whole(export: &mut Export, image: &RgbImage) -> Result<Outcome> {
    deliver(export, image, PixelRect::covering(image.size()))
}

fn deliver(export: &mut Export, image: &RgbImage, area: PixelRect) -> Result<Outcome> {
    let delivered = export.deliver(image, area)?;
    Ok(Outcome::Taken { area, delivered })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::selection::OnRelease;
    use crate::test_support::{Stub, rect, scratch, size, stub_server};

    #[test]
    fn each_mode_stands_for_its_job() -> Result<()> {
        let lightness = Tint::Lightness;
        let cases = [
            (
                Mode::Region,
                Job::Select(Start::Draw(OnRelease::Capture), lightness),
            ),
            (
                Mode::Fixed(size(30, 20)),
                Job::Select(Start::Fixed(size(30, 20)), lightness),
            ),
            (Mode::Whole(Whole::Window), Job::Whole(Whole::Window)),
            (
                Mode::Scroll(Scroll::Here),
                Job::Scroll(Scroll::Here, settings::SCROLL_HEIGHT),
            ),
        ];
        for (mode, want) in cases {
            assert_eq!(
                job(mode, Some(Last::Whole(Whole::Pick)), Settings::default())?,
                want
            );
        }
        Ok(())
    }

    #[test]
    fn a_selection_ends_and_shows_its_guides_as_the_settings_say() -> Result<()> {
        let mine = Settings {
            region: OnRelease::Adjust,
            guides: Tint::Hue,
            ..Settings::default()
        };
        assert_eq!(
            job(Mode::Region, None, mine)?,
            Job::Select(Start::Draw(OnRelease::Adjust), Tint::Hue)
        );
        let fixed = Mode::Fixed(size(30, 20));
        assert_eq!(
            job(fixed, None, mine)?,
            Job::Select(Start::Fixed(size(30, 20)), Tint::Hue)
        );
        Ok(())
    }

    #[test]
    fn the_job_comes_from_the_last_capture_and_the_settings_files() -> Result<()> {
        let dir = scratch("capture-job-for")?;
        std::fs::create_dir_all(&dir)?;
        let files = Files {
            state: dir.join("last"),
            settings: dir.join("settings.conf"),
        };
        std::fs::write(&files.state, "window\n")?;
        std::fs::write(&files.settings, "region = adjust\nguides = hue\n")?;
        let settings = settings::load(&files.settings)?;
        assert_eq!(
            job_for(Mode::Repeat, settings, &files)?,
            Job::Whole(Whole::Window)
        );
        assert_eq!(
            job_for(Mode::Region, settings, &files)?,
            Job::Select(Start::Draw(OnRelease::Adjust), Tint::Hue)
        );
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_damaged_settings_file_stops_every_mode_before_any_capture() -> Result<()> {
        let dir = scratch("capture-damaged-settings")?;
        std::fs::create_dir_all(&dir)?;
        let files = Files {
            state: dir.join("last"),
            settings: dir.join("settings.conf"),
        };
        std::fs::write(&files.settings, "after_capture = print\n")?;
        for mode in [Mode::Whole(Whole::Window), Mode::Repeat, Mode::Region] {
            let export = Export::new(dir.clone(), stub_server(Stub::Ready)?);
            let error = run(mode, 0, export, &files).err().map(|e| format!("{e:#}"));
            assert!(
                error.as_deref().is_some_and(
                    |e| e.ends_with("`after_capture` is `editor` or `save`, not `print`")
                ),
                "{error:?}"
            );
        }
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_selection_is_remembered_as_its_area_and_a_whole_capture_as_itself() {
        let area = rect((1, 2), (3, 4));
        let fixed = Job::Select(Start::Fixed(size(3, 3)), Tint::Hue);
        assert_eq!(remembered(fixed, area), Some(Last::Area(area)));
        assert_eq!(remembered(Job::Area(area), area), Some(Last::Area(area)));
        assert_eq!(
            remembered(Job::Whole(Whole::Window), area),
            Some(Last::Whole(Whole::Window))
        );
        assert_eq!(remembered(Job::Scroll(Scroll::Page, 500), area), None);
    }

    #[test]
    fn only_repeat_reads_the_last_capture() -> Result<()> {
        let dir = scratch("capture-last-for")?;
        std::fs::create_dir_all(&dir)?;
        let file = dir.join("last");
        std::fs::write(&file, "window\n")?;
        assert_eq!(last_for(Mode::Region, &file)?, None);
        assert_eq!(
            last_for(Mode::Repeat, &file)?,
            Some(Last::Whole(Whole::Window))
        );
        std::fs::write(&file, "circle\n")?;
        assert!(last_for(Mode::Whole(Whole::Screen), &file).is_ok());
        assert!(last_for(Mode::Repeat, &file).is_err());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_scrolling_capture_is_as_high_as_the_settings_allow() -> Result<()> {
        let mine = Settings {
            scroll_max_height: 800,
            ..Settings::default()
        };
        assert_eq!(
            job(Mode::Scroll(Scroll::Page), None, mine)?,
            Job::Scroll(Scroll::Page, 800)
        );
        Ok(())
    }

    #[test]
    fn a_cancelled_pick_delivers_nothing() -> Result<()> {
        let dir = scratch("capture-cancelled")?;
        let mut export = Export::new(dir.clone(), stub_server(Stub::Ready)?);
        assert!(matches!(taken(&mut export, None)?, Outcome::Cancelled));
        assert!(!dir.exists(), "nothing is saved");
        Ok(())
    }

    #[test]
    fn a_picked_capture_delivers_every_pixel() -> Result<()> {
        let dir = scratch("capture-whole")?;
        let mut export = Export::new(dir.clone(), stub_server(Stub::Ready)?);
        let image = RgbImage::new(size(3, 2), (0..18).collect())?;
        let Outcome::Taken {
            area,
            delivered: Delivered::Saved(path),
        } = taken(&mut export, Some(image.clone()))?
        else {
            return Err(anyhow!("not saved"));
        };
        assert_eq!(area, rect((0, 0), (2, 1)));
        assert_eq!(std::fs::read(path)?, crate::save::encode_png(&image)?);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn repeat_with_nothing_remembered_fails_before_any_capture() -> Result<()> {
        let dir = scratch("capture-repeat-none")?;
        std::fs::create_dir_all(&dir)?;
        let export = Export::new(dir.clone(), stub_server(Stub::Ready)?);
        let files = Files {
            state: dir.join("last"),
            settings: dir.join("settings.conf"),
        };
        let error = run(Mode::Repeat, 0, export, &files)
            .err()
            .map(|e| e.to_string());
        assert_eq!(error, Some("there is no capture to repeat yet".to_owned()));
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
