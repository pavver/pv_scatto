//! The `pv_scatto` command's errors, run as a process without touching the desktop session:
//! each failure exits with status 1 and a message that names the cause.

use std::io::Write;
use std::process::{Command, Output, Stdio};

use anyhow::{Context, Result};

const BINARY: &str = env!("CARGO_BIN_EXE_pv_scatto");

/// Runs `command` with `stdin` and returns what it did.
fn run(mut command: Command, stdin: &[u8]) -> Result<Output> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("cannot start pv_scatto")?;
    child.stdin.take().context("no stdin")?.write_all(stdin)?;
    Ok(child.wait_with_output()?)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn region_without_a_session_bus_names_the_bus() -> Result<()> {
    let mut command = Command::new(BINARY);
    command.arg("region").env(
        "DBUS_SESSION_BUS_ADDRESS",
        "unix:path=/nonexistent/pv_scatto-bus",
    );
    let output = run(command, b"")?;
    assert_eq!(output.status.code(), Some(1));
    assert!(
        text(&output.stderr).starts_with("pv_scatto: cannot connect to the D-Bus session bus"),
        "{}",
        text(&output.stderr)
    );
    Ok(())
}

#[test]
fn region_without_kwin_says_it_needs_plasma() -> Result<()> {
    // A private session bus has no KWin on it.
    let mut command = Command::new("dbus-run-session");
    command.args(["--", BINARY, "region"]);
    let output = run(command, b"")?;
    assert_eq!(output.status.code(), Some(1));
    assert!(
        text(&output.stderr).starts_with(
            "pv_scatto: KWin CaptureActiveScreen failed (pv_scatto needs KDE Plasma 6 on Wayland)"
        ),
        "{}",
        text(&output.stderr)
    );
    Ok(())
}

#[test]
fn the_clipboard_server_needs_an_image() -> Result<()> {
    let mut command = Command::new(BINARY);
    command.arg("serve-clipboard");
    let output = run(command, b"")?;
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(text(&output.stderr), "pv_scatto: no image on stdin\n");
    Ok(())
}

#[test]
fn the_clipboard_server_reports_a_missing_display_to_its_parent() -> Result<()> {
    let mut command = Command::new(BINARY);
    command
        .arg("serve-clipboard")
        .env("WAYLAND_DISPLAY", "pv_scatto-test-no-such-display");
    let output = run(command, b"png")?;
    assert_eq!(output.status.code(), Some(1));
    let stdout = text(&output.stdout);
    assert!(
        stdout.starts_with("error: cannot take the Wayland clipboard"),
        "{stdout}"
    );
    Ok(())
}
