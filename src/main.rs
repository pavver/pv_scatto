//! The `pv_scatto` command.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, anyhow};
use clap::{Args, Parser, Subcommand};

use pv_scatto::export::Export;
use pv_scatto::geometry::Size;
use pv_scatto::mode::{Mode, Whole};
use pv_scatto::overlay::Outcome;
use pv_scatto::{capture, clipboard, install, save, state, tray};

#[derive(Parser)]
#[command(
    version,
    about = "Screenshot tool for KDE Plasma on Wayland",
    after_help = "Without a command, pv_scatto runs in the tray.\n\
                  Captures are saved to ~/Pictures/pv_scatto and copied to the clipboard; \
                  the saved path is printed."
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

/// The wait before a capture.
#[derive(Args, Clone, Copy, Debug, PartialEq, Eq)]
struct Delay {
    /// Wait this many seconds first, counting down in a notification.
    #[arg(long, value_name = "SECONDS", default_value_t = 0)]
    delay: u32,
}

#[derive(Subcommand, Debug, PartialEq, Eq)]
enum Command {
    /// Run in the tray, with a capture menu and global shortcuts (the default).
    Tray,
    #[command(flatten)]
    Capture(Capture),
    /// Install the desktop entry (needed for global shortcuts) and start the tray with the
    /// session.
    Install,
    /// Internal: serve a PNG read from stdin on the clipboard until another client takes it.
    #[command(name = clipboard::SERVE_COMMAND, hide = true)]
    ServeClipboard,
}

#[derive(Subcommand, Debug, PartialEq, Eq)]
enum Capture {
    /// Freeze the active monitor and select a rectangle.
    Region(Delay),
    /// Capture the active monitor.
    Full(Delay),
    /// Capture the active window.
    Window(Delay),
    /// Click a window to capture it.
    Pick(Delay),
    /// Freeze the active monitor and position a frame of WIDTH x HEIGHT pixels.
    Fixed {
        #[arg(value_parser = clap::value_parser!(u32).range(1..))]
        width: u32,
        #[arg(value_parser = clap::value_parser!(u32).range(1..))]
        height: u32,
        #[command(flatten)]
        delay: Delay,
    },
    /// Capture the last area again, or repeat the last whole-window or monitor capture.
    Repeat(Delay),
}

impl Capture {
    /// The mode and delay this command asks for.
    fn mode(&self) -> Result<(Mode, u32)> {
        Ok(match *self {
            Self::Region(Delay { delay }) => (Mode::Region, delay),
            Self::Full(Delay { delay }) => (Mode::Whole(Whole::Screen), delay),
            Self::Window(Delay { delay }) => (Mode::Whole(Whole::Window), delay),
            Self::Pick(Delay { delay }) => (Mode::Whole(Whole::Pick), delay),
            Self::Fixed {
                width,
                height,
                delay: Delay { delay },
            } => {
                let size = Size::new(width, height)
                    .ok_or_else(|| anyhow!("a fixed size needs at least one pixel each way"))?;
                (Mode::Fixed(size), delay)
            }
            Self::Repeat(Delay { delay }) => (Mode::Repeat, delay),
        })
    }
}

fn main() -> ExitCode {
    match run(Cli::parse().command.unwrap_or(Command::Tray)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pv_scatto: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> Result<()> {
    match command {
        Command::Tray => tray::run(exe()?, save::screenshot_dir()?),
        Command::Capture(capture) => {
            let (mode, delay) = capture.mode()?;
            take(mode, delay)
        }
        Command::Install => install_entries(),
        Command::ServeClipboard => clipboard::serve_from_stdin(),
    }
}

fn exe() -> Result<PathBuf> {
    std::env::current_exe().context("cannot find the pv_scatto executable")
}

/// Runs one capture; prints the saved path for scripts, and nothing when cancelled.
fn take(mode: Mode, delay: u32) -> Result<()> {
    let export = Export::new(save::screenshot_dir()?, exe()?);
    let outcome = capture::run(mode, delay, export, &state::state_file()?)?;
    if let Outcome::Saved { path, .. } = outcome {
        println!("{}", path.display());
    }
    Ok(())
}

fn install_entries() -> Result<()> {
    let (applications, autostart) = install::user_folders()?;
    for file in install::install(&exe()?, &applications, &autostart)? {
        println!("{}", file.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Option<Command>> {
        let argv = std::iter::once("pv_scatto").chain(args.iter().copied());
        Ok(Cli::try_parse_from(argv)?.command)
    }

    #[test]
    fn every_mode_parses_back_from_its_own_arguments() -> Result<()> {
        let modes = [
            Mode::Region,
            Mode::Fixed(Size::new(640, 480).context("size")?),
            Mode::Whole(Whole::Screen),
            Mode::Whole(Whole::Window),
            Mode::Whole(Whole::Pick),
            Mode::Repeat,
        ];
        for mode in modes {
            let mut args = mode.args();
            args.extend(["--delay".to_owned(), "3".to_owned()]);
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let Some(Command::Capture(capture)) = parse(&args)? else {
                return Err(anyhow!("{args:?} is no capture"));
            };
            assert_eq!(capture.mode()?, (mode, 3), "{args:?}");
        }
        Ok(())
    }

    #[test]
    fn no_command_runs_the_tray_and_a_capture_waits_only_when_asked() -> Result<()> {
        assert_eq!(parse(&[])?, None);
        assert_eq!(parse(&["tray"])?, Some(Command::Tray));
        assert_eq!(
            parse(&["region"])?,
            Some(Command::Capture(Capture::Region(Delay { delay: 0 })))
        );
        Ok(())
    }

    #[test]
    fn a_fixed_size_of_zero_is_refused() {
        assert!(parse(&["fixed", "0", "10"]).is_err());
        assert!(parse(&["fixed", "10", "0"]).is_err());
    }
}
