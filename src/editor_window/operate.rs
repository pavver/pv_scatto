//! What the Image, Effects and Share entries do to the editor: picture operations as one undo
//! step each, the dialogs that ask for numbers first, the marks made of text, and the jobs that
//! print, mail, open or read the image off the window's thread.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use chrono::Local;

use super::editor::Editor;
use super::file_question::{FileAsk, Job, with_extension};
use super::form::{Form, Resize};
use super::menus::{ImageAction, Share};
use super::tool::Tool;
use super::view::Zoom;
use crate::clipboard;
use crate::editor::adjust::Adjustment;
use crate::editor::annotation::{Annotation, FontSpec};
use crate::editor::document::Edit;
use crate::editor::edge::EdgeEffect;
use crate::editor::picture::{Axis, Margins, Operation, Turn, apply};
use crate::editor::stamp::{Place, caption, date_stamp, watermark_text};
use crate::editor::style::{Color, Length, Opacity};
use crate::output::format::{self, Quality};
use crate::output::ocr::{TESSERACT, read_text};
use crate::output::pdf::pdf;
use crate::output::print::{Printed, print};
use crate::output::send::{self, Opened};
use crate::save::replace;

/// The extension of a PDF file.
pub const PDF: &str = "pdf";
/// The radius of rounded corners, in pixels.
const CORNER_RADIUS: u32 = 16;
/// The margin a new canvas size form starts with, in pixels.
const CANVAS_MARGIN: u32 = 20;
/// The border a new border form starts with, in pixels.
const FRAME_WIDTH: u32 = 6;
/// A watermark text is this part of the picture's width high, at least.
const WATERMARK_SHARE: f32 = 0.1;
/// How many characters of read text the toast shows.
const TEXT_PREVIEW: usize = 40;

/// The opacity a new watermark gets.
const WATERMARK_OPACITY: Opacity = match Opacity::percent(35) {
    Some(opacity) => opacity,
    None => panic!("an opacity is 1 to 100 %"),
};

/// What an entry of the Image or Effects menu does first.
enum Step {
    /// Changes the picture at once.
    Operate(Operation),
    /// Opens a dialog.
    Ask(Form),
    /// Asks for a file.
    File(FileAsk),
    /// Puts a date stamp on the picture.
    DateStamp,
}

/// What `action` does first on a picture of `size`.
fn step(action: ImageAction, size: crate::geometry::Size) -> Step {
    let operate = Step::Operate;
    let adjust = |adjustment| Step::Operate(Operation::Adjust(adjustment));
    match action {
        ImageAction::RotateRight => operate(Operation::Rotate(Turn::Right)),
        ImageAction::RotateLeft => operate(Operation::Rotate(Turn::Left)),
        ImageAction::RotateHalf => operate(Operation::Rotate(Turn::Half)),
        ImageAction::FlipHorizontal => operate(Operation::Flip(Axis::Horizontal)),
        ImageAction::FlipVertical => operate(Operation::Flip(Axis::Vertical)),
        ImageAction::DropShadow => operate(Operation::Edge(EdgeEffect::DropShadow)),
        ImageAction::RoundCorners => {
            operate(Operation::Edge(EdgeEffect::RoundCorners(CORNER_RADIUS)))
        }
        ImageAction::TornEdge => operate(Operation::Edge(EdgeEffect::TornEdge)),
        ImageAction::Grayscale => adjust(Adjustment::Grayscale),
        ImageAction::Invert => adjust(Adjustment::Invert),
        ImageAction::Sharpen => adjust(Adjustment::Sharpen),
        ImageAction::Resize => Step::Ask(Form::Resize(Resize::new(size))),
        ImageAction::CanvasSize => Step::Ask(Form::Canvas {
            margins: Margins::even(CANVAS_MARGIN),
            colour: Color::WHITE,
        }),
        ImageAction::Frame => Step::Ask(Form::Frame {
            width: FRAME_WIDTH,
            colour: Color::rgb(60, 60, 60),
            shadow: true,
        }),
        ImageAction::Light => Step::Ask(Form::Light {
            brightness: 0,
            contrast: 0,
        }),
        ImageAction::WatermarkText => Step::Ask(Form::WatermarkText {
            text: "DRAFT".to_owned(),
            opacity: WATERMARK_OPACITY,
        }),
        ImageAction::Caption => Step::Ask(Form::Caption {
            text: String::new(),
            place: Place::Bottom,
        }),
        ImageAction::WatermarkImage => Step::File(FileAsk::Watermark),
        ImageAction::DateStamp => Step::DateStamp,
    }
}

/// `path` ending in `.pdf`: added to a name without it, in place of another extension.
fn as_pdf(path: &Path) -> PathBuf {
    let pdf = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(PDF));
    if pdf {
        path.to_owned()
    } else {
        path.with_extension(PDF)
    }
}

impl Editor {
    /// Does what an entry of the Image or Effects menu asks: at once, or after its dialog or
    /// file chooser.
    pub fn image_action(&mut self, action: ImageAction) {
        self.finish_typing();
        match step(action, self.document().base().size()) {
            Step::Operate(operation) => self.operate(&operation),
            Step::Ask(form) => self.form = Some(form),
            Step::File(ask) => self.ask_file = Some(ask),
            Step::DateStamp => self.date_stamp(),
        }
    }

    /// Changes the whole picture by `operation`, the objects drawn in, as one undo step.
    pub fn operate(&mut self, operation: &Operation) {
        let changed = self
            .session
            .rendered(&self.fonts)
            .and_then(|image| apply(operation, &image));
        match changed {
            Ok(image) => self.new_picture(image, Vec::new()),
            Err(error) => self.fail("Cannot change the image", &error),
        }
    }

    /// Puts `image` and the objects `added` in place of the document, as one undo step.
    fn new_picture(&mut self, image: crate::image::RgbImage, added: Vec<Annotation>) {
        self.selected = None;
        self.apply(Edit::Picture(image, added));
        self.view.zoom = Zoom::Fit;
    }

    /// Applies the dialog's `form`.
    pub fn apply_form(&mut self, form: Form) {
        let done = match form {
            Form::WatermarkText { text, opacity } => self.watermark_text(&text, opacity),
            Form::Caption { text, place } => self.caption(&text, place),
            form => match form.operation() {
                Some(operation) => {
                    self.operate(&operation);
                    Ok(())
                }
                None => Err(anyhow::anyhow!("the new size has no pixels")),
            },
        };
        if let Err(error) = done {
            self.fail("Cannot change the image", &error);
        }
    }

    /// The font of the Text tool.
    fn text_font(&self) -> FontSpec {
        self.looks.get(Tool::Text).font
    }

    fn watermark_text(&mut self, text: &str, opacity: Opacity) -> Result<()> {
        let size = self.document().base().size();
        let mut font = self.text_font();
        let high = size.width() as f32 * WATERMARK_SHARE;
        font.size = Length::clamped(font.size.get().max(high));
        font.bold = true;
        let mark = watermark_text(size, text, font, opacity, &self.fonts)?;
        self.apply(Edit::Add(mark));
        Ok(())
    }

    fn caption(&mut self, text: &str, place: Place) -> Result<()> {
        let image = self.session.rendered(&self.fonts)?;
        let (grown, text) = caption(&image, text, self.text_font(), place, &self.fonts)?;
        self.new_picture(grown, vec![text]);
        Ok(())
    }

    fn date_stamp(&mut self) {
        let now = Local::now().format("%Y-%m-%d %H:%M").to_string();
        let size = self.document().base().size();
        match date_stamp(size, &now, self.text_font(), &self.fonts) {
            Ok(stamp) => self.apply(Edit::Add(stamp)),
            Err(error) => self.fail("Cannot stamp the date", &error),
        }
    }

    /// Lays the image in the file at `path` over the picture's bottom-right corner.
    pub fn watermark_image(&mut self, path: &Path) {
        match format::read(path) {
            Ok(mark) => self.operate(&Operation::Watermark(Arc::new(mark), WATERMARK_OPACITY)),
            Err(error) => self.fail("Cannot add the watermark", &error),
        }
    }

    /// Acts on the file `path` the file chooser gave for `ask`; a name typed without an
    /// extension gets the save format's, or `.pdf`.
    pub fn chosen(&mut self, ask: FileAsk, path: &Path) {
        let named = |extension: &str| with_extension(path, extension);
        match ask {
            FileAsk::SaveAs => self.save_as(&named(self.session.encoding().format.extension())),
            FileAsk::Pdf => self.save_pdf(&as_pdf(path)),
            FileAsk::Watermark => self.watermark_image(path),
        }
    }

    /// The JPEG quality of PDFs and prints.
    fn quality(&self) -> Quality {
        self.session.encoding().jpeg_quality
    }

    /// Saves the image as a one-page PDF at `path`.
    pub fn save_pdf(&mut self, path: &Path) {
        self.finish_typing();
        let written = self
            .session
            .rendered(&self.fonts)
            .and_then(|image| pdf(&image, self.quality()))
            .and_then(|file| replace(path, &file));
        match written {
            Ok(()) => self.tell(format!("Saved {}", path.display())),
            Err(error) => self.fail("Cannot save the PDF", &error),
        }
    }

    /// Does what an entry of the Share menu asks; slow work becomes a job for the window.
    pub fn share(&mut self, share: Share) {
        self.finish_typing();
        let job = match share {
            Share::Pdf => {
                self.ask_file = Some(FileAsk::Pdf);
                return;
            }
            Share::CopyPath => {
                self.copy_path();
                return;
            }
            Share::Print => self.print_job(),
            Share::ReadText => self.read_text_job(),
            Share::Email => self.file_job("Cannot email the image", |file| {
                send::email(&file)?;
                Ok("Opened a new message with the image attached".to_owned())
            }),
            Share::OpenWith => self.file_job("Cannot open the image", |file| {
                Ok(match send::open_with(&file)? {
                    Opened::Opened => format!("Opened {}", file.display()),
                    Opened::Cancelled => "Nothing opened".to_owned(),
                })
            }),
        };
        match job {
            Ok(job) => self.jobs.push(job),
            Err((what, error)) => self.fail(what, &error),
        }
    }

    fn print_job(&self) -> Result<Job, (&'static str, anyhow::Error)> {
        const FAILURE: &str = "Cannot print";
        let image = self
            .session
            .rendered(&self.fonts)
            .map_err(|error| (FAILURE, error))?;
        let (title, quality) = (self.session.title(), self.quality());
        Ok(Job {
            failure: FAILURE,
            work: Box::new(move || {
                Ok(match print(&pdf(&image, quality)?, &title)? {
                    Printed::Sent => "Sent to the printer".to_owned(),
                    Printed::Cancelled => "Printing cancelled".to_owned(),
                })
            }),
        })
    }

    fn read_text_job(&self) -> Result<Job, (&'static str, anyhow::Error)> {
        const FAILURE: &str = "Cannot read the text";
        let image = self
            .session
            .rendered(&self.fonts)
            .map_err(|error| (FAILURE, error))?;
        let server = self.session.server().to_owned();
        Ok(Job {
            failure: FAILURE,
            work: Box::new(move || {
                let text = read_text(Path::new(TESSERACT), &image)?;
                clipboard::hand_off_text(&server, &text)?;
                let preview: String = text.chars().take(TEXT_PREVIEW).collect();
                let more = if text.chars().count() > TEXT_PREVIEW {
                    "..."
                } else {
                    ""
                };
                Ok(format!("Copied the text: {preview}{more}"))
            }),
        })
    }

    /// A job running `work` on the image's shared file, saved first when needed.
    fn file_job(
        &mut self,
        failure: &'static str,
        work: impl FnOnce(PathBuf) -> Result<String> + Send + 'static,
    ) -> Result<Job, (&'static str, anyhow::Error)> {
        let file = self
            .session
            .shared_file(&self.fonts)
            .map_err(|error| (failure, error))?;
        Ok(Job {
            failure,
            work: Box::new(move || work(file)),
        })
    }

    fn copy_path(&mut self) {
        let copied = self.session.shared_file(&self.fonts).and_then(|file| {
            let path = file.display().to_string();
            clipboard::hand_off_text(self.session.server(), &path).map(|()| path)
        });
        match copied {
            Ok(path) => self.tell(format!("Copied {path}")),
            Err(error) => self.fail("Cannot copy the file path", &error),
        }
    }
}

#[cfg(test)]
mod tests {
    use emath::pos2;

    use super::*;
    use crate::editor::annotation::Kind;
    use crate::editor::fixtures::plain;
    use crate::editor_window::command::Command;
    use crate::geometry::Pixel;
    use crate::test_support::{Stub, scratch, size};

    fn editor(dir: &str, stub: Stub) -> Result<Editor> {
        crate::editor_window::editor::tests::editor_with(dir, stub)
    }

    fn draw_box(editor: &mut Editor) {
        editor.run(Command::Tool(Tool::Rectangle));
        editor.press(pos2(10.0, 10.0), 3.0);
        if let Some(gesture) = &mut editor.gesture {
            gesture.drag_to(pos2(50.0, 40.0));
        }
        editor.release();
    }

    #[test]
    fn a_rotation_draws_the_objects_in_and_undoes_in_one_step() -> Result<()> {
        let mut editor = editor("operate-rotate", Stub::Ready)?;
        draw_box(&mut editor);
        let before = editor.document().clone();
        editor.run(Command::Image(ImageAction::RotateRight));
        assert_eq!(editor.document().base().size(), size(100, 200));
        assert!(
            editor.document().objects().is_empty(),
            "drawn into the picture"
        );
        assert_eq!(editor.selected, None);
        assert_eq!(editor.view.zoom, Zoom::Fit);
        editor.run(Command::Undo);
        assert_eq!(editor.document(), &before);
        for action in [
            ImageAction::RotateLeft,
            ImageAction::RotateHalf,
            ImageAction::FlipHorizontal,
            ImageAction::FlipVertical,
            ImageAction::DropShadow,
            ImageAction::RoundCorners,
            ImageAction::TornEdge,
            ImageAction::Grayscale,
            ImageAction::Invert,
            ImageAction::Sharpen,
        ] {
            editor.run(Command::Image(action));
        }
        assert!(editor.toasts.open().is_empty(), "no entry failed");
        Ok(())
    }

    #[test]
    fn entries_that_need_numbers_open_their_dialog_and_apply_it() -> Result<()> {
        let mut editor = editor("operate-forms", Stub::Ready)?;
        editor.run(Command::Image(ImageAction::Resize));
        let Some(Form::Resize(mut resize)) = editor.form.take() else {
            anyhow::bail!("no resize dialog");
        };
        resize.set_percent(50.0);
        editor.apply_form(Form::Resize(resize));
        assert_eq!(editor.document().base().size(), size(100, 50));
        editor.run(Command::Image(ImageAction::CanvasSize));
        let canvas = editor
            .form
            .take()
            .ok_or_else(|| anyhow::anyhow!("no dialog"))?;
        editor.apply_form(canvas);
        assert_eq!(editor.document().base().size(), size(140, 90));
        for action in [ImageAction::Frame, ImageAction::Light] {
            editor.run(Command::Image(action));
            let form = editor
                .form
                .take()
                .ok_or_else(|| anyhow::anyhow!("no dialog"))?;
            editor.apply_form(form);
        }
        assert!(editor.document().base().size().width() > 140);
        editor.run(Command::Image(ImageAction::WatermarkImage));
        assert_eq!(editor.ask_file, Some(FileAsk::Watermark));
        assert!(editor.toasts.open().is_empty());
        Ok(())
    }

    #[test]
    fn text_marks_are_objects_and_a_caption_grows_the_picture() -> Result<()> {
        let mut editor = editor("operate-text", Stub::Ready)?;
        editor.run(Command::Image(ImageAction::DateStamp));
        assert_eq!(editor.document().objects().len(), 1);
        editor.run(Command::Image(ImageAction::WatermarkText));
        let form = editor
            .form
            .take()
            .ok_or_else(|| anyhow::anyhow!("no dialog"))?;
        editor.apply_form(form);
        let mark = editor
            .document()
            .objects()
            .last()
            .map(|o| o.annotation.clone());
        assert!(mark.is_some_and(|m| m.opacity == WATERMARK_OPACITY));
        editor.run(Command::Image(ImageAction::Caption));
        let Some(Form::Caption { place, .. }) = editor.form.take() else {
            anyhow::bail!("no caption dialog");
        };
        editor.apply_form(Form::Caption {
            text: String::new(),
            place,
        });
        assert_eq!(editor.toasts.open().len(), 1, "an empty caption is refused");
        editor.apply_form(Form::Caption {
            text: "Figure 1".to_owned(),
            place,
        });
        assert!(editor.document().base().size().height() > 100);
        let objects = editor.document().objects();
        assert_eq!(
            objects.len(),
            1,
            "the stamps are drawn in, the caption is new"
        );
        assert!(matches!(objects[0].annotation.kind, Kind::Text(_)));
        Ok(())
    }

    #[test]
    fn a_watermark_image_comes_from_a_file() -> Result<()> {
        let dir = scratch("operate-watermark")?;
        std::fs::create_dir_all(&dir)?;
        let mark = dir.join("mark.png");
        std::fs::write(&mark, crate::save::encode_png(&plain(20, 20, [0, 0, 0]))?)?;
        let mut editor = editor("operate-watermark-editor", Stub::Ready)?;
        editor.watermark_image(&mark);
        let corner = editor.document().base().pixel(Pixel { x: 170, y: 80 });
        assert!(corner.is_some_and(|p| p[0] < 250), "{corner:?}");
        editor.watermark_image(&dir.join("none.png"));
        assert_eq!(editor.toasts.open().len(), 1);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_pdf_is_saved_where_asked() -> Result<()> {
        let dir = scratch("operate-pdf")?;
        let mut editor = editor("operate-pdf-editor", Stub::Ready)?;
        editor.run(Command::Share(Share::Pdf));
        assert_eq!(editor.ask_file, Some(FileAsk::Pdf));
        let path = dir.join("shot.pdf");
        editor.save_pdf(&path);
        assert!(std::fs::read(&path)?.starts_with(b"%PDF-1.4"));
        assert!(editor.session.would_lose(), "a PDF is not the image saved");
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_chosen_file_gets_its_extension_and_is_written() -> Result<()> {
        let dir = scratch("operate-chosen")?;
        std::fs::create_dir_all(&dir)?;
        let mut editor = editor("operate-chosen-editor", Stub::Ready)?;
        editor.chosen(FileAsk::Pdf, &dir.join("page"));
        assert!(dir.join("page.pdf").is_file());
        editor.chosen(FileAsk::Pdf, &dir.join("other.png"));
        assert!(dir.join("other.pdf").is_file() && !dir.join("other.png").exists());
        assert_eq!(as_pdf(Path::new("/x/a.PDF")), PathBuf::from("/x/a.PDF"));
        editor.chosen(FileAsk::SaveAs, &dir.join("shot"));
        assert!(dir.join("shot.png").is_file());
        editor.chosen(FileAsk::SaveAs, &dir.join("shot.bmp"));
        assert!(dir.join("shot.bmp").is_file());
        let mark = dir.join("mark.png");
        std::fs::write(&mark, crate::save::encode_png(&plain(20, 20, [0, 0, 0]))?)?;
        editor.chosen(FileAsk::Watermark, &mark);
        assert!(
            editor.session.unsaved(),
            "the watermark changed the picture"
        );
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn copy_path_saves_first_and_copies_where() -> Result<()> {
        let mut editor = editor("operate-path", Stub::Ready)?;
        editor.run(Command::Share(Share::CopyPath));
        assert!(!editor.session.would_lose(), "saved to have a path");
        assert_eq!(editor.toasts.open().len(), 1);
        let mut failing = self::editor("operate-path-fails", Stub::Fails)?;
        failing.run(Command::Share(Share::CopyPath));
        assert_eq!(failing.toasts.open().len(), 1);
        Ok(())
    }

    #[test]
    fn mail_open_print_and_read_become_jobs() -> Result<()> {
        let mut editor = editor("operate-jobs", Stub::Ready)?;
        for share in [Share::Email, Share::OpenWith, Share::Print, Share::ReadText] {
            editor.run(Command::Share(share));
        }
        let failures: Vec<_> = editor.jobs.iter().map(|job| job.failure).collect();
        assert_eq!(
            failures,
            [
                "Cannot email the image",
                "Cannot open the image",
                "Cannot print",
                "Cannot read the text"
            ]
        );
        assert!(
            !editor.session.would_lose(),
            "mail and Open with need the file saved"
        );
        Ok(())
    }
}
