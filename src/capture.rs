//! One capture from request to delivery: wait out the delay, take the image from KWin, let the
//! user select when the mode needs it, deliver the result, and remember it for `repeat`.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};

use crate::export::Export;
use crate::geometry::PixelRect;
use crate::image::RgbImage;
use crate::kwin;
use crate::mode::{Mode, Whole};
use crate::notify;
use crate::overlay::guides::Tint;
use crate::overlay::{self, Outcome, selection::Start};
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
}

/// The job `mode` stands for; `repeat` takes `last` again, and a region ends as `settings` say.
fn job(mode: Mode, last: Option<Last>, settings: Settings) -> Result<Job> {
    Ok(match mode {
        Mode::Region => Job::Select(Start::Draw(settings.region), settings.guides),
        Mode::Fixed(size) => Job::Select(Start::Fixed(size), settings.guides),
        Mode::Whole(whole) => Job::Whole(whole),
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

/// The settings from `settings_file` when `mode` uses them; only the overlay modes (`region`,
/// `fixed`) read the file, so a damaged one stops no other mode.
fn settings_for(mode: Mode, settings_file: &Path) -> Result<Settings> {
    match mode {
        Mode::Region | Mode::Fixed(_) => settings::load(settings_file),
        _ => Ok(Settings::default()),
    }
}

/// What `repeat` takes after `job` saved `area`: a selection is repeated as its area.
fn remembered(job: Job, area: PixelRect) -> Last {
    match job {
        Job::Select(..) | Job::Area(_) => Last::Area(area),
        Job::Whole(whole) => Last::Whole(whole),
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

/// The job of `mode`, with what it needs from `files`.
fn job_for(mode: Mode, files: &Files) -> Result<Job> {
    job(
        mode,
        last_for(mode, &files.state)?,
        settings_for(mode, &files.settings)?,
    )
}

/// Runs a capture of `mode` after `delay` seconds; `export` delivers it.
pub fn run(mode: Mode, delay: u32, export: Export, files: &Files) -> Result<Outcome> {
    let state_file = &files.state;
    let job = job_for(mode, files)?;
    notify::countdown(delay)?;
    let outcome = take(job, export)?;
    if let Outcome::Saved { path, area } = &outcome {
        state::save(state_file, remembered(job, *area)).with_context(|| {
            format!(
                "saved {}, but cannot remember it for repeat",
                path.display()
            )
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
        Job::Whole(Whole::Pick) => match kwin::pick_window()? {
            Some(image) => deliver_whole(&mut export, &image),
            None => Ok(Outcome::Cancelled),
        },
    }
}

fn deliver_whole(export: &mut Export, image: &RgbImage) -> Result<Outcome> {
    deliver(export, image, PixelRect::covering(image.size()))
}

fn deliver(export: &mut Export, image: &RgbImage, area: PixelRect) -> Result<Outcome> {
    let path = export.deliver(image, area)?;
    Ok(Outcome::Saved { path, area })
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
        assert_eq!(job_for(Mode::Repeat, &files)?, Job::Whole(Whole::Window));
        assert_eq!(
            job_for(Mode::Region, &files)?,
            Job::Select(Start::Draw(OnRelease::Adjust), Tint::Hue)
        );
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn only_the_overlay_modes_read_the_settings() -> Result<()> {
        let dir = scratch("capture-settings-for")?;
        std::fs::create_dir_all(&dir)?;
        let file = dir.join("settings.conf");
        std::fs::write(&file, "guides = hue\n")?;
        assert_eq!(settings_for(Mode::Region, &file)?.guides, Tint::Hue);
        assert_eq!(
            settings_for(Mode::Fixed(size(3, 3)), &file)?.guides,
            Tint::Hue
        );
        std::fs::write(&file, "region = never\n")?;
        assert_eq!(settings_for(Mode::Repeat, &file)?, Settings::default());
        let window = Mode::Whole(Whole::Window);
        assert_eq!(settings_for(window, &file)?, Settings::default());
        assert!(settings_for(Mode::Region, &file).is_err());
        assert!(settings_for(Mode::Fixed(size(3, 3)), &file).is_err());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_selection_is_remembered_as_its_area_and_a_whole_capture_as_itself() {
        let area = rect((1, 2), (3, 4));
        let fixed = Job::Select(Start::Fixed(size(3, 3)), Tint::Hue);
        assert_eq!(remembered(fixed, area), Last::Area(area));
        assert_eq!(remembered(Job::Area(area), area), Last::Area(area));
        assert_eq!(
            remembered(Job::Whole(Whole::Window), area),
            Last::Whole(Whole::Window)
        );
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
    fn a_whole_capture_delivers_every_pixel() -> Result<()> {
        let dir = scratch("capture-whole")?;
        let mut export = Export::new(dir.clone(), stub_server(Stub::Ready)?);
        let image = RgbImage::new(size(3, 2), (0..18).collect())?;
        let Outcome::Saved { path, area } = deliver_whole(&mut export, &image)? else {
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
