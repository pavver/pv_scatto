//! A question for a file asked off the window's thread, so the window keeps drawing while the
//! portal's file chooser is open; the answer is picked up by a later frame.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use anyhow::{Result, anyhow};
use eframe::egui::Context;

use crate::save::PNG;

/// What the file chooser answered: a file, or none when the user cancelled.
pub type Answer = Result<Option<PathBuf>>;

/// A file question waiting for its answer.
pub struct FileQuestion {
    answer: Receiver<Answer>,
}

impl FileQuestion {
    /// Asks `question` on a thread of its own and wakes the window `ctx` when it is answered.
    pub fn ask(ctx: &Context, question: impl FnOnce() -> Answer + Send + 'static) -> Self {
        let (send, answer) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            // A closed window has dropped the question; nobody waits for the answer then.
            if send.send(question()).is_ok() {
                ctx.request_repaint();
            }
        });
        Self { answer }
    }

    /// The answer, once it has come.
    pub fn answer(&self) -> Option<Answer> {
        match self.answer.try_recv() {
            Ok(answer) => Some(answer),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(anyhow!("the file chooser stopped"))),
        }
    }
}

/// `path` as a PNG file: a name typed without an extension gets `.png`.
pub fn as_png(path: &Path) -> PathBuf {
    match path.extension() {
        Some(_) => path.to_owned(),
        None => path.with_extension(PNG),
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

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
    fn a_question_that_dies_answers_with_an_error() -> Result<()> {
        let ctx = Context::default();
        let dead = FileQuestion::ask(&ctx, || panic!("the chooser crashed"));
        let error = wait(&dead)?.err().map(|e| e.to_string());
        assert_eq!(error, Some("the file chooser stopped".to_owned()));
        Ok(())
    }

    #[test]
    fn a_name_without_an_extension_becomes_a_png() {
        assert_eq!(as_png(Path::new("/x/shot")), PathBuf::from("/x/shot.png"));
        assert_eq!(as_png(Path::new("/x/a.png")), PathBuf::from("/x/a.png"));
        assert_eq!(as_png(Path::new("/x/a.jpg")), PathBuf::from("/x/a.jpg"));
    }
}
