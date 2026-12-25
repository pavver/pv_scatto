//! The `pv_scatto` command.

use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

use pv_scatto::export::Export;
use pv_scatto::overlay::{self, Outcome};
use pv_scatto::{clipboard, kwin, save};

#[derive(Parser)]
#[command(version, about = "Screenshot tool for KDE Plasma on Wayland")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Freeze the active monitor and select a rectangle; the capture is saved to
    /// ~/Pictures/pv_scatto and copied to the clipboard.
    Region,
    /// Internal: serve a PNG read from stdin on the clipboard until another client takes it.
    #[command(name = clipboard::SERVE_COMMAND, hide = true)]
    ServeClipboard,
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pv_scatto: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> Result<()> {
    match command {
        Command::Region => region(),
        Command::ServeClipboard => clipboard::serve_from_stdin(),
    }
}

/// Captures the active monitor before any window of ours exists, then lets the user select.
fn region() -> Result<()> {
    let server = std::env::current_exe().context("cannot find the pv_scatto executable")?;
    let export = Export::new(save::screenshot_dir()?, server);
    let screen = kwin::capture_active_screen()?;
    report(overlay::run(screen, export)?);
    Ok(())
}

/// Prints the saved path on stdout for scripts; a cancelled capture prints nothing.
fn report(outcome: Outcome) {
    if let Outcome::Saved(path) = outcome {
        println!("{}", path.display());
    }
}
