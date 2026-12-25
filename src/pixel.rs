//! Conversion of raw `QImage` buffers (as sent by KWin) into tightly packed,
//! straight-alpha RGBA8.
//!
//! KWin's `org.kde.KWin.ScreenShot2` interface writes the bytes of a `QImage`
//! into a pipe and reports the `QImage::Format` enum value, the stride (bytes
//! per line, may include padding) and the dimensions in the reply metadata.

use anyhow::{Result, bail, ensure};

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
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Rgb888 | Self::Bgr888 => 3,
            Self::Rgbx64 | Self::Rgba64 | Self::Rgba64Premultiplied => 8,
            _ => 4,
        }
    }

    fn is_premultiplied(self) -> bool {
        matches!(
            self,
            Self::Argb32Premultiplied | Self::Rgba8888Premultiplied | Self::Rgba64Premultiplied
        )
    }

    /// Decodes one source pixel into (possibly premultiplied) RGBA8.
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
            Self::Rgb888 => [px[0], px[1], px[2], 255],
            Self::Bgr888 => [px[2], px[1], px[0], 255],
            Self::Rgbx8888 => [px[0], px[1], px[2], 255],
            Self::Rgba8888 | Self::Rgba8888Premultiplied => [px[0], px[1], px[2], px[3]],
            Self::Rgbx64 => [c16(0), c16(1), c16(2), 255],
            Self::Rgba64 | Self::Rgba64Premultiplied => [c16(0), c16(1), c16(2), c16(3)],
        }
    }
}

/// Undoes alpha premultiplication with rounding.
fn unpremultiply([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    match a {
        0 => [0, 0, 0, 0],
        255 => [r, g, b, a],
        _ => {
            let a32 = u32::from(a);
            let f = |c: u8| ((u32::from(c) * 255 + a32 / 2) / a32).min(255) as u8;
            [f(r), f(g), f(b), a]
        }
    }
}

/// Converts a raw buffer into tightly packed straight-alpha RGBA8.
pub fn to_rgba8(
    data: &[u8],
    width: u32,
    height: u32,
    stride: usize,
    format: QImageFormat,
) -> Result<Vec<u8>> {
    let (w, h) = (width as usize, height as usize);
    let bpp = format.bytes_per_pixel();
    ensure!(
        stride >= w * bpp,
        "stride {stride} is smaller than width {w} * {bpp} bytes"
    );
    // The last line may be unpadded, so only require `w * bpp` bytes for it.
    let needed = if h == 0 {
        0
    } else {
        stride * (h - 1) + w * bpp
    };
    ensure!(
        data.len() >= needed,
        "image buffer too short: got {} bytes, need {needed}",
        data.len()
    );

    let premultiplied = format.is_premultiplied();
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let line = &data[y * stride..y * stride + w * bpp];
        for px in line.chunks_exact(bpp) {
            let rgba = format.read_pixel(px);
            out.extend_from_slice(&if premultiplied {
                unpremultiply(rgba)
            } else {
                rgba
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argb_ne(a: u8, r: u8, g: u8, b: u8) -> [u8; 4] {
        (u32::from(a) << 24 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)).to_ne_bytes()
    }

    #[test]
    fn argb32_premultiplied_with_stride_padding() {
        // 2x2 image, stride 12 (4 bytes of padding per line).
        let mut data = Vec::new();
        data.extend_from_slice(&argb_ne(255, 10, 20, 30));
        data.extend_from_slice(&argb_ne(128, 64, 32, 0)); // premultiplied half alpha
        data.extend_from_slice(&[0xAA; 4]); // padding
        data.extend_from_slice(&argb_ne(0, 0, 0, 0));
        data.extend_from_slice(&argb_ne(255, 255, 255, 255));
        let fmt = QImageFormat::from_qt(6).unwrap();
        let out = to_rgba8(&data, 2, 2, 12, fmt).unwrap();
        assert_eq!(
            out,
            vec![
                10, 20, 30, 255, 128, 64, 0, 128, 0, 0, 0, 0, 255, 255, 255, 255
            ]
        );
    }

    #[test]
    fn rgbx8888_forces_opaque() {
        let data = [1, 2, 3, 0, 4, 5, 6, 7];
        let out = to_rgba8(&data, 2, 1, 8, QImageFormat::Rgbx8888).unwrap();
        assert_eq!(out, vec![1, 2, 3, 255, 4, 5, 6, 255]);
    }

    #[test]
    fn rgb32_ignores_alpha_byte() {
        let data = argb_ne(0, 9, 8, 7);
        let out = to_rgba8(&data, 1, 1, 4, QImageFormat::Rgb32).unwrap();
        assert_eq!(out, vec![9, 8, 7, 255]);
    }

    #[test]
    fn rgba64_takes_high_byte() {
        let mut data = Vec::new();
        for c in [0x1234u16, 0xABCD, 0x00FF, 0xFFFF] {
            data.extend_from_slice(&c.to_ne_bytes());
        }
        let out = to_rgba8(&data, 1, 1, 8, QImageFormat::Rgba64).unwrap();
        assert_eq!(out, vec![0x12, 0xAB, 0x00, 0xFF]);
    }

    #[test]
    fn short_buffer_is_an_error() {
        assert!(to_rgba8(&[0; 7], 2, 1, 8, QImageFormat::Rgba8888).is_err());
        assert!(to_rgba8(&[0; 8], 2, 1, 4, QImageFormat::Rgba8888).is_err());
    }

    #[test]
    fn unknown_format_is_an_error() {
        assert!(QImageFormat::from_qt(36).is_err());
    }
}
