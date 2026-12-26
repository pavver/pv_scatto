//! Where an edited image goes: a PNG in the screenshot folder, a PNG at a path the user chose,
//! or the clipboard. Each takes the image [`render`](super::render::render) made.

use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};

use crate::clipboard;
use crate::image::RgbImage;
use crate::save::{PNG, encode_png, replace, save_now};

/// Saves `image` as a new PNG in `dir`, named after the time; returns its path.
pub fn save_in(image: &RgbImage, dir: &Path) -> Result<PathBuf> {
    save_now(dir, PNG, &encode_png(image)?)
}

/// Saves `image` as a PNG at `path`, replacing the file whole. Only `.png` is written for now.
pub fn save_as(image: &RgbImage, path: &Path) -> Result<()> {
    let png = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"));
    ensure!(
        png,
        "only PNG files can be saved for now, not {}",
        path.display()
    );
    replace(path, &encode_png(image)?)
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
    use crate::test_support::{STUB_INPUT, Stub, scratch, stub_server};

    #[test]
    fn save_in_writes_the_png_of_the_image() -> Result<()> {
        let dir = scratch("editor-save-in")?;
        let path = save_in(&counting(), &dir)?;
        assert_eq!(path.parent(), Some(dir.as_path()));
        assert_eq!(fs::read(&path)?, encode_png(&counting())?);
        fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn save_as_writes_png_only() -> Result<()> {
        let dir = scratch("editor-save-as")?;
        save_as(&counting(), &dir.join("shot.PNG"))?;
        assert_eq!(fs::read(dir.join("shot.PNG"))?, encode_png(&counting())?);
        let error = save_as(&counting(), &dir.join("shot.jpg"))
            .err()
            .map(|e| e.to_string());
        let expected = format!(
            "only PNG files can be saved for now, not {}",
            dir.join("shot.jpg").display()
        );
        assert_eq!(error, Some(expected));
        assert!(!dir.join("shot.jpg").exists());
        assert!(save_as(&counting(), &dir.join("shot")).is_err());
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
