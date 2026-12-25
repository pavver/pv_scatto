//! Fallback capture backend using `org.freedesktop.portal.Screenshot`
//! (xdg-desktop-portal). Portable across desktops, but the portal decides
//! what is captured and may show a dialog; it returns a PNG file URI.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};
use ashpd::desktop::screenshot::Screenshot;

use super::{Capture, CaptureBackend, CaptureOptions, CaptureTarget};

/// Screenshot portal backend.
pub struct PortalBackend {
    /// Ask the portal to show its interactive dialog.
    pub interactive: bool,
    /// Delete the file the portal saved (KDE writes it to ~/Pictures) once decoded.
    pub delete_file: bool,
}

impl CaptureBackend for PortalBackend {
    fn name(&self) -> &'static str {
        "xdg-desktop-portal"
    }

    async fn capture(&self, target: &CaptureTarget, _options: &CaptureOptions) -> Result<Capture> {
        if *target != CaptureTarget::Workspace {
            bail!("the portal backend only supports full-screen captures");
        }
        let response = Screenshot::request()
            .interactive(self.interactive)
            .modal(true)
            .send()
            .await
            .context("Screenshot portal request failed")?
            .response()
            .context("Screenshot portal returned an error or was cancelled")?;
        let uri = response.uri().as_str().to_owned();
        let path = uri_to_path(&uri)?;

        let file = std::fs::File::open(&path)
            .with_context(|| format!("cannot open portal screenshot {}", path.display()))?;
        let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().context("cannot decode portal PNG")?;
        let mut buf = vec![0; reader.output_buffer_size().unwrap_or(0)];
        let info = reader.next_frame(&mut buf)?;
        buf.truncate(info.buffer_size());
        let rgba = match info.color_type {
            png::ColorType::Rgba => buf,
            png::ColorType::Rgb => buf
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|&[r, g, b]| [r, g, b, 255])
                .collect(),
            other => bail!("unexpected PNG color type {other:?} from portal"),
        };

        if self.delete_file {
            std::fs::remove_file(&path)
                .with_context(|| format!("cannot delete portal file {}", path.display()))?;
        }

        let metadata = BTreeMap::from([
            ("uri".to_owned(), uri),
            ("portal_file".to_owned(), path.display().to_string()),
        ]);
        Ok(Capture {
            width: info.width,
            height: info.height,
            rgba,
            scale: None,
            metadata,
        })
    }
}

/// Converts a `file://` URI into a path, decoding `%XX` escapes.
fn uri_to_path(uri: &str) -> Result<PathBuf> {
    let rest = uri
        .strip_prefix("file://")
        .ok_or_else(|| anyhow!("portal returned a non-file URI: {uri}"))?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = rest.get(i + 1..i + 3)
            && let Ok(b) = u8::from_str_radix(hex, 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    let s = String::from_utf8(out).context("portal URI is not UTF-8")?;
    Ok(PathBuf::from(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_file_uri() {
        let p = uri_to_path("file:///home/u/Pictures/Screenshot%20x.png").unwrap();
        assert_eq!(p, PathBuf::from("/home/u/Pictures/Screenshot x.png"));
        assert!(uri_to_path("https://x").is_err());
    }
}
