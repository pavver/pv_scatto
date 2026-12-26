//! Screen capture on KDE Plasma (Wayland) through KWin's private `org.kde.KWin.ScreenShot2`
//! D-Bus interface, the frames of a recording on one kept connection, and picking a window by
//! its id through `org.kde.KWin`.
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
use zbus::{Connection, Fd, Message, OwnedVariant, Variant};

use crate::geometry::Size;
use crate::image::RgbImage;
use crate::pixel::{QImageFormat, decode};

pub(crate) const SERVICE: &str = "org.kde.KWin";
const PATH: &str = "/org/kde/KWin/ScreenShot2";
const INTERFACE: &str = "org.kde.KWin.ScreenShot2";

/// The reply metadata of a ScreenShot2 call.
type Metadata = HashMap<String, OwnedVariant>;

/// The errors KWin answers when the user cancels a pick: a capture's, and a window query's.
const CANCELLED: [&str; 2] = [
    "org.kde.KWin.ScreenShot2.Error.Cancelled",
    "org.kde.KWin.Error.UserCancel",
];

/// `kind` of `CaptureInteractive` that picks a window.
const PICK_WINDOW: u32 = 0;

/// A ScreenShot2 capture call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Call<'a> {
    ActiveScreen,
    ActiveWindow,
    /// KWin asks the user to click a window, then captures it.
    PickWindow,
    /// The window of this id, its content only.
    Window(&'a str),
    /// The monitor of this connector name, with the pointer: a frame of a recording.
    Screen(&'a str),
    /// The window of this id with its title bar and the pointer: a frame of a recording.
    FramedWindow(&'a str),
}

impl Call<'_> {
    fn method(self) -> &'static str {
        match self {
            Self::ActiveScreen => "CaptureActiveScreen",
            Self::ActiveWindow => "CaptureActiveWindow",
            Self::PickWindow => "CaptureInteractive",
            Self::Window(_) | Self::FramedWindow(_) => "CaptureWindow",
            Self::Screen(_) => "CaptureScreen",
        }
    }

    /// Whether the pointer is in the image: only in the frames of a recording.
    fn cursor(self) -> bool {
        matches!(self, Self::Screen(_) | Self::FramedWindow(_))
    }

    /// Whether the title bar and frame are in the image: only a window's content is not.
    fn decorated(self) -> bool {
        !matches!(self, Self::Window(_))
    }
}

/// Captures KWin's active monitor (the one with focus, or with the pointer when "active screen
/// follows mouse" is on) in device pixels, without the cursor.
pub fn capture_active_screen() -> Result<RgbImage> {
    zbus::block_on(capture(Call::ActiveScreen))
}

/// Captures the active window with its title bar and without its shadow, in device pixels.
/// A translucent window comes out composited onto black.
pub fn capture_active_window() -> Result<RgbImage> {
    zbus::block_on(capture(Call::ActiveWindow))
}

/// Lets the user click a window and captures it like [`capture_active_window`]; none when the
/// user cancels with Esc or a right click. The call waits for the user however long it takes:
/// KWin stays in pick mode until they answer, so giving up early would leave it there.
pub fn pick_window() -> Result<Option<RgbImage>> {
    picked(zbus::block_on(capture(Call::PickWindow)))
}

/// Captures the content of the window `id` names, without its title bar, in device pixels; the
/// window need not be in front.
pub fn capture_window(id: &str) -> Result<RgbImage> {
    zbus::block_on(capture(Call::Window(id)))
}

/// Captures the active monitor like [`capture_active_screen`], with the connector name of the
/// monitor (such as `HDMI-A-1`), which [`Frames::screen`] captures again.
pub fn capture_active_screen_named() -> Result<(RgbImage, String)> {
    zbus::block_on(async {
        let (metadata, data) = call(&session().await?, Call::ActiveScreen).await?;
        Ok((
            parse_reply(&metadata, &data)?,
            text(&metadata, "screen")?.to_owned(),
        ))
    })
}

/// A connection to KWin kept for the many captures of a recording; each frame shows the
/// pointer.
pub struct Frames {
    connection: Connection,
}

impl Frames {
    pub fn connect() -> Result<Self> {
        Ok(Self {
            connection: zbus::block_on(session())?,
        })
    }

    /// The monitor of the connector name `screen`, in device pixels.
    pub fn screen(&self, screen: &str) -> Result<RgbImage> {
        zbus::block_on(capture_on(&self.connection, Call::Screen(screen)))
    }

    /// The window `id` names with its title bar, in device pixels.
    pub fn window(&self, id: &str) -> Result<RgbImage> {
        zbus::block_on(capture_on(&self.connection, Call::FramedWindow(id)))
    }
}

/// Lets the user click a window and returns its id; none when the user cancels. The pointer stays
/// where the user clicked, and KWin keeps the click to itself. Like [`pick_window`], it waits
/// for the user however long it takes.
pub fn pick_window_id() -> Result<Option<String>> {
    picked(zbus::block_on(query_window()))
}

/// The result of a pick: none when the user cancelled it.
fn picked<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Err(error) if is_cancelled(&error) => Ok(None),
        result => result.map(Some),
    }
}

pub(crate) async fn session() -> Result<Connection> {
    Connection::session()
        .await
        .context("cannot connect to the D-Bus session bus")
}

async fn query_window() -> Result<String> {
    let info: Metadata = session()
        .await?
        .call_method(
            Some(SERVICE),
            "/KWin",
            Some(SERVICE),
            "queryWindowInfo",
            &(),
        )
        .await
        .context("KWin queryWindowInfo failed (pv_scatto needs KDE Plasma 6 on Wayland)")?
        .body()
        .deserialize()
        .context("unexpected KWin window info")?;
    text(&info, "uuid").map(str::to_owned)
}

/// Whether `error` is KWin's answer to a cancelled pick.
fn is_cancelled(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<zbus::Error>(),
            Some(zbus::Error::MethodError(name, _, _)) if CANCELLED.contains(&name.as_str())
        )
    })
}

/// Makes one capture call and decodes the image.
async fn capture(call: Call<'_>) -> Result<RgbImage> {
    capture_on(&session().await?, call).await
}

/// Makes one capture call on `connection` and decodes the image.
async fn capture_on(connection: &Connection, call: Call<'_>) -> Result<RgbImage> {
    let (metadata, data) = self::call(connection, call).await?;
    parse_reply(&metadata, &data)
}

/// Makes `call` with the options and a fresh pipe; returns the reply metadata and the bytes KWin
/// wrote into the pipe.
async fn call(connection: &Connection, call: Call<'_>) -> Result<(Metadata, Vec<u8>)> {
    let (mut reader, writer) = std::io::pipe().context("cannot create a pipe")?;
    // Drain the pipe concurrently: KWin writes after replying, and images are far larger than
    // the pipe buffer.
    let read_thread = std::thread::spawn(move || {
        let mut data = Vec::new();
        reader.read_to_end(&mut data).map(|_| data)
    });
    let options = HashMap::from([
        ("include-cursor", Variant::from(call.cursor())),
        ("include-decoration", Variant::from(call.decorated())),
        ("include-shadow", Variant::from(false)),
        ("native-resolution", Variant::from(true)),
        ("hide-caller-windows", Variant::from(true)),
    ]);
    let method = call.method();
    let pipe = Fd::from(&writer);
    let reply = match call {
        Call::PickWindow => screenshot(connection, method, &(PICK_WINDOW, options, pipe)).await,
        Call::Window(id) | Call::FramedWindow(id) | Call::Screen(id) => {
            screenshot(connection, method, &(id, options, pipe)).await
        }
        Call::ActiveScreen | Call::ActiveWindow => {
            screenshot(connection, method, &(options, pipe)).await
        }
    };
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

/// Calls the ScreenShot2 `method` with `body`.
async fn screenshot<B>(connection: &Connection, method: &str, body: &B) -> zbus::Result<Message>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    connection
        .call_method(Some(SERVICE), PATH, Some(INTERFACE), method, body)
        .await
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

    fn method_error(name: &str) -> Result<anyhow::Error> {
        let name = zbus::names::OwnedErrorName::try_from(name.to_owned())?;
        let call = zbus::message::Message::method_call("/", "M").build(&())?;
        let error = zbus::Error::MethodError(name, None, call);
        Ok(anyhow::Error::new(error).context("KWin CaptureInteractive failed"))
    }

    #[test]
    fn only_kwins_cancel_answer_counts_as_cancelled() -> Result<()> {
        for name in CANCELLED {
            assert!(is_cancelled(&method_error(name)?));
        }
        assert!(!is_cancelled(&method_error(
            "org.kde.KWin.ScreenShot2.Error.InvalidWindow"
        )?));
        assert!(!is_cancelled(&anyhow!("cannot create a pipe")));
        Ok(())
    }

    #[test]
    fn a_screen_reply_names_its_monitor() -> Result<()> {
        let mut reply = rgbx_2x1()?;
        assert!(text(&reply, "screen").is_err());
        reply.insert(
            "screen".to_owned(),
            Variant::from("HDMI-A-1").try_to_owned()?,
        );
        assert_eq!(text(&reply, "screen")?, "HDMI-A-1");
        Ok(())
    }

    #[test]
    fn only_the_frames_of_a_recording_show_the_pointer() {
        assert!(Call::Screen("HDMI-A-1").cursor());
        assert!(Call::FramedWindow("{id}").cursor());
        for call in [
            Call::ActiveScreen,
            Call::ActiveWindow,
            Call::PickWindow,
            Call::Window("{id}"),
        ] {
            assert!(!call.cursor(), "{call:?}");
        }
        assert!(Call::FramedWindow("{id}").decorated());
        assert_eq!(Call::Screen("HDMI-A-1").method(), "CaptureScreen");
        assert_eq!(Call::FramedWindow("{id}").method(), "CaptureWindow");
    }

    #[test]
    fn each_call_uses_its_kwin_method() {
        assert_eq!(Call::ActiveScreen.method(), "CaptureActiveScreen");
        assert_eq!(Call::ActiveWindow.method(), "CaptureActiveWindow");
        assert_eq!(Call::PickWindow.method(), "CaptureInteractive");
        assert_eq!(Call::Window("{id}").method(), "CaptureWindow");
    }

    #[test]
    fn only_a_window_by_id_is_captured_without_its_title_bar() {
        assert!(Call::ActiveWindow.decorated());
        assert!(Call::PickWindow.decorated());
        assert!(Call::ActiveScreen.decorated());
        assert!(!Call::Window("{id}").decorated());
    }

    #[test]
    fn an_empty_image_is_refused() -> Result<()> {
        let mut reply = rgbx_2x1()?;
        reply.insert("width".to_owned(), Variant::from(0u32).try_to_owned()?);
        assert!(parse_reply(&reply, &[]).is_err());
        Ok(())
    }
}
