//! Handing bytes to a detached pv_scatto child that outlives the caller: the clipboard server and
//! the editor window both start this way.
//!
//! The caller starts pv_scatto again in its own process group, writes the bytes to its stdin and
//! closes it; the child answers one line on stdout, `ready` once it has taken the bytes or
//! `error: <reason>` when it cannot, and goes on alone.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use anyhow::{Context, Result, bail, ensure};

/// The line the child prints once it has taken the bytes.
const READY: &str = "ready";
/// The start of the line the child prints when it cannot take them.
const FAILED: &str = "error: ";

/// Starts `server` (pv_scatto itself) with `args` as a detached child named `role` in messages,
/// gives it `data` on stdin and returns once it answers that it has taken them.
pub fn hand_off(server: &Path, args: &[&str], role: &str, data: &[u8]) -> Result<()> {
    let mut child = Command::new(server)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // Its own process group, so the child outlives whatever started pv_scatto.
        .process_group(0)
        // It may live long; it should keep no folder of the caller busy.
        .current_dir("/")
        .spawn()
        .with_context(|| format!("cannot start the {role} process {}", server.display()))?;
    let answer = exchange(&mut child, data, role).and_then(|line| parse_reply(&line, role));
    if let Err(error) = &answer
        && let Err(wait) = child.wait()
    {
        bail!("{error:#} (and cannot wait for the {role} process: {wait})");
    }
    if answer.is_ok() {
        // Reaped when it ends, so a long-lived caller (the editor copying again and again)
        // gathers no zombies; a short-lived one leaves it to init.
        drop(std::thread::spawn(move || child.wait()));
    }
    answer
}

/// Gives the child the bytes and reads its first line.
fn exchange(child: &mut Child, data: &[u8], role: &str) -> Result<String> {
    let mut stdin = child
        .stdin
        .take()
        .with_context(|| format!("the {role} process has no stdin"))?;
    stdin
        .write_all(data)
        .with_context(|| format!("cannot pass the image to the {role} process"))?;
    drop(stdin);
    let stdout = child
        .stdout
        .take()
        .with_context(|| format!("the {role} process has no stdout"))?;
    let mut line = String::new();
    BufReader::new(stdout)
        .read_line(&mut line)
        .with_context(|| format!("cannot read the answer of the {role} process"))?;
    Ok(line)
}

/// What the child's first line says: taken, or the reason it is not.
fn parse_reply(line: &str, role: &str) -> Result<()> {
    let line = line.trim_end();
    if line == READY {
        return Ok(());
    }
    if let Some(reason) = line.strip_prefix(FAILED) {
        bail!("{reason}");
    }
    if line.is_empty() {
        bail!("the {role} process exited without taking the image");
    }
    bail!("the {role} process answered `{line}`")
}

/// The child side: all of `input`, which must not be empty.
pub fn read_input(mut input: impl Read) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    input
        .read_to_end(&mut data)
        .context("cannot read the image from stdin")?;
    ensure!(!data.is_empty(), "no image on stdin");
    Ok(data)
}

/// The child side: tells the caller on stdout how taking the bytes went.
pub fn reply<T>(result: &Result<T>) -> Result<()> {
    let mut stdout = std::io::stdout();
    writeln!(stdout, "{}", reply_line(result)).context("cannot report to pv_scatto")?;
    stdout.flush().context("cannot report to pv_scatto")
}

/// The line that tells the caller how taking the bytes went.
fn reply_line<T>(result: &Result<T>) -> String {
    match result {
        Ok(_) => READY.to_owned(),
        Err(error) => format!("{FAILED}{error:#}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::test_support::{STUB_INPUT, Stub, stub_server};

    fn send(stub: Stub, data: &[u8]) -> Result<()> {
        hand_off(&stub_server(stub)?, &["any"], "test", data)
    }

    #[test]
    fn hand_off_returns_once_the_child_has_the_bytes() -> Result<()> {
        send(Stub::Exact, STUB_INPUT)
    }

    #[test]
    fn hand_off_passes_the_exact_bytes() {
        let error = send(Stub::Exact, b"other").err();
        assert_eq!(error.map(|e| e.to_string()), Some("wrong input".to_owned()));
    }

    #[test]
    fn hand_off_reports_the_reason_the_child_gives() {
        let error = send(Stub::Fails, STUB_INPUT).err();
        assert_eq!(error.map(|e| e.to_string()), Some("boom".to_owned()));
    }

    #[test]
    fn hand_off_reports_a_child_that_says_nothing() {
        let error = send(Stub::Silent, STUB_INPUT).err();
        assert_eq!(
            error.map(|e| e.to_string()),
            Some("the test process exited without taking the image".to_owned())
        );
    }

    #[test]
    fn hand_off_reports_a_child_that_cannot_start() {
        let missing = Path::new("/nonexistent/pv_scatto");
        let error = hand_off(missing, &[], "editor", STUB_INPUT).err();
        assert_eq!(
            error.map(|e| e.to_string()),
            Some("cannot start the editor process /nonexistent/pv_scatto".to_owned())
        );
    }

    #[test]
    fn read_input_needs_some_bytes() -> Result<()> {
        assert_eq!(read_input(&b"abc"[..])?, b"abc");
        let error = read_input(&b""[..]).err();
        assert_eq!(
            error.map(|e| e.to_string()),
            Some("no image on stdin".to_owned())
        );
        Ok(())
    }

    #[test]
    fn the_reply_line_is_what_parse_reply_reads() {
        assert_eq!(reply_line(&Ok(())), "ready");
        let failed: Result<()> = Err(anyhow::anyhow!("no seat"));
        assert_eq!(reply_line(&failed), "error: no seat");
        assert!(parse_reply(&reply_line(&Ok(())), "test").is_ok());
        let reason = parse_reply(&reply_line(&failed), "test").err();
        assert_eq!(reason.map(|e| e.to_string()), Some("no seat".to_owned()));
    }

    #[test]
    fn ready_means_taken_and_anything_else_is_an_error() {
        assert!(parse_reply("ready\n", "test").is_ok());
        let error = parse_reply("error: no data-control protocol\n", "test").err();
        assert_eq!(
            error.map(|e| e.to_string()),
            Some("no data-control protocol".to_owned())
        );
        let garbage = parse_reply("garbage\n", "test").err();
        assert_eq!(
            garbage.map(|e| e.to_string()),
            Some("the test process answered `garbage`".to_owned())
        );
    }
}
