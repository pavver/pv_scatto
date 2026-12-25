//! The app icon: its names in the icon theme, the SVGs a user install copies into the theme, and
//! the rasters the tray carries for when the theme has no pv_scatto icon (a build run from the
//! source tree). `scripts/render-icons.sh` renders the rasters from `assets/pv_scatto.svg`.

use anyhow::{Context, Result, bail};
use ksni::Icon;

/// The full-colour icon of the desktop entry and the notifications.
pub const ICON: &str = "pv_scatto";
/// The tray icon: brackets in the panel's text colour around the shutter.
pub const TRAY_ICON: &str = "pv_scatto-symbolic";

/// Each icon's theme name and SVG, as installed under `hicolor/scalable/apps`.
pub const SVGS: [(&str, &str); 2] = [
    (ICON, include_str!("../assets/pv_scatto.svg")),
    (TRAY_ICON, include_str!("../assets/pv_scatto-symbolic.svg")),
];

/// The full-colour icon as 8-bit RGBA PNGs, smallest first.
const RASTERS: [&[u8]; 4] = [
    include_bytes!("../assets/pv_scatto-16.png"),
    include_bytes!("../assets/pv_scatto-22.png"),
    include_bytes!("../assets/pv_scatto-32.png"),
    include_bytes!("../assets/pv_scatto-48.png"),
];

/// An 8-bit RGBA PNG as a tray pixmap: ARGB32 in network byte order.
fn argb(png: &[u8]) -> Result<Icon> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .context("cannot read the icon PNG")?;
    let size = reader
        .output_buffer_size()
        .context("the icon PNG is too large")?;
    let mut rgba = vec![0; size];
    let info = reader
        .next_frame(&mut rgba)
        .context("cannot decode the icon PNG")?;
    if (info.color_type, info.bit_depth) != (png::ColorType::Rgba, png::BitDepth::Eight) {
        bail!("the icon PNG is not 8-bit RGBA");
    }
    let data = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, a]| [a, r, g, b])
        .collect();
    Ok(Icon {
        width: i32::try_from(info.width).context("the icon PNG is too wide")?,
        height: i32::try_from(info.height).context("the icon PNG is too high")?,
        data,
    })
}

/// The tray pixmaps of every embedded raster.
pub fn pixmaps() -> Result<Vec<Icon>> {
    RASTERS.iter().map(|png| argb(png)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PNG of `width` x 1 pixels of `color` type holding `data`.
    fn png(width: u32, color: png::ColorType, data: &[u8]) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, width, 1);
        encoder.set_color(color);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(data)?;
        writer.finish()?;
        Ok(out)
    }

    #[test]
    fn a_pixmap_puts_alpha_first() -> Result<()> {
        let icon = argb(&png(2, png::ColorType::Rgba, &[1, 2, 3, 4, 5, 6, 7, 8])?)?;
        assert_eq!((icon.width, icon.height), (2, 1));
        assert_eq!(icon.data, [4, 1, 2, 3, 8, 5, 6, 7]);
        Ok(())
    }

    #[test]
    fn a_png_without_alpha_is_refused() -> Result<()> {
        let error = argb(&png(1, png::ColorType::Rgb, &[1, 2, 3])?).err();
        assert_eq!(
            error.map(|e| e.to_string()),
            Some("the icon PNG is not 8-bit RGBA".to_owned())
        );
        assert!(argb(b"not a png").is_err());
        Ok(())
    }

    #[test]
    fn every_embedded_raster_becomes_an_opaque_cornered_square() -> Result<()> {
        let icons = pixmaps()?;
        let sizes: Vec<_> = icons.iter().map(|i| (i.width, i.height)).collect();
        assert_eq!(sizes, [(16, 16), (22, 22), (32, 32), (48, 48)]);
        for icon in &icons {
            // Sharp corners: even the corner pixel is opaque.
            assert_eq!(icon.data.first(), Some(&255), "{}", icon.width);
        }
        Ok(())
    }

    #[test]
    fn each_svg_is_an_svg_document() {
        for (name, svg) in SVGS {
            assert!(
                svg.starts_with("<svg ") && svg.trim_end().ends_with("</svg>"),
                "{name}"
            );
        }
    }
}
