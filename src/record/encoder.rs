//! The video encoder: an `ffmpeg` child process that takes raw RGB frames at a constant frame
//! rate on its stdin, drops the frames that repeat the one before, and encodes the rest.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::thread::JoinHandle;

use anyhow::{Context, Result, anyhow, ensure};

use crate::geometry::Size;
use crate::image::RgbImage;

/// The video codec of a recording.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Codec {
    /// AV1 through SVT-AV1: the smallest files; plays in browsers and current players.
    #[default]
    Av1,
    /// H.264 through x264: larger files that play everywhere.
    H264,
}

impl Codec {
    /// The ffmpeg encoder and its settings: measured on screen content in
    /// `docs/recorder-findings.md`.
    fn encoder(self) -> [&'static str; 6] {
        match self {
            Self::Av1 => ["-c:v", "libsvtav1", "-preset", "8", "-crf", "35"],
            Self::H264 => ["-c:v", "libx264", "-preset", "veryfast", "-crf", "23"],
        }
    }
}

/// The ffmpeg arguments that encode raw RGB frames of `size` at `fps` a second from stdin into
/// `out`, which it overwrites: the caller claims a free name first. Only a frame identical to
/// the one before is dropped (at most a second of them in a row, so a still ending keeps its
/// length); the video then has a variable frame rate.
fn args(size: Size, fps: u32, codec: Codec, out: &Path) -> Vec<OsString> {
    let video_size = format!("{}x{}", size.width(), size.height());
    let decimate = format!("mpdecimate=hi=0:lo=0:frac=0:max={fps}");
    let fps = fps.to_string();
    let words = [
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "rawvideo",
        "-pixel_format",
        "rgb24",
        "-video_size",
        &video_size,
        "-framerate",
        &fps,
        "-i",
        "pipe:0",
        "-vf",
        &decimate,
        "-fps_mode",
        "vfr",
    ];
    let tail = ["-pix_fmt", "yuv420p", "-movflags", "+faststart", "-y"];
    words
        .into_iter()
        .chain(codec.encoder())
        .chain(tail)
        .map(OsString::from)
        .chain([out.as_os_str().to_owned()])
        .collect()
}

/// The video size for frames of `size`: each side rounded down to even, as 4:2:0 video needs;
/// none when a side is under two pixels.
pub fn video_size(size: Size) -> Option<Size> {
    Size::new(size.width() & !1, size.height() & !1)
}

/// A running ffmpeg encoding one video.
pub struct Encoder {
    child: Child,
    stdin: Option<ChildStdin>,
    size: Size,
    /// Reads ffmpeg's error output, so a failure can say why.
    stderr: Option<JoinHandle<std::io::Result<String>>>,
    /// Whether a write found ffmpeg gone and said why already.
    failed: bool,
}

impl Encoder {
    /// Starts ffmpeg encoding frames of `size` (even sides) at `fps` into `out`.
    pub fn start(size: Size, fps: u32, codec: Codec, out: &Path) -> Result<Self> {
        ensure!(
            video_size(size) == Some(size),
            "a video of {}x{} needs even sides",
            size.width(),
            size.height()
        );
        let mut child = Command::new("ffmpeg")
            .args(args(size, fps, codec, out))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .context("cannot start ffmpeg, which records the video: install the ffmpeg package")?;
        let stdin = child.stdin.take();
        let stderr = child.stderr.take().map(|mut pipe| {
            std::thread::spawn(move || {
                let mut text = String::new();
                pipe.read_to_string(&mut text).map(|_| text)
            })
        });
        Ok(Self {
            child,
            stdin,
            size,
            stderr,
            failed: false,
        })
    }

    /// Writes `frame` `copies` times; it must have the video's size.
    pub fn write(&mut self, frame: &RgbImage, copies: u64) -> Result<()> {
        ensure!(
            frame.size() == self.size,
            "a {}x{} frame does not fit the {}x{} video",
            frame.size().width(),
            frame.size().height(),
            self.size.width(),
            self.size.height()
        );
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| anyhow!("the encoder is closed"))?;
        for _ in 0..copies {
            if let Err(error) = stdin.write_all(frame.rgb()) {
                return Err(self.failure(error.into()));
            }
        }
        Ok(())
    }

    /// Ends the video: closes ffmpeg's input and waits for it to write the file. After a write
    /// failed, which said why, there is nothing left to end.
    pub fn finish(mut self) -> Result<()> {
        if self.failed {
            return Ok(());
        }
        drop(self.stdin.take());
        let status = self.child.wait().context("cannot wait for ffmpeg")?;
        let said = self.said()?;
        ensure!(status.success(), "ffmpeg failed ({status}): {said}");
        Ok(())
    }

    /// Why ffmpeg stopped taking frames: it ended, and says why on its error output.
    fn failure(&mut self, error: anyhow::Error) -> anyhow::Error {
        self.failed = true;
        drop(self.stdin.take());
        let wait = self.child.wait();
        match (wait, self.said()) {
            (Ok(status), Ok(said)) => anyhow!("ffmpeg stopped ({status}): {said}"),
            (Err(waited), _) => anyhow::Error::new(waited).context("cannot wait for ffmpeg"),
            (_, Err(read)) => read.context(error.to_string()),
        }
    }

    /// The last line ffmpeg wrote on its error output.
    fn said(&mut self) -> Result<String> {
        let text = match self.stderr.take() {
            Some(reader) => reader
                .join()
                .map_err(|_| anyhow!("the ffmpeg output reader panicked"))?
                .context("cannot read the ffmpeg output")?,
            None => String::new(),
        };
        Ok(text
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("no reason given")
            .to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{scratch, size};

    fn words(args: &[OsString]) -> String {
        args.iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn the_command_reads_raw_frames_and_drops_only_exact_repeats() {
        let line = words(&args(
            size(640, 480),
            25,
            Codec::Av1,
            Path::new("/v/out.mp4"),
        ));
        assert!(
            line.contains(
                "-f rawvideo -pixel_format rgb24 -video_size 640x480 -framerate 25 -i pipe:0"
            ),
            "{line}"
        );
        assert!(
            line.contains("-vf mpdecimate=hi=0:lo=0:frac=0:max=25 -fps_mode vfr"),
            "{line}"
        );
        assert!(line.contains("-c:v libsvtav1 -preset 8 -crf 35"), "{line}");
        assert!(line.ends_with("-y /v/out.mp4"), "{line}");
        let h264 = words(&args(size(2, 2), 30, Codec::H264, Path::new("o.mp4")));
        assert!(
            h264.contains("-c:v libx264 -preset veryfast -crf 23"),
            "{h264}"
        );
    }

    #[test]
    fn a_video_side_is_even() {
        assert_eq!(video_size(size(641, 481)), Some(size(640, 480)));
        assert_eq!(video_size(size(2, 2)), Some(size(2, 2)));
        assert_eq!(video_size(size(1, 9)), None);
    }

    #[test]
    fn frames_written_to_the_encoder_become_a_video() -> Result<()> {
        let dir = scratch("encoder-video")?;
        std::fs::create_dir_all(&dir)?;
        let out = dir.join("clip.mp4");
        let mut encoder = Encoder::start(size(64, 48), 10, Codec::Av1, &out)?;
        let grey = RgbImage::new(size(64, 48), vec![90; 64 * 48 * 3])?;
        let white = RgbImage::new(size(64, 48), vec![255; 64 * 48 * 3])?;
        encoder.write(&grey, 5)?;
        encoder.write(&white, 5)?;
        let wrong = RgbImage::new(size(2, 2), vec![0; 12])?;
        assert!(encoder.write(&wrong, 1).is_err());
        encoder.finish()?;
        let probe = std::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_name,width,height",
            ])
            .args(["-of", "csv=p=0"])
            .arg(&out)
            .output()?;
        assert_eq!(String::from_utf8_lossy(&probe.stdout).trim(), "av1,64,48");
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn an_encoder_failure_names_ffmpegs_reason() -> Result<()> {
        let dir = scratch("encoder-fails")?;
        let out = dir.join("missing-folder").join("clip.mp4");
        let grey = RgbImage::new(size(64, 48), vec![90; 64 * 48 * 3])?;
        let encoder = Encoder::start(size(64, 48), 10, Codec::H264, &out)?;
        let error = encoder.finish().err().map(|e| format!("{e:#}"));
        assert!(
            error
                .as_deref()
                .is_some_and(|e| e.starts_with("ffmpeg failed")),
            "{error:?}"
        );
        let mut encoder = Encoder::start(size(64, 48), 10, Codec::H264, &out)?;
        let error = encoder.write(&grey, 1000).err().map(|e| format!("{e:#}"));
        assert!(
            error.as_deref().is_some_and(
                |e| e.starts_with("ffmpeg stopped") && e.contains("Error opening output")
            ),
            "{error:?}"
        );
        assert!(encoder.write(&grey, 1).is_err(), "the encoder is closed");
        encoder.finish()?;
        Ok(())
    }
}
