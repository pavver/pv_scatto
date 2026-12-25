//! Screen capture on KDE Plasma (Wayland) through KWin's private `org.kde.KWin.ScreenShot2`
//! D-Bus interface.
//!
//! Protocol summary (interface version 5, KWin 6.8):
//! * Every method takes an options dict `a{sv}` and a pipe write end `h`.
//! * KWin replies with a metadata dict (`type = "raw"`, `width`, `height`, `stride`,
//!   `format` = `QImage::Format`, `scale`, `screen`), then writes the raw `QImage` bytes into the
//!   pipe from a worker thread and closes it.
//! * KWin 6.8 does no permission check for unsandboxed callers: a native binary needs no
//!   `.desktop` file; Flatpak and Snap clients are limited to the portals (see
//!   `docs/prototype-findings.md`).

use std::collections::HashMap;
use std::io::Read;

use anyhow::{Context, Result, anyhow, ensure};
use zbus::{Connection, Fd, OwnedVariant, Variant};

use crate::geometry::Size;
use crate::image::RgbImage;
use crate::pixel::{QImageFormat, decode};

const SERVICE: &str = "org.kde.KWin";
const PATH: &str = "/org/kde/KWin/ScreenShot2";
const INTERFACE: &str = "org.kde.KWin.ScreenShot2";

/// The reply metadata of a ScreenShot2 call.
type Metadata = HashMap<String, OwnedVariant>;

/// Captures KWin's active monitor (the one with focus, or with the pointer when "active screen
/// follows mouse" is on) in device pixels, without the cursor.
pub fn capture_active_screen() -> Result<RgbImage> {
    zbus::block_on(capture("CaptureActiveScreen"))
}

/// Calls a ScreenShot2 `method` that takes only the options and the pipe, and decodes the image.
async fn capture(method: &str) -> Result<RgbImage> {
    let connection = Connection::session()
        .await
        .context("cannot connect to the D-Bus session bus")?;
    let (metadata, data) = call(&connection, method).await?;
    parse_reply(&metadata, &data)
}

/// Calls `method` with the options and a fresh pipe; returns the reply metadata and the bytes
/// KWin wrote into the pipe.
async fn call(connection: &Connection, method: &str) -> Result<(Metadata, Vec<u8>)> {
    let (mut reader, writer) = std::io::pipe().context("cannot create a pipe")?;
    // Drain the pipe concurrently: KWin writes after replying, and images are far larger than
    // the pipe buffer.
    let read_thread = std::thread::spawn(move || {
        let mut data = Vec::new();
        reader.read_to_end(&mut data).map(|_| data)
    });
    let options = HashMap::from([
        ("include-cursor", Variant::from(false)),
        ("native-resolution", Variant::from(true)),
        ("hide-caller-windows", Variant::from(true)),
    ]);
    let reply = connection
        .call_method(
            Some(SERVICE),
            PATH,
            Some(INTERFACE),
            method,
            &(options, Fd::from(&writer)),
        )
        .await;
    // Close our copy of the write end so the reader sees EOF once KWin is done.
    drop(writer);
    let metadata = reply
        .with_context(|| format!("KWin {method} failed (pv_scatto needs KDE Plasma 6 on Wayland)"))?
        .body()
        .deserialize()
        .context("unexpected KWin reply signature")?;
    let data = read_thread
        .join()
        .map_err(|_| anyhow!("the pipe reader thread panicked"))?
        .context("cannot read the image from KWin")?;
    Ok((metadata, data))
}

/// Decodes the image a reply's metadata describes from the bytes KWin wrote.
fn parse_reply(metadata: &Metadata, data: &[u8]) -> Result<RgbImage> {
    let kind = text(metadata, "type")?;
    ensure!(
        kind == "raw",
        "unsupported KWin image transfer type `{kind}`"
    );
    let (width, height) = (number(metadata, "width")?, number(metadata, "height")?);
    let size = Size::new(width, height)
        .ok_or_else(|| anyhow!("KWin sent an empty {width}x{height} image"))?;
    let format = QImageFormat::from_qt(number(metadata, "format")?)?;
    decode(data, size, number(metadata, "stride")? as usize, format)
}

fn field<'a>(metadata: &'a Metadata, key: &str) -> Result<&'a OwnedVariant> {
    metadata
        .get(key)
        .ok_or_else(|| anyhow!("KWin reply lacks `{key}`"))
}

fn text<'a>(metadata: &'a Metadata, key: &str) -> Result<&'a str> {
    <&str>::try_from(field(metadata, key)?)
        .map_err(|e| anyhow!("KWin reply `{key}` is not a string: {e}"))
}

fn number(metadata: &Metadata, key: &str) -> Result<u32> {
    u32::try_from(field(metadata, key)?)
        .map_err(|e| anyhow!("KWin reply `{key}` is not a u32: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::size;

    fn metadata(entries: &[(&str, Variant<'_>)]) -> Result<Metadata> {
        entries
            .iter()
            .map(|(key, value)| Ok(((*key).to_owned(), value.try_to_owned()?)))
            .collect()
    }

    fn rgbx_2x1() -> Result<Metadata> {
        metadata(&[
            ("type", Variant::from("raw")),
            ("width", Variant::from(2u32)),
            ("height", Variant::from(1u32)),
            ("stride", Variant::from(8u32)),
            ("format", Variant::from(16u32)),
            ("scale", Variant::from(1.0f64)),
        ])
    }

    #[test]
    fn a_raw_reply_decodes_into_the_image() -> Result<()> {
        let image = parse_reply(&rgbx_2x1()?, &[1, 2, 3, 0, 4, 5, 6, 0])?;
        assert_eq!(image.size(), size(2, 1));
        assert_eq!(image.rgb(), &[1, 2, 3, 4, 5, 6]);
        Ok(())
    }

    #[test]
    fn a_missing_key_is_named() -> Result<()> {
        let mut reply = rgbx_2x1()?;
        reply.remove("stride");
        let error = parse_reply(&reply, &[0; 8]).err().map(|e| e.to_string());
        assert_eq!(error, Some("KWin reply lacks `stride`".to_owned()));
        Ok(())
    }

    #[test]
    fn another_transfer_type_is_refused() -> Result<()> {
        let mut reply = rgbx_2x1()?;
        reply.insert("type".to_owned(), Variant::from("png").try_to_owned()?);
        assert!(parse_reply(&reply, &[0; 8]).is_err());
        Ok(())
    }

    #[test]
    fn a_field_of_the_wrong_type_is_named() -> Result<()> {
        let cases = [
            (
                "type",
                Variant::from(5u32),
                "KWin reply `type` is not a string",
            ),
            (
                "width",
                Variant::from("wide"),
                "KWin reply `width` is not a u32",
            ),
        ];
        for (key, value, message) in cases {
            let mut reply = rgbx_2x1()?;
            reply.insert(key.to_owned(), value.try_to_owned()?);
            let error = parse_reply(&reply, &[0; 8]).err().map(|e| e.to_string());
            assert!(
                error.as_deref().is_some_and(|e| e.starts_with(message)),
                "{error:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn an_empty_image_is_refused() -> Result<()> {
        let mut reply = rgbx_2x1()?;
        reply.insert("width".to_owned(), Variant::from(0u32).try_to_owned()?);
        assert!(parse_reply(&reply, &[]).is_err());
        Ok(())
    }
}
