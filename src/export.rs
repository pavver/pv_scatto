//! Delivering a confirmed selection: crop the frozen screen exactly, then either open it in the
//! editor window, or save it in the screenshot folder in the save format and put it on the
//! clipboard as a PNG.

use std::path::PathBuf;

use anyhow::{Context, Result};

use crate::clipboard;
use crate::editor::output::save_in;
use crate::geometry::PixelRect;
use crate::handoff;
use crate::image::RgbImage;
use crate::output::format::Encoding;
use crate::save::encode_png;

/// The `pv_scatto` arguments of an editor that reads its image from stdin.
pub const EDIT_STDIN: [&str; 2] = ["edit", "-"];

/// What happens to a capture once it is taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AfterCapture {
    /// It opens in the editor window, where the user saves or copies it.
    #[default]
    Editor,
    /// It is saved to the screenshot folder and copied to the clipboard at once.
    Save,
}

/// Where a delivered capture went.
#[derive(Debug, PartialEq, Eq)]
pub enum Delivered {
    /// Saved at this path and copied to the clipboard.
    Saved(PathBuf),
    /// Opened in an editor window of its own.
    Editing,
}

/// A file already saved for a selection, kept so a retry does not save it twice.
struct Saved {
    rect: PixelRect,
    path: PathBuf,
    /// The PNG the clipboard gets.
    png: Vec<u8>,
}

/// Delivers selections to the editor, or into a folder and onto the clipboard. When the
/// clipboard fails after the file was saved, delivering the same selection again only retries
/// the clipboard.
pub struct Export {
    dir: PathBuf,
    server: PathBuf,
    after: AfterCapture,
    encoding: Encoding,
    saved: Option<Saved>,
}

impl Export {
    /// Saves into `dir` and copies; `server` is the pv_scatto executable that serves the
    /// clipboard and runs the editor.
    pub fn new(dir: PathBuf, server: PathBuf) -> Self {
        Self {
            dir,
            server,
            after: AfterCapture::Save,
            encoding: Encoding::default(),
            saved: None,
        }
    }

    /// The same export, delivering as `after` says.
    pub fn after(self, after: AfterCapture) -> Self {
        Self { after, ..self }
    }

    /// The same export, saving files as `encoding` says.
    pub fn encoding(self, encoding: Encoding) -> Self {
        Self { encoding, ..self }
    }

    /// Delivers `rect` of `image` as the export was told to.
    pub fn deliver(&mut self, image: &RgbImage, rect: PixelRect) -> Result<Delivered> {
        match self.after {
            AfterCapture::Save => self.save_and_copy(image, rect).map(Delivered::Saved),
            AfterCapture::Editor => {
                let png = encode_png(&image.crop(rect)?)?;
                handoff::hand_off(&self.server, &EDIT_STDIN, "editor", &png)?;
                Ok(Delivered::Editing)
            }
        }
    }

    /// Saves `rect` of `image` and copies it to the clipboard; returns the saved file.
    fn save_and_copy(&mut self, image: &RgbImage, rect: PixelRect) -> Result<PathBuf> {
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
        let crop = image.crop(rect)?;
        let png = encode_png(&crop)?;
        let path = save_in(&crop, &self.dir, self.encoding)?;
        Ok(Saved { rect, path, png })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::output::format::{Format, read};
    use crate::test_support::{Stub, kept, rect, scratch, size, stub_server};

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
        let Delivered::Saved(path) = export.deliver(&image()?, rect((1, 0), (2, 1)))? else {
            return Err(anyhow::anyhow!("not saved"));
        };
        assert_eq!(path.parent(), Some(dir.as_path()));
        let want = encode_png(&image()?.crop(rect((1, 0), (2, 1)))?)?;
        assert_eq!(fs::read(&path)?, want);
        fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn deliver_saves_in_the_save_format_and_copies_a_png() -> Result<()> {
        let dir = scratch("export-format")?;
        let bmp = Encoding {
            format: Format::Bmp,
            ..Encoding::default()
        };
        let mut export = Export::new(dir.clone(), stub_server(Stub::Ready)?).encoding(bmp);
        let Delivered::Saved(path) = export.deliver(&image()?, rect((1, 0), (2, 1)))? else {
            return Err(anyhow::anyhow!("not saved"));
        };
        assert_eq!(path.extension(), Some(std::ffi::OsStr::new("bmp")));
        assert_eq!(read(&path)?, image()?.crop(rect((1, 0), (2, 1)))?);
        let copied = export.saved.as_ref().map(|saved| saved.png.clone());
        assert_eq!(
            copied,
            Some(encode_png(&image()?.crop(rect((1, 0), (2, 1)))?)?)
        );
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
        let delivered = export.deliver(&image()?, selection)?;
        assert_eq!(files(&dir)?, 1);
        assert!(matches!(delivered, Delivered::Saved(path) if path.exists()));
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

    #[test]
    fn the_editor_gets_the_exact_crop_and_nothing_is_saved() -> Result<()> {
        let dir = scratch("export-editor")?;
        let server = stub_server(Stub::Keeps)?;
        let mut export = Export::new(dir.clone(), server).after(AfterCapture::Editor);
        let delivered = export.deliver(&image()?, rect((1, 0), (2, 1)))?;
        assert_eq!(delivered, Delivered::Editing);
        let (args, input) = kept()?;
        assert_eq!(args, "edit -\n");
        assert_eq!(input, encode_png(&image()?.crop(rect((1, 0), (2, 1)))?)?);
        assert!(!dir.exists(), "nothing is saved for the editor");
        Ok(())
    }
}
