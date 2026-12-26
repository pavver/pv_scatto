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
use crate::launcher::{Launchers, show_failure};
use crate::mode::{FIXED_SIZE, Mode, Record, Scroll, Task, Tool, Whole};
use crate::portal::{PORTAL, PORTAL_PATH, next, request};

const GLOBAL_SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";
const REGISTRY: &str = "org.freedesktop.host.portal.Registry";

/// What a global shortcut does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    /// Starts a task; a recording shortcut pressed during a recording stops it.
    Start(Task),
    /// Pauses or resumes the running recording.
    Pause,
}

/// The shortcut id of the pause action.
const PAUSE_ID: &str = "record-pause";

impl Action {
    /// The shortcut id: the subcommand of a task.
    fn id(self) -> String {
        match self {
            Self::Start(task) => task.args().join(" "),
            Self::Pause => PAUSE_ID.to_owned(),
        }
    }

    fn label(self) -> String {
        match self {
            Self::Start(task) => task.label(),
            Self::Pause => "Pause or resume the recording".to_owned(),
        }
    }
}

/// The actions that get a global shortcut, with the trigger pv_scatto asks for first: FastStone
/// Capture's defaults, among them Ctrl+Alt+PrtSc for a scrolling page, and Shift+Alt+PrtSc, free
/// in FastStone and Plasma, for scrolling from here (FastStone's Ctrl+Shift+PrtSc freehand waits
/// for that mode). FastStone gives the screen tools no default key, so they ask for none. The
/// recordings ask for Spectacle's recording keys (Meta+Shift+R a region, Meta+Ctrl+R a window,
/// Meta+Alt+R the screen), so Spectacle's must be cleared first; pressing one again stops the
/// recording. The user can change or set any of them.
const SHORTCUTS: [(Action, Option<&str>); 15] = [
    (
        start(Task::Capture(Mode::Whole(Whole::Screen))),
        Some("Print"),
    ),
    (
        start(Task::Capture(Mode::Whole(Whole::Window))),
        Some("ALT+Print"),
    ),
    (
        start(Task::Capture(Mode::Whole(Whole::Pick))),
        Some("SHIFT+Print"),
    ),
    (start(Task::Capture(Mode::Region)), Some("CTRL+Print")),
    (
        start(Task::Capture(Mode::Fixed(FIXED_SIZE))),
        Some("CTRL+SHIFT+ALT+Print"),
    ),
    (
        start(Task::Capture(Mode::Scroll(Scroll::Page))),
        Some("CTRL+ALT+Print"),
    ),
    (
        start(Task::Capture(Mode::Scroll(Scroll::Here))),
        Some("SHIFT+ALT+Print"),
    ),
    (start(Task::Capture(Mode::Repeat)), None),
    (start(Task::Tool(Tool::PickColor)), None),
    (start(Task::Tool(Tool::Ruler)), None),
    (start(Task::Tool(Tool::Magnify)), None),
    (start(Task::Record(Record::Region)), Some("META+SHIFT+R")),
    (start(Task::Record(Record::Window)), Some("META+CTRL+R")),
    (start(Task::Record(Record::Screen)), Some("META+ALT+R")),
    (Action::Pause, None),
];

/// The action that starts `task`.
const fn start(task: Task) -> Action {
    Action::Start(task)
}

/// The action of the shortcut `id`, if it is one of ours.
fn action_of(id: &str) -> Option<Action> {
    SHORTCUTS
        .iter()
        .map(|&(action, _)| action)
        .find(|&action| action.id() == id)
}

/// The shortcuts as `BindShortcuts` takes them.
fn shortcut_list() -> Vec<(String, HashMap<&'static str, Variant<'static>>)> {
    SHORTCUTS
        .iter()
        .map(|&(action, trigger)| {
            let mut options = HashMap::from([("description", Variant::from(action.label()))]);
            if let Some(trigger) = trigger {
                options.insert("preferred_trigger", Variant::from(trigger));
            }
            (action.id(), options)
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

/// Does what the shortcut `id` stands for through `launchers`; an id not ours does nothing.
/// Fails when it asks to pause and no recording runs.
fn act(launchers: &Launchers, id: &str) -> Result<()> {
    match action_of(id) {
        Some(Action::Start(task)) => {
            launchers.start(task);
            Ok(())
        }
        Some(Action::Pause) => launchers.recordings.pause(),
        None => Ok(()),
    }
}

/// Binds the shortcuts and starts a capture or recording through `launchers` whenever one is
/// pressed, or pauses the recording. Runs as long as the session does.
pub fn listen(launchers: &Launchers) -> Result<()> {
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
            if let Err(error) = act(launchers, &id) {
                show_failure("Cannot pause the recording", &format!("{error:#}"));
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
    use crate::test_support::{fake_pv_scatto, scratch, wait_for_args};

    #[test]
    fn each_shortcut_starts_its_own_task() {
        for (action, _) in SHORTCUTS {
            assert_eq!(action_of(&action.id()), Some(action));
        }
        let full = Task::from(Mode::Whole(Whole::Screen));
        assert_eq!(action_of("full"), Some(Action::Start(full)));
        assert_eq!(action_of("ruler"), Some(Action::Start(Tool::Ruler.into())));
        assert_eq!(
            action_of("record-window"),
            Some(Action::Start(Record::Window.into()))
        );
        assert_eq!(action_of("record-pause"), Some(Action::Pause));
        assert_eq!(Action::Pause.label(), "Pause or resume the recording");
        assert_eq!(action_of("scroll"), None);
    }

    #[test]
    fn a_recording_shortcut_starts_it_and_the_pause_shortcut_pauses_it() -> Result<()> {
        let dir = scratch("shortcuts-act")?;
        std::fs::create_dir_all(&dir)?;
        let launchers = Launchers::new(fake_pv_scatto(&dir)?);
        assert!(
            act(&launchers, "record-pause").is_err(),
            "no recording runs"
        );
        act(&launchers, "record-window")?;
        wait_for_args(&dir, "record-window\n");
        act(&launchers, "record-pause")?;
        act(&launchers, "no-such-shortcut")?;
        wait_for_args(&dir, "record-window\ngot pause\n");
        act(&launchers, "record-screen")?;
        wait_for_args(&dir, "record-window\ngot pause\ngot stop\n");
        std::fs::remove_dir_all(&dir)?;
        Ok(())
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
        for tool in ["pick-color", "ruler", "magnify"] {
            assert_eq!(trigger(tool), None);
        }
        assert_eq!(
            trigger("record-region"),
            Some("\"META+SHIFT+R\"".to_owned())
        );
        assert_eq!(trigger("record-window"), Some("\"META+CTRL+R\"".to_owned()));
        assert_eq!(trigger("record-screen"), Some("\"META+ALT+R\"".to_owned()));
        assert_eq!(trigger("record-pause"), None);
        assert_eq!(list.len(), 15);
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
