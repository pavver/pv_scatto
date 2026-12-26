//! Calls to the XDG desktop portal: waiting for the answer of a portal request, and the file
//! chooser that asks the user for an image to open or a place to save one.

use std::collections::HashMap;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};

use anyhow::{Context, Result, anyhow, bail};
use futures_core::Stream;
use zbus::{Connection, Message, OwnedVariant, Proxy, Variant};

pub const PORTAL: &str = "org.freedesktop.portal.Desktop";
pub const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const REQUEST: &str = "org.freedesktop.portal.Request";
const FILE_CHOOSER: &str = "org.freedesktop.portal.FileChooser";
/// The answer code of a request the user cancelled.
const CANCELLED: u32 = 1;

/// The object path of the request a portal call with `token` makes for the connection `sender`.
fn request_path(sender: &str, token: &str) -> String {
    let sender = sender.trim_start_matches(':').replace('.', "_");
    format!("{PORTAL_PATH}/request/{sender}/{token}")
}

/// The results of a portal request, or why it failed.
fn response(
    code: u32,
    results: HashMap<String, OwnedVariant>,
) -> Result<HashMap<String, OwnedVariant>> {
    match code {
        0 => Ok(results),
        CANCELLED => bail!("the user cancelled the request"),
        _ => bail!("the portal request failed"),
    }
}

/// The results of a portal request that answered `code`; none when the user cancelled it.
pub fn finished(
    code: u32,
    results: HashMap<String, OwnedVariant>,
) -> Result<Option<HashMap<String, OwnedVariant>>> {
    if code == CANCELLED {
        return Ok(None);
    }
    response(code, results).map(Some)
}

/// A `handle_token` for a portal request about `what` that no other request of this process
/// uses.
pub fn token(what: &str) -> String {
    static CALLS: AtomicU32 = AtomicU32::new(0);
    format!(
        "pv_scatto_{what}_{}_{}",
        std::process::id(),
        CALLS.fetch_add(1, Ordering::Relaxed)
    )
}

/// Waits for the answer code and results of the portal request `call` makes with `token` in its
/// options; `call` is not sent before the answer is listened for.
pub async fn answer(
    connection: &Connection,
    token: &str,
    call: impl Future<Output = zbus::Result<Message>>,
) -> Result<(u32, HashMap<String, OwnedVariant>)> {
    let sender = connection
        .unique_name()
        .ok_or_else(|| anyhow!("the D-Bus connection has no name"))?;
    let path = request_path(sender.as_str(), token);
    // Listen before calling, so the response cannot come first.
    let request = Proxy::new(connection, PORTAL, path.as_str(), REQUEST).await?;
    let mut responses = request.receive_signal("Response").await?;
    call.await?;
    let message = next(&mut responses)
        .await
        .ok_or_else(|| anyhow!("the portal closed the request without a response"))?;
    message
        .body()
        .deserialize()
        .context("unexpected portal response")
}

/// Waits for the results of the portal request `call` makes with `token`; a cancel is an error.
pub async fn request(
    connection: &Connection,
    token: &str,
    call: impl Future<Output = zbus::Result<Message>>,
) -> Result<HashMap<String, OwnedVariant>> {
    let (code, results) = answer(connection, token, call).await?;
    response(code, results)
}

/// The next message of a signal stream.
pub async fn next<S: Stream<Item = Message> + Unpin>(stream: &mut S) -> Option<Message> {
    std::future::poll_fn(|cx| Pin::new(&mut *stream).poll_next(cx)).await
}

/// What the file chooser asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choose<'a> {
    /// An existing image to open.
    Open,
    /// Where to save an image, proposing this file name.
    Save(&'a str),
}

/// Asks the user through the portal's file chooser, titled `title`, for an image file of a
/// format pv_scatto opens; none when the user cancels.
pub fn choose_image(choose: Choose<'_>, title: &str) -> Result<Option<PathBuf>> {
    choose_file(choose, title, "Images", &crate::output::format::globs())
}

/// Asks the user through the portal's file chooser, titled `title`, for a file matching one of
/// `globs`, a filter named `kind`; none when the user cancels.
pub fn choose_file(
    choose: Choose<'_>,
    title: &str,
    kind: &str,
    globs: &[String],
) -> Result<Option<PathBuf>> {
    let token = token("file");
    zbus::block_on(async {
        let connection = Connection::session()
            .await
            .context("cannot connect to the D-Bus session bus")?;
        let patterns: Vec<(u32, &str)> = globs.iter().map(|glob| (0, glob.as_str())).collect();
        let filters = vec![(kind, patterns)];
        let mut options = HashMap::from([
            ("handle_token", Variant::from(token.as_str())),
            ("modal", Variant::from(true)),
            ("filters", Variant::from(filters)),
        ]);
        let method = match choose {
            Choose::Open => "OpenFile",
            Choose::Save(name) => {
                options.insert("current_name", Variant::from(name));
                "SaveFile"
            }
        };
        let body = ("", title, options);
        let call =
            connection.call_method(Some(PORTAL), PORTAL_PATH, Some(FILE_CHOOSER), method, &body);
        let (code, results) = answer(&connection, &token, call)
            .await
            .context("the file chooser failed")?;
        finished(code, results)?.map(chosen).transpose()
    })
}

/// The file the chooser's results name.
fn chosen(results: HashMap<String, OwnedVariant>) -> Result<PathBuf> {
    let uris = results
        .get("uris")
        .ok_or_else(|| anyhow!("the file chooser named no file"))?;
    let uris = Vec::<String>::try_from(uris.try_clone()?)
        .context("the file chooser sent no list of files")?;
    path_of_uri(
        uris.first()
            .ok_or_else(|| anyhow!("the file chooser named no file"))?,
    )
}

/// The local path a `file://` URI names, with its `%XX` escapes decoded.
fn path_of_uri(uri: &str) -> Result<PathBuf> {
    let rest = uri
        .strip_prefix("file://")
        .ok_or_else(|| anyhow!("{uri} is not a local file"))?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path.starts_with('/') {
        bail!("{uri} is not a local file");
    }
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        if byte == b'%' {
            let hex = after
                .get(..2)
                .and_then(|hex| std::str::from_utf8(hex).ok())
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                .ok_or_else(|| anyhow!("{uri} has a broken escape"))?;
            bytes.push(hex);
            rest = &after[2..];
        } else {
            bytes.push(byte);
            rest = after;
        }
    }
    Ok(PathBuf::from(OsString::from_vec(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_token_is_new_and_names_its_request() {
        let first = token("print");
        let second = token("print");
        let prefix = format!("pv_scatto_print_{}_", std::process::id());
        assert!(
            first.starts_with(&prefix) && second.starts_with(&prefix),
            "{first}"
        );
        assert_ne!(first, second);
    }

    #[test]
    fn a_request_path_is_built_from_the_sender_and_token() {
        assert_eq!(
            request_path(":1.42", "pv_scatto_bind"),
            "/org/freedesktop/portal/desktop/request/1_42/pv_scatto_bind"
        );
    }

    #[test]
    fn a_cancel_is_no_failure_and_another_code_is() -> Result<()> {
        assert_eq!(finished(CANCELLED, HashMap::new())?, None);
        assert_eq!(finished(0, HashMap::new())?, Some(HashMap::new()));
        assert!(finished(2, HashMap::new()).is_err());
        Ok(())
    }

    #[test]
    fn only_a_zero_response_succeeds() -> Result<()> {
        assert!(response(0, HashMap::new())?.is_empty());
        let error = |code| response(code, HashMap::new()).err().map(|e| e.to_string());
        assert_eq!(error(1), Some("the user cancelled the request".to_owned()));
        assert_eq!(error(2), Some("the portal request failed".to_owned()));
        Ok(())
    }

    #[test]
    fn a_file_uri_becomes_its_path() -> Result<()> {
        assert_eq!(
            path_of_uri("file:///home/me/My%20shot%E2%9C%93.png")?,
            PathBuf::from("/home/me/My shot\u{2713}.png")
        );
        assert_eq!(
            path_of_uri("file://localhost/tmp/a.png")?,
            PathBuf::from("/tmp/a.png")
        );
        for bad in [
            "http://x/a.png",
            "file://host/a.png",
            "file:///a%2",
            "file:///a%zz",
        ] {
            assert!(path_of_uri(bad).is_err(), "{bad}");
        }
        Ok(())
    }

    #[test]
    fn the_chosen_file_is_the_first_uri() -> Result<()> {
        let uris = OwnedVariant::try_from(Variant::from(vec!["file:///tmp/x.png", "file:///y"]))?;
        let results = HashMap::from([("uris".to_owned(), uris)]);
        assert_eq!(chosen(results)?, PathBuf::from("/tmp/x.png"));
        assert!(chosen(HashMap::new()).is_err());
        let empty = OwnedVariant::try_from(Variant::from(Vec::<String>::new()))?;
        assert!(chosen(HashMap::from([("uris".to_owned(), empty)])).is_err());
        Ok(())
    }
}
