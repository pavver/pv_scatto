//! Moving a file to the user's trash as the freedesktop.org Trash specification says, so the file
//! manager lists it and can put it back: the file goes into `files/` of the trash folder and a
//! `.trashinfo` file of the same name in `info/` records where it came from and when.
//!
//! Only the home trash, `$XDG_DATA_HOME/Trash`; a file on another file system cannot be renamed
//! into it, and that is an error rather than a copy.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use chrono::NaiveDateTime;

/// How many names a file tries in the trash before giving up.
const NAME_TRIES: u32 = 1000;

/// The user's home trash folder.
pub fn home_trash() -> Result<PathBuf> {
    let data = dirs::data_dir().ok_or_else(|| anyhow!("cannot find the user data folder"))?;
    Ok(data.join("Trash"))
}

/// `path` as a trash info file writes it: percent-encoded except for unreserved bytes and `/`.
fn encoded(path: &Path) -> String {
    path.as_os_str()
        .as_bytes()
        .iter()
        .map(|&byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// The contents of the info file of `path` deleted at `when` (local time).
fn info(path: &Path, when: NaiveDateTime) -> String {
    format!(
        "[Trash Info]\nPath={}\nDeletionDate={}\n",
        encoded(path),
        when.format("%Y-%m-%dT%H:%M:%S")
    )
}

/// The name a file called `name` takes in the trash on try `attempt`: its own first, then with
/// a number before the extension.
fn trash_name(name: &str, attempt: u32) -> String {
    if attempt == 0 {
        return name.to_owned();
    }
    match name.split_once('.') {
        Some((stem, extension)) => format!("{stem}.{attempt}.{extension}"),
        None => format!("{name}.{attempt}"),
    }
}

/// The info file `info_file`, made for writing, which claims its name in the trash; none when
/// it is there already.
fn claim(info_file: &Path) -> Result<Option<File>> {
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(info_file)
    {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(None),
        Err(error) => Err(error).with_context(|| format!("cannot write {}", info_file.display())),
    }
}

/// Writes the claimed `info` file of `path` deleted at `when` and moves `path` to `target`; on
/// failure removes the info file again.
fn move_in(path: &Path, target: &Path, info: (File, &Path), when: NaiveDateTime) -> Result<()> {
    let (mut file, info_file) = info;
    let moved = file
        .write_all(self::info(path, when).as_bytes())
        .with_context(|| format!("cannot write {}", info_file.display()))
        .and_then(|()| {
            std::fs::rename(path, target)
                .with_context(|| format!("cannot move {} to the trash", path.display()))
        });
    let Err(error) = moved else {
        return Ok(());
    };
    match std::fs::remove_file(info_file) {
        Ok(()) => Err(error),
        Err(cleanup) => Err(error.context(format!(
            "and cannot remove {}: {cleanup}",
            info_file.display()
        ))),
    }
}

/// Moves the file `path` (absolute) into the trash folder `trash`, noting it was deleted at
/// `when`; returns where it went.
pub fn trash(path: &Path, trash: &Path, when: NaiveDateTime) -> Result<PathBuf> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| anyhow!("{} has no file name", path.display()))?;
    let (files, infos) = (trash.join("files"), trash.join("info"));
    for folder in [&files, &infos] {
        std::fs::create_dir_all(folder)
            .with_context(|| format!("cannot create {}", folder.display()))?;
    }
    for attempt in 0..NAME_TRIES {
        let taken = trash_name(name, attempt);
        let target = files.join(&taken);
        let info_file = infos.join(format!("{taken}.trashinfo"));
        if target.exists() {
            continue;
        }
        if let Some(claim) = claim(&info_file)? {
            return move_in(path, &target, (claim, &info_file), when).map(|()| target);
        }
    }
    bail!("the trash has no free name for {name}")
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::test_support::scratch;
    use chrono::NaiveDate;

    #[test]
    fn a_claim_that_cannot_be_written_is_an_error_not_a_taken_name() -> Result<()> {
        let dir = scratch("trash-claim")?;
        let info = dir.join("missing").join("a.png.trashinfo");
        let error = claim(&info).err().map(|e| e.to_string());
        assert_eq!(error, Some(format!("cannot write {}", info.display())));
        Ok(())
    }

    fn when() -> Result<NaiveDateTime> {
        NaiveDate::from_ymd_opt(2026, 12, 26)
            .and_then(|day| day.and_hms_opt(9, 5, 3))
            .ok_or_else(|| anyhow!("no such time"))
    }

    #[test]
    fn the_info_file_names_the_encoded_path_and_the_time() -> Result<()> {
        assert_eq!(
            info(Path::new("/home/u/Pictures/my shot#1.png"), when()?),
            "[Trash Info]\nPath=/home/u/Pictures/my%20shot%231.png\n\
             DeletionDate=2026-12-26T09:05:03\n"
        );
        Ok(())
    }

    #[test]
    fn a_name_already_in_the_trash_gets_a_number_before_its_extension() {
        assert_eq!(trash_name("a.png", 0), "a.png");
        assert_eq!(trash_name("a.png", 2), "a.2.png");
        assert_eq!(trash_name("a.pvs.png", 1), "a.1.pvs.png");
        assert_eq!(trash_name("notes", 3), "notes.3");
    }

    #[test]
    fn a_file_moves_into_the_trash_with_its_info_and_a_second_gets_another_name() -> Result<()> {
        let dir = scratch("trash-move")?;
        let (pictures, bin) = (dir.join("pictures"), dir.join("Trash"));
        std::fs::create_dir_all(&pictures)?;
        let shot = pictures.join("shot.png");
        std::fs::write(&shot, b"first")?;
        let first = trash(&shot, &bin, when()?)?;
        assert_eq!(first, bin.join("files/shot.png"));
        assert!(!shot.exists());
        assert_eq!(std::fs::read(&first)?, b"first");
        let recorded = std::fs::read_to_string(bin.join("info/shot.png.trashinfo"))?;
        assert_eq!(recorded, info(&shot, when()?));
        std::fs::write(&shot, b"second")?;
        assert_eq!(trash(&shot, &bin, when()?)?, bin.join("files/shot.1.png"));
        assert!(bin.join("info/shot.1.png.trashinfo").exists());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_name_taken_in_files_or_info_alone_is_passed_over() -> Result<()> {
        let dir = scratch("trash-taken")?;
        let bin = dir.join("Trash");
        std::fs::create_dir_all(bin.join("files"))?;
        std::fs::create_dir_all(bin.join("info"))?;
        std::fs::write(bin.join("files/b.png"), b"old")?;
        std::fs::write(bin.join("info/b.1.png.trashinfo"), b"old")?;
        let shot = dir.join("b.png");
        std::fs::write(&shot, b"new")?;
        assert_eq!(trash(&shot, &bin, when()?)?, bin.join("files/b.2.png"));
        assert!(!bin.join("info/b.png.trashinfo").exists());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_file_that_cannot_move_leaves_no_info_behind() -> Result<()> {
        let dir = scratch("trash-missing")?;
        let bin = dir.join("Trash");
        let error = trash(&dir.join("gone.png"), &bin, when()?).err();
        assert!(error.is_some_and(|e| e.to_string().starts_with("cannot move")));
        assert_eq!(std::fs::read_dir(bin.join("info"))?.count(), 0);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
