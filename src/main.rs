//! The `pv_scatto` command.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, anyhow};
use clap::{Args, Parser, Subcommand};

use pv_scatto::editor::document::Document;
use pv_scatto::editor_window::{self, session::Opened, session::Outputs};
use pv_scatto::export::{Delivered, Export};
use pv_scatto::geometry::Size;
use pv_scatto::launcher::show_failure;
use pv_scatto::mode::{Mode, Record, Scroll, Tool, Whole};
use pv_scatto::overlay::Outcome;
use pv_scatto::{
    capture, clipboard, handoff, install, output, record, save, settings, tools, tray,
};

#[derive(Parser)]
#[command(
    version,
    about = "Screenshot tool for KDE Plasma on Wayland",
    after_help = "Without a command, pv_scatto runs in the tray.\n\
                  A capture opens in the editor, or with `after_capture = save` in \
                  ~/.config/pv_scatto/settings.conf is saved to ~/Pictures/pv_scatto and \
                  copied to the clipboard; the saved path is printed."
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
    #[command(flatten)]
    Tool(Tool),
    #[command(flatten)]
    Record(Recording),
    /// Open an image (PNG, JPEG, WebP, BMP, GIF, TIFF) or a pv_scatto project (.pvs.png) in the
    /// editor; `-` reads a PNG from
    /// stdin, as a capture hands it over.
    Edit {
        #[arg(value_name = "FILE")]
        file: PathBuf,
    },
    /// Pin an image to the screen in a small window of its own; `-` reads a PNG from stdin,
    /// as the editor hands it over.
    Pin {
        #[arg(value_name = "FILE")]
        file: PathBuf,
    },
    /// List recent captures in the screenshot folder: open, copy or move them to the trash.
    History,
    /// Install the desktop entry (needed for global shortcuts) and start the tray with the
    /// session.
    Install,
    /// Internal: serve a PNG (or with --text, text) read from stdin on the clipboard until
    /// another client takes it.
    #[command(name = clipboard::SERVE_COMMAND, hide = true)]
    ServeClipboard {
        #[arg(long)]
        text: bool,
    },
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
    /// Click a window, scroll it to the top, then capture it scrolling down to the end. Press
    /// the hotkey again (or Enter in a terminal) to stop early and keep what is captured.
    ScrollPage(Delay),
    /// Click a window and capture it scrolling down from where it is to the end.
    ScrollHere(Delay),
    /// Capture the last area again, or repeat the last whole-window or monitor capture.
    Repeat(Delay),
}

/// A screen recording: it runs until a line on stdin stops it (Enter in a terminal, or the
/// recording hotkey again from the tray); a line `pause` pauses or resumes it.
#[derive(Subcommand, Debug, PartialEq, Eq)]
enum Recording {
    /// Freeze the active monitor, select a rectangle and record it.
    #[command(name = "record-region")]
    Region(Delay),
    /// Click a window and record it.
    #[command(name = "record-window")]
    Window(Delay),
    /// Record the active monitor.
    #[command(name = "record-screen")]
    Screen(Delay),
}

impl Recording {
    /// The source and delay this command asks for.
    fn source(&self) -> (Record, u32) {
        match *self {
            Self::Region(Delay { delay }) => (Record::Region, delay),
            Self::Window(Delay { delay }) => (Record::Window, delay),
            Self::Screen(Delay { delay }) => (Record::Screen, delay),
        }
    }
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
            Self::ScrollPage(Delay { delay }) => (Mode::Scroll(Scroll::Page), delay),
            Self::ScrollHere(Delay { delay }) => (Mode::Scroll(Scroll::Here), delay),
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
        Command::Tray => tray::run(exe()?, save::screenshot_dir()?, settings::settings_file()?),
        Command::Capture(capture) => {
            let (mode, delay) = capture.mode()?;
            take(mode, delay)
        }
        Command::Edit { file } => edit(&file),
        Command::Pin { file } => pin(&file),
        Command::History => tools::history::run(save::screenshot_dir()?, exe()?),
        Command::Install => install_entries(),
        Command::Tool(tool) => tools::run(tool, &exe()?, &settings::settings_file()?),
        Command::Record(recording) => {
            let (source, delay) = recording.source();
            record::run(source, delay, &settings::settings_file()?)
        }
        Command::ServeClipboard { text } => clipboard::serve_from_stdin(match text {
            true => clipboard::Kind::Text,
            false => clipboard::Kind::Png,
        }),
    }
}

fn exe() -> Result<PathBuf> {
    std::env::current_exe().context("cannot find the pv_scatto executable")
}

/// Runs one capture; prints the saved path for scripts, and nothing when cancelled.
fn take(mode: Mode, delay: u32) -> Result<()> {
    let export = Export::new(save::screenshot_dir()?, exe()?);
    let outcome = capture::run(mode, delay, export, &capture::Files::user()?)?;
    if let Outcome::Taken {
        delivered: Delivered::Saved(path),
        ..
    } = outcome
    {
        println!("{}", path.display());
    }
    Ok(())
}

/// Opens the editor on `file`, or on the capture on stdin when it is `-`.
fn edit(file: &Path) -> Result<()> {
    // The editor runs detached from the tray or the capture that started it, where nobody reads
    // its errors, so it shows them in a notification; only what fails before it answers a capture
    // goes back in the reply, and the capture shows it.
    let say = |error: anyhow::Error| {
        show_failure("Cannot open the editor", &format!("{error:#}"));
        error
    };
    if file != Path::new("-") {
        let opened = Opened::path(file).and_then(|opened| Ok((opened, outputs()?)));
        let (opened, outputs) = opened.map_err(say)?;
        return editor_window::run(opened, outputs).map_err(say);
    }
    let taken = handoff::read_input(std::io::stdin())
        .and_then(|png| save::decode_png(&png))
        .and_then(|capture| Ok((Opened::capture(Document::new(capture)), outputs()?)));
    handoff::reply(&taken)?;
    let (opened, outputs) = taken?;
    editor_window::run(opened, outputs).map_err(say)
}

/// Pins `file`, or the PNG on stdin when it is `-`; like the editor, it says what fails in a
/// notification, and what fails before it shows also in its reply.
fn pin(file: &Path) -> Result<()> {
    let say = |error: anyhow::Error| {
        show_failure("Cannot pin the image", &format!("{error:#}"));
        error
    };
    let image = if file == Path::new("-") {
        let taken = handoff::read_input(std::io::stdin()).and_then(|png| save::decode_png(&png));
        handoff::reply(&taken)?;
        taken?
    } else {
        output::format::read(file).map_err(say)?
    };
    tools::pin::run(image, outputs().map_err(say)?).map_err(say)
}

/// Where a window saves and copies: the screenshot folder and this executable.
fn outputs() -> Result<Outputs> {
    Ok(Outputs {
        folder: save::screenshot_dir()?,
        server: exe()?,
        encoding: settings::load(&settings::settings_file()?)?.encoding,
    })
}

fn install_entries() -> Result<()> {
    for file in install::install(&exe()?, &install::user_folders()?)? {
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
            Mode::Scroll(Scroll::Page),
            Mode::Scroll(Scroll::Here),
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
            parse(&["edit", "shot.png"])?,
            Some(Command::Edit {
                file: PathBuf::from("shot.png")
            })
        );
        assert!(parse(&["edit"]).is_err(), "edit needs a file");
        assert_eq!(
            parse(&["region"])?,
            Some(Command::Capture(Capture::Region(Delay { delay: 0 })))
        );
        Ok(())
    }

    #[test]
    fn every_recording_parses_back_from_its_own_word() -> Result<()> {
        for source in Record::ALL {
            let Some(Command::Record(recording)) = parse(&[source.word(), "--delay", "2"])? else {
                return Err(anyhow!("{} is no recording", source.word()));
            };
            assert_eq!(recording.source(), (source, 2));
        }
        Ok(())
    }

    #[test]
    fn every_tool_parses_back_from_its_own_word() -> Result<()> {
        for tool in Tool::ALL {
            assert_eq!(parse(&[tool.word()])?, Some(Command::Tool(tool)));
        }
        Ok(())
    }

    #[test]
    fn the_window_words_the_tray_starts_are_subcommands() -> Result<()> {
        assert_eq!(
            parse(&[tools::pin::WORD, "-"])?,
            Some(Command::Pin {
                file: PathBuf::from("-")
            })
        );
        assert_eq!(parse(&[tools::history::WORD])?, Some(Command::History));
        Ok(())
    }

    #[test]
    fn the_clipboard_server_serves_text_only_when_told() -> Result<()> {
        assert_eq!(
            parse(&["serve-clipboard"])?,
            Some(Command::ServeClipboard { text: false })
        );
        assert_eq!(
            parse(&["serve-clipboard", "--text"])?,
            Some(Command::ServeClipboard { text: true })
        );
        Ok(())
    }

    #[test]
    fn a_fixed_size_of_zero_is_refused() {
        assert!(parse(&["fixed", "0", "10"]).is_err());
        assert!(parse(&["fixed", "10", "0"]).is_err());
    }
}
