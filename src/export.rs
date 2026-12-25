//! Delivering a confirmed selection: crop the frozen screen exactly, save it as a PNG in the
//! screenshot folder and put the same PNG on the clipboard.

use std::path::PathBuf;

use anyhow::{Context, Result};
use chrono::Local;

use crate::clipboard;
use crate::geometry::PixelRect;
use crate::image::RgbImage;
use crate::save::{encode_png, save_new, stamp};

/// A file already saved for a selection, kept so a retry does not save it twice.
struct Saved {
    rect: PixelRect,
    path: PathBuf,
    png: Vec<u8>,
}

/// Delivers selections into a folder and onto the clipboard. When the clipboard fails after the
/// file was saved, delivering the same selection again only retries the clipboard.
pub struct Export {
    dir: PathBuf,
    server: PathBuf,
    saved: Option<Saved>,
}

impl Export {
    /// Saves into `dir`; `server` is the pv_scatto executable that serves the clipboard.
    pub fn new(dir: PathBuf, server: PathBuf) -> Self {
        Self {
            dir,
            server,
            saved: None,
        }
    }

    /// Saves `rect` of `image` and copies it to the clipboard; returns the saved file.
    pub fn deliver(&mut self, image: &RgbImage, rect: PixelRect) -> Result<PathBuf> {
        let saved = match self.saved.take() {
            Some(saved) if saved.rect == rect => saved,
            _ => self.save(image, rect)?,
        };
        let copied = clipboard::hand_off(&self.server, &saved.png);
        let path = saved.path.clone();
        self.saved = Some(saved);
        copied
            .with_context(|| {
                format!(
                    "saved {}, but copying it to the clipboard failed",
                    path.display()
                )
            })
            .map(|()| path)
    }

    fn save(&self, image: &RgbImage, rect: PixelRect) -> Result<Saved> {
        let png = encode_png(&image.crop(rect)?)?;
        let path = save_new(&self.dir, &stamp(Local::now().naive_local()), &png)?;
        Ok(Saved { rect, path, png })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::test_support::{Stub, rect, scratch, size, stub_server};

    /// A 4x2 image whose bytes count up from 0.
    fn image() -> Result<RgbImage> {
        RgbImage::new(size(4, 2), (0..24).collect())
    }

    fn files(dir: &std::path::Path) -> Result<usize> {
        Ok(fs::read_dir(dir)?.count())
    }

    #[test]
    fn deliver_saves_the_exact_crop() -> Result<()> {
        let dir = scratch("export-crop")?;
        let mut export = Export::new(dir.clone(), stub_server(Stub::Ready)?);
        let path = export.deliver(&image()?, rect((1, 0), (2, 1)))?;
        assert_eq!(path.parent(), Some(dir.as_path()));
        let want = encode_png(&image()?.crop(rect((1, 0), (2, 1)))?)?;
        assert_eq!(fs::read(&path)?, want);
        fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_retry_after_a_clipboard_failure_saves_no_second_file() -> Result<()> {
        let dir = scratch("export-retry")?;
        let mut export = Export::new(dir.clone(), stub_server(Stub::Fails)?);
        let selection = rect((0, 0), (1, 1));
        assert!(export.deliver(&image()?, selection).is_err());
        let error = export.deliver(&image()?, selection).err();
        assert_eq!(files(&dir)?, 1);
        let saved = fs::read_dir(&dir)?
            .next()
            .transpose()?
            .map(|entry| entry.path());
        let expected = saved.map(|path| format!("saved {}, but copying", path.display()));
        let message = error.map(|error| format!("{error:#}"));
        assert!(
            matches!((&message, &expected), (Some(m), Some(e)) if m.starts_with(e)),
            "{message:?}"
        );
        assert!(message.is_some_and(|message| message.ends_with("boom")));
        export.server = stub_server(Stub::Ready)?;
        let path = export.deliver(&image()?, selection)?;
        assert_eq!(files(&dir)?, 1);
        assert!(path.exists());
        fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn another_selection_is_saved_anew() -> Result<()> {
        let dir = scratch("export-another")?;
        let mut export = Export::new(dir.clone(), stub_server(Stub::Fails)?);
        assert!(export.deliver(&image()?, rect((0, 0), (1, 1))).is_err());
        assert!(export.deliver(&image()?, rect((2, 0), (3, 1))).is_err());
        assert_eq!(files(&dir)?, 2);
        fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
