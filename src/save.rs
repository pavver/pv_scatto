//! Saving a capture: PNG encoding and decoding, the screenshot folder, and a file name from the local time
//! that never overwrites an existing file.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use chrono::{Local, NaiveDateTime};

use crate::geometry::Size;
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

/// Reads the PNG file at `path` as [`decode_png`] decodes it.
pub fn read_png(path: &Path) -> Result<RgbImage> {
    let png = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    decode_png(&png).with_context(|| format!("cannot open {}", path.display()))
}

/// Decodes any PNG into an opaque RGB image: grey becomes RGB, deeper samples become 8-bit, a
/// palette is looked up, and see-through pixels are laid over white.
pub fn decode_png(png: &[u8]) -> Result<RgbImage> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().context("this is not a PNG image")?;
    let mut samples = vec![
        0;
        reader
            .output_buffer_size()
            .context("the image is too large")?
    ];
    let frame = reader
        .next_frame(&mut samples)
        .context("the PNG image is damaged")?;
    let size = Size::new(frame.width, frame.height).context("the PNG image is empty")?;
    let channels = frame.color_type.samples();
    let rgb = samples[..frame.buffer_size()]
        .chunks_exact(channels)
        .flat_map(opaque)
        .collect();
    RgbImage::new(size, rgb)
}

/// The RGB of one pixel of 1 to 4 samples (grey, grey and alpha, RGB, RGBA), laid over white.
fn opaque(pixel: &[u8]) -> [u8; 3] {
    let (colour, alpha) = match *pixel {
        [grey] => ([grey; 3], 255),
        [grey, alpha] => ([grey; 3], alpha),
        [r, g, b] => ([r, g, b], 255),
        [r, g, b, alpha, ..] => ([r, g, b], alpha),
        [] => ([255; 3], 255),
    };
    let alpha = u16::from(alpha);
    colour.map(|c| ((u16::from(c) * alpha + 255 * (255 - alpha) + 127) / 255) as u8)
}

/// `~/Pictures/pv_scatto`, following `XDG_PICTURES_DIR`.
pub fn screenshot_dir() -> Result<PathBuf> {
    app_folder(dirs::picture_dir(), "Pictures")
}

/// `~/Videos/pv_scatto`, following `XDG_VIDEOS_DIR` when the user folders name one, where
/// recordings go.
pub fn video_dir() -> Result<PathBuf> {
    app_folder(videos(dirs::video_dir(), dirs::home_dir()), "Videos")
}

/// The Videos folder: the `xdg` one, or else `Videos` in `home`, as the user folders name none
/// until a desktop creates them.
fn videos(xdg: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    xdg.or_else(|| home.map(|home| home.join("Videos")))
}

/// The pv_scatto folder in the user folder `folder`, which the XDG variable for `name` sets.
fn app_folder(folder: Option<PathBuf>, name: &str) -> Result<PathBuf> {
    let folder = folder.ok_or_else(|| {
        anyhow!(
            "no {name} folder: neither XDG_{}_DIR nor HOME is set",
            name.to_uppercase()
        )
    })?;
    Ok(folder.join(FOLDER))
}

/// The time part of a file name: `YYYY-MM-DD_HH-MM-SS`.
pub fn stamp(time: NaiveDateTime) -> String {
    time.format("%Y-%m-%d_%H-%M-%S").to_string()
}

/// The extension of a saved image.
pub const PNG: &str = "png";
/// The extension of a project file: still a PNG, so any viewer shows it.
pub const PROJECT: &str = "pvs.png";

/// `pv_scatto_<stamp>.<extension>`, or `pv_scatto_<stamp>_<attempt>.<extension>` after a clash.
pub fn file_name(stamp: &str, attempt: u32, extension: &str) -> String {
    match attempt {
        0 => format!("{FOLDER}_{stamp}.{extension}"),
        n => format!("{FOLDER}_{stamp}_{n}.{extension}"),
    }
}

/// Writes `png` into `dir` (created when missing) under a free name with `extension` for the
/// local time now, and returns its path.
pub fn save_now(dir: &Path, extension: &str, png: &[u8]) -> Result<PathBuf> {
    save_new(dir, &stamp(Local::now().naive_local()), extension, png)
}

/// Writes `png` into `dir` (created when missing) under the first free name for `stamp` with
/// `extension`, and returns its path. A file that fails halfway is removed.
pub fn save_new(dir: &Path, stamp: &str, extension: &str, png: &[u8]) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let (path, file) = create_free(dir, stamp, extension)?;
    if let Err(error) = write_all(file, png) {
        std::fs::remove_file(&path).with_context(|| {
            format!("cannot remove the unfinished {}: {error:#}", path.display())
        })?;
        return Err(error.context(format!("cannot write {}", path.display())));
    }
    Ok(path)
}

/// Creates an empty file in `dir` (created when missing) under the first free name for `stamp`
/// with `extension`, for a writer that fills it later, such as the video encoder; returns its
/// path.
pub fn claim(dir: &Path, stamp: &str, extension: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    create_free(dir, stamp, extension).map(|(path, _)| path)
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

/// Creates the first name for `stamp` with `extension` in `dir` that does not exist yet.
fn create_free(dir: &Path, stamp: &str, extension: &str) -> Result<(PathBuf, File)> {
    for attempt in 0..MAX_ATTEMPTS {
        let path = dir.join(file_name(stamp, attempt, extension));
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
        file_name(stamp, 0, extension),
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
    use crate::test_support::scratch;

    #[test]
    fn a_png_file_reads_back_and_a_missing_or_damaged_one_is_named() -> Result<()> {
        let dir = scratch("read-png")?;
        fs::create_dir_all(&dir)?;
        let shot = dir.join("shot.png");
        fs::write(&shot, encode_png(&crate::test_support::counting())?)?;
        assert_eq!(read_png(&shot)?, crate::test_support::counting());
        let missing = dir.join("missing.png");
        let error = read_png(&missing).err().map(|e| e.to_string());
        assert_eq!(error, Some(format!("cannot read {}", missing.display())));
        fs::write(&shot, b"text")?;
        let error = read_png(&shot).err().map(|e| e.to_string());
        assert_eq!(error, Some(format!("cannot open {}", shot.display())));
        fs::remove_dir_all(&dir)?;
        Ok(())
    }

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
            file_name("2026-01-02_03-04-05", 0, PNG),
            "pv_scatto_2026-01-02_03-04-05.png"
        );
        assert_eq!(
            file_name("2026-01-02_03-04-05", 2, PNG),
            "pv_scatto_2026-01-02_03-04-05_2.png"
        );
        assert_eq!(
            file_name("2026-01-02_03-04-05", 1, PROJECT),
            "pv_scatto_2026-01-02_03-04-05_1.pvs.png"
        );
    }

    #[test]
    fn a_claimed_name_is_an_empty_file_and_the_next_claim_takes_another() -> Result<()> {
        let dir = scratch("save-claim")?;
        let first = claim(&dir, "2026-12-26_10-00-00", "mp4")?;
        let second = claim(&dir, "2026-12-26_10-00-00", "mp4")?;
        assert_eq!(first, dir.join("pv_scatto_2026-12-26_10-00-00.mp4"));
        assert_eq!(second, dir.join("pv_scatto_2026-12-26_10-00-00_1.mp4"));
        assert_eq!(std::fs::read(&first)?.len(), 0);
        assert!(video_dir()?.ends_with("pv_scatto"));
        let home = || Some(PathBuf::from("/home/u"));
        let xdg = Some(PathBuf::from("/data/Films"));
        assert_eq!(videos(xdg.clone(), home()), xdg);
        assert_eq!(videos(None, home()), Some(PathBuf::from("/home/u/Videos")));
        assert_eq!(videos(None, None), None);
        let none = app_folder(None, "Videos").err().map(|e| e.to_string());
        assert_eq!(
            none.as_deref(),
            Some("no Videos folder: neither XDG_VIDEOS_DIR nor HOME is set")
        );
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn save_new_creates_the_folder_and_never_overwrites() -> Result<()> {
        let dir = scratch("clash")?.join("nested");
        let first = save_new(&dir, "S", PNG, b"one")?;
        let second = save_new(&dir, "S", PNG, b"two")?;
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
        let error = save_new(&blocker.join("sub"), "S", PNG, b"png");
        assert!(error.is_err());
        fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_missing_folder_is_the_error_not_a_clash() -> Result<()> {
        let dir = scratch("missing")?;
        let error = create_free(&dir, "S", PNG)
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
        let path = save_now(&dir, PNG, b"png")?;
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

    /// A 2x1 PNG of `color` with the samples `data`.
    fn encoded(color: png::ColorType, depth: png::BitDepth, data: &[u8]) -> Result<Vec<u8>> {
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, 2, 1);
        encoder.set_color(color);
        encoder.set_depth(depth);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(data)?;
        writer.finish()?;
        Ok(png)
    }

    #[test]
    fn decode_png_reads_back_what_encode_png_wrote() -> Result<()> {
        let size = Size::new(2, 1).ok_or_else(|| anyhow!("empty"))?;
        let image = RgbImage::new(size, vec![1, 2, 3, 250, 251, 252])?;
        assert_eq!(decode_png(&encode_png(&image)?)?, image);
        Ok(())
    }

    #[test]
    fn decode_png_turns_grey_deep_and_see_through_pngs_into_opaque_rgb() -> Result<()> {
        use png::{BitDepth, ColorType};
        let grey = encoded(ColorType::Grayscale, BitDepth::Eight, &[0, 200])?;
        assert_eq!(decode_png(&grey)?.rgb(), [0, 0, 0, 200, 200, 200]);
        let deep = encoded(
            ColorType::Rgb,
            BitDepth::Sixteen,
            &[1, 0, 2, 0, 3, 0, 4, 0, 5, 0, 6, 0],
        )?;
        assert_eq!(decode_png(&deep)?.rgb(), [1, 2, 3, 4, 5, 6]);
        // Half see-through black over white is mid grey; a clear pixel is white.
        let rgba = encoded(
            ColorType::Rgba,
            BitDepth::Eight,
            &[0, 0, 0, 128, 9, 9, 9, 0],
        )?;
        assert_eq!(decode_png(&rgba)?.rgb(), [127, 127, 127, 255, 255, 255]);
        let grey_alpha = encoded(ColorType::GrayscaleAlpha, BitDepth::Eight, &[10, 255, 0, 0])?;
        assert_eq!(decode_png(&grey_alpha)?.rgb(), [10, 10, 10, 255, 255, 255]);
        Ok(())
    }

    #[test]
    fn decode_png_refuses_what_is_not_a_png() {
        let error = decode_png(b"GIF89a").err().map(|e| e.to_string());
        assert_eq!(error.as_deref(), Some("this is not a PNG image"));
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
