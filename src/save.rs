//! Saving a capture: PNG encoding, the screenshot folder, and a file name from the local time
//! that never overwrites an existing file.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use chrono::{Local, NaiveDateTime};

use crate::image::RgbImage;

/// The folder inside the user's Pictures folder that captures go to.
const FOLDER: &str = "pv_scatto";
/// How many numbered names to try when the plain one is taken.
const MAX_ATTEMPTS: u32 = 1000;

/// Encodes an image as an 8-bit RGB PNG.
pub fn encode_png(image: &RgbImage) -> Result<Vec<u8>> {
    encode_png_with(image, &[])
}

/// Encodes an image as an 8-bit RGB PNG carrying `chunks` (name, data) after its pixels; each
/// name must follow the PNG chunk naming rules.
pub fn encode_png_with(image: &RgbImage, chunks: &[([u8; 4], &[u8])]) -> Result<Vec<u8>> {
    let size = image.size();
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, size.width(), size.height());
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().context("cannot start the PNG")?;
    writer
        .write_image_data(image.rgb())
        .context("cannot encode the PNG")?;
    for (name, data) in chunks {
        writer
            .write_chunk(png::chunk::ChunkType(*name), data)
            .context("cannot add a chunk to the PNG")?;
    }
    writer.finish().context("cannot finish the PNG")?;
    Ok(png)
}

/// `~/Pictures/pv_scatto`, following `XDG_PICTURES_DIR`.
pub fn screenshot_dir() -> Result<PathBuf> {
    let pictures = dirs::picture_dir()
        .ok_or_else(|| anyhow!("no Pictures folder: neither XDG_PICTURES_DIR nor HOME is set"))?;
    Ok(pictures.join(FOLDER))
}

/// The time part of a file name: `YYYY-MM-DD_HH-MM-SS`.
pub fn stamp(time: NaiveDateTime) -> String {
    time.format("%Y-%m-%d_%H-%M-%S").to_string()
}

/// `pv_scatto_<stamp>.png`, or `pv_scatto_<stamp>_<attempt>.png` after a clash.
pub fn file_name(stamp: &str, attempt: u32) -> String {
    match attempt {
        0 => format!("{FOLDER}_{stamp}.png"),
        n => format!("{FOLDER}_{stamp}_{n}.png"),
    }
}

/// Writes `png` into `dir` (created when missing) under a free name for the local time now, and
/// returns its path.
pub fn save_now(dir: &Path, png: &[u8]) -> Result<PathBuf> {
    save_new(dir, &stamp(Local::now().naive_local()), png)
}

/// Writes `png` into `dir` (created when missing) under the first free name for `stamp`, and
/// returns its path. A file that fails halfway is removed.
pub fn save_new(dir: &Path, stamp: &str, png: &[u8]) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let (path, file) = create_free(dir, stamp)?;
    if let Err(error) = write_all(file, png) {
        std::fs::remove_file(&path).with_context(|| {
            format!("cannot remove the unfinished {}: {error:#}", path.display())
        })?;
        return Err(error.context(format!("cannot write {}", path.display())));
    }
    Ok(path)
}

/// Writes `contents` to `file` whole, creating its folder: a crash leaves the old file or the
/// new one, never a part of it.
pub fn replace(file: &Path, contents: &[u8]) -> Result<()> {
    let dir = file
        .parent()
        .with_context(|| format!("{} has no folder", file.display()))?;
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let mut partial = file.as_os_str().to_owned();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    std::fs::write(&partial, contents)
        .with_context(|| format!("cannot write {}", partial.display()))?;
    std::fs::rename(&partial, file).with_context(|| format!("cannot replace {}", file.display()))
}

/// The text of `file`; none when it does not exist.
pub fn read_if_present(file: &Path) -> Result<Option<String>> {
    match std::fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("cannot read {}", file.display())),
    }
}

/// Creates the first name for `stamp` in `dir` that does not exist yet.
fn create_free(dir: &Path, stamp: &str) -> Result<(PathBuf, File)> {
    for attempt in 0..MAX_ATTEMPTS {
        let path = dir.join(file_name(stamp, attempt));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(error).with_context(|| format!("cannot create {}", path.display()));
            }
        }
    }
    bail!(
        "{MAX_ATTEMPTS} files named {} already exist in {}",
        file_name(stamp, 0),
        dir.display()
    )
}

fn write_all(mut file: File, png: &[u8]) -> Result<()> {
    file.write_all(png)?;
    file.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use chrono::NaiveDate;

    use super::*;
    use crate::geometry::Size;
    use crate::test_support::scratch;

    #[test]
    fn a_file_is_read_when_present_and_a_folder_is_an_error() -> Result<()> {
        let dir = scratch("read-if-present")?;
        fs::create_dir_all(&dir)?;
        let file = dir.join("settings.conf");
        assert_eq!(read_if_present(&file)?, None);
        fs::write(&file, "text")?;
        assert_eq!(read_if_present(&file)?, Some("text".to_owned()));
        let error = read_if_present(&dir).err().map(|e| e.to_string());
        assert_eq!(error, Some(format!("cannot read {}", dir.display())));
        fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn the_stamp_is_date_and_time_with_dashes() -> Result<()> {
        let time = NaiveDate::from_ymd_opt(2026, 1, 2)
            .and_then(|date| date.and_hms_opt(3, 4, 5))
            .ok_or_else(|| anyhow!("bad test time"))?;
        assert_eq!(stamp(time), "2026-01-02_03-04-05");
        Ok(())
    }

    #[test]
    fn a_clash_appends_a_counter() {
        assert_eq!(
            file_name("2026-01-02_03-04-05", 0),
            "pv_scatto_2026-01-02_03-04-05.png"
        );
        assert_eq!(
            file_name("2026-01-02_03-04-05", 2),
            "pv_scatto_2026-01-02_03-04-05_2.png"
        );
    }

    #[test]
    fn save_new_creates_the_folder_and_never_overwrites() -> Result<()> {
        let dir = scratch("clash")?.join("nested");
        let first = save_new(&dir, "S", b"one")?;
        let second = save_new(&dir, "S", b"two")?;
        assert_eq!(first, dir.join("pv_scatto_S.png"));
        assert_eq!(second, dir.join("pv_scatto_S_1.png"));
        assert_eq!(fs::read(&first)?, b"one");
        assert_eq!(fs::read(&second)?, b"two");
        fs::remove_dir_all(dir.parent().unwrap_or(&dir))?;
        Ok(())
    }

    #[test]
    fn save_new_reports_a_folder_it_cannot_create() -> Result<()> {
        let dir = scratch("blocked")?;
        fs::create_dir_all(&dir)?;
        let blocker = dir.join("file");
        fs::write(&blocker, b"x")?;
        let error = save_new(&blocker.join("sub"), "S", b"png");
        assert!(error.is_err());
        fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_missing_folder_is_the_error_not_a_clash() -> Result<()> {
        let dir = scratch("missing")?;
        let error = create_free(&dir, "S")
            .err()
            .map(|error| format!("{error:#}"));
        let expected = format!("cannot create {}", dir.join("pv_scatto_S.png").display());
        assert!(error.is_some_and(|error| error.starts_with(&expected)));
        Ok(())
    }

    #[test]
    fn screenshots_go_to_a_pv_scatto_folder_under_pictures() -> Result<()> {
        let dir = screenshot_dir()?;
        assert!(dir.is_absolute());
        assert_eq!(dir.file_name(), Some(std::ffi::OsStr::new(FOLDER)));
        Ok(())
    }

    #[test]
    fn save_now_names_the_file_after_the_time() -> Result<()> {
        let dir = scratch("save-now")?;
        let path = save_now(&dir, b"png")?;
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let today = Local::now().format("pv_scatto_%Y-%m-%d_").to_string();
        assert!(name.starts_with(&today) && name.ends_with(".png"), "{name}");
        assert_eq!(fs::read(&path)?, b"png");
        fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn extra_chunks_ride_along_and_the_pixels_stay() -> Result<()> {
        let size = Size::new(1, 1).ok_or_else(|| anyhow!("empty"))?;
        let image = RgbImage::new(size, vec![9, 8, 7])?;
        let png = encode_png_with(&image, &[(*b"tsTA", b"hello")])?;
        let at = png.windows(4).position(|w| w == b"tsTA");
        let data = at.and_then(|at| png.get(at + 4..at + 9));
        assert_eq!(data, Some(&b"hello"[..]));
        let length = at.and_then(|at| png.get(at - 4..at));
        assert_eq!(length, Some(&[0, 0, 0, 5][..]));
        let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info()?;
        let mut pixels = vec![0; reader.output_buffer_size().unwrap_or(0)];
        reader.next_frame(&mut pixels)?;
        assert_eq!(&pixels[..3], image.rgb());
        Ok(())
    }

    #[test]
    fn the_png_holds_the_exact_rgb_pixels() -> Result<()> {
        let size = Size::new(2, 1).ok_or_else(|| anyhow!("empty"))?;
        let image = RgbImage::new(size, vec![1, 2, 3, 250, 251, 252])?;
        let png = encode_png(&image)?;
        let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info()?;
        let mut pixels = vec![0; reader.output_buffer_size().unwrap_or(0)];
        let info = reader.next_frame(&mut pixels)?;
        assert_eq!((info.width, info.height), (2, 1));
        assert_eq!(info.color_type, png::ColorType::Rgb);
        assert_eq!(&pixels[..info.buffer_size()], image.rgb());
        Ok(())
    }
}
