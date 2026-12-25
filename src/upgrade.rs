//! Restarting the tray after its executable was replaced on disk, as a package upgrade does, so
//! the new version takes over the tray and the shortcuts without a manual restart.
//!
//! The tray polls `/proc/self/exe` every few seconds instead of watching the file with inotify:
//! the link names the file this process runs and gains a ` (deleted)` suffix once that file is
//! replaced or removed, whatever path it was started from, and reading it needs no new crate.
//! The new file must look the same on two polls in a row, so a file pacman is still writing is
//! not started, and no capture may be running, so none is cut off.

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use anyhow::{Context, Result, bail};

/// How often the tray looks at its executable.
pub const POLL: Duration = Duration::from_secs(3);

/// The link to the executable of the running process.
pub const SELF_EXE: &str = "/proc/self/exe";

/// What the kernel appends to the target of an `exe` link whose file is gone from its path.
const DELETED: &[u8] = b" (deleted)";

/// What tells one version of a file from another: its inode, size and modification time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    inode: u64,
    len: u64,
    modified: (i64, i64),
}

impl Stamp {
    fn of(metadata: &std::fs::Metadata) -> Self {
        Self {
            inode: metadata.ino(),
            len: metadata.len(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
        }
    }
}

/// The state of the running executable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exe {
    /// The process still runs the file at its path.
    Current,
    /// Another file now sits at the path the process was started from.
    Replaced(PathBuf, Stamp),
    /// The file was removed and nothing took its place.
    Gone,
}

/// Reads the state of the executable an `exe` link (such as [`SELF_EXE`]) points to.
pub fn read_exe(link: &Path) -> Result<Exe> {
    let target = std::fs::read_link(link)
        .with_context(|| format!("cannot read the link {}", link.display()))?;
    let Some(path) = target.as_os_str().as_bytes().strip_suffix(DELETED) else {
        return Ok(Exe::Current);
    };
    let path = PathBuf::from(OsString::from_vec(path.to_vec()));
    match std::fs::metadata(&path) {
        Ok(metadata) => Ok(Exe::Replaced(path, Stamp::of(&metadata))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Exe::Gone),
        Err(error) => Err(error).with_context(|| format!("cannot read {}", path.display())),
    }
}

/// Decides when to restart: remembers the replacement seen on the previous poll.
#[derive(Debug, Default)]
pub struct Watch {
    pending: Option<Stamp>,
}

impl Watch {
    /// Whether the executable's state at this poll allows a restart: only once the same
    /// replacement was seen on the previous poll too.
    pub fn ready(&mut self, exe: &Exe) -> bool {
        let Exe::Replaced(_, stamp) = exe else {
            self.pending = None;
            return false;
        };
        let steady = self.pending == Some(*stamp);
        self.pending = Some(*stamp);
        steady
    }
}

/// Waits for a message on `quit`, looking at the executable `link` points to every `poll`;
/// returns none on quit, or the new executable once [`Watch`] is ready for it and
/// `may_restart` agrees (it is asked only then, and may refuse while a capture runs).
pub fn until_quit_or_replaced(
    quit: &Receiver<()>,
    poll: Duration,
    link: &Path,
    mut may_restart: impl FnMut() -> bool,
) -> Result<Option<PathBuf>> {
    let mut watch = Watch::default();
    loop {
        match quit.recv_timeout(poll) {
            Ok(()) => return Ok(None),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => bail!("the tray menu stopped without a quit"),
        }
        let exe = read_exe(link)?;
        if watch.ready(&exe)
            && may_restart()
            && let Exe::Replaced(path, _) = exe
        {
            return Ok(Some(path));
        }
    }
}

/// Replaces this process with `exe`, run with the same arguments; returns only when that fails.
pub fn reexec(exe: &Path) -> anyhow::Error {
    let error = Command::new(exe).args(std::env::args_os().skip(1)).exec();
    anyhow::Error::new(error).context(format!("cannot restart {}", exe.display()))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::process::Stdio;

    use super::*;
    use crate::test_support::scratch;

    fn replaced(inode: u64) -> Exe {
        let stamp = Stamp {
            inode,
            len: 10,
            modified: (1, 0),
        };
        Exe::Replaced(PathBuf::from("/usr/bin/pv_scatto"), stamp)
    }

    #[test]
    fn a_replacement_restarts_once_it_is_seen_twice_unchanged() {
        let mut watch = Watch::default();
        assert!(!watch.ready(&Exe::Current));
        assert!(!watch.ready(&replaced(1)));
        assert!(watch.ready(&replaced(1)));
    }

    #[test]
    fn a_file_still_changing_waits_for_a_steady_poll() {
        let mut watch = Watch::default();
        assert!(!watch.ready(&replaced(1)));
        assert!(!watch.ready(&replaced(2)));
        assert!(watch.ready(&replaced(2)));
    }

    #[test]
    fn a_removed_file_never_restarts() {
        let mut watch = Watch::default();
        assert!(!watch.ready(&replaced(1)));
        assert!(!watch.ready(&Exe::Gone));
        assert!(!watch.ready(&replaced(1)));
        assert!(!watch.ready(&Exe::Gone));
        assert!(!watch.ready(&Exe::Gone));
    }

    /// A scratch folder holding an executable `pv_scatto` and two links like `/proc/self/exe`:
    /// `current` runs it, and `replaced` ran the file it replaced.
    fn links(name: &str) -> Result<(PathBuf, PathBuf)> {
        let dir = scratch(name)?;
        std::fs::create_dir_all(&dir)?;
        let exe = dir.join("pv_scatto");
        std::fs::write(&exe, "new")?;
        symlink(&exe, dir.join("current"))?;
        symlink(dir.join("pv_scatto (deleted)"), dir.join("replaced"))?;
        Ok((dir, exe))
    }

    #[test]
    fn the_link_target_tells_current_replaced_and_gone() -> Result<()> {
        let (dir, exe) = links("upgrade-link")?;
        symlink(dir.join("missing (deleted)"), dir.join("gone"))?;
        assert_eq!(read_exe(&dir.join("current"))?, Exe::Current);
        let stamp = Stamp::of(&std::fs::metadata(&exe)?);
        assert_eq!(read_exe(&dir.join("replaced"))?, Exe::Replaced(exe, stamp));
        assert_eq!(read_exe(&dir.join("gone"))?, Exe::Gone);
        assert!(read_exe(&dir.join("no-link")).is_err());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn the_wait_ends_on_quit_on_a_steady_replacement_or_with_the_menu_gone() -> Result<()> {
        let (dir, exe) = links("upgrade-wait")?;
        let poll = Duration::from_millis(1);
        let (quit, quitting) = std::sync::mpsc::channel();
        quit.send(())?;
        let current = dir.join("current");
        assert_eq!(
            until_quit_or_replaced(&quitting, poll, &current, || true)?,
            None
        );
        let replaced = dir.join("replaced");
        let mut asked = 0;
        let refuse_once = || {
            asked += 1;
            asked > 1
        };
        let found = until_quit_or_replaced(&quitting, poll, &replaced, refuse_once)?;
        assert_eq!(found, Some(exe));
        assert_eq!(
            asked, 2,
            "asked only once steady, and again after a refusal"
        );
        drop(quit);
        let error = until_quit_or_replaced(&quitting, poll, &current, || true).err();
        assert_eq!(
            error.map(|e| e.to_string()),
            Some("the tray menu stopped without a quit".to_owned())
        );
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_running_process_sees_its_executable_replaced() -> Result<()> {
        let dir = scratch("upgrade-proc")?;
        std::fs::create_dir_all(&dir)?;
        let exe = dir.join("sleeper");
        std::fs::copy("/usr/bin/sleep", &exe)?;
        let mut child = Command::new(&exe).arg("30").stdin(Stdio::null()).spawn()?;
        let link = PathBuf::from(format!("/proc/{}/exe", child.id()));
        let before = read_exe(&link);
        let next = dir.join("sleeper.new");
        std::fs::copy("/usr/bin/sleep", &next)?;
        std::fs::rename(&next, &exe)?;
        let after = read_exe(&link);
        child.kill()?;
        child.wait()?;
        assert_eq!(before?, Exe::Current);
        let stamp = Stamp::of(&std::fs::metadata(&exe)?);
        assert_eq!(after?, Exe::Replaced(exe, stamp));
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
