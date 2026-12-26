//! Helpers the unit tests share: pixels, sizes, a sample image, a wheel event, scratch folders, stub
//! clipboard servers, a fake executable.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{Result, anyhow};

use crate::geometry::{Pixel, PixelRect, Size};
use crate::image::RgbImage;

/// The input a [`Stub::Exact`] server accepts.
pub const STUB_INPUT: &[u8] = b"png-bytes";

/// A pixel.
pub fn px(x: u32, y: u32) -> Pixel {
    Pixel { x, y }
}

/// The pixel rectangle with corners `a` and `b`.
pub fn rect(a: (u32, u32), b: (u32, u32)) -> PixelRect {
    PixelRect::spanning(px(a.0, a.1), px(b.0, b.1))
}

/// A size; a test that asks for an empty one is wrong, so it panics.
pub fn size(width: u32, height: u32) -> Size {
    Size::new(width, height).unwrap_or_else(|| panic!("empty test size {width}x{height}"))
}

/// The event of `notches` wheel notches, up when positive.
pub fn wheel_notches(notches: f32) -> eframe::egui::Event {
    use eframe::egui::{Event, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase, vec2};
    Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, notches),
        phase: TouchPhase::Move,
        modifiers: Modifiers::NONE,
        source: MouseWheelSource::Wheel,
    }
}

/// A 4x3 image whose pixel (x, y) is `[x, y, 10 * y + x]`.
pub fn counting() -> RgbImage {
    let mut rgb = Vec::new();
    for y in 0..3u8 {
        for x in 0..4u8 {
            rgb.extend_from_slice(&[x, y, 10 * y + x]);
        }
    }
    RgbImage::new(size(4, 3), rgb).unwrap_or_else(|e| panic!("bad test image: {e}"))
}

/// A stand-in for the pv_scatto executable in `dir`: it appends its arguments as a line to
/// `args` in `dir`; a `pick` then waits a minute, like a pick nobody answers, a scrolling
/// capture waits for a line on stdin and appends `stopped` and that line, and a recording
/// appends `got` and each line on stdin until `stop`.
pub fn fake_pv_scatto(dir: &Path) -> Result<PathBuf> {
    let exe = dir.join("fake_pv_scatto");
    let args = dir.join("args");
    let script = format!(
        "#!/bin/sh\necho \"$@\" >> {args}\n[ \"$1\" = pick ] && exec sleep 60\n\
         case \"$1\" in scroll-*) read line; echo \"stopped $line\" >> {args};;\n\
         record-*) while read line; do echo \"got $line\" >> {args}; \
         [ \"$line\" = stop ] && break; done;; esac\nexit 0\n",
        args = args.display()
    );
    executable(&exe, &script)?;
    Ok(exe)
}

/// Writes `script` to `path` and makes it executable; returns the path.
pub fn executable(path: &Path, script: &str) -> Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, script)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    Ok(path.to_owned())
}

/// Waits up to five seconds until `done` holds; returns whether it did.
pub fn wait_until(done: impl Fn() -> bool) -> bool {
    let begun = std::time::Instant::now();
    while !done() {
        if begun.elapsed() > std::time::Duration::from_secs(5) {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    true
}

/// Waits until the [`fake_pv_scatto`] in `dir` wrote exactly `args`; panics after five seconds.
pub fn wait_for_args(dir: &Path, args: &str) {
    let written = || std::fs::read_to_string(dir.join("args")).is_ok_and(|text| text == args);
    assert!(wait_until(written), "the capture did not write {args:?}");
}

/// The path of the scratch folder `name` of this test process.
pub fn scratch_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("pv_scatto-{}-{name}", std::process::id()))
}

/// A fresh empty folder under the system temp folder for one test.
pub fn scratch(name: &str) -> Result<PathBuf> {
    let dir = scratch_path(name);
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    Ok(dir)
}

/// Removes the scratch folders of test processes that have ended, such as a panicked test's.
fn sweep_finished_runs() -> Result<()> {
    for entry in std::fs::read_dir(std::env::temp_dir())? {
        let path = entry?.path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        let pid = name
            .strip_prefix("pv_scatto-")
            .and_then(|rest| rest.split('-').next());
        let ended = pid.is_some_and(|pid| !Path::new("/proc").join(pid).exists());
        if ended {
            std::fs::remove_dir_all(&path)?;
        }
    }
    Ok(())
}

/// How a stub clipboard server answers.
#[derive(Clone, Copy, Debug)]
pub enum Stub {
    /// `ready` for any input.
    Ready,
    /// `ready` when it received exactly [`STUB_INPUT`], else an error line.
    Exact,
    /// An error line with the reason `boom`.
    Fails,
    /// Nothing at all.
    Silent,
    /// `ready`, after keeping its arguments and input in [`kept`]; only one test may use it.
    Keeps,
}

/// The arguments line and the input the [`Stub::Keeps`] server last got.
pub fn kept() -> Result<(String, Vec<u8>)> {
    let dir = stub_server(Stub::Keeps)?
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| anyhow!("the stubs have no folder"))?;
    Ok((
        std::fs::read_to_string(dir.join("kept-args"))?,
        std::fs::read(dir.join("kept-input"))?,
    ))
}

/// The path of a stub clipboard server script.
///
/// Every script is written once, before any test runs one: a script still open for writing in
/// this process while another test spawns a child would fail to start with "text file busy".
pub fn stub_server(stub: Stub) -> Result<PathBuf> {
    static STUBS: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    let dir = STUBS
        .get_or_init(|| write_stubs().map_err(|error| format!("{error:#}")))
        .as_ref()
        .map_err(|error| anyhow!("cannot write the stub servers: {error}"))?;
    Ok(dir.join(format!("{stub:?}").to_lowercase()))
}

fn write_stubs() -> Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    sweep_finished_runs()?;
    let dir = scratch("stubs")?;
    std::fs::create_dir_all(&dir)?;
    let expected = String::from_utf8_lossy(STUB_INPUT);
    let scripts = [
        ("ready", "cat >/dev/null; echo ready".to_owned()),
        (
            "exact",
            format!(
                "if [ \"$(cat)\" = \"{expected}\" ]; then echo ready; else echo 'error: wrong input'; fi"
            ),
        ),
        (
            "fails",
            "cat >/dev/null; echo 'error: boom'; exit 1".to_owned(),
        ),
        ("silent", "cat >/dev/null; exit 1".to_owned()),
        (
            "keeps",
            "d=$(dirname \"$0\"); echo \"$@\" > \"$d/kept-args\"; cat > \"$d/kept-input\"; echo ready"
                .to_owned(),
        ),
    ];
    for (name, body) in scripts {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n"))?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(dir)
}
