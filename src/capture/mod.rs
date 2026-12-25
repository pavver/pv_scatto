//! Screen capture backends.
//!
//! A backend turns a [`CaptureTarget`] plus [`CaptureOptions`] into a
//! [`Capture`]: straight-alpha RGBA8 pixels with some metadata.

pub mod kwin;
pub mod portal;

use std::collections::BTreeMap;

use anyhow::Result;

/// What to capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureTarget {
    /// All screens combined into one image (the whole workspace).
    Workspace,
    /// One monitor by connector name (e.g. `HDMI-A-1`), or the active one if `None`.
    Monitor(Option<String>),
    /// The currently active (focused) window.
    ActiveWindow,
    /// A window picked interactively by the user (click on it).
    PickWindow,
    /// A monitor picked interactively by the user.
    PickMonitor,
    /// A rectangle in logical (global compositor) coordinates.
    Area {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
}

/// Options that tune a capture. Backends ignore what they do not support.
#[derive(Debug, Clone, Default)]
pub struct CaptureOptions {
    /// Draw the mouse cursor into the image.
    pub include_cursor: bool,
    /// For windows: include server-side decorations (title bar, borders).
    pub include_decoration: bool,
    /// For windows: include the drop shadow.
    pub include_shadow: bool,
    /// Capture in device pixels rather than logical pixels on scaled outputs.
    pub native_resolution: bool,
    /// Hide the calling application's own windows from the capture.
    pub hide_caller_windows: bool,
}

/// A captured image.
#[derive(Debug, Clone)]
pub struct Capture {
    pub width: u32,
    pub height: u32,
    /// Straight (non-premultiplied) RGBA8, tightly packed, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
    /// Device-pixel-ratio reported by the backend, if any.
    pub scale: Option<f64>,
    /// Backend-specific metadata as human readable key/value pairs, for diagnostics.
    pub metadata: BTreeMap<String, String>,
}

/// A source of screenshots.
#[allow(async_fn_in_trait)] // Used only inside this crate with concrete types.
pub trait CaptureBackend {
    /// Short human readable backend name.
    fn name(&self) -> &'static str;

    /// Takes one screenshot.
    async fn capture(&self, target: &CaptureTarget, options: &CaptureOptions) -> Result<Capture>;
}
