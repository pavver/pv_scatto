//! Reading the text in an image with the `tesseract` OCR program, in the languages its installed
//! data knows (English and Ukrainian first when installed).

use std::io::{ErrorKind, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, anyhow, bail, ensure};

use crate::image::RgbImage;
use crate::save::encode_png;

/// The OCR program, from the `tesseract` package.
pub const TESSERACT: &str = "tesseract";
/// The languages read when their data is installed, in this order.
const PREFERRED: [&str; 2] = ["eng", "ukr"];
/// How many other languages are read when none of [`PREFERRED`] is installed; each more makes
/// the reading slower.
const MOST_OTHERS: usize = 3;
/// What to tell a user who has no OCR.
const INSTALL: &str = "install the tesseract package and a language for it, such as \
                       tesseract-data-eng";

/// The `-l` argument for the languages `tesseract --list-langs` printed in `listing`: the
/// preferred ones that are there, else a few others. The script detector `osd` is no language.
fn languages(listing: &str) -> Result<String> {
    let installed: Vec<&str> = listing
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|name| !name.is_empty() && *name != "osd")
        .collect();
    let preferred: Vec<&str> = PREFERRED
        .into_iter()
        .filter(|name| installed.contains(name))
        .collect();
    let chosen = if preferred.is_empty() {
        installed.into_iter().take(MOST_OTHERS).collect()
    } else {
        preferred
    };
    ensure!(
        !chosen.is_empty(),
        "tesseract has no language data: {INSTALL}"
    );
    Ok(chosen.join("+"))
}

/// Runs `program` with `args` and `input` on stdin; its stdout, or why it failed.
fn run(program: &Path, args: &[&str], input: &[u8]) -> Result<String> {
    let child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            bail!("{} is not installed: {INSTALL}", program.display())
        }
        Err(error) => {
            return Err(error).with_context(|| format!("cannot run {}", program.display()));
        }
    };
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| anyhow!("{} took no input", program.display()))?;
    let input = input.to_vec();
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let output = child
        .wait_with_output()
        .with_context(|| format!("cannot wait for {}", program.display()))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        bail!(
            "{} failed ({}): {}",
            program.display(),
            output.status,
            said.trim()
        );
    }
    match writer.join() {
        Ok(written) => {
            written.with_context(|| format!("cannot give {} the image", program.display()))?
        }
        Err(_) => bail!("the thread feeding {} panicked", program.display()),
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The text `program` (tesseract) reads in `image`, trimmed; fails when it reads none.
pub fn read_text(program: &Path, image: &RgbImage) -> Result<String> {
    let listing = run(program, &["--list-langs"], &[])?;
    let languages = languages(&listing)?;
    let png = encode_png(image)?;
    let text = run(program, &["stdin", "stdout", "-l", &languages], &png)?;
    let text = text.trim();
    ensure!(!text.is_empty(), "no text was found in the image");
    Ok(text.to_owned())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::editor::fixtures::plain;
    use crate::test_support::{executable, scratch};

    const LISTING: &str = "List of available languages in \"/usr/share/tessdata/\" (2):\n";

    #[test]
    fn the_preferred_languages_go_first_and_osd_is_left_out() -> Result<()> {
        assert_eq!(
            languages(&format!("{LISTING}afr\neng\nosd\nukr\n"))?,
            "eng+ukr"
        );
        assert_eq!(languages(&format!("{LISTING}ukr\nosd\n"))?, "ukr");
        assert_eq!(languages(&format!("{LISTING}afr\nosd\n"))?, "afr");
        assert_eq!(languages(&format!("{LISTING}a\nb\nc\nd\n"))?, "a+b+c");
        let error = languages(&format!("{LISTING}osd\n"))
            .err()
            .map(|e| e.to_string());
        assert_eq!(
            error.as_deref(),
            Some(
                "tesseract has no language data: install the tesseract package and a language \
                 for it, such as tesseract-data-eng"
            )
        );
        Ok(())
    }

    /// A stand-in tesseract in `dir` that lists `languages`, and reads the image as `text`
    /// after logging its arguments and the size of its input.
    fn fake(dir: &Path, languages: &str, text: &str) -> Result<PathBuf> {
        let path = dir.join("tesseract");
        let log = dir.join("log");
        let body = format!(
            "#!/bin/sh\nif [ \"$1\" = --list-langs ]; then printf '{LISTING}{languages}'; exit 0; fi\n\
             echo \"$@\" > {log}\nwc -c >> {log}\nprintf '{text}'\n",
            log = log.display()
        );
        executable(&path, &body)
    }

    #[test]
    fn the_text_tesseract_reads_comes_back_trimmed() -> Result<()> {
        let dir = scratch("ocr-read")?;
        std::fs::create_dir_all(&dir)?;
        let image = plain(4, 4, [255, 255, 255]);
        let program = fake(&dir, "eng\\nosd\\n", "  Hello\\nworld \\n")?;
        assert_eq!(read_text(&program, &image)?, "Hello\nworld");
        let log = std::fs::read_to_string(dir.join("log"))?;
        let png = encode_png(&image)?.len();
        assert_eq!(log, format!("stdin stdout -l eng\n{png}\n"));
        let blank = fake(&dir, "eng\\n", "  \\n")?;
        let error = read_text(&blank, &image).err().map(|e| e.to_string());
        assert_eq!(error.as_deref(), Some("no text was found in the image"));
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_missing_or_failing_tesseract_says_why() -> Result<()> {
        let dir = scratch("ocr-fails")?;
        std::fs::create_dir_all(&dir)?;
        let image = plain(2, 2, [0, 0, 0]);
        let missing = dir.join("none");
        let error = read_text(&missing, &image).err().map(|e| e.to_string());
        assert_eq!(
            error,
            Some(format!(
                "{} is not installed: install the tesseract package and a language for it, \
                 such as tesseract-data-eng",
                missing.display()
            ))
        );
        let not_runnable = dir.join("plain.txt");
        std::fs::write(&not_runnable, "text")?;
        let error = read_text(&not_runnable, &image)
            .err()
            .map(|e| e.to_string());
        assert_eq!(
            error,
            Some(format!("cannot run {}", not_runnable.display()))
        );
        let failing = executable(
            &dir.join("failing"),
            "#!/bin/sh\necho 'bad data' >&2\nexit 1\n",
        )?;
        let error = read_text(&failing, &image).err().map(|e| e.to_string());
        assert_eq!(
            error,
            Some(format!(
                "{} failed (exit status: 1): bad data",
                failing.display()
            ))
        );
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
