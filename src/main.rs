//! pv_scatto prototype CLI: proves how to take screenshots on KDE Plasma
//! (Wayland) and probes scroll injection for scrolling screenshots.

mod capture;
mod output;
mod pixel;
mod scroll;

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use clap::{Args, Parser, Subcommand, ValueEnum};

use capture::kwin::KwinBackend;
use capture::portal::PortalBackend;
use capture::{Capture, CaptureBackend, CaptureOptions, CaptureTarget};
use scroll::ScrollInjector;

#[derive(Parser)]
#[command(version, about = "pv_scatto screenshot prototype")]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Capture all screens (the whole workspace).
    Screen(CaptureArgs),
    /// Capture one monitor by connector name, or the active monitor.
    Monitor {
        /// Connector name as shown by `kscreen-doctor -o`, e.g. HDMI-A-1.
        name: Option<String>,
        #[command(flatten)]
        args: CaptureArgs,
    },
    /// Capture the active window.
    Active(CaptureArgs),
    /// Let the user click a window to capture.
    Window(CaptureArgs),
    /// Let the user click a monitor to capture.
    PickMonitor(CaptureArgs),
    /// Capture a rectangle in logical coordinates.
    Area {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        #[command(flatten)]
        args: CaptureArgs,
    },
    /// Capture via the xdg-desktop-portal Screenshot interface (for comparison).
    Portal {
        /// Ask the portal to show its interactive dialog.
        #[arg(long)]
        interactive: bool,
        /// Keep the file the portal writes (to ~/Pictures on KDE).
        #[arg(long)]
        keep_portal_file: bool,
        #[command(flatten)]
        args: CaptureArgs,
    },
    /// Print KWin ScreenShot2 interface information.
    Info,
    /// Send N wheel clicks to whatever is under the pointer and report
    /// whether the screen content changed.
    ScrollTest(ScrollTestArgs),
    /// Internal: serve a PNG file on the clipboard until replaced.
    #[command(hide = true)]
    ServeClipboard { file: PathBuf },
    /// Debug: list clipboard MIME types and optionally save the image/png offer.
    #[command(hide = true)]
    PasteTest { out: Option<PathBuf> },
}

#[derive(Args)]
struct ScrollTestArgs {
    /// Number of wheel clicks.
    clicks: u32,
    #[arg(long, value_enum, default_value_t = ScrollMethod::Portal)]
    method: ScrollMethod,
    /// Scroll up instead of down.
    #[arg(long)]
    up: bool,
    /// Portal only: use smooth NotifyPointerAxis instead of the discrete call.
    #[arg(long)]
    smooth: bool,
    /// Pause between clicks in milliseconds.
    #[arg(long, default_value_t = 50)]
    delay_ms: u64,
    /// Move the pointer here first (uses fake-input), logical coordinates.
    #[arg(long, num_args = 2, value_names = ["X", "Y"])]
    at: Option<Vec<f64>>,
    /// Seconds to wait for a permission dialog.
    #[arg(long, default_value_t = 30)]
    timeout: u64,
}

#[derive(Clone, Copy, ValueEnum)]
enum ScrollMethod {
    /// org.freedesktop.portal.RemoteDesktop (NotifyPointerAxisDiscrete).
    Portal,
    /// KWin org_kde_kwin_fake_input Wayland protocol.
    FakeInput,
}

#[derive(Args, Clone)]
struct CaptureArgs {
    /// Output PNG path (default: out/<kind>-<millis>.png).
    #[arg(long, short)]
    out: Option<PathBuf>,
    /// Also copy the PNG to the Wayland clipboard.
    #[arg(long)]
    clipboard: bool,
    /// Include the mouse cursor.
    #[arg(long, overrides_with = "no_cursor")]
    cursor: bool,
    /// Do not include the mouse cursor (default).
    #[arg(long)]
    no_cursor: bool,
    /// Capture in device pixels on scaled (HiDPI) outputs.
    #[arg(long)]
    native_resolution: bool,
    /// Windows: leave out the title bar and borders.
    #[arg(long)]
    no_decoration: bool,
    /// Windows: include the drop shadow.
    #[arg(long)]
    shadow: bool,
    /// Capture N times and print latency statistics (only the last image is saved).
    #[arg(long, default_value_t = 1)]
    repeat: u32,
    /// Seconds to wait for interactive picks / dialogs.
    #[arg(long, default_value_t = 60)]
    timeout: u64,
}

impl CaptureArgs {
    fn options(&self) -> CaptureOptions {
        CaptureOptions {
            include_cursor: self.cursor && !self.no_cursor,
            include_decoration: !self.no_decoration,
            include_shadow: self.shadow,
            native_resolution: self.native_resolution,
            hide_caller_windows: true,
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Cmd::Screen(a) => run_kwin(CaptureTarget::Workspace, "screen", a).await,
        Cmd::Monitor { name, args } => {
            run_kwin(CaptureTarget::Monitor(name), "monitor", args).await
        }
        Cmd::Active(a) => run_kwin(CaptureTarget::ActiveWindow, "active", a).await,
        Cmd::Window(a) => run_kwin(CaptureTarget::PickWindow, "window", a).await,
        Cmd::PickMonitor(a) => run_kwin(CaptureTarget::PickMonitor, "pick-monitor", a).await,
        Cmd::Area {
            x,
            y,
            width,
            height,
            args,
        } => {
            let target = CaptureTarget::Area {
                x,
                y,
                width,
                height,
            };
            run_kwin(target, "area", args).await
        }
        Cmd::Portal {
            interactive,
            keep_portal_file,
            args,
        } => {
            let backend = PortalBackend {
                interactive,
                delete_file: !keep_portal_file,
            };
            run_capture(&backend, CaptureTarget::Workspace, "portal", args).await
        }
        Cmd::Info => info().await,
        Cmd::ScrollTest(a) => scroll_test(a).await,
        Cmd::ServeClipboard { file } => {
            let png =
                std::fs::read(&file).with_context(|| format!("cannot read {}", file.display()))?;
            output::serve_clipboard_blocking(png)
        }
        Cmd::PasteTest { out } => output::paste_test(out.as_deref()),
    }
}

async fn run_kwin(target: CaptureTarget, kind: &str, args: CaptureArgs) -> Result<()> {
    let backend = KwinBackend::new().await?;
    run_capture(&backend, target, kind, args).await
}

async fn run_capture(
    backend: &impl CaptureBackend,
    target: CaptureTarget,
    kind: &str,
    args: CaptureArgs,
) -> Result<()> {
    let options = args.options();
    let timeout = Duration::from_secs(args.timeout);
    let mut timings = Vec::new();
    let mut last = None;
    for _ in 0..args.repeat.max(1) {
        let start = Instant::now();
        let capture = tokio::time::timeout(timeout, backend.capture(&target, &options))
            .await
            .map_err(|_| anyhow!("capture timed out after {timeout:?} (needs a human click?)"))??;
        timings.push(start.elapsed());
        last = Some(capture);
    }
    let capture = last.ok_or_else(|| anyhow!("no capture taken"))?;

    let encode_start = Instant::now();
    let png = output::encode_png(&capture)?;
    let encode_time = encode_start.elapsed();
    let path = args
        .out
        .clone()
        .unwrap_or_else(|| output::default_path(kind));
    output::write_file(&path, &png)?;

    print_report(backend.name(), &capture, &timings, encode_time);
    println!("saved {} ({} bytes)", path.display(), png.len());

    if args.clipboard {
        spawn_clipboard_server(&path)?;
        println!("clipboard: offering image/png from a background process");
    }
    Ok(())
}

fn print_report(backend: &str, capture: &Capture, timings: &[Duration], encode: Duration) {
    println!("backend: {backend}");
    println!(
        "image: {}x{} scale={}",
        capture.width,
        capture.height,
        capture
            .scale
            .map_or_else(|| "n/a".to_owned(), |s| s.to_string())
    );
    for (k, v) in &capture.metadata {
        println!("  {k} = {v}");
    }
    let ms = |d: &Duration| d.as_secs_f64() * 1000.0;
    if let (Some(min), Some(max)) = (timings.iter().min(), timings.iter().max()) {
        let avg = timings.iter().map(ms).sum::<f64>() / timings.len() as f64;
        println!(
            "capture latency over {} run(s): min {:.1} ms, avg {avg:.1} ms, max {:.1} ms",
            timings.len(),
            ms(min),
            ms(max)
        );
    }
    println!("png encode: {:.1} ms", ms(&encode));
}

/// Re-executes ourselves as a detached clipboard server, because Wayland
/// clipboard data is served by the owning process.
fn spawn_clipboard_server(path: &std::path::Path) -> Result<()> {
    let exe = std::env::current_exe().context("cannot find own executable")?;
    Command::new(exe)
        .arg("serve-clipboard")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("cannot spawn clipboard server")?;
    Ok(())
}

async fn info() -> Result<()> {
    let backend = KwinBackend::new().await?;
    println!(
        "org.kde.KWin.ScreenShot2 Version = {}",
        backend.version().await?
    );
    Ok(())
}

async fn scroll_test(args: ScrollTestArgs) -> Result<()> {
    let kwin = KwinBackend::new().await?;
    let options = CaptureOptions::default();
    let down = !args.up;
    let delay = Duration::from_millis(args.delay_ms);

    if let Some([x, y]) = args.at.as_deref() {
        scroll::fake_input::FakeInputScroll::connect()?.move_pointer(*x, *y)?;
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    let mut fake = None;
    let mut portal = None;
    match args.method {
        ScrollMethod::FakeInput => fake = Some(scroll::fake_input::FakeInputScroll::connect()?),
        ScrollMethod::Portal => {
            let timeout = Duration::from_secs(args.timeout);
            portal = Some(scroll::portal::PortalScroll::start(timeout, args.smooth).await?);
            // Let a permission dialog / notification settle so it does not
            // pollute the "before" capture.
            tokio::time::sleep(Duration::from_millis(1500)).await;
        }
    }

    let before = kwin.capture(&CaptureTarget::Workspace, &options).await?;
    let start = Instant::now();
    if let Some(f) = fake.as_mut() {
        f.scroll(args.clicks, down, delay).await?;
    }
    if let Some(p) = portal.as_mut() {
        p.scroll(args.clicks, down, delay).await?;
    }
    let inject_time = start.elapsed();
    // Give the application time to repaint.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let after = kwin.capture(&CaptureTarget::Workspace, &options).await?;
    if let Some(p) = portal {
        p.close().await?;
    }

    for (name, cap) in [("before", &before), ("after", &after)] {
        let path = output::default_path(&format!("scroll-{name}"));
        output::write_file(&path, &output::encode_png(cap)?)?;
        println!("{name}: {}", path.display());
    }
    println!(
        "sent {} click(s) {} in {:.1} ms",
        args.clicks,
        if down { "down" } else { "up" },
        inject_time.as_secs_f64() * 1000.0
    );
    match output::changed_region(&before, &after) {
        Some(diff) => println!("{diff}"),
        None => println!("changed pixels: screen size changed between captures"),
    }
    Ok(())
}
