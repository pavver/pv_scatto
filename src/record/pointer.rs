//! Where the pointer is during a recording, and marks for its clicks, both from KWin without
//! any permission: a KWin script reports the pointer over D-Bus whenever it moves, relative to
//! the recorded monitor or window, and KWin's own "mouse click" effect draws rings at clicks,
//! which the captured frames show.

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context, Result, anyhow, bail, ensure};
use futures_core::Stream;
use zbus::Connection;

use crate::kwin;
use zbus::message::Type;
use zbus::{Structure, Variant};

/// The D-Bus path and interface the KWin script calls.
const PATH: &str = "/io/github/pavver/pv_scatto/Pointer";
const INTERFACE: &str = "io.github.pavver.pv_scatto.Pointer";
/// The method the script calls with the pointer's position.
const MOVED: &str = "Moved";
/// The KWin script's plugin name: one recording runs at a time, so a script a crashed recording
/// left loaded is found by it and unloaded first.
const PLUGIN: &str = "pv_scatto_pointer";
/// KWin's effect that draws rings where the mouse buttons are pressed.
const CLICK_EFFECT: &str = "mouseclick";

/// What the pointer is reported against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame<'a> {
    /// The monitor of this connector name.
    Monitor(&'a str),
    /// The window of this KWin id, with its title bar.
    Window(&'a str),
}

/// The pointer relative to the top-left corner of the recorded monitor or window, in logical
/// pixels, and the device pixels a logical pixel takes there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
}

/// `text` as a JavaScript string literal: a JSON string is one.
fn js_string(text: &str) -> Result<String> {
    serde_json::to_string(text).context("cannot quote a name for the KWin script")
}

/// The KWin script that calls `service` with the pointer relative to `frame` whenever the
/// pointer moves, and once at the start. A frame that is gone reports nothing.
fn script(service: &str, frame: &Frame<'_>) -> Result<String> {
    let find = match frame {
        Frame::Monitor(name) => format!(
            "const output = workspace.screens.find(s => s.name === {});\n    \
             const area = output && output.geometry;\n    \
             const scale = output && output.devicePixelRatio;",
            js_string(name)?
        ),
        Frame::Window(id) => format!(
            "const window = workspace.windowList().find(w => String(w.internalId) === {});\n    \
             const area = window && window.frameGeometry;\n    \
             const scale = window && window.output.devicePixelRatio;",
            js_string(id)?
        ),
    };
    Ok(format!(
        "// pv_scatto: reports the pointer to a running recording.\n\
         function report() {{\n    \
         {find}\n    \
         if (!area) return;\n    \
         const at = workspace.cursorPos;\n    \
         callDBus({service}, {PATH:?}, {INTERFACE:?}, {MOVED:?}, \
         at.x - area.x, at.y - area.y, scale);\n\
         }}\n\
         workspace.cursorPosChanged.connect(report);\n\
         report();\n",
        service = js_string(service)?
    ))
}

/// A number of a pointer report: KWin passes a whole number as an integer, others as doubles.
fn number(value: &Variant<'_>) -> Option<f64> {
    match *value {
        Variant::F64(n) => Some(n),
        Variant::I32(n) => Some(f64::from(n)),
        Variant::U32(n) => Some(f64::from(n)),
        _ => None,
    }
}

/// The pointer from the body of a `Moved` call.
fn pointer_of(message: &zbus::Message) -> Result<Pointer> {
    let content = message.body();
    let body: Structure<'_> = content.deserialize().context("unexpected pointer report")?;
    let numbers: Option<Vec<f64>> = body.fields().iter().map(number).collect();
    let Some(&[x, y, scale]) = numbers.as_deref() else {
        bail!("a pointer report is not three numbers: {body:?}");
    };
    ensure!(
        x.is_finite() && y.is_finite() && scale.is_finite() && scale > 0.0,
        "a pointer report out of range: {x}, {y} at scale {scale}"
    );
    Ok(Pointer { x, y, scale })
}

/// The last pointer position the KWin script reported; none before the first report.
pub type Latest = Arc<Mutex<Option<Pointer>>>;

/// The latest pointer in `latest`.
pub fn latest(latest: &Latest) -> Option<Pointer> {
    *latest.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The KWin script running for one recording, and the click effect when it loaded it; dropping
/// it does not stop them, [`Tracker::stop`] does.
pub struct Tracker {
    connection: Connection,
    file: PathBuf,
    /// Whether the click effect was loaded for the recording and is unloaded after it.
    loaded_clicks: bool,
}

impl Tracker {
    /// Starts reporting the pointer relative to `frame` into the returned [`Latest`], and turns
    /// on KWin's click rings unless they are on already. A step that fails undoes the ones
    /// before it.
    pub fn start(frame: &Frame<'_>) -> Result<(Self, Latest)> {
        zbus::block_on(async {
            let connection = kwin::session().await?;
            let latest = Latest::default();
            listen(connection.clone(), Arc::clone(&latest));
            unload_leftover(&connection).await?;
            let file = dirs::runtime_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join(format!("{PLUGIN}.js"));
            let service = connection
                .unique_name()
                .ok_or_else(|| anyhow!("the D-Bus connection has no name"))?;
            std::fs::write(&file, script(service.as_str(), frame)?)
                .with_context(|| format!("cannot write {}", file.display()))?;
            let mut tracker = Self {
                connection,
                file,
                loaded_clicks: false,
            };
            if let Err(error) = tracker.begin().await {
                let ended = tracker.end().await;
                return super::together(Err(error), ended);
            }
            Ok((tracker, latest))
        })
    }

    /// Turns the click rings on if they are off, then loads and runs the script.
    async fn begin(&mut self) -> Result<()> {
        if !effect_loaded(&self.connection, CLICK_EFFECT).await? {
            let loaded: bool = effects(&self.connection, "loadEffect", CLICK_EFFECT)
                .await?
                .body()
                .deserialize()
                .context("unexpected KWin loadEffect reply")?;
            ensure!(
                loaded,
                "KWin has no {CLICK_EFFECT} effect to show the clicks"
            );
            self.loaded_clicks = true;
        }
        let path = self.file.to_string_lossy().into_owned();
        let id: i32 = scripting(&self.connection, "loadScript", &(path, PLUGIN))
            .await?
            .body()
            .deserialize()
            .context("unexpected KWin loadScript reply")?;
        ensure!(id >= 0, "KWin did not load the pointer script");
        self.connection
            .call_method(
                Some(kwin::SERVICE),
                format!("/Scripting/Script{id}"),
                Some("org.kde.kwin.Script"),
                "run",
                &(),
            )
            .await
            .context("KWin did not run the pointer script")?;
        Ok(())
    }

    /// Unloads the script, removes its file and turns the click rings off if it turned them on.
    pub fn stop(self) -> Result<()> {
        zbus::block_on(self.end())
    }

    /// Every step of [`Tracker::stop`], each tried whether the others fail; the errors together.
    async fn end(&self) -> Result<()> {
        let script = unload_script(&self.connection).await;
        let file = std::fs::remove_file(&self.file)
            .with_context(|| format!("cannot remove {}", self.file.display()));
        let clicks = if self.loaded_clicks {
            effects(&self.connection, "unloadEffect", CLICK_EFFECT)
                .await
                .map(|_| ())
        } else {
            Ok(())
        };
        super::together(super::together(script, file), clicks)
    }
}

/// Whether `message` is the KWin script's pointer report.
fn is_report(message: &zbus::Message) -> bool {
    let header = message.header();
    header.message_type() == Type::MethodCall
        && header.member().is_some_and(|member| member == MOVED)
        && header.interface().is_some_and(|name| name == INTERFACE)
}

/// Keeps a reported pointer in `latest`; a report that does not read is said on stderr and
/// leaves the last one.
fn keep(latest: &Latest, report: Result<Pointer>) {
    match report {
        Ok(pointer) => *latest.lock().unwrap_or_else(PoisonError::into_inner) = Some(pointer),
        Err(error) => eprintln!("pv_scatto: {error:#}"),
    }
}

/// Keeps the pointer the KWin script reports to `connection` in `latest`, in a thread of its
/// own that lives as long as the process; it listens from before this returns, so no report
/// is missed.
fn listen(connection: Connection, latest: Latest) {
    let mut stream = zbus::MessageStream::from(&connection);
    std::thread::spawn(move || {
        zbus::block_on(async {
            while let Some(message) =
                std::future::poll_fn(|cx| Pin::new(&mut stream).poll_next(cx)).await
            {
                let message = match message {
                    Ok(message) => message,
                    Err(error) => {
                        eprintln!("pv_scatto: a D-Bus message did not read: {error}");
                        continue;
                    }
                };
                if !is_report(&message) {
                    continue;
                }
                keep(&latest, pointer_of(&message));
                if let Err(error) = connection.reply(&message.header(), &()).await {
                    eprintln!("pv_scatto: cannot answer the pointer report: {error}");
                }
            }
        });
    });
}

/// Unloads the script of a recording that ended without stopping it, if one is loaded.
async fn unload_leftover(connection: &Connection) -> Result<()> {
    let loaded: bool = scripting(connection, "isScriptLoaded", &(PLUGIN,))
        .await?
        .body()
        .deserialize()
        .context("unexpected KWin isScriptLoaded reply")?;
    if loaded {
        unload_script(connection).await?;
    }
    Ok(())
}

/// Unloads the pointer script; fails when KWin had none loaded.
async fn unload_script(connection: &Connection) -> Result<()> {
    let unloaded: bool = scripting(connection, "unloadScript", &(PLUGIN,))
        .await?
        .body()
        .deserialize()
        .context("unexpected KWin unloadScript reply")?;
    ensure!(unloaded, "KWin had no pointer script to unload");
    Ok(())
}

async fn scripting<B>(connection: &Connection, method: &str, body: &B) -> Result<zbus::Message>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    connection
        .call_method(
            Some(kwin::SERVICE),
            "/Scripting",
            Some("org.kde.kwin.Scripting"),
            method,
            body,
        )
        .await
        .with_context(|| format!("KWin scripting {method} failed"))
}

async fn effects(connection: &Connection, method: &str, effect: &str) -> Result<zbus::Message> {
    connection
        .call_method(
            Some(kwin::SERVICE),
            "/Effects",
            Some("org.kde.kwin.Effects"),
            method,
            &effect,
        )
        .await
        .with_context(|| format!("KWin {method} {effect} failed"))
}

/// Whether KWin has `effect` on now.
async fn effect_loaded(connection: &Connection, effect: &str) -> Result<bool> {
    effects(connection, "isEffectLoaded", effect)
        .await?
        .body()
        .deserialize()
        .context("unexpected KWin isEffectLoaded reply")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_quoted_safely_for_the_script() -> Result<()> {
        assert_eq!(js_string("HDMI-A-1")?, "\"HDMI-A-1\"");
        assert_eq!(js_string("a\"b\\c\n")?, "\"a\\\"b\\\\c\\n\"");
        Ok(())
    }

    #[test]
    fn the_script_reports_the_pointer_against_the_monitor_or_the_window() -> Result<()> {
        let monitor = script(":1.42", &Frame::Monitor("HDMI-A-1"))?;
        assert!(monitor.contains("s.name === \"HDMI-A-1\""), "{monitor}");
        assert!(monitor.contains("output.devicePixelRatio"), "{monitor}");
        assert!(
            monitor.contains(
                "callDBus(\":1.42\", \"/io/github/pavver/pv_scatto/Pointer\", \
                 \"io.github.pavver.pv_scatto.Pointer\", \"Moved\", \
                 at.x - area.x, at.y - area.y, scale);"
            ),
            "{monitor}"
        );
        assert!(monitor.contains("workspace.cursorPosChanged.connect(report);"));
        let window = script(":1.42", &Frame::Window("{1234}"))?;
        assert!(
            window.contains("String(w.internalId) === \"{1234}\""),
            "{window}"
        );
        assert!(window.contains("window.frameGeometry"), "{window}");
        Ok(())
    }

    #[test]
    fn a_report_is_three_numbers_and_the_scale_must_be_positive() -> Result<()> {
        let report = |body: &(f64, f64, f64)| -> Result<Result<Pointer>> {
            let message = zbus::Message::method_call(PATH, MOVED)
                .interface(INTERFACE)
                .build(body)?;
            Ok(pointer_of(&message))
        };
        let pointer = report(&(10.5, 20.0, 1.25))??;
        assert_eq!(
            pointer,
            Pointer {
                x: 10.5,
                y: 20.0,
                scale: 1.25
            }
        );
        assert!(report(&(1.0, 1.0, 0.0))?.is_err());
        let whole = zbus::Message::method_call(PATH, MOVED).build(&(10i32, 20u32, 1i32))?;
        assert_eq!(
            pointer_of(&whole)?,
            Pointer {
                x: 10.0,
                y: 20.0,
                scale: 1.0
            }
        );
        let two = zbus::Message::method_call(PATH, MOVED).build(&(1.0, 2.0))?;
        assert!(pointer_of(&two).is_err());
        assert!(report(&(f64::NAN, 1.0, 1.0))?.is_err());
        let text = zbus::Message::method_call(PATH, MOVED).build(&("x",))?;
        assert!(pointer_of(&text).is_err());
        let latest = Latest::default();
        assert_eq!(super::latest(&latest), None);
        keep(&latest, Ok(pointer));
        keep(&latest, Err(anyhow!("garbled")));
        assert_eq!(super::latest(&latest), Some(pointer));
        Ok(())
    }

    #[test]
    fn only_a_moved_call_on_the_pointer_interface_is_a_report() -> Result<()> {
        let call = |interface: &str, member: &str| -> Result<zbus::Message> {
            Ok(zbus::Message::method_call(PATH, member)
                .interface(interface)
                .build(&(1.0, 2.0, 1.0))?)
        };
        assert!(is_report(&call(INTERFACE, MOVED)?));
        assert!(!is_report(&call(INTERFACE, "Other")?));
        assert!(!is_report(&call("org.example.Other", MOVED)?));
        let signal = zbus::Message::signal(PATH, INTERFACE, MOVED).build(&(1.0, 2.0, 1.0))?;
        assert!(!is_report(&signal));
        Ok(())
    }
}
