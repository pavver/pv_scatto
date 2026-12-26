//! The image file formats pv_scatto saves and opens: PNG, JPEG, WebP, BMP, GIF and TIFF, picked
//! by a file's extension or by the `save_format` setting, with the JPEG quality.

use std::ffi::OsStr;
use std::io::Cursor;
use std::path::Path;

use ::image::codecs::bmp::BmpEncoder;
use ::image::codecs::gif::GifEncoder;
use ::image::codecs::jpeg::JpegEncoder;
use ::image::codecs::tiff::TiffEncoder;
use ::image::codecs::webp::WebPEncoder;
use ::image::{ExtendedColorType, ImageEncoder};
use anyhow::{Context, Result, anyhow, ensure};

use crate::geometry::Size;
use crate::image::RgbImage;
use crate::save::{PNG_SIGNATURE, decode_png, encode_png, opaque, read_with};

/// How hard the GIF encoder works on its palette: 1 is best and slowest, 30 fastest; 10 keeps a
/// full-screen capture under a second.
const GIF_SPEED: i32 = 10;

/// A file format an image is saved in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    /// Lossless; the default, and the only one that keeps a project's objects.
    #[default]
    Png,
    /// Lossy, at a [`Quality`].
    Jpeg,
    /// Lossless WebP.
    WebP,
    Bmp,
    /// 256 colours at most.
    Gif,
    Tiff,
}

impl Format {
    /// Every format, in the order menus list them.
    pub const ALL: [Self; 6] = [
        Self::Png,
        Self::Jpeg,
        Self::WebP,
        Self::Bmp,
        Self::Gif,
        Self::Tiff,
    ];

    /// The file name extensions of the format, lower case; the first is the one new files get.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Png => &["png"],
            Self::Jpeg => &["jpg", "jpeg"],
            Self::WebP => &["webp"],
            Self::Bmp => &["bmp"],
            Self::Gif => &["gif"],
            Self::Tiff => &["tif", "tiff"],
        }
    }

    /// The extension new files get.
    pub fn extension(self) -> &'static str {
        self.extensions()[0]
    }

    /// The word of the format in the settings file.
    pub fn word(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
            Self::WebP => "webp",
            Self::Bmp => "bmp",
            Self::Gif => "gif",
            Self::Tiff => "tiff",
        }
    }

    /// The name people know the format by.
    pub fn name(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::WebP => "WebP",
            Self::Bmp => "BMP",
            Self::Gif => "GIF",
            Self::Tiff => "TIFF",
        }
    }

    /// The longest side the format can hold, in pixels, where it has a limit.
    pub fn max_side(self) -> Option<u32> {
        match self {
            Self::WebP => Some(16_383),
            Self::Jpeg | Self::Gif => Some(65_535),
            Self::Png | Self::Bmp | Self::Tiff => None,
        }
    }

    /// The format the settings word `word` names.
    pub fn of_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|format| format.word() == word)
    }

    /// The format the extension of `path` names, in any letter case.
    pub fn of_path(path: &Path) -> Result<Self> {
        let extension = path
            .extension()
            .and_then(OsStr::to_str)
            .map(str::to_ascii_lowercase);
        extension
            .and_then(|extension| {
                Self::ALL
                    .into_iter()
                    .find(|format| format.extensions().contains(&extension.as_str()))
            })
            .ok_or_else(|| {
                anyhow!(
                    "{} does not end in an image extension: {}",
                    path.display(),
                    globs().join(" ")
                )
            })
    }
}

/// `*.<extension>` for every extension of every format, lower case, then upper case, as the
/// file chooser's filter lists them.
pub fn globs() -> Vec<String> {
    let lower = Format::ALL
        .iter()
        .flat_map(|format| format.extensions())
        .map(|extension| format!("*.{extension}"));
    let upper = lower.clone().map(|glob| glob.to_ascii_uppercase());
    lower.chain(upper).collect()
}

/// How good a JPEG looks, from 1 (smallest) to 100 (best).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quality(u8);

impl Quality {
    /// The quality a JPEG gets unless the settings say otherwise.
    pub const DEFAULT: Self = Self(90);

    /// A quality, or `None` outside 1 to 100.
    pub const fn new(quality: u8) -> Option<Self> {
        if quality >= 1 && quality <= 100 {
            Some(Self(quality))
        } else {
            None
        }
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

impl Default for Quality {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How new image files are written: the format of files with no name yet, and the JPEG quality.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Encoding {
    pub format: Format,
    pub jpeg_quality: Quality,
}

/// The file of `image` in `format`; a JPEG at `quality`.
pub fn encode(image: &RgbImage, format: Format, quality: Quality) -> Result<Vec<u8>> {
    let (width, height) = (image.size().width(), image.size().height());
    if let Some(most) = format.max_side() {
        ensure!(
            width <= most && height <= most,
            "a {} image is at most {most} pixels on a side; this one is {width} \u{d7} {height}",
            format.name()
        );
    }
    let (rgb, colour) = (image.rgb(), ExtendedColorType::Rgb8);
    let mut file = Cursor::new(Vec::new());
    let written = match format {
        Format::Png => return encode_png(image),
        Format::Jpeg => JpegEncoder::new_with_quality(&mut file, quality.get())
            .write_image(rgb, width, height, colour),
        Format::WebP => {
            WebPEncoder::new_lossless(&mut file).write_image(rgb, width, height, colour)
        }
        Format::Bmp => BmpEncoder::new(&mut file).write_image(rgb, width, height, colour),
        Format::Gif => {
            GifEncoder::new_with_speed(&mut file, GIF_SPEED).encode(rgb, width, height, colour)
        }
        Format::Tiff => TiffEncoder::new(&mut file).write_image(rgb, width, height, colour),
    };
    written.with_context(|| format!("cannot encode the {} image", format.name()))?;
    Ok(file.into_inner())
}

/// The opaque image in a file of any format here; see-through pixels are laid over white, as
/// [`decode_png`] lays them.
pub fn decode(file: &[u8]) -> Result<RgbImage> {
    if file.starts_with(&PNG_SIGNATURE) {
        return decode_png(file);
    }
    let decoded = ::image::load_from_memory(file).with_context(|| {
        format!(
            "this is not an image pv_scatto opens ({})",
            Format::ALL.map(Format::name).join(", ")
        )
    })?;
    let rgba = decoded.to_rgba8();
    let size = Size::new(rgba.width(), rgba.height()).context("the image is empty")?;
    RgbImage::new(
        size,
        rgba.as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| opaque(pixel))
            .collect(),
    )
}

/// The image in the file at `path`, as [`decode`] reads it.
pub fn read(path: &Path) -> Result<RgbImage> {
    read_with(path, decode)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::test_support::{counting, scratch};

    #[test]
    fn the_extension_picks_the_format_in_any_case() -> Result<()> {
        let of = |name: &str| Format::of_path(&PathBuf::from(name));
        assert_eq!(of("a.png")?, Format::Png);
        assert_eq!(of("a.JPG")?, Format::Jpeg);
        assert_eq!(of("a.jpeg")?, Format::Jpeg);
        assert_eq!(of("a.webp")?, Format::WebP);
        assert_eq!(of("a.Bmp")?, Format::Bmp);
        assert_eq!(of("a.gif")?, Format::Gif);
        assert_eq!(of("a.tif")?, Format::Tiff);
        assert_eq!(of("a.tiff")?, Format::Tiff);
        assert_eq!(of("a.pvs.png")?, Format::Png);
        let error = of("a.xcf").err().map(|e| e.to_string());
        assert_eq!(
            error.as_deref(),
            Some(
                "a.xcf does not end in an image extension: *.png *.jpg *.jpeg *.webp *.bmp \
                 *.gif *.tif *.tiff *.PNG *.JPG *.JPEG *.WEBP *.BMP *.GIF *.TIF *.TIFF"
            )
        );
        assert!(of("noextension").is_err());
        Ok(())
    }

    #[test]
    fn settings_words_name_each_format_once() {
        for format in Format::ALL {
            assert_eq!(Format::of_word(format.word()), Some(format));
            assert!(format.extensions().contains(&format.extension()));
        }
        assert_eq!(Format::of_word("jpg"), None);
        assert_eq!(Format::default(), Format::Png);
        let names = Format::ALL.map(Format::name).join(" ");
        assert_eq!(names, "PNG JPEG WebP BMP GIF TIFF");
    }

    #[test]
    fn quality_is_one_to_a_hundred() {
        assert_eq!(Quality::new(0), None);
        assert_eq!(Quality::new(1).map(Quality::get), Some(1));
        assert_eq!(Quality::new(100).map(Quality::get), Some(100));
        assert_eq!(Quality::new(101), None);
        assert_eq!(Quality::default().get(), 90);
    }

    #[test]
    fn lossless_formats_read_back_the_exact_pixels() -> Result<()> {
        for format in [Format::Png, Format::WebP, Format::Bmp, Format::Tiff] {
            let file = encode(&counting(), format, Quality::DEFAULT)?;
            assert_eq!(decode(&file)?, counting(), "{format:?}");
            assert_eq!(
                Format::of_path(Path::new(&format!("x.{}", format.extension())))?,
                format
            );
        }
        assert_eq!(
            encode(&counting(), Format::Png, Quality::DEFAULT)?,
            encode_png(&counting())?
        );
        Ok(())
    }

    #[test]
    fn jpeg_and_gif_read_back_close_and_jpeg_quality_changes_the_size() -> Result<()> {
        let image = crate::editor::fixtures::plain(64, 64, [200, 40, 90]);
        for format in [Format::Jpeg, Format::Gif] {
            let back = decode(&encode(&image, format, Quality::DEFAULT)?)?;
            assert_eq!(back.size(), image.size());
            let near = back
                .rgb()
                .iter()
                .zip(image.rgb())
                .all(|(a, b)| a.abs_diff(*b) <= 8);
            assert!(near, "{format:?}");
        }
        let noisy = RgbImage::new(
            crate::test_support::size(64, 64),
            (0..64 * 64 * 3)
                .map(|i: u32| (i * 7919 % 251) as u8)
                .collect(),
        )?;
        let small = encode(&noisy, Format::Jpeg, Quality(10))?.len();
        let large = encode(&noisy, Format::Jpeg, Quality(100))?.len();
        assert!(small < large, "{small} < {large}");
        Ok(())
    }

    #[test]
    fn a_format_refuses_a_side_longer_than_it_holds() -> Result<()> {
        let tall = crate::editor::fixtures::plain(1, 16_384, [0, 0, 0]);
        let error = encode(&tall, Format::WebP, Quality::DEFAULT)
            .err()
            .map(|e| e.to_string());
        assert_eq!(
            error.as_deref(),
            Some("a WebP image is at most 16383 pixels on a side; this one is 1 \u{d7} 16384")
        );
        assert!(encode(&tall, Format::Png, Quality::DEFAULT).is_ok());
        assert!(encode(&tall, Format::Jpeg, Quality::DEFAULT).is_ok());
        let wide = crate::editor::fixtures::plain(16_383, 1, [0, 0, 0]);
        assert!(encode(&wide, Format::WebP, Quality::DEFAULT).is_ok());
        assert_eq!(Format::Gif.max_side(), Some(65_535));
        assert_eq!(Format::Tiff.max_side(), None);
        Ok(())
    }

    #[test]
    fn anything_else_is_refused_and_a_file_is_named() -> Result<()> {
        let error = decode(b"text").err().map(|e| e.to_string());
        assert_eq!(
            error.as_deref(),
            Some("this is not an image pv_scatto opens (PNG, JPEG, WebP, BMP, GIF, TIFF)")
        );
        let dir = scratch("format-read")?;
        std::fs::create_dir_all(&dir)?;
        let shot = dir.join("shot.bmp");
        std::fs::write(&shot, encode(&counting(), Format::Bmp, Quality::DEFAULT)?)?;
        assert_eq!(read(&shot)?, counting());
        let missing = read(&dir.join("none.gif")).err().map(|e| e.to_string());
        assert_eq!(
            missing,
            Some(format!("cannot read {}", dir.join("none.gif").display()))
        );
        std::fs::write(&shot, b"junk")?;
        let damaged = read(&shot).err().map(|e| e.to_string());
        assert_eq!(damaged, Some(format!("cannot open {}", shot.display())));
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
