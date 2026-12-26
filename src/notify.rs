//! Desktop notifications through `org.freedesktop.Notifications`: the countdown before a delayed
//! capture, a picked colour, and failures in the tray.
//!
//! A countdown window was the other choice; on Wayland it cannot keep itself on top or choose
//! where it shows, and it would take the focus, which changes the active window and monitor a
//! capture takes. A notification takes no focus and is closed before the screen is captured.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context, Result};
use zbus::{Connection, Variant};

use crate::icon::ICON;
use crate::install::APP_ID;

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// How long a countdown notification lives if pv_scatto dies before it closes it, in ms.
const COUNTDOWN_EXPIRY: i32 = 2000;
/// How long Plasma takes to fade a closed notification out, so it is not in the capture.
const FADE_OUT: Duration = Duration::from_millis(500);

/// The text of the countdown notification with `left` seconds to go.
fn countdown_text(left: u32) -> String {
    format!("Capture in {left} s")
}

/// Waits `seconds`, showing how many are left in a notification, and closes it before
/// returning. Zero returns at once without touching the desktop.
pub fn countdown(seconds: u32) -> Result<()> {
    if seconds == 0 {
        return Ok(());
    }
    zbus::block_on(async {
        let connection = connect().await?;
        let mut id = 0;
        for left in (1..=seconds).rev() {
            let text = countdown_text(left);
            id = notify(
                &connection,
                id,
                &text,
                "",
                Lasting::Transient(COUNTDOWN_EXPIRY),
            )
            .await?;
            std::thread::sleep(Duration::from_secs(1));
        }
        connection
            .call_method(Some(SERVICE), PATH, Some(SERVICE), "CloseNotification", &id)
            .await
            .context("cannot close the countdown notification")?;
        std::thread::sleep(FADE_OUT);
        Ok(())
    })
}

/// How long an information notification stays, in ms.
const INFO_EXPIRY: i32 = 5000;

/// Shows `summary` with `body` for a few seconds, kept out of the notification history.
pub fn info(summary: &str, body: &str) -> Result<()> {
    zbus::block_on(async {
        let connection = connect().await?;
        notify(
            &connection,
            0,
            summary,
            body,
            Lasting::Transient(INFO_EXPIRY),
        )
        .await
        .map(|_| ())
    })
}

/// Shows that `what` failed, with the reason.
pub fn failure(what: &str, reason: &str) -> Result<()> {
    zbus::block_on(async {
        let connection = connect().await?;
        notify(&connection, 0, what, reason, Lasting::Kept)
            .await
            .map(|_| ())
    })
}

async fn connect() -> Result<Connection> {
    Connection::session()
        .await
        .context("cannot connect to the D-Bus session bus")
}

/// How long a notification stays.
#[derive(Clone, Copy)]
enum Lasting {
    /// Expires after this many ms and stays out of the notification history.
    Transient(i32),
    /// Expires when the server decides and stays in the history, so a missed one can be read.
    Kept,
}

/// Shows a notification, replacing `replaces` when it is not zero; returns its id.
async fn notify(
    connection: &Connection,
    replaces: u32,
    summary: &str,
    body: &str,
    lasting: Lasting,
) -> Result<u32> {
    let (transient, expiry) = match lasting {
        Lasting::Transient(expiry) => (true, expiry),
        Lasting::Kept => (false, -1),
    };
    let hints = HashMap::from([("transient", Variant::from(transient))]);
    let actions: &[&str] = &[];
    let reply = connection
        .call_method(
            Some(SERVICE),
            PATH,
            Some(SERVICE),
            "Notify",
            &(
                APP_ID, replaces, ICON, summary, body, actions, hints, expiry,
            ),
        )
        .await
        .context("cannot show a notification")?;
    reply
        .body()
        .deserialize()
        .context("unexpected notification reply")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_countdown_says_the_seconds_left() {
        assert_eq!(countdown_text(3), "Capture in 3 s");
    }

    #[test]
    fn no_delay_returns_at_once_without_a_desktop() {
        assert!(countdown(0).is_ok());
    }
}
