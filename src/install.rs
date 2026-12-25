//! `pv_scatto install`: the desktop entry under the user's applications, which the portal needs
//! to know pv_scatto by its app id (for global shortcuts) when no package installed one, and the
//! same entry in XDG autostart, so the tray starts with the session, and the app icons in the
//! user's icon theme.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::icon::{ICON, SVGS};
use crate::save::replace;

/// The app id: the name of the desktop entry (as packaged), the Wayland app id, and how the
/// portal and KDE know pv_scatto.
pub const APP_ID: &str = "pv_scatto";

/// The desktop entry that runs the tray from `exe`.
fn entry(exe: &Path) -> Result<String> {
    let Some(exe) = exe.to_str() else {
        bail!("the path {} is not UTF-8", exe.display());
    };
    Ok(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=pv_scatto\n\
         Comment=Screenshot tool in the tray\n\
         Exec={}\n\
         Icon={}\n\
         Terminal=false\n\
         Categories=Utility;Graphics;\n",
        exec_value(exe),
        ICON
    ))
}

/// `arg` as written in an `Exec` value: quoted as an argument, then with `%` doubled so it is no
/// field code and backslashes doubled for the string escaping the file applies first.
fn exec_value(arg: &str) -> String {
    quoted(arg).replace('\\', "\\\\").replace('%', "%%")
}

/// `arg` as a desktop entry `Exec` argument: quoted, with the reserved characters escaped, when
/// it holds any character the specification reserves.
fn quoted(arg: &str) -> String {
    const RESERVED: &str = " \t\n\"'\\><~|&;$*?#()`";
    if !arg.chars().any(|c| RESERVED.contains(c)) {
        return arg.to_owned();
    }
    let mut out = String::from('"');
    for c in arg.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// The folders `install` writes into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    /// Desktop entries of the applications menu.
    pub applications: PathBuf,
    /// Desktop entries started with the session.
    pub autostart: PathBuf,
    /// Scalable app icons of the hicolor theme.
    pub icons: PathBuf,
}

impl Folders {
    /// The folders under the XDG data folder `data` and config folder `config`.
    fn under(data: &Path, config: &Path) -> Self {
        Self {
            applications: data.join("applications"),
            autostart: config.join("autostart"),
            icons: data.join("icons/hicolor/scalable/apps"),
        }
    }
}

/// Writes the desktop entry for `exe` into the applications and autostart folders and the icons
/// into the icon folder, and returns the paths written. Running it again rewrites the same files.
pub fn install(exe: &Path, folders: &Folders) -> Result<Vec<PathBuf>> {
    let entry = entry(exe)?;
    let name = format!("{APP_ID}.desktop");
    let entries = [&folders.applications, &folders.autostart]
        .map(|folder| (folder.join(&name), entry.as_bytes()));
    let icons = SVGS.map(|(icon, svg)| (folders.icons.join(format!("{icon}.svg")), svg.as_bytes()));
    let mut written = Vec::new();
    for (file, content) in entries.into_iter().chain(icons) {
        replace(&file, content)?;
        written.push(file);
    }
    Ok(written)
}

/// The user's folders: `~/.local/share/applications`, `~/.config/autostart` and
/// `~/.local/share/icons/hicolor/scalable/apps`, following the XDG variables.
pub fn user_folders() -> Result<Folders> {
    let data = dirs::data_dir().context("cannot find the XDG data folder")?;
    let config = dirs::config_dir().context("cannot find the XDG config folder")?;
    Ok(Folders::under(&data, &config))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::test_support::scratch;

    #[test]
    fn the_entry_runs_the_given_binary() -> Result<()> {
        let entry = entry(Path::new("/home/me/bin/pv_scatto"))?;
        assert!(entry.contains("\nExec=/home/me/bin/pv_scatto\n"), "{entry}");
        assert!(entry.starts_with("[Desktop Entry]\n"));
        Ok(())
    }

    #[test]
    fn an_exec_value_doubles_backslashes_and_percent_signs() {
        assert_eq!(exec_value("/opt/pv_scatto"), "/opt/pv_scatto");
        assert_eq!(exec_value("/a\\b"), "\"/a\\\\\\\\b\"");
        assert_eq!(exec_value("/a b\""), "\"/a b\\\\\"\"");
        assert_eq!(exec_value("/100%"), "/100%%");
    }

    #[test]
    fn a_path_with_reserved_characters_is_quoted() {
        assert_eq!(quoted("/opt/pv_scatto"), "/opt/pv_scatto");
        assert_eq!(quoted("/my apps/pv"), "\"/my apps/pv\"");
        assert_eq!(quoted("/a$b\"c`d\\e"), "\"/a\\$b\\\"c\\`d\\\\e\"");
        assert_eq!(quoted("/a'b"), "\"/a'b\"");
    }

    #[test]
    fn the_entry_shows_the_pv_scatto_icon() -> Result<()> {
        let entry = entry(Path::new("/usr/bin/pv_scatto"))?;
        assert!(entry.contains("\nIcon=pv_scatto\n"), "{entry}");
        Ok(())
    }

    #[test]
    fn install_writes_the_entries_and_icons_twice_and_again() -> Result<()> {
        let dir = scratch("install")?;
        let exe = Path::new("/opt/pv/pv_scatto");
        let folders = Folders::under(&dir.join("data"), &dir.join("config"));
        install(exe, &folders)?;
        let files = install(exe, &folders)?;
        let icons = dir.join("data/icons/hicolor/scalable/apps");
        assert_eq!(
            files,
            [
                dir.join("data/applications/pv_scatto.desktop"),
                dir.join("config/autostart/pv_scatto.desktop"),
                icons.join("pv_scatto.svg"),
                icons.join("pv_scatto-symbolic.svg"),
            ]
        );
        for file in &files[..2] {
            assert_eq!(fs::read_to_string(file)?, entry(exe)?);
            assert_eq!(
                fs::read_dir(file.parent().context("no folder")?)?.count(),
                1
            );
        }
        assert_eq!(fs::read_to_string(&files[2])?, SVGS[0].1);
        assert_eq!(fs::read_to_string(&files[3])?, SVGS[1].1);
        assert_eq!(fs::read_dir(&icons)?.count(), 2);
        fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
