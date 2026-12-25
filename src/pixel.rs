//! Decoding raw `QImage` buffers, as KWin sends them, into opaque RGB.
//!
//! KWin's `org.kde.KWin.ScreenShot2` interface writes the bytes of a `QImage` into a pipe and
//! reports the `QImage::Format` enum value, the stride (bytes per line, may include padding) and
//! the dimensions in the reply metadata.
//!
//! A screen capture is the composited output, so it is opaque already (`Format_RGBX8888`). A
//! format with alpha is composited onto black, which for premultiplied formats is the stored
//! colour itself, so the result is what an opaque screen would show.

use anyhow::{Result, bail, ensure};
use eframe::egui::Color32;

use crate::geometry::Size;
use crate::image::RgbImage;

/// The subset of `QImage::Format` values we know how to decode.
///
/// Numbers are the values of the `QImage::Format` enum in Qt 6.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QImageFormat {
    /// `Format_RGB32` (4): native-endian `0xffRRGGBB`, i.e. `B G R X` bytes on little-endian.
    Rgb32,
    /// `Format_ARGB32` (5): native-endian `0xAARRGGBB`.
    Argb32,
    /// `Format_ARGB32_Premultiplied` (6).
    Argb32Premultiplied,
    /// `Format_RGB888` (13): `R G B` bytes.
    Rgb888,
    /// `Format_RGBX8888` (16): `R G B X` bytes.
    Rgbx8888,
    /// `Format_RGBA8888` (17): `R G B A` bytes.
    Rgba8888,
    /// `Format_RGBA8888_Premultiplied` (18).
    Rgba8888Premultiplied,
    /// `Format_RGBX64` (25): native-endian `u16` per channel, `R G B X`.
    Rgbx64,
    /// `Format_RGBA64` (26).
    Rgba64,
    /// `Format_RGBA64_Premultiplied` (27).
    Rgba64Premultiplied,
    /// `Format_BGR888` (29): `B G R` bytes.
    Bgr888,
}

impl QImageFormat {
    /// Maps a raw `QImage::Format` enum value to a known format.
    pub fn from_qt(value: u32) -> Result<Self> {
        Ok(match value {
            4 => Self::Rgb32,
            5 => Self::Argb32,
            6 => Self::Argb32Premultiplied,
            13 => Self::Rgb888,
            16 => Self::Rgbx8888,
            17 => Self::Rgba8888,
            18 => Self::Rgba8888Premultiplied,
            25 => Self::Rgbx64,
            26 => Self::Rgba64,
            27 => Self::Rgba64Premultiplied,
            29 => Self::Bgr888,
            other => bail!("unsupported QImage::Format value {other}"),
        })
    }

    /// Bytes per pixel in the source buffer.
    fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Rgb888 | Self::Bgr888 => 3,
            Self::Rgbx64 | Self::Rgba64 | Self::Rgba64Premultiplied => 8,
            _ => 4,
        }
    }

    /// Whether the colour channels are stored multiplied by alpha already.
    fn is_premultiplied(self) -> bool {
        matches!(
            self,
            Self::Argb32Premultiplied | Self::Rgba8888Premultiplied | Self::Rgba64Premultiplied
        )
    }

    /// Decodes one source pixel into RGBA8 as stored (premultiplied or not).
    fn read_pixel(self, px: &[u8]) -> [u8; 4] {
        // 32-bit "ARGB" formats are stored as a native-endian u32.
        let argb = |px: &[u8]| {
            let v = u32::from_ne_bytes([px[0], px[1], px[2], px[3]]);
            [(v >> 16) as u8, (v >> 8) as u8, v as u8, (v >> 24) as u8]
        };
        // 64-bit formats: native-endian u16 per channel, keep the high byte.
        let c16 = |i: usize| (u16::from_ne_bytes([px[2 * i], px[2 * i + 1]]) >> 8) as u8;
        match self {
            Self::Rgb32 => {
                let [r, g, b, _] = argb(px);
                [r, g, b, 255]
            }
            Self::Argb32 | Self::Argb32Premultiplied => argb(px),
            Self::Rgb888 | Self::Rgbx8888 => [px[0], px[1], px[2], 255],
            Self::Bgr888 => [px[2], px[1], px[0], 255],
            Self::Rgba8888 | Self::Rgba8888Premultiplied => [px[0], px[1], px[2], px[3]],
            Self::Rgbx64 => [c16(0), c16(1), c16(2), 255],
            Self::Rgba64 | Self::Rgba64Premultiplied => [c16(0), c16(1), c16(2), c16(3)],
        }
    }
}

/// A pixel composited onto black: straight colours are scaled by alpha with rounding;
/// premultiplied colours already are.
fn over_black([r, g, b, a]: [u8; 4], premultiplied: bool) -> [u8; 3] {
    if premultiplied {
        return [r, g, b];
    }
    let [r, g, b, _] = Color32::from_rgba_unmultiplied(r, g, b, a).to_array();
    [r, g, b]
}

/// Converts a raw `QImage` buffer of `size` with `stride` bytes per line into an opaque image.
pub fn decode(data: &[u8], size: Size, stride: usize, format: QImageFormat) -> Result<RgbImage> {
    let (w, h) = (size.width() as usize, size.height() as usize);
    let bpp = format.bytes_per_pixel();
    ensure!(
        stride >= w * bpp,
        "stride {stride} is smaller than width {w} * {bpp} bytes"
    );
    // The last line may be unpadded, so only require `w * bpp` bytes for it.
    let needed = stride * (h - 1) + w * bpp;
    ensure!(
        data.len() >= needed,
        "image buffer too short: got {} bytes, need {needed}",
        data.len()
    );
    let premultiplied = format.is_premultiplied();
    let mut rgb = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        let line = &data[y * stride..y * stride + w * bpp];
        for px in line.chunks_exact(bpp) {
            rgb.extend_from_slice(&over_black(format.read_pixel(px), premultiplied));
        }
    }
    RgbImage::new(size, rgb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::size;

    fn argb_ne(a: u8, r: u8, g: u8, b: u8) -> [u8; 4] {
        (u32::from(a) << 24 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)).to_ne_bytes()
    }

    #[test]
    fn premultiplied_colours_are_kept_and_stride_padding_is_skipped() -> Result<()> {
        // 2x2 image, stride 12 (4 bytes of padding per line).
        let mut data = Vec::new();
        data.extend_from_slice(&argb_ne(255, 10, 20, 30));
        data.extend_from_slice(&argb_ne(128, 64, 32, 0));
        data.extend_from_slice(&[0xAA; 4]);
        data.extend_from_slice(&argb_ne(0, 0, 0, 0));
        data.extend_from_slice(&argb_ne(255, 255, 255, 255));
        let fmt = QImageFormat::from_qt(6)?;
        let image = decode(&data, size(2, 2), 12, fmt)?;
        assert_eq!(
            image.rgb(),
            &[10, 20, 30, 64, 32, 0, 0, 0, 0, 255, 255, 255]
        );
        Ok(())
    }

    #[test]
    fn straight_alpha_is_composited_onto_black() -> Result<()> {
        let data = [200, 100, 50, 128, 255, 255, 255, 0, 9, 8, 7, 255];
        let image = decode(&data, size(3, 1), 12, QImageFormat::Rgba8888)?;
        assert_eq!(image.rgb(), &[100, 50, 25, 0, 0, 0, 9, 8, 7]);
        Ok(())
    }

    #[test]
    fn straight_argb32_reads_its_alpha_from_the_top_byte() -> Result<()> {
        let data = argb_ne(128, 200, 100, 50);
        let image = decode(&data, size(1, 1), 4, QImageFormat::Argb32)?;
        assert_eq!(image.rgb(), &[100, 50, 25]);
        Ok(())
    }

    #[test]
    fn rgbx8888_ignores_the_padding_byte() -> Result<()> {
        let data = [1, 2, 3, 0, 4, 5, 6, 7];
        let image = decode(&data, size(2, 1), 8, QImageFormat::Rgbx8888)?;
        assert_eq!(image.rgb(), &[1, 2, 3, 4, 5, 6]);
        Ok(())
    }

    #[test]
    fn rgb32_ignores_the_alpha_byte() -> Result<()> {
        let data = argb_ne(0, 9, 8, 7);
        let image = decode(&data, size(1, 1), 4, QImageFormat::Rgb32)?;
        assert_eq!(image.rgb(), &[9, 8, 7]);
        Ok(())
    }

    #[test]
    fn bgr888_swaps_the_channels() -> Result<()> {
        let image = decode(&[1, 2, 3], size(1, 1), 3, QImageFormat::Bgr888)?;
        assert_eq!(image.rgb(), &[3, 2, 1]);
        Ok(())
    }

    #[test]
    fn rgba64_takes_the_high_byte_and_its_alpha() -> Result<()> {
        let mut data = Vec::new();
        for c in [0x1234u16, 0xABCD, 0x00FF, 0xFFFF] {
            data.extend_from_slice(&c.to_ne_bytes());
        }
        let image = decode(&data, size(1, 1), 8, QImageFormat::Rgba64Premultiplied)?;
        assert_eq!(image.rgb(), &[0x12, 0xAB, 0x00]);
        Ok(())
    }

    #[test]
    fn a_short_buffer_or_stride_is_an_error() -> Result<()> {
        assert!(decode(&[0; 7], size(2, 1), 8, QImageFormat::Rgba8888).is_err());
        assert!(decode(&[0; 8], size(2, 1), 4, QImageFormat::Rgba8888).is_err());
        Ok(())
    }

    #[test]
    fn the_last_line_may_lack_its_padding() -> Result<()> {
        let data = [1, 2, 3, 0, 0, 0, 4, 5, 6];
        let image = decode(&data, size(1, 2), 6, QImageFormat::Rgb888)?;
        assert_eq!(image.rgb(), &[1, 2, 3, 4, 5, 6]);
        Ok(())
    }

    #[test]
    fn every_known_qt_value_maps_to_its_format() -> Result<()> {
        use QImageFormat::*;
        let table = [
            (4, Rgb32),
            (5, Argb32),
            (6, Argb32Premultiplied),
            (13, Rgb888),
            (16, Rgbx8888),
            (17, Rgba8888),
            (18, Rgba8888Premultiplied),
            (25, Rgbx64),
            (26, Rgba64),
            (27, Rgba64Premultiplied),
            (29, Bgr888),
        ];
        for (value, format) in table {
            assert_eq!(QImageFormat::from_qt(value)?, format);
        }
        Ok(())
    }

    #[test]
    fn an_unknown_format_is_an_error() {
        assert!(QImageFormat::from_qt(36).is_err());
    }
}
