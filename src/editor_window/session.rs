//! The document open in an editor window with its history, where it came from and where it was
//! saved: Save, Save as, Save project and Copy, and whether there are unsaved changes.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::editor::document::Document;
use crate::editor::fonts::Fonts;
use crate::editor::history::History;
use crate::editor::project::Contents;
use crate::editor::render::render;
use crate::editor::{output, project};
use crate::image::RgbImage;
use crate::output::format::Encoding;
use crate::save::file_name;

/// A document as it was opened, and the files it came from.
#[derive(Debug, PartialEq)]
pub struct Opened {
    pub document: Document,
    /// The plain image it was opened from; Save writes it back.
    pub image_file: Option<PathBuf>,
    /// The project file it was opened from; Save project writes it back.
    pub project_file: Option<PathBuf>,
}

impl Opened {
    /// A fresh capture: no file yet.
    pub fn capture(document: Document) -> Self {
        Self {
            document,
            image_file: None,
            project_file: None,
        }
    }

    /// The bytes of the image `file` read from `path`: a plain image or a project.
    pub fn file(path: &Path, file: &[u8]) -> Result<Self> {
        let open = || -> Result<Self> {
            let path = Some(path.to_owned());
            Ok(match project::read_any(file)? {
                Contents::Project(document) => Self {
                    document,
                    image_file: None,
                    project_file: path,
                },
                Contents::Image(document) => Self {
                    document,
                    image_file: path,
                    project_file: None,
                },
            })
        };
        open().with_context(|| format!("cannot open {}", path.display()))
    }

    /// The file at `path`.
    pub fn path(path: &Path) -> Result<Self> {
        let file =
            std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
        Self::file(path, &file)
    }
}

/// Where the editor saves and how it copies.
#[derive(Clone, Debug)]
pub struct Outputs {
    /// The screenshot folder, for files that have no name yet.
    pub folder: PathBuf,
    /// The pv_scatto executable that serves the clipboard.
    pub server: PathBuf,
    /// The format of files that have no name yet, and the JPEG quality.
    pub encoding: Encoding,
}

/// The open document, its history and its files.
pub struct Session {
    pub history: History,
    /// The document as last opened or saved; any other is unsaved.
    saved: Document,
    /// Whether the image is kept anywhere: in a file, or on the clipboard. A fresh capture is
    /// not, until it is saved or copied.
    kept: bool,
    image_file: Option<PathBuf>,
    project_file: Option<PathBuf>,
    outputs: Outputs,
}

impl Session {
    pub fn new(opened: Opened, outputs: Outputs) -> Self {
        Self {
            kept: opened.image_file.is_some() || opened.project_file.is_some(),
            saved: opened.document.clone(),
            history: History::new(opened.document),
            image_file: opened.image_file,
            project_file: opened.project_file,
            outputs,
        }
    }

    pub fn document(&self) -> &Document {
        self.history.document()
    }

    /// How new files are written.
    pub fn encoding(&self) -> Encoding {
        self.outputs.encoding
    }

    /// Whether the document changed since it was opened or last saved.
    pub fn unsaved(&self) -> bool {
        self.saved != *self.document()
    }

    /// Whether closing would lose something: unsaved changes, or a capture never kept.
    pub fn would_lose(&self) -> bool {
        self.unsaved() || !self.kept
    }

    /// The window title: the file name, or a new capture, marked when unsaved.
    pub fn title(&self) -> String {
        let name = self
            .image_file
            .as_ref()
            .or(self.project_file.as_ref())
            .and_then(|path| path.file_name())
            .map_or_else(
                || "New capture".to_owned(),
                |name| name.to_string_lossy().into_owned(),
            );
        let mark = if self.unsaved() { "*" } else { "" };
        format!("{mark}{name} - pv_scatto")
    }

    /// The file name Save as proposes: the image's own name, else a new capture's name for
    /// `stamp` in the save format.
    pub fn proposed_name(&self, stamp: &str) -> String {
        self.image_file
            .as_ref()
            .and_then(|path| path.file_name())
            .map_or_else(
                || file_name(stamp, 0, self.outputs.encoding.format.extension()),
                |name| name.to_string_lossy().into_owned(),
            )
    }

    /// The pv_scatto executable that serves the clipboard.
    pub fn server(&self) -> &Path {
        &self.outputs.server
    }

    /// The finished image: the document with its objects drawn in.
    pub fn rendered(&self, fonts: &Fonts) -> Result<RgbImage> {
        Ok(render(self.document(), fonts)?.image)
    }

    /// Saves the image: over the image file it came from or was saved as; a project opened and not
    /// saved as an image since saves as that project; else a new file in the screenshot folder.
    /// Returns where.
    pub fn save(&mut self, fonts: &Fonts) -> Result<PathBuf> {
        if self.image_file.is_none() && self.project_file.is_some() {
            return self.save_project(fonts);
        }
        let image = self.rendered(fonts)?;
        let path = match &self.image_file {
            Some(path) => {
                output::save_as(&image, path, self.outputs.encoding.jpeg_quality)?;
                path.clone()
            }
            None => output::save_in(&image, &self.outputs.folder, self.outputs.encoding)?,
        };
        self.image_file = Some(path.clone());
        self.mark_saved();
        Ok(path)
    }

    fn mark_saved(&mut self) {
        self.saved = self.document().clone();
        self.kept = true;
    }

    /// A file holding the image as it is now, to hand to another program: the file it was
    /// opened from or saved to while nothing changed since, else the file Save writes.
    pub fn shared_file(&mut self, fonts: &Fonts) -> Result<PathBuf> {
        if !self.unsaved()
            && let Some(file) = self.image_file.as_ref().or(self.project_file.as_ref())
        {
            return Ok(file.clone());
        }
        self.save(fonts)
    }

    /// Saves the image as `path`, in the format its extension names, which Save then writes.
    pub fn save_as(&mut self, fonts: &Fonts, path: &Path) -> Result<()> {
        let quality = self.outputs.encoding.jpeg_quality;
        output::save_as(&self.rendered(fonts)?, path, quality)?;
        self.image_file = Some(path.to_owned());
        self.mark_saved();
        Ok(())
    }

    /// Saves the project, with every object still editable: over the project it came from or
    /// was saved as, else as a new `.pvs.png` in the screenshot folder. Returns where.
    pub fn save_project(&mut self, fonts: &Fonts) -> Result<PathBuf> {
        let image = self.rendered(fonts)?;
        let path = match &self.project_file {
            Some(path) => {
                project::save(path, self.document(), &image)?;
                path.clone()
            }
            None => project::save_in(&self.outputs.folder, self.document(), &image)?,
        };
        self.project_file = Some(path.clone());
        self.mark_saved();
        Ok(path)
    }

    /// Shows the image in a pin window of its own.
    pub fn pin(&self, fonts: &Fonts) -> Result<()> {
        crate::tools::pin::hand_off(&self.outputs.server, &self.rendered(fonts)?)
    }

    /// Puts the image on the clipboard.
    pub fn copy(&mut self, fonts: &Fonts) -> Result<()> {
        output::copy(&self.rendered(fonts)?, &self.outputs.server)?;
        self.kept = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use emath::pos2;

    use super::*;
    use crate::editor::document::Edit;
    use crate::editor::fixtures::{counting, fonts, line, opaque};
    use crate::save::{decode_png, encode_png};
    use crate::test_support::{Stub, scratch, stub_server};

    fn session(dir: &Path, opened: Opened, stub: Stub) -> Result<Session> {
        let outputs = Outputs {
            folder: dir.to_owned(),
            server: stub_server(stub)?,
            encoding: Encoding::default(),
        };
        Ok(Session::new(opened, outputs))
    }

    fn draw(session: &mut Session) -> Result<()> {
        session
            .history
            .apply(Edit::Add(opaque(line(pos2(0.0, 0.0), pos2(3.0, 2.0)))))?;
        Ok(())
    }

    #[test]
    fn a_capture_is_saved_once_as_a_new_file_and_then_over_it() -> Result<()> {
        let dir = scratch("session-save")?;
        let mut session = session(
            &dir,
            Opened::capture(Document::new(counting())),
            Stub::Ready,
        )?;
        assert!(!session.unsaved());
        assert!(session.would_lose(), "a capture is in no file yet");
        assert_eq!(session.title(), "New capture - pv_scatto");
        draw(&mut session)?;
        assert!(session.unsaved());
        assert_eq!(session.title(), "*New capture - pv_scatto");
        let first = session.save(fonts())?;
        assert_eq!(first.parent(), Some(dir.as_path()));
        let name = first.to_string_lossy();
        assert!(
            name.ends_with(".png") && !name.ends_with(".pvs.png"),
            "{name}"
        );
        assert!(!session.unsaved() && !session.would_lose());
        let rendered = render(session.document(), fonts())?.image;
        assert_eq!(decode_png(&std::fs::read(&first)?)?, rendered);
        draw(&mut session)?;
        assert_eq!(
            session.save(fonts())?,
            first,
            "Save writes the same file again"
        );
        assert_eq!(std::fs::read_dir(&dir)?.count(), 1);
        let name = first.file_name().map(|n| n.to_string_lossy().into_owned());
        assert_eq!(
            session.title(),
            format!("{} - pv_scatto", name.unwrap_or_default())
        );
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn save_as_names_the_file_save_writes() -> Result<()> {
        let dir = scratch("session-save-as")?;
        let mut session = session(
            &dir,
            Opened::capture(Document::new(counting())),
            Stub::Ready,
        )?;
        assert_eq!(
            session.proposed_name("2026-01-02_03-04-05"),
            "pv_scatto_2026-01-02_03-04-05.png"
        );
        draw(&mut session)?;
        let chosen = dir.join("mine.png");
        session.save_as(fonts(), &chosen)?;
        assert!(!session.unsaved());
        draw(&mut session)?;
        assert_eq!(session.save(fonts())?, chosen);
        assert!(session.save_as(fonts(), &dir.join("mine.xcf")).is_err());
        assert_eq!(session.proposed_name("stamp"), "mine.png");
        session.save_as(fonts(), &dir.join("mine.jpg"))?;
        assert_eq!(session.proposed_name("stamp"), "mine.jpg");
        draw(&mut session)?;
        assert_eq!(
            session.save(fonts())?,
            dir.join("mine.jpg"),
            "Save keeps the JPEG"
        );
        let jpeg = std::fs::read(dir.join("mine.jpg"))?;
        assert_eq!(jpeg.get(..2), Some(&[0xff, 0xd8][..]));
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_capture_saves_in_the_save_format_and_a_jpeg_opens_as_its_own_file() -> Result<()> {
        let dir = scratch("session-save-format")?;
        let mut session = session(
            &dir,
            Opened::capture(Document::new(counting())),
            Stub::Ready,
        )?;
        session.outputs.encoding.format = crate::output::format::Format::Jpeg;
        assert_eq!(session.proposed_name("S"), "pv_scatto_S.jpg");
        let saved = session.save(fonts())?;
        assert_eq!(saved.extension(), Some(std::ffi::OsStr::new("jpg")));
        let opened = Opened::path(&saved)?;
        assert_eq!(opened.image_file.as_deref(), Some(saved.as_path()));
        assert_eq!(opened.document.base().size(), counting().size());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_project_saves_and_reopens_with_its_objects() -> Result<()> {
        let dir = scratch("session-project")?;
        let mut session = session(
            &dir,
            Opened::capture(Document::new(counting())),
            Stub::Ready,
        )?;
        draw(&mut session)?;
        let path = session.save_project(fonts())?;
        assert!(path.to_string_lossy().ends_with(".pvs.png"));
        let opened = Opened::path(&path)?;
        assert_eq!(&opened.document, session.document());
        assert_eq!(opened.project_file.as_deref(), Some(path.as_path()));
        assert_eq!(opened.image_file, None);
        let mut reopened = Session::new(opened, session.outputs.clone());
        draw(&mut reopened)?;
        assert_eq!(
            reopened.save_project(fonts())?,
            path,
            "over the project it came from"
        );
        draw(&mut reopened)?;
        assert_eq!(
            reopened.save(fonts())?,
            path,
            "Save keeps an opened project a project"
        );
        assert!(!reopened.would_lose());
        assert_eq!(Opened::path(&path)?.document, *reopened.document());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_plain_png_opens_as_its_own_image_file() -> Result<()> {
        let dir = scratch("session-open-png")?;
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("shot.png");
        std::fs::write(&path, encode_png(&counting())?)?;
        let opened = Opened::path(&path)?;
        assert_eq!(opened.document, Document::new(counting()));
        assert_eq!(opened.image_file.as_deref(), Some(path.as_path()));
        assert_eq!(opened.project_file, None);
        let session = self::session(&dir, opened, Stub::Ready)?;
        assert!(!session.would_lose(), "an opened file is kept");
        let missing = Opened::path(&dir.join("none.png"))
            .err()
            .map(|e| e.to_string());
        assert_eq!(
            missing,
            Some(format!("cannot read {}", dir.join("none.png").display()))
        );
        let error = Opened::file(&path, b"junk").err().map(|e| format!("{e:#}"));
        assert_eq!(
            error,
            Some(format!(
                "cannot open {}: this is not an image pv_scatto opens (PNG, JPEG, WebP, BMP, GIF, \
                 TIFF): The image format could not be determined",
                path.display()
            ))
        );
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn the_shared_file_is_the_saved_one_or_a_new_save() -> Result<()> {
        let dir = scratch("session-shared")?;
        let mut session = session(
            &dir,
            Opened::capture(Document::new(counting())),
            Stub::Ready,
        )?;
        let first = session.shared_file(fonts())?;
        assert_eq!(
            first.parent(),
            Some(dir.as_path()),
            "a capture is saved first"
        );
        assert_eq!(
            session.shared_file(fonts())?,
            first,
            "and then shared as it is"
        );
        assert_eq!(std::fs::read_dir(&dir)?.count(), 1);
        draw(&mut session)?;
        assert_eq!(session.shared_file(fonts())?, first);
        assert!(!session.unsaved(), "a change is saved before sharing");
        assert_eq!(
            decode_png(&std::fs::read(&first)?)?,
            session.rendered(fonts())?
        );
        assert_eq!(session.server(), session.outputs.server.as_path());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_pin_that_cannot_start_says_why() -> Result<()> {
        let dir = scratch("session-pin")?;
        let opened = Opened::capture(Document::new(counting()));
        let error = session(&dir, opened, Stub::Fails)?.pin(fonts()).err();
        assert_eq!(error.map(|e| e.to_string()), Some("boom".to_owned()));
        Ok(())
    }

    #[test]
    fn copy_hands_the_rendered_image_to_the_clipboard() -> Result<()> {
        let dir = scratch("session-copy")?;
        let mut session = session(
            &dir,
            Opened::capture(Document::new(counting())),
            Stub::Ready,
        )?;
        session.copy(fonts())?;
        assert!(!session.would_lose(), "a copied capture is kept");
        draw(&mut session)?;
        assert!(
            session.unsaved() && session.would_lose(),
            "a copy is not a save"
        );
        let mut failing = self::session(
            &dir,
            Opened::capture(Document::new(counting())),
            Stub::Fails,
        )?;
        let error = failing.copy(fonts()).err().map(|e| e.to_string());
        assert_eq!(error, Some("boom".to_owned()));
        assert!(failing.would_lose());
        assert!(!dir.exists(), "copying writes no file");
        Ok(())
    }
}
