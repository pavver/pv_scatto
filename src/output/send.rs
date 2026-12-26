//! Sending a saved image on: a new mail message with it attached, through `xdg-email` and the
//! user's mail client, or another program the user picks in the portal's "Open with" dialog.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use zbus::{Connection, Fd, Variant};

use crate::detached;
use crate::portal::{PORTAL, PORTAL_PATH, answer, finished, token};

const OPEN_URI: &str = "org.freedesktop.portal.OpenURI";
/// The program of the xdg-utils package that opens a new mail message.
pub const XDG_EMAIL: &str = "xdg-email";
/// How long a started program may take to fail before it is taken to be running.
const FAIL_PATIENCE: Duration = Duration::from_secs(3);

/// How an "Open with" ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opened {
    Opened,
    /// The user closed the dialog.
    Cancelled,
}

/// Opens a new message in the user's mail client with `file` attached.
pub fn email(file: &Path) -> Result<()> {
    run_briefly(
        Path::new(XDG_EMAIL),
        &[OsStr::new("--attach"), file.as_os_str()],
    )
}

/// Starts `program` with `args`, detached; fails when it cannot start or ends with a failure
/// within [`FAIL_PATIENCE`]. One still running then is left to run, and reaped when it ends.
fn run_briefly(program: &Path, args: &[&OsStr]) -> Result<()> {
    let child = detached::command(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) if error.kind() == ErrorKind::NotFound => bail!(
            "{} is not installed: install the xdg-utils package",
            program.display()
        ),
        Err(error) => {
            return Err(error).with_context(|| format!("cannot run {}", program.display()));
        }
    };
    let started = Instant::now();
    while started.elapsed() < FAIL_PATIENCE {
        let status = child
            .try_wait()
            .with_context(|| format!("cannot wait for {}", program.display()))?;
        match status {
            Some(status) if status.success() => return Ok(()),
            Some(status) => bail!(
                "{} failed ({status}): is a mail client set up?",
                program.display()
            ),
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    detached::reap(child, program.display().to_string());
    Ok(())
}

/// Asks the user through the portal which program should open `file`, and opens it there.
pub fn open_with(file: &Path) -> Result<Opened> {
    let opened =
        std::fs::File::open(file).with_context(|| format!("cannot read {}", file.display()))?;
    zbus::block_on(async {
        let connection = Connection::session()
            .await
            .context("cannot connect to the D-Bus session bus")?;
        let handle = token("open");
        let options = HashMap::from([
            ("handle_token", Variant::from(handle.as_str())),
            ("ask", Variant::from(true)),
        ]);
        let body = ("", Fd::from(&opened), options);
        let call =
            connection.call_method(Some(PORTAL), PORTAL_PATH, Some(OPEN_URI), "OpenFile", &body);
        let (code, results) = answer(&connection, &handle, call)
            .await
            .context("the Open with dialog failed")?;
        Ok(match finished(code, results)? {
            Some(_) => Opened::Opened,
            None => Opened::Cancelled,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{executable, scratch};

    /// An executable shell script `name` in `dir` running `body`.
    fn script(dir: &Path, name: &str, body: &str) -> Result<std::path::PathBuf> {
        executable(&dir.join(name), &format!("#!/bin/sh\n{body}\n"))
    }

    #[test]
    fn a_mail_program_that_starts_or_keeps_running_is_fine() -> Result<()> {
        let dir = scratch("send-mail")?;
        std::fs::create_dir_all(&dir)?;
        let log = dir.join("args");
        let quick = script(&dir, "quick", &format!("echo \"$@\" > {}", log.display()))?;
        let file = dir.join("shot.png");
        run_briefly(&quick, &[OsStr::new("--attach"), file.as_os_str()])?;
        let args = std::fs::read_to_string(&log)?;
        assert_eq!(args.trim(), format!("--attach {}", file.display()));
        let slow = script(&dir, "slow", "sleep 10")?;
        let started = Instant::now();
        run_briefly(&slow, &[])?;
        assert!(started.elapsed() >= FAIL_PATIENCE);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_failing_or_missing_mail_program_says_why() -> Result<()> {
        let dir = scratch("send-mail-fails")?;
        std::fs::create_dir_all(&dir)?;
        let failing = script(&dir, "failing", "exit 3")?;
        let error = run_briefly(&failing, &[]).err().map(|e| e.to_string());
        assert_eq!(
            error,
            Some(format!(
                "{} failed (exit status: 3): is a mail client set up?",
                failing.display()
            ))
        );
        let missing = dir.join("missing");
        let error = run_briefly(&missing, &[]).err().map(|e| e.to_string());
        assert_eq!(
            error,
            Some(format!(
                "{} is not installed: install the xdg-utils package",
                missing.display()
            ))
        );
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn open_with_needs_a_file_it_can_read() {
        let missing = Path::new("/nonexistent/pv_scatto.png");
        let error = open_with(missing).err().map(|e| e.to_string());
        assert_eq!(
            error.as_deref(),
            Some("cannot read /nonexistent/pv_scatto.png")
        );
    }
}
