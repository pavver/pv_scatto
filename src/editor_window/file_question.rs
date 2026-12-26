//! Work done off the window's thread, so the window keeps drawing meanwhile: a question to the
//! portal's file chooser, or a job such as printing or reading text; the answer is picked up by
//! a later frame.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use anyhow::{Result, anyhow};
use eframe::egui::Context;

/// What the file chooser answered: a file, or none when the user cancelled.
pub type Answer = Result<Option<PathBuf>>;

/// Work running on a thread of its own until its answer comes.
pub struct Waiting<T> {
    answer: Receiver<Result<T>>,
    /// What to say when the thread ends without an answer.
    stopped: &'static str,
}

/// A file question waiting for its answer.
pub type FileQuestion = Waiting<Option<PathBuf>>;

impl<T: Send + 'static> Waiting<T> {
    /// Runs `work` on a thread of its own and wakes the window `ctx` when it is done; `stopped`
    /// is the error when the thread dies first.
    pub fn start(
        ctx: &Context,
        stopped: &'static str,
        work: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Self {
        let (send, answer) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            // A closed window has dropped the work; nobody waits for the answer then.
            if send.send(work()).is_ok() {
                ctx.request_repaint();
            }
        });
        Self { answer, stopped }
    }

    /// The answer, once it has come.
    pub fn answer(&self) -> Option<Result<T>> {
        match self.answer.try_recv() {
            Ok(answer) => Some(answer),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(anyhow!(self.stopped))),
        }
    }
}

impl FileQuestion {
    /// Asks `question` on a thread of its own and wakes the window `ctx` when it is answered.
    pub fn ask(ctx: &Context, question: impl FnOnce() -> Answer + Send + 'static) -> Self {
        Self::start(ctx, "the file chooser stopped", question)
    }
}

/// What a file is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileAsk {
    /// Where to save the image.
    SaveAs,
    /// Where to save the image as a PDF.
    Pdf,
    /// An image to lay over the picture as a watermark.
    Watermark,
}

impl FileAsk {
    /// What the error toast starts with when the file chooser fails.
    pub fn failure(self) -> &'static str {
        match self {
            Self::SaveAs => "Cannot save",
            Self::Pdf => "Cannot save the PDF",
            Self::Watermark => "Cannot add the watermark",
        }
    }
}

/// Work for a thread of its own that ends in a sentence for the user.
pub struct Job {
    /// What the error toast starts with when the work fails.
    pub failure: &'static str,
    pub work: Box<dyn FnOnce() -> Result<String> + Send>,
}

/// `path` as the user typed it, or with `extension` when it was typed without one.
pub fn with_extension(path: &Path, extension: &str) -> PathBuf {
    match path.extension() {
        Some(_) => path.to_owned(),
        None => path.with_extension(extension),
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::output::format::Format;

    fn wait(question: &FileQuestion) -> Result<Answer> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if let Some(answer) = question.answer() {
                return Ok(answer);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Err(anyhow!("no answer"))
    }

    #[test]
    fn the_answer_comes_back_to_a_later_frame() -> Result<()> {
        let ctx = Context::default();
        let chosen = FileQuestion::ask(&ctx, || Ok(Some(PathBuf::from("/x/a.png"))));
        assert_eq!(wait(&chosen)??, Some(PathBuf::from("/x/a.png")));
        let cancelled = FileQuestion::ask(&ctx, || Ok(None));
        assert_eq!(wait(&cancelled)??, None);
        let failed = FileQuestion::ask(&ctx, || Err(anyhow!("no portal")));
        let error = wait(&failed)?.err().map(|e| e.to_string());
        assert_eq!(error, Some("no portal".to_owned()));
        Ok(())
    }

    #[test]
    fn each_file_question_names_its_failure() {
        assert_eq!(FileAsk::SaveAs.failure(), "Cannot save");
        assert_eq!(FileAsk::Pdf.failure(), "Cannot save the PDF");
        assert_eq!(FileAsk::Watermark.failure(), "Cannot add the watermark");
    }

    #[test]
    fn a_job_answers_with_its_sentence() -> Result<()> {
        let ctx = Context::default();
        let job = Waiting::start(&ctx, "the job stopped", || Ok("done".to_owned()));
        let start = Instant::now();
        let mut answer = None;
        while answer.is_none() && start.elapsed() < Duration::from_secs(5) {
            answer = job.answer();
        }
        assert_eq!(answer.transpose()?, Some("done".to_owned()));
        let dead: Waiting<String> = Waiting::start(&ctx, "the job stopped", || panic!("crash"));
        let start = Instant::now();
        let mut answer = None;
        while answer.is_none() && start.elapsed() < Duration::from_secs(5) {
            answer = dead.answer();
        }
        let error = answer.and_then(|a| a.err()).map(|e| e.to_string());
        assert_eq!(error.as_deref(), Some("the job stopped"));
        Ok(())
    }

    #[test]
    fn a_question_that_dies_answers_with_an_error() -> Result<()> {
        let ctx = Context::default();
        let dead = FileQuestion::ask(&ctx, || panic!("the chooser crashed"));
        let error = wait(&dead)?.err().map(|e| e.to_string());
        assert_eq!(error, Some("the file chooser stopped".to_owned()));
        Ok(())
    }

    #[test]
    fn a_name_without_an_extension_gets_the_save_format() {
        assert_eq!(
            with_extension(Path::new("/x/shot"), Format::Png.extension()),
            PathBuf::from("/x/shot.png")
        );
        assert_eq!(
            with_extension(Path::new("/x/shot"), Format::Jpeg.extension()),
            PathBuf::from("/x/shot.jpg")
        );
        assert_eq!(
            with_extension(Path::new("/x/a.png"), Format::Gif.extension()),
            PathBuf::from("/x/a.png")
        );
        assert_eq!(
            with_extension(Path::new("/x/a.jpg"), Format::Png.extension()),
            PathBuf::from("/x/a.jpg")
        );
    }
}
