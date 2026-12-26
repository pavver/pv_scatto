//! Windows that outlive the pv_scatto process starting them: the editor, a pin and the capture
//! history run as `pv_scatto <word> ...` in a process group of their own, so a tray restart or a
//! closed history window leaves them open; the file manager opens a folder the same way.

use std::ffi::OsStr;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use anyhow::{Context, Result};

use crate::launcher::show_failure;
use crate::portal::{Choose, choose_image};

/// A command running `exe` in its own process group, so it outlives its caller, and in `/`, so
/// it keeps no folder of the caller busy however long it lives.
pub fn command(exe: &Path) -> Command {
    let mut command = Command::new(exe);
    command.process_group(0).current_dir("/");
    command
}

/// Starts `exe` with `args` as [`command`] says, with nothing on stdin.
pub fn start<S: AsRef<OsStr>>(exe: &Path, args: &[S]) -> Result<Child> {
    command(exe)
        .args(args)
        .stdin(Stdio::null())
        .spawn()
        .with_context(|| format!("cannot run {}", exe.display()))
}

/// Starts `exe` with `args` as [`start`] does and reaps it when it ends; says that `what` cannot
/// open when it cannot start (the window shows its own failures).
pub fn launch<S: AsRef<OsStr>>(exe: &Path, args: &[S], what: &str) {
    match start(exe, args) {
        Ok(child) => reap(child, what.to_owned()),
        Err(error) => show_failure(&format!("Cannot open {what}"), &format!("{error:#}")),
    }
}

/// Waits for `child` on a thread of its own, so it does not stay a zombie.
pub fn reap(mut child: Child, what: String) {
    std::thread::spawn(move || {
        if let Err(error) = child.wait() {
            show_failure(&format!("{what} was lost"), &format!("{error:#}"));
        }
    });
}

/// Asks for an image through the portal's file chooser titled `title`, off the caller's thread, and
/// opens it with `exe <word> <file>`; says why when that cannot start.
pub fn open_chosen(exe: PathBuf, word: &'static str, title: &'static str) {
    std::thread::spawn(move || {
        let opened = choose_image(Choose::Open, title).and_then(|chosen| {
            chosen
                .map(|file| start(&exe, &[OsStr::new(word), file.as_os_str()]))
                .transpose()
        });
        match opened {
            Ok(Some(child)) => reap(child, format!("The {word} window")),
            Ok(None) => {}
            Err(error) => show_failure("Cannot open the image", &format!("{error:#}")),
        }
    });
}

/// Opens `folder` in the file manager, creating it first.
pub fn open_folder(folder: &Path) {
    let opened = std::fs::create_dir_all(folder)
        .with_context(|| format!("cannot create {}", folder.display()))
        .and_then(|()| {
            Command::new("xdg-open")
                .arg(folder)
                .spawn()
                .context("cannot run xdg-open")
        });
    match opened {
        Ok(child) => reap(child, "The file manager".to_owned()),
        Err(error) => show_failure("Cannot open the screenshot folder", &format!("{error:#}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{fake_pv_scatto, scratch};

    #[test]
    fn a_window_starts_with_its_word_and_file() -> Result<()> {
        let dir = scratch("detached-start")?;
        std::fs::create_dir_all(&dir)?;
        let exe = fake_pv_scatto(&dir)?;
        let status = start(&exe, &["edit", "/x/my shot.png"])?.wait()?;
        assert!(status.success());
        let recorded = std::fs::read_to_string(dir.join("args"))?;
        assert_eq!(recorded, "edit /x/my shot.png\n");
        assert!(start(&dir.join("missing"), &["edit", "/x/a.png"]).is_err());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
