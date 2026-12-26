//! The re-editable project file, like FastStone's FSC: a PNG whose pixels are the finished image,
//! so any viewer shows it, carrying the original capture and the objects in two private chunks.
//!
//! `pvIM` holds the capture as a PNG of its own; `pvOB` holds the objects as JSON. Both chunk
//! names mark the data as private and unsafe to copy, so a program that edits the pixels drops
//! them rather than keep a project that no longer matches.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use super::document::{Document, Object};
use crate::image::RgbImage;
use crate::output::format;
use crate::save::{
    PNG_SIGNATURE as SIGNATURE, PROJECT, decode_png, encode_png, encode_png_with, read_with,
    replace, save_now,
};

/// The chunk holding the capture.
const IMAGE_CHUNK: [u8; 4] = *b"pvIM";
/// The chunk holding the objects.
const OBJECTS_CHUNK: [u8; 4] = *b"pvOB";
/// The version of the objects' JSON this build writes and reads.
const VERSION: u32 = 1;

/// What `pvOB` holds.
#[derive(Serialize, Deserialize)]
struct Objects {
    version: u32,
    next_id: u64,
    objects: Vec<Object>,
}

/// The project file of `document`, showing `rendered`: the image rendered from it.
pub fn encode(document: &Document, rendered: &RgbImage) -> Result<Vec<u8>> {
    let base = encode_png(document.base())?;
    let objects = serde_json::to_vec(&Objects {
        version: VERSION,
        next_id: document.next_id(),
        objects: document.objects().to_vec(),
    })
    .context("cannot write the objects")?;
    encode_png_with(rendered, &[(IMAGE_CHUNK, &base), (OBJECTS_CHUNK, &objects)])
}

/// The document a project file holds.
pub fn decode(file: &[u8]) -> Result<Document> {
    let base = chunk(file, IMAGE_CHUNK)?;
    let objects = chunk(file, OBJECTS_CHUNK)?;
    let (Some(base), Some(objects)) = (base, objects) else {
        bail!("this PNG is not a pv_scatto project");
    };
    let saved: Objects =
        serde_json::from_slice(objects).context("the project's objects are damaged")?;
    ensure!(
        saved.version == VERSION,
        "the project was made by another pv_scatto version (format {}, this one reads {VERSION})",
        saved.version
    );
    let base = decode_png(base).context("the project's capture is damaged")?;
    Document::from_parts(base, saved.objects, saved.next_id)
}

/// Whether the PNG `file` is a project, carrying objects.
fn is_project(file: &[u8]) -> Result<bool> {
    Ok(chunk(file, OBJECTS_CHUNK)?.is_some())
}

/// What an image file holds for the editor.
#[derive(Debug, PartialEq)]
pub enum Contents {
    /// A plain image, opened with no objects.
    Image(Document),
    /// A project, with its objects still editable.
    Project(Document),
}

/// The document of any image file: a project with its objects, or a plain image of any format
/// with none.
pub fn read_any(file: &[u8]) -> Result<Contents> {
    if !file.starts_with(&SIGNATURE) {
        return Ok(Contents::Image(Document::new(format::decode(file)?)));
    }
    if is_project(file)? {
        Ok(Contents::Project(decode(file)?))
    } else {
        Ok(Contents::Image(Document::new(decode_png(file)?)))
    }
}

/// Saves the project file of `document` as a new `.pvs.png` in `dir`, named after the time;
/// returns its path.
pub fn save_in(dir: &Path, document: &Document, rendered: &RgbImage) -> Result<PathBuf> {
    save_now(dir, PROJECT, &encode(document, rendered)?)
}

/// Writes the project file of `document` to `path`, replacing it whole.
pub fn save(path: &Path, document: &Document, rendered: &RgbImage) -> Result<()> {
    replace(path, &encode(document, rendered)?)
}

/// Reads the project file at `path`.
pub fn open(path: &Path) -> Result<Document> {
    read_with(path, decode)
}

/// The data of the first chunk called `name` in the PNG `file`, if it has one.
fn chunk(file: &[u8], name: [u8; 4]) -> Result<Option<&[u8]>> {
    let mut rest = file
        .strip_prefix(&SIGNATURE[..])
        .context("this is not a PNG file")?;
    while !rest.is_empty() {
        let (head, body) = rest.split_at_checked(8).context("the PNG is cut short")?;
        let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let (data, after) = body
            .split_at_checked(length)
            .context("the PNG is cut short")?;
        if head[4..] == name {
            return Ok(Some(data));
        }
        rest = after.get(4..).context("the PNG is cut short")?;
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use emath::pos2;

    use super::*;
    use crate::editor::annotation::{
        Align, Annotation, Head, Kind, Line, Shadow, Shape, TextOutline,
    };
    use crate::editor::document::Edit;
    use crate::editor::fixtures::{
        counting, family, fonts, length, line, opaque, plain, rectangle, step, text,
    };
    use crate::editor::render::render;
    use crate::editor::style::{Color, Dash, Opacity, Paint, Stroke};
    use crate::test_support::scratch;

    /// A document of every kind of object, with one removed so the next name is not the count.
    fn busy() -> Result<Document> {
        let mut document = Document::new(plain(40, 30, [10, 200, 30]));
        let mut note = text("Привіт\nworld", &family(), 12.0);
        note.background = Some(Color::rgba(1, 2, 3, 4));
        note.align = Align::Right;
        note.font.bold = true;
        note.outline = Some(TextOutline {
            color: Color::WHITE,
            width: length(1.5),
        });
        note.shadow = Some(Shadow {
            color: Color::BLACK,
            offset: emath::vec2(1.0, -2.0),
        });
        let arrow = Kind::Line(Line {
            from: pos2(1.0, 1.0),
            to: pos2(20.0, 5.0),
            stroke: Stroke {
                color: Color::rgb(200, 0, 0),
                width: length(3.0),
                dash: Dash::DashDot,
            },
            start: Head::Open(length(6.0)),
            end: Head::Triangle(length(8.0)),
        });
        let ellipse = Kind::Ellipse(Shape {
            rect: emath::Rect::from_min_max(pos2(2.0, 2.0), pos2(12.0, 9.0)),
            paint: Paint::StrokeAndFill {
                stroke: Stroke {
                    color: Color::BLACK,
                    width: length(1.0),
                    dash: Dash::Dotted,
                },
                fill: Color::rgba(0, 0, 255, 128),
            },
        });
        let rect = emath::Rect::from_min_max(pos2(1.0, 2.0), pos2(9.0, 8.0));
        for kind in [
            line(pos2(0.5, 1.5), pos2(30.0, 20.0)),
            rectangle(Paint::Fill(Color::WHITE)),
            Kind::Blur {
                rect,
                radius: length(2.0),
            },
            Kind::Pixelate {
                rect,
                block: length(3.0),
            },
            Kind::Highlighter {
                rect,
                color: Color::rgb(255, 255, 0),
            },
            step(pos2(20.0, 20.0), 3),
            Kind::Text(note),
            arrow,
            ellipse,
        ] {
            document.apply(Edit::Add(opaque(kind)))?;
        }
        document.apply(Edit::Remove(crate::editor::document::ObjectId(2)))?;
        let half = Annotation {
            kind: step(pos2(5.0, 5.0), 9),
            opacity: Opacity::percent(40).unwrap_or(Opacity::FULL),
        };
        document.apply(Edit::Add(half))?;
        Ok(document)
    }

    #[test]
    fn a_project_comes_back_as_the_same_document() -> Result<()> {
        let document = busy()?;
        let rendered = render(&document, fonts())?.image;
        let file = encode(&document, &rendered)?;
        let back = decode(&file)?;
        assert_eq!(back, document);
        assert_eq!(back.next_id(), document.next_id());
        Ok(())
    }

    #[test]
    fn the_project_pixels_are_the_rendered_image() -> Result<()> {
        let document = busy()?;
        let rendered = render(&document, fonts())?.image;
        let file = encode(&document, &rendered)?;
        let mut reader = png::Decoder::new(std::io::Cursor::new(file)).read_info()?;
        let mut pixels = vec![0; reader.output_buffer_size().unwrap_or(0)];
        reader.next_frame(&mut pixels)?;
        assert_eq!(&pixels[..rendered.rgb().len()], rendered.rgb());
        Ok(())
    }

    #[test]
    fn a_project_file_saves_and_opens() -> Result<()> {
        let dir = scratch("editor-project")?;
        let path = dir.join("shot.pvs.png");
        let document = busy()?;
        save(&path, &document, &render(&document, fonts())?.image)?;
        assert_eq!(open(&path)?, document);
        let named = save_in(&dir, &document, &render(&document, fonts())?.image)?;
        let name = named.file_name().and_then(|n| n.to_str()).unwrap_or("");
        assert!(
            name.starts_with("pv_scatto_") && name.ends_with(".pvs.png"),
            "{name}"
        );
        assert_eq!(open(&named)?, document);
        let missing = open(&dir.join("none.png")).err().map(|e| e.to_string());
        assert_eq!(
            missing,
            Some(format!("cannot read {}", dir.join("none.png").display()))
        );
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_plain_png_or_other_file_is_not_a_project() -> Result<()> {
        let error = |file: &[u8]| decode(file).err().map(|e| e.to_string());
        let plain_png = encode_png(&counting())?;
        assert_eq!(
            error(&plain_png).as_deref(),
            Some("this PNG is not a pv_scatto project")
        );
        assert_eq!(error(b"GIF89a").as_deref(), Some("this is not a PNG file"));
        let cut = &plain_png[..plain_png.len() - 2];
        assert_eq!(error(cut).as_deref(), Some("the PNG is cut short"));
        assert_eq!(
            error(&plain_png[..20]).as_deref(),
            Some("the PNG is cut short")
        );
        assert_eq!(
            error(&SIGNATURE[..]).as_deref(),
            Some("this PNG is not a pv_scatto project")
        );
        Ok(())
    }

    /// The project file of `document` with its objects' JSON replaced by `json`.
    fn with_objects(document: &Document, json: &str) -> Result<Vec<u8>> {
        let base = encode_png(document.base())?;
        encode_png_with(
            document.base(),
            &[(IMAGE_CHUNK, &base), (OBJECTS_CHUNK, json.as_bytes())],
        )
    }

    #[test]
    fn damaged_or_foreign_objects_are_refused() -> Result<()> {
        let document = Document::new(counting());
        let error = |json: &str| -> Result<Option<String>> {
            Ok(decode(&with_objects(&document, json)?)
                .err()
                .map(|e| format!("{e:#}")))
        };
        let newer = error(r#"{"version":2,"next_id":1,"objects":[]}"#)?;
        assert_eq!(
            newer.as_deref(),
            Some("the project was made by another pv_scatto version (format 2, this one reads 1)")
        );
        let damaged = error("{")?;
        assert!(damaged.is_some_and(|e| e.starts_with("the project's objects are damaged")));
        let zero_width = r#"{"version":1,"next_id":2,"objects":[{"id":1,"annotation":{"kind":{"Line":{"from":{"x":0,"y":0},"to":{"x":1,"y":1},"stroke":{"color":{"r":0,"g":0,"b":0,"a":255},"width":0.0,"dash":"Solid"},"start":"None","end":"None"}},"opacity":100}}]}"#;
        let zero = error(zero_width)?;
        assert!(
            zero.is_some_and(|e| e.contains("a length must be above zero")),
            "a stroke of no width"
        );
        let inverted = r#"{"version":1,"next_id":2,"objects":[{"id":1,"annotation":{"kind":{"Blur":{"rect":{"min":{"x":5,"y":5},"max":{"x":1,"y":1}},"radius":2.0}},"opacity":100}}]}"#;
        assert_eq!(
            error(inverted)?.as_deref(),
            Some("object 1 has an invalid shape")
        );
        Ok(())
    }

    #[test]
    fn a_grey_capture_reads_as_rgb_and_a_damaged_one_is_refused() -> Result<()> {
        let mut grey = Vec::new();
        let mut encoder = png::Encoder::new(&mut grey, 1, 1);
        encoder.set_color(png::ColorType::Grayscale);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&[7])?;
        writer.finish()?;
        let json = br#"{"version":1,"next_id":1,"objects":[]}"#;
        let file = encode_png_with(&counting(), &[(IMAGE_CHUNK, &grey), (OBJECTS_CHUNK, json)])?;
        assert_eq!(decode(&file)?.base().rgb(), [7, 7, 7]);
        let file = encode_png_with(
            &counting(),
            &[(IMAGE_CHUNK, b"junk"), (OBJECTS_CHUNK, json)],
        )?;
        let error = decode(&file).err().map(|e| e.to_string());
        assert_eq!(error.as_deref(), Some("the project's capture is damaged"));
        Ok(())
    }

    #[test]
    fn any_png_opens_as_a_document() -> Result<()> {
        let plain_png = encode_png(&counting())?;
        assert!(!is_project(&plain_png)?);
        assert_eq!(
            read_any(&plain_png)?,
            Contents::Image(Document::new(counting()))
        );
        let document = busy()?;
        let project = encode(&document, &render(&document, fonts())?.image)?;
        assert!(is_project(&project)?);
        assert_eq!(read_any(&project)?, Contents::Project(document));
        let bmp = crate::output::format::encode(
            &counting(),
            crate::output::format::Format::Bmp,
            crate::output::format::Quality::DEFAULT,
        )?;
        assert_eq!(read_any(&bmp)?, Contents::Image(Document::new(counting())));
        let error = read_any(b"GIF89a").err().map(|e| e.to_string());
        assert_eq!(
            error.as_deref(),
            Some("this is not an image pv_scatto opens (PNG, JPEG, WebP, BMP, GIF, TIFF)")
        );
        Ok(())
    }
}
