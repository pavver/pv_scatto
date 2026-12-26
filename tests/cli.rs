//! The `pv_scatto` command's errors, run as a process without touching the desktop session:
//! each failure exits with status 1 and a message that names the cause, and `install` writes into
//! scratch XDG folders.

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

#[test]
fn repeat_before_any_capture_says_there_is_nothing_to_repeat() -> Result<()> {
    let state = std::env::temp_dir().join(format!("pv_scatto-cli-{}", std::process::id()));
    std::fs::create_dir_all(&state)?;
    let mut command = Command::new(BINARY);
    command.arg("repeat").env("XDG_STATE_HOME", &state);
    let output = run(command, b"")?;
    std::fs::remove_dir_all(&state)?;
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stderr),
        "pv_scatto: there is no capture to repeat yet\n"
    );
    Ok(())
}

#[test]
fn a_fixed_size_of_zero_is_a_usage_error() -> Result<()> {
    let mut command = Command::new(BINARY);
    command.args(["fixed", "0", "480"]);
    let output = run(command, b"")?;
    assert_eq!(output.status.code(), Some(2));
    assert!(
        text(&output.stderr).contains("0 is not in 1.."),
        "{}",
        text(&output.stderr)
    );
    Ok(())
}

/// A fresh folder for one test.
fn scratch(name: &str) -> Result<std::path::PathBuf> {
    let dir = std::env::temp_dir().join(format!("pv_scatto-cli-{}-{name}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Runs pv_scatto with `args` on a private session bus, which has no desktop services on it.
fn on_private_bus(args: &[&str], state: &std::path::Path) -> Result<Output> {
    let mut command = Command::new("dbus-run-session");
    command
        .args(["--", BINARY])
        .args(args)
        .env("XDG_STATE_HOME", state);
    run(command, b"")
}

#[test]
fn each_capture_mode_names_the_kwin_call_it_needs() -> Result<()> {
    let state = scratch("modes")?;
    std::fs::create_dir_all(state.join("pv_scatto"))?;
    std::fs::write(state.join("pv_scatto").join("last"), "area 0 0 5 5\n")?;
    let cases: [(&[&str], &str); 5] = [
        (&["full"], "CaptureActiveScreen"),
        (&["window"], "CaptureActiveWindow"),
        (&["pick"], "CaptureInteractive"),
        (&["fixed", "10", "10"], "CaptureActiveScreen"),
        (&["repeat"], "CaptureActiveScreen"),
    ];
    for (args, method) in cases {
        let output = on_private_bus(args, &state)?;
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        let want = format!("pv_scatto: KWin {method} failed");
        assert!(
            text(&output.stderr).starts_with(&want),
            "{args:?}: {}",
            text(&output.stderr)
        );
    }
    std::fs::remove_dir_all(&state)?;
    Ok(())
}

#[test]
fn each_screen_tool_freezes_the_active_monitor_through_kwin() -> Result<()> {
    let state = scratch("tools")?;
    for tool in ["pick-color", "ruler", "magnify"] {
        let output = on_private_bus(&[tool], &state)?;
        assert_eq!(output.status.code(), Some(1), "{tool}");
        assert!(
            text(&output.stderr).starts_with("pv_scatto: KWin CaptureActiveScreen failed"),
            "{tool}: {}",
            text(&output.stderr)
        );
    }
    std::fs::remove_dir_all(&state)?;
    Ok(())
}

#[test]
fn the_tray_without_a_panel_says_it_cannot_show_its_icon() -> Result<()> {
    let state = scratch("tray")?;
    let output = on_private_bus(&["tray"], &state)?;
    std::fs::remove_dir_all(&state)?;
    assert_eq!(output.status.code(), Some(1));
    assert!(
        text(&output.stderr).starts_with("pv_scatto: cannot show the tray icon"),
        "{}",
        text(&output.stderr)
    );
    Ok(())
}

#[test]
fn install_writes_the_entries_into_the_xdg_folders_and_prints_them() -> Result<()> {
    let home = scratch("install")?;
    let (data, config) = (home.join("data"), home.join("config"));
    let mut command = Command::new(BINARY);
    command
        .arg("install")
        .env("XDG_DATA_HOME", &data)
        .env("XDG_CONFIG_HOME", &config);
    let output = run(command, b"")?;
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let icons = data.join("icons/hicolor/scalable/apps");
    let files = [
        data.join("applications/pv_scatto.desktop"),
        config.join("autostart/pv_scatto.desktop"),
        icons.join("pv_scatto.svg"),
        icons.join("pv_scatto-symbolic.svg"),
    ];
    let printed: String = files.iter().map(|f| format!("{}\n", f.display())).collect();
    assert_eq!(text(&output.stdout), printed);
    for file in &files[2..] {
        assert!(
            std::fs::read_to_string(file)?.starts_with("<svg "),
            "{}",
            file.display()
        );
    }
    for file in &files[..2] {
        let entry = std::fs::read_to_string(file)?;
        assert!(entry.contains(&format!("\nExec={BINARY}\n")), "{entry}");
    }
    std::fs::remove_dir_all(&home)?;
    Ok(())
}

#[test]
fn a_damaged_repeat_state_stops_only_repeat() -> Result<()> {
    let state = scratch("damaged")?;
    std::fs::create_dir_all(state.join("pv_scatto"))?;
    std::fs::write(state.join("pv_scatto").join("last"), "circle\n")?;
    let other = on_private_bus(&["fixed", "10", "10"], &state)?;
    let repeat = on_private_bus(&["repeat"], &state)?;
    std::fs::remove_dir_all(&state)?;
    assert!(
        text(&other.stderr).starts_with("pv_scatto: KWin CaptureActiveScreen failed"),
        "{}",
        text(&other.stderr)
    );
    assert!(
        text(&repeat.stderr).contains("is damaged: unknown last capture `circle`"),
        "{}",
        text(&repeat.stderr)
    );
    Ok(())
}
