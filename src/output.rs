//! Saving captures as PNG and putting them on the Wayland clipboard.

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use wl_clipboard_rs::copy::{MimeType, Options, Source};

use crate::capture::Capture;

/// Encodes a capture as an RGBA PNG into memory.
pub fn encode_png(capture: &Capture) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut buf, capture.width, capture.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&capture.rgba)?;
        writer.finish()?;
    }
    Ok(buf)
}

/// Writes PNG bytes to `path`, creating parent directories.
pub fn write_file(path: &Path, png: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    let file = File::create(path).with_context(|| format!("cannot create {}", path.display()))?;
    let mut w = BufWriter::new(file);
    std::io::Write::write_all(&mut w, png)?;
    std::io::Write::flush(&mut w)?;
    Ok(())
}

/// Default output path: `out/<prefix>-<unix-millis>.png`.
pub fn default_path(prefix: &str) -> PathBuf {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    PathBuf::from("out").join(format!("{prefix}-{millis}.png"))
}

/// Offers PNG bytes on the clipboard and keeps serving them (blocking)
/// until another client takes the clipboard over.
///
/// Wayland clipboards are served by the owning process, so a CLI has to stay
/// alive; `main` runs this in a detached child process.
pub fn serve_clipboard_blocking(png: Vec<u8>) -> Result<()> {
    let mut opts = Options::new();
    opts.foreground(true);
    opts.copy(
        Source::Bytes(png.into_boxed_slice()),
        MimeType::Specific("image/png".to_owned()),
    )
    .context("cannot set the Wayland clipboard (needs ext/wlr data-control support)")?;
    Ok(())
}

/// Prints the MIME types on the clipboard; saves the `image/png` offer to
/// `out` if given. Used to verify `--clipboard` without external tools.
pub fn paste_test(out: Option<&Path>) -> Result<()> {
    use wl_clipboard_rs::paste::{self, ClipboardType, Seat};
    let types = paste::get_mime_types_ordered(ClipboardType::Regular, Seat::Unspecified)
        .context("cannot read clipboard MIME types")?;
    println!("clipboard offers: {types:?}");
    if let Some(out) = out {
        let (mut pipe, mime) = paste::get_contents(
            ClipboardType::Regular,
            Seat::Unspecified,
            paste::MimeType::Specific("image/png"),
        )
        .context("clipboard has no image/png")?;
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut pipe, &mut data)?;
        write_file(out, &data)?;
        println!("saved {mime} ({} bytes) to {}", data.len(), out.display());
    }
    Ok(())
}

/// Result of comparing two equally sized captures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diff {
    pub changed: usize,
    pub total: usize,
    /// Bounding box of changed pixels as (x0, y0, x1, y1), inclusive.
    pub bbox: Option<(u32, u32, u32, u32)>,
}

impl std::fmt::Display for Diff {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let pct = self.changed as f64 * 100.0 / self.total.max(1) as f64;
        write!(
            f,
            "changed pixels: {} of {} ({pct:.2}%)",
            self.changed, self.total
        )?;
        if let Some((x0, y0, x1, y1)) = self.bbox {
            write!(f, ", bbox x {x0}..={x1}, y {y0}..={y1}")?;
        }
        Ok(())
    }
}

/// Exact pixel comparison used to verify that something changed between two
/// captures. Returns `None` if the dimensions differ.
pub fn changed_region(a: &Capture, b: &Capture) -> Option<Diff> {
    if a.width != b.width || a.height != b.height {
        return None;
    }
    let mut changed = 0;
    let mut bbox: Option<(u32, u32, u32, u32)> = None;
    let width = a.width as usize;
    let (pa, pb) = (a.rgba.as_chunks::<4>().0, b.rgba.as_chunks::<4>().0);
    for (i, (p, q)) in pa.iter().zip(pb).enumerate() {
        if p != q {
            changed += 1;
            let (x, y) = ((i % width) as u32, (i / width) as u32);
            bbox = Some(match bbox {
                None => (x, y, x, y),
                Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
            });
        }
    }
    Some(Diff {
        changed,
        total: a.rgba.len() / 4,
        bbox,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cap(w: u32, h: u32, rgba: Vec<u8>) -> Capture {
        Capture {
            width: w,
            height: h,
            rgba,
            scale: None,
            metadata: Default::default(),
        }
    }

    #[test]
    fn diff_reports_count_and_bbox() {
        let a = cap(2, 2, vec![0; 16]);
        let mut px = vec![0; 16];
        px[12] = 1; // pixel (1, 1)
        let d = changed_region(&a, &cap(2, 2, px)).unwrap();
        assert_eq!(d.changed, 1);
        assert_eq!(d.bbox, Some((1, 1, 1, 1)));
        assert!(changed_region(&a, &cap(1, 4, vec![0; 16])).is_none());
    }
}
