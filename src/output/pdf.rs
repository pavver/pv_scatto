//! A one-page PDF of an image: the image as a JPEG, which PDF readers decode themselves
//! (`DCTDecode`), on an A4 page turned to the image's shape, so a few hundred lines of PDF syntax
//! need no PDF library.

use anyhow::Result;

use super::format::{Format, Quality, encode};
use crate::image::RgbImage;

/// The short and the long side of an A4 page, in PDF points (1/72 inch).
const A4: (f32, f32) = (595.28, 841.89);
/// The white margin around the image on the page, in points.
const MARGIN: f32 = 36.0;
/// Points per image pixel at most, so a small capture prints at screen size (96 pixels an
/// inch) instead of blown up.
const MAX_SCALE: f32 = 0.75;

/// Where the image lies on the page: the page's width and height, then the image's left,
/// bottom, width and height, all in points.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Layout {
    page: (f32, f32),
    image: (f32, f32, f32, f32),
}

/// The page for an image `width` by `height` pixels: A4 in the image's orientation, the image
/// centred and as large as the margins allow, but never above [`MAX_SCALE`].
fn layout(width: u32, height: u32) -> Layout {
    let (w, h) = (width as f32, height as f32);
    let page = if w > h { (A4.1, A4.0) } else { A4 };
    let room = (page.0 - 2.0 * MARGIN, page.1 - 2.0 * MARGIN);
    let scale = (room.0 / w).min(room.1 / h).min(MAX_SCALE);
    let (shown_w, shown_h) = (w * scale, h * scale);
    Layout {
        page,
        image: (
            (page.0 - shown_w) / 2.0,
            (page.1 - shown_h) / 2.0,
            shown_w,
            shown_h,
        ),
    }
}

/// The bytes of a one-page PDF showing `image`, embedded as a JPEG at `quality`.
pub fn pdf(image: &RgbImage, quality: Quality) -> Result<Vec<u8>> {
    let jpeg = encode(image, Format::Jpeg, quality)?;
    let size = image.size();
    let Layout { page, image: shown } = layout(size.width(), size.height());
    let (x, y, w, h) = shown;
    let contents = format!("q {w:.2} 0 0 {h:.2} {x:.2} {y:.2} cm /Im0 Do Q");
    let objects: [Vec<u8>; 5] = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] \
             /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>",
            page.0, page.1
        )
        .into_bytes(),
        stream(
            &format!(
                "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB \
                 /BitsPerComponent 8 /Filter /DCTDecode",
                size.width(),
                size.height()
            ),
            &jpeg,
        ),
        stream("", contents.as_bytes()),
    ];
    Ok(document(&objects))
}

/// A stream object with the extra dictionary entries `entries` and the data `data`.
fn stream(entries: &str, data: &[u8]) -> Vec<u8> {
    let mut object = format!("<< {entries} /Length {} >>\nstream\n", data.len()).into_bytes();
    object.extend_from_slice(data);
    object.extend_from_slice(b"\nendstream");
    object
}

/// The PDF file of `objects`, numbered from 1, with the cross-reference table that says where
/// each starts; object 1 is the catalogue.
fn document(objects: &[Vec<u8>]) -> Vec<u8> {
    // The second line's bytes above 127 tell tools the file holds binary data.
    let mut file = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (number, object) in (1..).zip(objects) {
        offsets.push(file.len());
        file.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
        file.extend_from_slice(object);
        file.extend_from_slice(b"\nendobj\n");
    }
    let start = file.len();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for offset in offsets {
        table.push_str(&format!("{offset:010} 00000 n \n"));
    }
    table.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n",
        objects.len() + 1
    ));
    file.extend_from_slice(table.as_bytes());
    file
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::fixtures::plain;

    /// Where `needle` first starts in `haystack`.
    fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack.windows(needle.len()).position(|w| w == needle)
    }

    #[test]
    fn a_small_image_keeps_screen_size_and_a_large_one_fits_the_margins() {
        let small = layout(400, 300);
        assert_eq!(small.page, (A4.1, A4.0), "wider than high: landscape");
        assert_eq!((small.image.2, small.image.3), (300.0, 225.0));
        assert!((small.image.0 - (A4.1 - 300.0) / 2.0).abs() < 0.01);
        let tall = layout(1000, 4000);
        assert_eq!(tall.page, A4);
        assert!((tall.image.3 - (A4.1 - 2.0 * MARGIN)).abs() < 0.01);
        assert!((tall.image.1 - MARGIN).abs() < 0.01);
        let wide = layout(4000, 1000);
        assert!((wide.image.2 - (A4.1 - 2.0 * MARGIN)).abs() < 0.01);
    }

    #[test]
    fn the_pdf_holds_the_jpeg_and_a_table_pointing_at_every_object() -> Result<()> {
        let image = plain(40, 20, [200, 30, 30]);
        let file = pdf(&image, Quality::DEFAULT)?;
        assert!(file.starts_with(b"%PDF-1.4\n"));
        assert!(file.ends_with(b"%%EOF\n"));
        let jpeg = encode(&image, Format::Jpeg, Quality::DEFAULT)?;
        assert!(find(&file, &jpeg).is_some(), "the JPEG is embedded whole");
        assert!(find(&file, b"/Width 40 /Height 20").is_some());
        assert!(find(&file, format!("/Length {}", jpeg.len()).as_bytes()).is_some());
        let text = String::from_utf8_lossy(&file);
        let start: usize = text
            .rsplit("startxref\n")
            .next()
            .and_then(|tail| tail.lines().next())
            .and_then(|line| line.parse().ok())
            .ok_or_else(|| anyhow::anyhow!("no startxref"))?;
        assert_eq!(file.get(start..start + 4), Some(&b"xref"[..]));
        let table = String::from_utf8_lossy(&file[start..]).into_owned();
        let offsets: Vec<usize> = table
            .lines()
            .filter(|line| line.ends_with(" n "))
            .filter_map(|line| line.get(..10)?.parse().ok())
            .collect();
        assert_eq!(offsets.len(), 5);
        for (number, offset) in (1..).zip(offsets) {
            let head = format!("{number} 0 obj\n");
            assert_eq!(file.get(offset..offset + head.len()), Some(head.as_bytes()));
        }
        Ok(())
    }
}
