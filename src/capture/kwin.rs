//! Capture backend for KDE Plasma (Wayland) using KWin's private
//! `org.kde.KWin.ScreenShot2` D-Bus interface.
//!
//! Protocol summary (interface version 5, KWin 6.8):
//! * Every method takes an options dict `a{sv}` and a pipe write end `h`.
//! * KWin replies with a metadata dict (`type = "raw"`, `width`, `height`,
//!   `stride`, `format` = `QImage::Format`, `scale`, plus `windowId` or
//!   `screen`), then writes the raw `QImage` bytes into the pipe from a worker
//!   thread and closes it.
//! * KWin 6.8 does no permission check for unsandboxed callers: a native
//!   binary needs no `.desktop` file; Flatpak/snap clients are limited to the
//!   portals (see `docs/prototype-findings.md`).

use std::collections::{BTreeMap, HashMap};
use std::io::Read;

use anyhow::{Context, Result, anyhow, bail};
use zbus::{Connection, Fd, OwnedVariant, Variant};

use super::{Capture, CaptureBackend, CaptureOptions, CaptureTarget};
use crate::pixel::{QImageFormat, to_rgba8};

const SERVICE: &str = "org.kde.KWin";
const PATH: &str = "/org/kde/KWin/ScreenShot2";
const INTERFACE: &str = "org.kde.KWin.ScreenShot2";

/// `kind` argument of `CaptureInteractive`.
const INTERACTIVE_WINDOW: u32 = 0;
const INTERACTIVE_SCREEN: u32 = 1;

/// KWin `ScreenShot2` backend. Holds a session bus connection.
pub struct KwinBackend {
    connection: Connection,
}

impl KwinBackend {
    pub async fn new() -> Result<Self> {
        let connection = Connection::session()
            .await
            .context("cannot connect to the D-Bus session bus")?;
        Ok(Self { connection })
    }

    /// Reads the interface `Version` property.
    pub async fn version(&self) -> Result<u32> {
        let reply = self
            .connection
            .call_method(
                Some(SERVICE),
                PATH,
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(INTERFACE, "Version"),
            )
            .await
            .context("cannot read ScreenShot2 Version property")?;
        let value: OwnedVariant = reply.body().deserialize()?;
        Ok(u32::try_from(value)?)
    }

    /// Calls `method` with `args` (everything before the options dict),
    /// the options and a fresh pipe; returns metadata and the raw bytes.
    async fn call<A>(
        &self,
        method: &str,
        args: A,
        options: &CaptureOptions,
    ) -> Result<(HashMap<String, OwnedVariant>, Vec<u8>)>
    where
        A: CallArgs,
    {
        let (mut reader, writer) = std::io::pipe().context("cannot create pipe")?;
        // Drain the pipe concurrently: KWin writes after replying, and images
        // are far larger than the pipe buffer.
        let read_task = tokio::task::spawn_blocking(move || {
            let mut data = Vec::new();
            reader.read_to_end(&mut data).map(|_| data)
        });

        let opts = options_dict(options);
        let fd = Fd::from(&writer);
        let reply = args.call(&self.connection, method, &opts, fd).await;
        // Close our copy of the write end so the reader sees EOF once KWin is done.
        drop(writer);

        let reply = reply.map_err(|e| anyhow!("KWin {method} failed: {e}"))?;
        let metadata: HashMap<String, OwnedVariant> = reply
            .body()
            .deserialize()
            .context("unexpected reply signature")?;
        let data = read_task
            .await
            .context("pipe reader task panicked")?
            .context("cannot read image data from pipe")?;
        Ok((metadata, data))
    }
}

/// Builds the KWin options dictionary.
fn options_dict(o: &CaptureOptions) -> HashMap<&'static str, Variant<'static>> {
    HashMap::from([
        ("include-cursor", Variant::from(o.include_cursor)),
        ("include-decoration", Variant::from(o.include_decoration)),
        ("include-shadow", Variant::from(o.include_shadow)),
        ("native-resolution", Variant::from(o.native_resolution)),
        ("hide-caller-windows", Variant::from(o.hide_caller_windows)),
    ])
}

/// Leading arguments of a ScreenShot2 method (before `options` and `pipe`).
trait CallArgs {
    async fn call(
        self,
        conn: &Connection,
        method: &str,
        opts: &HashMap<&'static str, Variant<'static>>,
        fd: Fd<'_>,
    ) -> zbus::Result<zbus::Message>;
}

macro_rules! impl_call_args {
    ($(($($name:ident: $ty:ty),*)),* $(,)?) => {$(
        impl CallArgs for ($($ty,)*) {
            #[allow(non_snake_case, unused_parens)]
            async fn call(
                self,
                conn: &Connection,
                method: &str,
                opts: &HashMap<&'static str, Variant<'static>>,
                fd: Fd<'_>,
            ) -> zbus::Result<zbus::Message> {
                let ($($name,)*) = self;
                conn.call_method(Some(SERVICE), PATH, Some(INTERFACE), method, &($($name,)* opts, fd))
                    .await
            }
        }
    )*};
}

impl_call_args!((), (a: u32), (a: &str), (a: i32, b: i32, c: u32, d: u32));

/// Typed view of the reply metadata.
fn parse_capture(meta: HashMap<String, OwnedVariant>, data: &[u8]) -> Result<Capture> {
    let get_u32 = |key: &str| -> Result<u32> {
        let v = meta
            .get(key)
            .ok_or_else(|| anyhow!("reply metadata lacks `{key}`"))?;
        u32::try_from(v).map_err(|e| anyhow!("metadata `{key}` is not u32: {e}"))
    };
    if let Some(kind) = meta.get("type") {
        let kind = <&str>::try_from(kind).unwrap_or("?");
        if kind != "raw" {
            bail!("unsupported image transfer type `{kind}`");
        }
    }
    let width = get_u32("width")?;
    let height = get_u32("height")?;
    let stride = get_u32("stride")? as usize;
    let format_raw = get_u32("format")?;
    let format = QImageFormat::from_qt(format_raw)?;
    let scale = meta.get("scale").and_then(|v| f64::try_from(v).ok());

    let rgba = to_rgba8(data, width, height, stride, format)?;

    let mut metadata: BTreeMap<String, String> = meta
        .iter()
        .map(|(k, v)| (k.clone(), format!("{:?}", **v)))
        .collect();
    metadata.insert(
        "format_decoded".into(),
        format!("{format_raw} = {format:?}"),
    );
    metadata.insert("bytes_received".into(), data.len().to_string());
    Ok(Capture {
        width,
        height,
        rgba,
        scale,
        metadata,
    })
}

impl CaptureBackend for KwinBackend {
    fn name(&self) -> &'static str {
        "kwin-screenshot2"
    }

    async fn capture(&self, target: &CaptureTarget, options: &CaptureOptions) -> Result<Capture> {
        let (meta, data) = match target {
            CaptureTarget::Workspace => self.call("CaptureWorkspace", (), options).await?,
            CaptureTarget::Monitor(None) => self.call("CaptureActiveScreen", (), options).await?,
            CaptureTarget::Monitor(Some(name)) => {
                self.call("CaptureScreen", (name.as_str(),), options)
                    .await?
            }
            CaptureTarget::ActiveWindow => self.call("CaptureActiveWindow", (), options).await?,
            CaptureTarget::PickWindow => {
                self.call("CaptureInteractive", (INTERACTIVE_WINDOW,), options)
                    .await?
            }
            CaptureTarget::PickMonitor => {
                self.call("CaptureInteractive", (INTERACTIVE_SCREEN,), options)
                    .await?
            }
            CaptureTarget::Area {
                x,
                y,
                width,
                height,
            } => {
                self.call("CaptureArea", (*x, *y, *width, *height), options)
                    .await?
            }
        };
        parse_capture(meta, &data)
    }
}
