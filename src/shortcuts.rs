//! Global shortcuts through the XDG GlobalShortcuts portal, which KDE Plasma 6 implements: the
//! user sees and changes them in System Settings > Keyboard > Shortcuts, under pv_scatto.
//!
//! The portal knows an unsandboxed app only after it registers its app id, which needs the
//! desktop entry `pv_scatto install` writes.

use std::collections::HashMap;

use anyhow::{Context, Result, anyhow, bail};
use zbus::{Connection, Proxy, Variant};
use zbus::{ObjectPath, OwnedObjectPath, OwnedVariant};

use crate::install::APP_ID;
use crate::launcher::Launcher;
use crate::mode::{FIXED_SIZE, Mode, Scroll, Whole};
use crate::portal::{PORTAL, PORTAL_PATH, next, request};

const GLOBAL_SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";
const REGISTRY: &str = "org.freedesktop.host.portal.Registry";

/// The modes that get a global shortcut, with the trigger pv_scatto asks for first: FastStone
/// Capture's defaults, among them Ctrl+Alt+PrtSc for a scrolling page, and Shift+Alt+PrtSc, free
/// in FastStone and Plasma, for scrolling from here (FastStone's Ctrl+Shift+PrtSc freehand waits
/// for that mode). The user can change or set any of them.
const SHORTCUTS: [(Mode, Option<&str>); 8] = [
    (Mode::Whole(Whole::Screen), Some("Print")),
    (Mode::Whole(Whole::Window), Some("ALT+Print")),
    (Mode::Whole(Whole::Pick), Some("SHIFT+Print")),
    (Mode::Region, Some("CTRL+Print")),
    (Mode::Fixed(FIXED_SIZE), Some("CTRL+SHIFT+ALT+Print")),
    (Mode::Scroll(Scroll::Page), Some("CTRL+ALT+Print")),
    (Mode::Scroll(Scroll::Here), Some("SHIFT+ALT+Print")),
    (Mode::Repeat, None),
];

/// The shortcut id of `mode`: its subcommand.
fn id(mode: Mode) -> String {
    mode.args().join(" ")
}

/// The mode of the shortcut `id`, if it is one of ours.
fn mode_of(id: &str) -> Option<Mode> {
    SHORTCUTS
        .iter()
        .map(|&(mode, _)| mode)
        .find(|&mode| self::id(mode) == id)
}

/// The shortcuts as `BindShortcuts` takes them.
fn shortcut_list() -> Vec<(String, HashMap<&'static str, Variant<'static>>)> {
    SHORTCUTS
        .iter()
        .map(|&(mode, trigger)| {
            let mut options = HashMap::from([("description", Variant::from(mode.label()))]);
            if let Some(trigger) = trigger {
                options.insert("preferred_trigger", Variant::from(trigger));
            }
            (id(mode), options)
        })
        .collect()
}

/// The session a `CreateSession` response names; portals have sent it as a string and as a path.
fn session_handle(results: &HashMap<String, OwnedVariant>) -> Result<OwnedObjectPath> {
    let value = results
        .get("session_handle")
        .ok_or_else(|| anyhow!("the portal sent no session"))?;
    match &**value {
        Variant::ObjectPath(path) => Ok(path.clone().into()),
        Variant::Str(text) => Ok(ObjectPath::try_from(text.as_str())
            .context("the portal session is not a path")?
            .into()),
        _ => bail!("the portal session is not a path"),
    }
}

/// Binds the shortcuts and starts a capture through `launcher` whenever one is pressed. Runs as
/// long as the session does.
pub fn listen(launcher: &std::sync::Arc<Launcher>) -> Result<()> {
    zbus::block_on(async {
        let connection = Connection::session()
            .await
            .context("cannot connect to the D-Bus session bus")?;
        connection
            .call_method(
                Some(PORTAL),
                PORTAL_PATH,
                Some(REGISTRY),
                "Register",
                &(APP_ID, HashMap::<&str, Variant<'_>>::new()),
            )
            .await
            .context("the portal refused the app id pv_scatto: it needs pv_scatto.desktop, which the package or `pv_scatto install` provides")?;
        let portal = Proxy::new(&connection, PORTAL, PORTAL_PATH, GLOBAL_SHORTCUTS).await?;
        let mut activations = portal.receive_signal("Activated").await?;
        let session = create_session(&connection).await?;
        bind(&connection, &session).await?;
        while let Some(message) = next(&mut activations).await {
            let (_, id, _, _): (OwnedObjectPath, String, u64, HashMap<String, OwnedVariant>) =
                message
                    .body()
                    .deserialize()
                    .context("unexpected shortcut signal")?;
            if let Some(mode) = mode_of(&id) {
                launcher.start(mode);
            }
        }
        Err(anyhow!("the portal stopped sending shortcuts"))
    })
}

async fn create_session(connection: &Connection) -> Result<OwnedObjectPath> {
    let token = "pv_scatto_session";
    let options = HashMap::from([
        ("handle_token", Variant::from(token)),
        ("session_handle_token", Variant::from("pv_scatto")),
    ]);
    let body = (options,);
    let call = connection.call_method(
        Some(PORTAL),
        PORTAL_PATH,
        Some(GLOBAL_SHORTCUTS),
        "CreateSession",
        &body,
    );
    let results = request(connection, token, call)
        .await
        .context("cannot create a global shortcuts session")?;
    session_handle(&results)
}

async fn bind(connection: &Connection, session: &OwnedObjectPath) -> Result<()> {
    let token = "pv_scatto_bind";
    let options = HashMap::from([("handle_token", Variant::from(token))]);
    let body = (session, shortcut_list(), "", options);
    let call = connection.call_method(
        Some(PORTAL),
        PORTAL_PATH,
        Some(GLOBAL_SHORTCUTS),
        "BindShortcuts",
        &body,
    );
    request(connection, token, call)
        .await
        .context("cannot bind the global shortcuts")
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_shortcut_starts_its_own_mode() {
        for (mode, _) in SHORTCUTS {
            assert_eq!(mode_of(&id(mode)), Some(mode));
        }
        assert_eq!(mode_of("full"), Some(Mode::Whole(Whole::Screen)));
        assert_eq!(mode_of("scroll"), None);
    }

    #[test]
    fn the_shortcuts_ask_for_the_faststone_keys() {
        let list = shortcut_list();
        let trigger = |id: &str| {
            list.iter()
                .find(|(shortcut, _)| shortcut == id)
                .and_then(|(_, options)| options.get("preferred_trigger"))
                .map(|value| value.to_string())
        };
        assert_eq!(trigger("full"), Some("\"Print\"".to_owned()));
        assert_eq!(trigger("window"), Some("\"ALT+Print\"".to_owned()));
        assert_eq!(trigger("pick"), Some("\"SHIFT+Print\"".to_owned()));
        assert_eq!(trigger("region"), Some("\"CTRL+Print\"".to_owned()));
        assert_eq!(
            trigger("fixed 640 480"),
            Some("\"CTRL+SHIFT+ALT+Print\"".to_owned())
        );
        assert_eq!(
            trigger("scroll-page"),
            Some("\"CTRL+ALT+Print\"".to_owned())
        );
        assert_eq!(
            trigger("scroll-here"),
            Some("\"SHIFT+ALT+Print\"".to_owned())
        );
        assert_eq!(trigger("repeat"), None);
        assert_eq!(list.len(), 8);
        let described = list
            .iter()
            .all(|(_, options)| options.contains_key("description"));
        assert!(described);
    }

    #[test]
    fn the_session_comes_as_a_path_or_a_string() -> Result<()> {
        let path = "/org/freedesktop/portal/desktop/session/1_42/pv_scatto";
        let as_path = OwnedVariant::try_from(Variant::from(ObjectPath::try_from(path)?))?;
        let as_text = OwnedVariant::try_from(Variant::from(path))?;
        for value in [as_path, as_text] {
            let results = HashMap::from([("session_handle".to_owned(), value)]);
            assert_eq!(session_handle(&results)?.as_str(), path);
        }
        assert!(session_handle(&HashMap::new()).is_err());
        let bad = HashMap::from([("session_handle".to_owned(), OwnedVariant::from(3u32))]);
        assert!(session_handle(&bad).is_err());
        Ok(())
    }
}
