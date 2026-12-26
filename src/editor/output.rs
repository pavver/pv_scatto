//! Where an edited image goes: a new file in the screenshot folder, a file at a path the user
//! chose (in the format its extension names), or the clipboard. Each takes the image
//! [`render`](super::render::render) made.

use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::clipboard;
use crate::image::RgbImage;
use crate::output::format::{Encoding, Format, Quality, encode};
use crate::save::{encode_png, replace, save_now};

/// Saves `image` as a new file in `dir` in the format of `encoding`, named after the time;
/// returns its path.
pub fn save_in(image: &RgbImage, dir: &Path, encoding: Encoding) -> Result<PathBuf> {
    let format = encoding.format;
    save_now(
        dir,
        format.extension(),
        &encode(image, format, encoding.jpeg_quality)?,
    )
}

/// Saves `image` at `path` in the format its extension names, a JPEG at `quality`, replacing
/// the file whole.
pub fn save_as(image: &RgbImage, path: &Path, quality: Quality) -> Result<()> {
    replace(path, &encode(image, Format::of_path(path)?, quality)?)
}

/// Puts `image` on the clipboard as a PNG; `server` is the pv_scatto executable that keeps
/// serving it after the editor closes.
pub fn copy(image: &RgbImage, server: &Path) -> Result<()> {
    clipboard::hand_off(server, &encode_png(image)?)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::editor::fixtures::counting;
    use crate::output::format::{self, Format};
    use crate::test_support::{STUB_INPUT, Stub, scratch, stub_server};

    #[test]
    fn save_in_writes_the_file_of_the_image_in_the_chosen_format() -> Result<()> {
        let dir = scratch("editor-save-in")?;
        let path = save_in(&counting(), &dir, Encoding::default())?;
        assert_eq!(path.parent(), Some(dir.as_path()));
        assert_eq!(fs::read(&path)?, encode_png(&counting())?);
        let tiff = Encoding {
            format: Format::Tiff,
            ..Encoding::default()
        };
        let path = save_in(&counting(), &dir, tiff)?;
        assert_eq!(path.extension(), Some(std::ffi::OsStr::new("tif")));
        assert_eq!(format::read(&path)?, counting());
        fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn save_as_writes_the_format_its_extension_names() -> Result<()> {
        let dir = scratch("editor-save-as")?;
        save_as(&counting(), &dir.join("shot.PNG"), Quality::DEFAULT)?;
        assert_eq!(fs::read(dir.join("shot.PNG"))?, encode_png(&counting())?);
        save_as(&counting(), &dir.join("shot.bmp"), Quality::DEFAULT)?;
        assert_eq!(format::read(&dir.join("shot.bmp"))?, counting());
        save_as(&counting(), &dir.join("shot.jpg"), Quality::DEFAULT)?;
        let jpeg = fs::read(dir.join("shot.jpg"))?;
        assert_eq!(jpeg.get(..2), Some(&[0xff, 0xd8][..]), "a JPEG file");
        let error = save_as(&counting(), &dir.join("shot.xcf"), Quality::DEFAULT)
            .err()
            .map(|e| e.to_string());
        assert!(error.is_some_and(|e| e.contains("does not end in an image extension")));
        assert!(!dir.join("shot.xcf").exists());
        assert!(save_as(&counting(), &dir.join("shot"), Quality::DEFAULT).is_err());
        fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn copy_hands_the_png_to_the_clipboard_server() -> Result<()> {
        copy(&counting(), &stub_server(Stub::Ready)?)?;
        let error = copy(&counting(), &stub_server(Stub::Exact)?)
            .err()
            .map(|e| e.to_string());
        assert_eq!(
            error.as_deref(),
            Some("wrong input"),
            "the PNG, not {STUB_INPUT:?}"
        );
        let error = copy(&counting(), &stub_server(Stub::Fails)?)
            .err()
            .map(|e| e.to_string());
        assert_eq!(error.as_deref(), Some("boom"));
        Ok(())
    }
}
