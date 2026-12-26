//! Printing through the XDG Print portal: the desktop shows its own print dialog (KDE's on
//! Plasma), then the portal sends the PDF of the image to the printer the user picked. No
//! printing library and no `lp` command line: the portal knows the printers and their options.

use std::collections::HashMap;
use std::io::{Seek, Write};

use anyhow::{Context, Result, anyhow};
use zbus::{Connection, Fd, OwnedVariant, Variant};

use crate::portal::{PORTAL, PORTAL_PATH, answer, finished, token};

const PRINT: &str = "org.freedesktop.portal.Print";

/// How a print ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Printed {
    /// The portal took the document for the printer.
    Sent,
    /// The user closed the print dialog.
    Cancelled,
}

/// The print token in the results of `PreparePrint`.
fn print_token(results: &HashMap<String, OwnedVariant>) -> Result<u32> {
    let token = results
        .get("token")
        .ok_or_else(|| anyhow!("the print dialog gave no print token"))?;
    u32::try_from(token.try_clone()?).context("the print dialog gave a print token of another type")
}

/// The options of a portal request with `handle_token` and a modal dialog.
fn options(handle_token: &str) -> HashMap<&'static str, Variant<'_>> {
    HashMap::from([
        ("handle_token", Variant::from(handle_token)),
        ("modal", Variant::from(true)),
    ])
}

/// A file holding `pdf`, read from its start, with no name left on disk.
fn unnamed_file(pdf: &[u8]) -> Result<std::fs::File> {
    let path = std::env::temp_dir().join(token("print"));
    let mut file = std::fs::File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .with_context(|| format!("cannot create {}", path.display()))?;
    std::fs::remove_file(&path).with_context(|| format!("cannot remove {}", path.display()))?;
    file.write_all(pdf)
        .context("cannot write the document to print")?;
    file.rewind()
        .context("cannot rewind the document to print")?;
    Ok(file)
}

/// Shows the print dialog titled `title`; the print token of the user's choices, none when
/// the user cancelled.
async fn prepare(connection: &Connection, title: &str) -> Result<Option<u32>> {
    let handle = token("print");
    let settings: HashMap<&str, Variant<'_>> = HashMap::new();
    let page_setup: HashMap<&str, Variant<'_>> = HashMap::new();
    let body = ("", title, settings, page_setup, options(&handle));
    let call = connection.call_method(
        Some(PORTAL),
        PORTAL_PATH,
        Some(PRINT),
        "PreparePrint",
        &body,
    );
    let (code, results) = answer(connection, &handle, call)
        .await
        .context("the print dialog failed")?;
    finished(code, results)?
        .map(|results| print_token(&results))
        .transpose()
}

/// Shows the print dialog titled `title` and prints the PDF `pdf` as the user chooses there.
pub fn print(pdf: &[u8], title: &str) -> Result<Printed> {
    zbus::block_on(async {
        let connection = Connection::session()
            .await
            .context("cannot connect to the D-Bus session bus")?;
        let Some(chosen) = prepare(&connection, title).await? else {
            return Ok(Printed::Cancelled);
        };
        let file = unnamed_file(pdf)?;
        let handle = token("print");
        let mut options = options(&handle);
        options.insert("token", Variant::from(chosen));
        let body = ("", title, Fd::from(&file), options);
        let call = connection.call_method(Some(PORTAL), PORTAL_PATH, Some(PRINT), "Print", &body);
        let (code, results) = answer(&connection, &handle, call)
            .await
            .context("printing failed")?;
        Ok(match finished(code, results)? {
            Some(_) => Printed::Sent,
            None => Printed::Cancelled,
        })
    })
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    #[test]
    fn the_print_token_is_read_from_the_dialog_results() -> Result<()> {
        let results = HashMap::from([("token".to_owned(), OwnedVariant::from(7u32))]);
        assert_eq!(print_token(&results)?, 7);
        let error = print_token(&HashMap::new()).err().map(|e| e.to_string());
        assert_eq!(
            error.as_deref(),
            Some("the print dialog gave no print token")
        );
        let wrong = HashMap::from([("token".to_owned(), OwnedVariant::from(true))]);
        assert!(print_token(&wrong).is_err());
        Ok(())
    }

    #[test]
    fn the_document_goes_in_a_file_with_no_name() -> Result<()> {
        let mut file = unnamed_file(b"%PDF-1.4 test")?;
        let mut read = Vec::new();
        file.read_to_end(&mut read)?;
        assert_eq!(read, b"%PDF-1.4 test");
        let left = std::fs::read_dir(std::env::temp_dir())?
            .filter_map(|entry| entry.ok())
            .filter(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                name.starts_with(&format!("pv_scatto_print_{}_", std::process::id()))
            })
            .count();
        assert_eq!(left, 0, "no file name is left behind");
        let modal = options("t");
        assert_eq!(modal.get("modal"), Some(&Variant::from(true)));
        assert_eq!(modal.get("handle_token"), Some(&Variant::from("t")));
        Ok(())
    }
}
