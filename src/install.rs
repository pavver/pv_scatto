//! `pv_scatto install`: the desktop entry under the user's applications, which the portal needs
//! to know pv_scatto by its app id (for global shortcuts) when no package installed one, and the
//! same entry in XDG autostart, so the tray starts with the session.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::save::replace;

/// The app id: the name of the desktop entry (as packaged), the Wayland app id, and how the
/// portal and KDE know pv_scatto.
pub const APP_ID: &str = "pv_scatto";

/// The icon of the tray, the notifications and the desktop entry, from the icon theme.
pub const ICON: &str = "applets-screenshooter";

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

/// Writes the desktop entry for `exe` into `applications` and `autostart`, and returns both paths.
/// Running it again rewrites the same files.
pub fn install(exe: &Path, applications: &Path, autostart: &Path) -> Result<[PathBuf; 2]> {
    let entry = entry(exe)?;
    let name = format!("{APP_ID}.desktop");
    let files = [applications.join(&name), autostart.join(&name)];
    for file in &files {
        replace(file, entry.as_bytes())?;
    }
    Ok(files)
}

/// `~/.local/share/applications` and `~/.config/autostart`, following the XDG variables.
pub fn user_folders() -> Result<(PathBuf, PathBuf)> {
    let data = dirs::data_dir().context("cannot find the XDG data folder")?;
    let config = dirs::config_dir().context("cannot find the XDG config folder")?;
    Ok((data.join("applications"), config.join("autostart")))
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
    fn install_writes_the_same_entry_twice_and_again() -> Result<()> {
        let dir = scratch("install")?;
        let exe = Path::new("/opt/pv/pv_scatto");
        let (apps, auto) = (dir.join("applications"), dir.join("autostart"));
        install(exe, &apps, &auto)?;
        let files = install(exe, &apps, &auto)?;
        assert_eq!(
            files,
            [
                apps.join("pv_scatto.desktop"),
                auto.join("pv_scatto.desktop"),
            ]
        );
        for file in &files {
            assert_eq!(fs::read_to_string(file)?, entry(exe)?);
            assert_eq!(
                fs::read_dir(file.parent().context("no folder")?)?.count(),
                1
            );
        }
        fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
