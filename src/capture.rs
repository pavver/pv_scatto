//! One capture from request to delivery: wait out the delay, take the image from KWin, let the
//! user select when the mode needs it, deliver the result, and remember it for `repeat`.

use std::path::Path;

use anyhow::{Context, Result, anyhow};

use crate::export::Export;
use crate::geometry::PixelRect;
use crate::image::RgbImage;
use crate::kwin;
use crate::mode::{Mode, Whole};
use crate::notify;
use crate::overlay::{self, Outcome, selection::Start};
use crate::state::{self, Last};

/// What a capture does once the delay is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    /// Freeze the active monitor and let the user select on it.
    Select(Start),
    /// Take this rectangle of the active monitor as it is.
    Area(PixelRect),
    Whole(Whole),
}

/// The job `mode` stands for; `repeat` takes `last` again.
fn job(mode: Mode, last: Option<Last>) -> Result<Job> {
    Ok(match mode {
        Mode::Region => Job::Select(Start::Draw),
        Mode::Fixed(size) => Job::Select(Start::Fixed(size)),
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

/// What `repeat` takes after `job` saved `area`: a selection is repeated as its area.
fn remembered(job: Job, area: PixelRect) -> Last {
    match job {
        Job::Select(_) | Job::Area(_) => Last::Area(area),
        Job::Whole(whole) => Last::Whole(whole),
    }
}

/// Runs a capture of `mode` after `delay` seconds; `export` delivers it and `state_file` keeps
/// the last capture for `repeat`.
pub fn run(mode: Mode, delay: u32, export: Export, state_file: &Path) -> Result<Outcome> {
    let job = job(mode, last_for(mode, state_file)?)?;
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
        Job::Select(start) => overlay::run(kwin::capture_active_screen()?, start, export),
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
    use crate::test_support::{Stub, rect, scratch, size, stub_server};

    #[test]
    fn each_mode_stands_for_its_job() -> Result<()> {
        let cases = [
            (Mode::Region, Job::Select(Start::Draw)),
            (
                Mode::Fixed(size(30, 20)),
                Job::Select(Start::Fixed(size(30, 20))),
            ),
            (Mode::Whole(Whole::Window), Job::Whole(Whole::Window)),
        ];
        for (mode, want) in cases {
            assert_eq!(job(mode, Some(Last::Whole(Whole::Pick)))?, want);
        }
        Ok(())
    }

    #[test]
    fn repeat_takes_the_last_area_or_whole_capture() -> Result<()> {
        let area = rect((5, 6), (40, 30));
        assert_eq!(job(Mode::Repeat, Some(Last::Area(area)))?, Job::Area(area));
        assert_eq!(
            job(Mode::Repeat, Some(Last::Whole(Whole::Pick)))?,
            Job::Whole(Whole::Pick)
        );
        let error = job(Mode::Repeat, None).err().map(|e| e.to_string());
        assert_eq!(error, Some("there is no capture to repeat yet".to_owned()));
        Ok(())
    }

    #[test]
    fn a_selection_is_remembered_as_its_area_and_a_whole_capture_as_itself() {
        let area = rect((1, 2), (3, 4));
        let fixed = Job::Select(Start::Fixed(size(3, 3)));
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
        let error = run(Mode::Repeat, 0, export, &dir.join("last"))
            .err()
            .map(|e| e.to_string());
        assert_eq!(error, Some("there is no capture to repeat yet".to_owned()));
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
