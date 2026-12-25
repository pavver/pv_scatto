//! Dev-only end-to-end check of `pv_scatto region` on a live KDE Plasma (Wayland) session.
//!
//! It drives the real overlay through KWin's `org_kde_kwin_fake_input` protocol (no prompt for
//! unsandboxed clients): a drag of a known rectangle and Enter, then Esc in a second run. It
//! checks that the saved PNG has the expected size and the pixels of a reference screenshot, that
//! the clipboard of another process serves the same PNG bytes, and that Esc writes no file.
//!
//! Run: `cargo run --example e2e_region -- target/release/pv_scatto`

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use pv_scatto::geometry::{Pixel, PixelRect};
use pv_scatto::image::RgbImage;
use pv_scatto::{kwin, save};

mod fake_input;

use fake_input::FakeInput;

/// Linux input event codes.
const KEY_ENTER: u32 = 28;
const KEY_ESC: u32 = 1;
/// The drag: from this logical point to that one, both pixels included. The pixel checks take
/// them as device pixels too, so the run needs a monitor at scale 1.
const FROM: (u32, u32) = (300, 200);
const TO: (u32, u32) = (699, 449);
/// How long to wait for the overlay to show or the command to end.
const PATIENCE: Duration = Duration::from_secs(10);

/// Kills the command if the check stops early, so no overlay is left on screen.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            eprintln!("killing the pv_scatto that is still running");
            if let Err(error) = self.0.kill() {
                eprintln!("cannot kill it: {error}");
            }
            if let Err(error) = self.0.wait() {
                eprintln!("cannot reap it: {error}");
            }
        }
    }
}

fn main() -> Result<()> {
    let binary = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("usage: e2e_region <path to pv_scatto>"))?;
    clipboard_run(&binary)?;
    // Input sent while the session is locked would go to the lock screen.
    if session_locked()? {
        bail!("the session is locked: the overlay checks need an unlocked session");
    }
    let folder = save::screenshot_dir()?;
    let folder_existed = folder.exists();
    let mut input = FakeInput::connect()?;
    wake(&mut input)?;
    let result = confirm_run(&binary, &mut input).and_then(|()| cancel_run(&binary, &mut input));
    input.move_to(960.0, 540.0)?;
    // `remove_dir` takes only an empty folder, so nothing but the run's own folder goes.
    if !folder_existed
        && folder.exists()
        && let Err(error) = std::fs::remove_dir(&folder)
    {
        eprintln!("cannot remove {}: {error}", folder.display());
    }
    result?;
    println!("e2e: all checks passed");
    Ok(())
}

/// Whether the screen locker is up, from `org.freedesktop.ScreenSaver.GetActive`.
fn session_locked() -> Result<bool> {
    zbus::block_on(async {
        let connection = zbus::Connection::session().await?;
        let reply = connection
            .call_method(
                Some("org.freedesktop.ScreenSaver"),
                "/ScreenSaver",
                Some("org.freedesktop.ScreenSaver"),
                "GetActive",
                &(),
            )
            .await
            .context("cannot ask the screen locker")?;
        Ok(reply.body().deserialize::<bool>()?)
    })
}

/// The clipboard child alone: given a PNG on stdin it answers `ready`, and another process then
/// pastes the same bytes. Needs no input, so it also runs on a locked session.
fn clipboard_run(binary: &Path) -> Result<()> {
    use std::io::{BufRead, BufReader, Write};
    let size = pv_scatto::geometry::Size::new(3, 2).ok_or_else(|| anyhow!("empty"))?;
    let image = RgbImage::new(size, (0..18).map(|n| n * 13).collect())?;
    let png = save::encode_png(&image)?;
    let mut child = Command::new(binary)
        .arg("serve-clipboard")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("cannot start the clipboard child")?;
    let mut stdin = child.stdin.take().ok_or_else(|| anyhow!("no stdin"))?;
    stdin.write_all(&png)?;
    drop(stdin);
    let mut line = String::new();
    let stdout = child.stdout.take().ok_or_else(|| anyhow!("no stdout"))?;
    BufReader::new(stdout).read_line(&mut line)?;
    ensure!(line == "ready\n", "the clipboard child answered {line:?}");
    let (types, pasted) = paste()?;
    println!(
        "clipboard child: offers {types:?}, pasted {} bytes, identical: {}",
        pasted.len(),
        pasted == png
    );
    ensure!(pasted == png, "the pasted PNG differs from the one given");
    Ok(())
}

/// Moves the pointer so a monitor in power saving comes back, and waits for a non-black screen.
fn wake(input: &mut FakeInput) -> Result<()> {
    let started = Instant::now();
    while started.elapsed() < PATIENCE {
        input.move_to(960.0, 540.0)?;
        input.move_to(970.0, 550.0)?;
        sleep(Duration::from_millis(500));
        let brightness = mean(&kwin::capture_active_screen()?);
        if brightness > 1.0 {
            println!("screen awake, mean brightness {brightness:.1}");
            return Ok(());
        }
    }
    bail!("the screen stayed black for {PATIENCE:?}")
}

/// Drag, Enter: the file and the clipboard hold exactly the reference pixels.
fn confirm_run(binary: &Path, input: &mut FakeInput) -> Result<()> {
    let (before, reference, mut running) = launch(binary)?;
    drag_and_confirm(input)?;
    let (status, stdout) = finish(&mut running)?;
    println!("confirm run: {status}, stdout {stdout:?}");
    ensure!(status.success(), "pv_scatto region failed: {status}");
    let path = PathBuf::from(stdout.trim());
    let after = saved_files()?;
    let new: Vec<_> = after.difference(&before).collect();
    ensure!(
        new == vec![&path],
        "expected exactly {path:?} as new file, got {new:?}"
    );
    let file = std::fs::read(&path)?;
    println!("saved {}: {} bytes", path.display(), file.len());
    // The file is only evidence for this check; the screenshots folder stays as it was.
    std::fs::remove_file(&path).with_context(|| format!("cannot remove {}", path.display()))?;
    check_pixels(&file, &reference)?;
    check_clipboard(&file)
}

/// Drags from `FROM` to `TO` in ten steps, then presses Enter.
fn drag_and_confirm(input: &mut FakeInput) -> Result<()> {
    input.move_to(f64::from(FROM.0), f64::from(FROM.1))?;
    input.button(true)?;
    for step in 1..=10 {
        let along =
            |a: u32, b: u32| f64::from(a) + (f64::from(b) - f64::from(a)) * step as f64 / 10.0;
        input.move_to(along(FROM.0, TO.0), along(FROM.1, TO.1))?;
    }
    input.button(false)?;
    sleep(Duration::from_millis(200));
    debug_shot("after-drag")?;
    input.key(KEY_ENTER)?;
    sleep(Duration::from_millis(300));
    debug_shot("after-enter")
}

/// The saved PNG `file` has the size of the drag and the pixels `reference` had there.
fn check_pixels(file: &[u8], reference: &RgbImage) -> Result<()> {
    let rect = PixelRect::spanning(
        Pixel {
            x: FROM.0,
            y: FROM.1,
        },
        Pixel { x: TO.0, y: TO.1 },
    );
    let want = reference.crop(rect)?;
    let steady = differing(&want, &kwin::capture_active_screen()?.crop(rect)?);
    println!("reference area changed by {steady} pixels between before and after");
    let (size, pixels) = decode_png(file)?;
    println!("saved size: {}x{} px", size.0, size.1);
    ensure!(
        size == (rect.width(), rect.height()),
        "saved size {size:?}, expected {}x{}",
        rect.width(),
        rect.height()
    );
    let wrong = differing(&want, &RgbImage::new(rect.size(), pixels)?);
    println!(
        "pixels differing from the reference: {wrong} of {}",
        rect.size().area()
    );
    ensure!(
        wrong == 0 || steady > 0,
        "the saved pixels differ from a steady reference"
    );
    ensure!(
        wrong == 0,
        "the screen area changed while testing; pick a quieter area"
    );
    Ok(())
}

/// Another process pastes `image/png` bytes equal to the saved `file`, after the command ended.
fn check_clipboard(file: &[u8]) -> Result<()> {
    let (types, pasted) = paste()?;
    println!(
        "clipboard offers {types:?}; pasted {} bytes, identical to the file: {}",
        pasted.len(),
        pasted == file
    );
    ensure!(
        pasted == file,
        "the clipboard PNG differs from the saved file"
    );
    Ok(())
}

/// A click, then Esc: the command ends and writes no file.
fn cancel_run(binary: &Path, input: &mut FakeInput) -> Result<()> {
    let (before, _, mut running) = launch(binary)?;
    // A click without moving selects nothing, but gives the overlay the keyboard focus.
    input.move_to(500.0, 500.0)?;
    input.button(true)?;
    input.button(false)?;
    input.key(KEY_ESC)?;
    let (status, stdout) = finish(&mut running)?;
    let new = saved_files()?.difference(&before).count();
    println!("cancel run: {status}, stdout {stdout:?}, new files {new}");
    ensure!(
        status.success() && stdout.is_empty(),
        "Esc did not end the capture cleanly"
    );
    ensure!(new == 0, "Esc wrote {new} file(s)");
    Ok(())
}

/// The saved files and the screen before a run, and the running `pv_scatto region` once its
/// overlay is up.
fn launch(binary: &Path) -> Result<(BTreeSet<PathBuf>, RgbImage, Running)> {
    let before = saved_files()?;
    let reference = settled()?;
    let running = start(binary, &reference)?;
    Ok((before, reference, running))
}

/// The screen once two captures in a row barely differ, so a closing window or its fade-out is
/// not taken for the reference.
fn settled() -> Result<RgbImage> {
    let started = Instant::now();
    let mut last = kwin::capture_active_screen()?;
    while started.elapsed() < PATIENCE {
        sleep(Duration::from_millis(300));
        let now = kwin::capture_active_screen()?;
        if differing(&last, &now) * 100 < now.size().area() {
            return Ok(now);
        }
        last = now;
    }
    bail!("the screen kept changing for {PATIENCE:?}")
}

/// Starts `pv_scatto region` and waits until the dimmed overlay covers the screen.
fn start(binary: &Path, reference: &RgbImage) -> Result<Running> {
    let child = Command::new(binary)
        .arg("region")
        .stdout(Stdio::piped())
        .spawn()
        .context("cannot start pv_scatto")?;
    let running = Running(child);
    let started = Instant::now();
    while started.elapsed() < PATIENCE {
        sleep(Duration::from_millis(100));
        let now = kwin::capture_active_screen()?;
        if dimmed(reference, &now) {
            println!("overlay up after {} ms", started.elapsed().as_millis());
            sleep(Duration::from_millis(300));
            return Ok(running);
        }
    }
    bail!("the overlay did not show within {PATIENCE:?}")
}

/// Waits for the command to end; returns its status and stdout.
fn finish(running: &mut Running) -> Result<(ExitStatus, String)> {
    let started = Instant::now();
    loop {
        if let Some(status) = running.0.try_wait()? {
            let mut stdout = String::new();
            if let Some(mut pipe) = running.0.stdout.take() {
                pipe.read_to_string(&mut stdout)?;
            }
            return Ok((status, stdout));
        }
        ensure!(
            started.elapsed() < PATIENCE,
            "pv_scatto did not end within {PATIENCE:?}"
        );
        sleep(Duration::from_millis(50));
    }
}

/// Saves the screen as `<name>.png` into the folder `E2E_SHOTS` names, when it is set.
fn debug_shot(name: &str) -> Result<()> {
    let Some(dir) = std::env::var_os("E2E_SHOTS") else {
        return Ok(());
    };
    let png = save::encode_png(&kwin::capture_active_screen()?)?;
    std::fs::write(Path::new(&dir).join(format!("{name}.png")), png)?;
    Ok(())
}

fn saved_files() -> Result<BTreeSet<PathBuf>> {
    let dir = save::screenshot_dir()?;
    if !dir.exists() {
        return Ok(BTreeSet::new());
    }
    let mut files = BTreeSet::new();
    for entry in std::fs::read_dir(dir)? {
        files.insert(entry?.path());
    }
    Ok(files)
}

/// Whether `now` is `reference` under the overlay's scrim (black at 140 of 255, blended in
/// gamma space): most sampled bright pixels match `c * 115 / 255` within a small tolerance.
/// Dark pixels are left out, since they look the same dimmed or not.
fn dimmed(reference: &RgbImage, now: &RgbImage) -> bool {
    let (a, b) = (reference.rgb(), now.rgb());
    if a.len() != b.len() {
        return false;
    }
    let bright: Vec<usize> = (0..a.len()).step_by(997).filter(|&i| a[i] >= 40).collect();
    let matching = bright
        .iter()
        .filter(|&&i| (i32::from(a[i]) * 115 / 255 - i32::from(b[i])).abs() <= 6)
        .count();
    bright.len() >= 100 && matching * 10 >= bright.len() * 9
}

fn mean(image: &RgbImage) -> f64 {
    let sum: u64 = image.rgb().iter().map(|&c| u64::from(c)).sum();
    sum as f64 / image.rgb().len() as f64
}

fn differing(a: &RgbImage, b: &RgbImage) -> usize {
    let (pa, pb) = (a.rgb().as_chunks::<3>().0, b.rgb().as_chunks::<3>().0);
    pa.iter().zip(pb).filter(|(p, q)| p != q).count()
}

/// The size and RGB pixels of an 8-bit RGB PNG.
fn decode_png(bytes: &[u8]) -> Result<((u32, u32), Vec<u8>)> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info()?;
    let mut pixels = vec![0; reader.output_buffer_size().unwrap_or(0)];
    let info = reader.next_frame(&mut pixels)?;
    ensure!(
        info.color_type == png::ColorType::Rgb,
        "not an RGB PNG: {:?}",
        info.color_type
    );
    pixels.truncate(info.buffer_size());
    Ok(((info.width, info.height), pixels))
}

/// The clipboard's MIME types and its `image/png` bytes, read from this process.
fn paste() -> Result<(Vec<String>, Vec<u8>)> {
    use wl_clipboard_rs::paste::{
        ClipboardType, MimeType, Seat, get_contents, get_mime_types_ordered,
    };
    let types = get_mime_types_ordered(ClipboardType::Regular, Seat::Unspecified)?;
    let (mut pipe, _) = get_contents(
        ClipboardType::Regular,
        Seat::Unspecified,
        MimeType::Specific("image/png"),
    )?;
    let mut data = Vec::new();
    pipe.read_to_end(&mut data)?;
    Ok((types, data))
}
