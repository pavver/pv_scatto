//! The editor's state behind the window: the session, the tool and its looks, the selection, the
//! drag or text in progress, the view, and what each command does to them.

use anyhow::Result;
use emath::{Pos2, vec2};
use operator_ui_egui::components::toast::{Toasts, Tone};

use super::command::Command;
use super::file_question::{FileAsk, Job};
use super::form::Form;
use super::gesture::{Draft, Gesture, Press, Preview, Typing, press, previewed};
use super::look::{Look, Looks};
use super::session::Session;
use super::tool::Tool;
use super::view::{Frame, View, Zoom};
use crate::editor::document::{Document, Edit, ObjectId};
use crate::editor::fonts::Fonts;

/// How much one zoom step changes the zoom.
pub const ZOOM_STEP: f32 = 1.25;
/// How far a duplicate lands from its original, in image pixels.
const DUPLICATE_OFFSET: f32 = 10.0;

/// What the toolbar and the panel show, and what the canvas edits.
pub struct Editor {
    pub session: Session,
    pub fonts: Fonts,
    /// The installed font families, by name.
    pub families: Vec<String>,
    pub looks: Looks,
    pub tool: Tool,
    pub selected: Option<ObjectId>,
    pub gesture: Option<Gesture>,
    pub draft: Option<Draft>,
    pub view: View,
    pub toasts: Toasts,
    /// The last frame's mapping, for zoom commands from the keyboard and toolbar.
    pub frame: Option<Frame>,
    /// Screen pixels per point of the window.
    pub ppp: f32,
    /// A file was asked for (Save as, Save as PDF, a watermark); the window opens the file
    /// chooser.
    pub ask_file: Option<FileAsk>,
    /// The dialog of an Image or Effects entry, while it is open.
    pub form: Option<Form>,
    /// Work started by the Share menu, for the window to run off its thread.
    pub jobs: Vec<Job>,
}

impl Editor {
    pub fn new(session: Session, fonts: Fonts) -> Self {
        let families = fonts.families().into_iter().map(|f| f.name).collect();
        Self {
            session,
            fonts,
            families,
            looks: Looks::default(),
            tool: Tool::Select,
            selected: None,
            gesture: None,
            draft: None,
            view: View::default(),
            toasts: Toasts::default(),
            frame: None,
            ppp: 1.0,
            ask_file: None,
            form: None,
            jobs: Vec::new(),
        }
    }

    pub fn document(&self) -> &Document {
        self.session.document()
    }

    /// Applies `edit` as one undo step; a new object becomes the selection. A failure is shown.
    pub fn apply(&mut self, edit: Edit) {
        match self.session.history.apply(edit) {
            Ok(Some(made)) => self.selected = Some(made),
            Ok(None) => {}
            Err(error) => self.fail("Cannot change the image", &error),
        }
    }

    /// Shows `error` as an error toast after `what`.
    pub fn fail(&mut self, what: &str, error: &anyhow::Error) {
        self.toasts
            .message(Tone::Error, format!("{what}: {error:#}"));
    }

    /// Drops a selection whose object is gone, as after an undo.
    pub fn forget_missing(&mut self) {
        if self
            .selected
            .is_some_and(|id| self.document().object(id).is_none())
        {
            self.selected = None;
        }
    }

    /// The tool whose look the panel shows, and that look: the text being typed, else the
    /// selected object, else the current tool.
    pub fn styled(&self) -> (Tool, Look, String) {
        if let Some(draft) = &self.draft {
            let look = self.looks.get(Tool::Text).read(&draft.object());
            return (Tool::Text, look, "Text".to_owned());
        }
        if let Some(object) = self.selected.and_then(|id| self.document().object(id)) {
            let tool = Tool::of(&object.annotation.kind);
            let look = self.looks.get(tool).read(&object.annotation);
            return (
                tool,
                look,
                format!("Selected {}", tool.name().to_lowercase()),
            );
        }
        (
            self.tool,
            self.looks.get(self.tool),
            self.tool.name().to_owned(),
        )
    }

    /// The panel changed the look of `tool` to `look`: the tool keeps it, and the text being
    /// typed or the selected object takes it.
    pub fn restyle(&mut self, tool: Tool, look: Look) {
        if let Some(draft) = &mut self.draft {
            if let crate::editor::annotation::Kind::Text(text) = look.restyle(&draft.object()).kind
            {
                draft.text = text;
                draft.opacity = look.opacity;
            }
        } else if let Some(id) = self.selected
            && let Some(object) = self.document().object(id)
        {
            let restyled = look.restyle(&object.annotation);
            if restyled != object.annotation {
                self.apply(Edit::Replace(id, restyled));
            }
        }
        self.looks.set(tool, look);
    }

    /// What is shown in place of the document's own state now, if anything.
    pub fn preview(&self) -> Option<Preview> {
        if let Some(gesture) = &self.gesture {
            let tool = match gesture {
                Gesture::Draw { tool, .. } => *tool,
                Gesture::Hold { .. } => self.tool,
            };
            return gesture.preview(self.document(), &self.looks.get(tool));
        }
        self.draft.as_ref().and_then(Draft::preview)
    }

    /// The document as the canvas shows it: with the preview applied.
    pub fn shown(&self) -> Result<Document> {
        match self.preview() {
            Some(preview) => previewed(self.document(), &preview),
            None => Ok(self.document().clone()),
        }
    }

    /// A press on the canvas at the image point `pos`, `reach` image pixels wide.
    pub fn press(&mut self, pos: Pos2, reach: f32) {
        self.finish_typing();
        match press(
            self.document(),
            &self.fonts,
            self.tool,
            self.selected,
            pos,
            reach,
        ) {
            Ok(Press::Drag(gesture)) => {
                if let Some(id) = gesture.held() {
                    self.selected = Some(id);
                }
                self.gesture = Some(gesture);
            }
            Ok(Press::Deselect) => self.selected = None,
            Ok(Press::Type(typing)) => self.start_typing(typing),
            Err(error) => self.fail("Cannot pick an object", &error),
        }
    }

    /// Starts typing into a text.
    pub fn start_typing(&mut self, typing: Typing) {
        self.selected = match typing {
            Typing::Existing(id) => Some(id),
            Typing::New(_) => None,
        };
        self.draft = Draft::start(self.document(), typing, &self.looks.get(Tool::Text));
    }

    /// Ends typing: the text goes into the document as one edit.
    pub fn finish_typing(&mut self) {
        if let Some(draft) = self.draft.take()
            && let Some(edit) = draft.finish(self.document())
        {
            let removed = matches!(edit, Edit::Remove(_));
            self.apply(edit);
            if removed {
                self.selected = None;
            }
        }
    }

    /// The pointer was released: the drag ends in one edit.
    pub fn release(&mut self) {
        let Some(gesture) = self.gesture.take() else {
            return;
        };
        let tool = match &gesture {
            Gesture::Draw { tool, .. } => *tool,
            Gesture::Hold { .. } => self.tool,
        };
        if let Some(edit) = gesture.finish(self.document(), &self.looks.get(tool)) {
            let crop = matches!(edit, Edit::Crop(_));
            self.apply(edit);
            if crop {
                self.selected = None;
                self.view.zoom = Zoom::Fit;
            }
        }
    }

    /// Does what `command` asks.
    pub fn run(&mut self, command: Command) {
        match command {
            Command::Tool(tool) => {
                self.finish_typing();
                self.tool = tool;
            }
            Command::Undo => self.undo(),
            Command::Redo => {
                self.session.history.redo();
                self.forget_missing();
            }
            Command::Escape => self.escape(),
            Command::Delete => self.delete(),
            Command::Duplicate => self.duplicate(),
            Command::Nudge(dx, dy) => self.nudge(dx, dy),
            Command::ZoomIn => self.zoom(ZOOM_STEP),
            Command::ZoomOut => self.zoom(1.0 / ZOOM_STEP),
            Command::Fit => self.view.zoom = Zoom::Fit,
            Command::ActualSize => self.actual_size(),
            Command::Save => self.save(),
            Command::SaveAs => self.ask_file = Some(FileAsk::SaveAs),
            Command::SaveProject => self.save_project(),
            Command::Copy => self.copy(),
            Command::Pin => self.pin(),
            Command::Image(action) => self.image_action(action),
            Command::Share(share) => self.share(share),
        }
    }

    fn undo(&mut self) {
        self.finish_typing();
        self.session.history.undo();
        self.forget_missing();
    }

    fn delete(&mut self) {
        if let Some(id) = self.selected.take() {
            self.apply(Edit::Remove(id));
        }
    }

    fn duplicate(&mut self) {
        if let Some(id) = self.selected {
            let by = vec2(DUPLICATE_OFFSET, DUPLICATE_OFFSET);
            self.apply(Edit::Duplicate(id, by));
        }
    }

    fn actual_size(&mut self) {
        if let Some(frame) = self.frame {
            self.view.set_scale(&frame, 1.0);
        }
    }

    fn escape(&mut self) {
        if self.gesture.take().is_some() {
            return;
        }
        if self.draft.is_some() {
            self.finish_typing();
        } else if self.selected.take().is_none() {
            self.tool = Tool::Select;
        }
    }

    fn nudge(&mut self, dx: i8, dy: i8) {
        if let Some(id) = self.selected
            && let Some(object) = self.document().object(id)
        {
            let by = vec2(f32::from(dx), f32::from(dy));
            let moved = crate::editor::shape::translated(&object.annotation, by);
            self.apply(Edit::Replace(id, moved));
        }
    }

    fn zoom(&mut self, factor: f32) {
        if let Some(frame) = self.frame {
            self.view
                .zoom_by(&frame, self.ppp, factor, frame.canvas_centre());
        }
    }

    fn save(&mut self) {
        self.finish_typing();
        match self.session.save(&self.fonts) {
            Ok(path) => self.tell(format!("Saved {}", path.display())),
            Err(error) => self.fail("Cannot save", &error),
        }
    }

    /// Saves the image as the PNG `path` the user chose.
    pub fn save_as(&mut self, path: &std::path::Path) {
        self.finish_typing();
        match self.session.save_as(&self.fonts, path) {
            Ok(()) => self.tell(format!("Saved {}", path.display())),
            Err(error) => self.fail("Cannot save", &error),
        }
    }

    fn save_project(&mut self) {
        self.finish_typing();
        match self.session.save_project(&self.fonts) {
            Ok(path) => self.tell(format!("Project saved as {}", path.display())),
            Err(error) => self.fail("Cannot save the project", &error),
        }
    }

    fn copy(&mut self) {
        self.finish_typing();
        match self.session.copy(&self.fonts) {
            Ok(()) => self.tell("Copied to the clipboard".to_owned()),
            Err(error) => self.fail("Cannot copy", &error),
        }
    }

    fn pin(&mut self) {
        self.finish_typing();
        match self.session.pin(&self.fonts) {
            Ok(()) => self.tell("Pinned to the screen".to_owned()),
            Err(error) => self.fail("Cannot pin", &error),
        }
    }

    pub fn tell(&mut self, text: String) {
        self.toasts.message(Tone::Success, text);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use emath::pos2;

    use super::*;
    use crate::editor::annotation::Kind;
    use crate::editor::fixtures::plain;
    use crate::editor_window::session::{Opened, Outputs};
    use crate::test_support::{Stub, scratch, stub_server};

    fn editor(dir: &str) -> Result<Editor> {
        editor_with(dir, Stub::Ready)
    }

    /// An editor on a 200x100 light grey capture, saving into the scratch folder `dir`, with
    /// the clipboard server `stub`.
    pub(crate) fn editor_with(dir: &str, stub: Stub) -> Result<Editor> {
        let outputs = Outputs {
            folder: scratch(dir)?,
            server: stub_server(stub)?,
            encoding: crate::output::format::Encoding::default(),
        };
        let opened = Opened::capture(Document::new(plain(200, 100, [250, 250, 250])));
        Ok(Editor::new(Session::new(opened, outputs), Fonts::system()))
    }

    fn drag(editor: &mut Editor, from: Pos2, to: Pos2) {
        editor.press(from, 3.0);
        if let Some(gesture) = &mut editor.gesture {
            gesture.drag_to(pos2((from.x + to.x) / 2.0, (from.y + to.y) / 2.0));
            gesture.drag_to(to);
        }
        editor.release();
    }

    #[test]
    fn a_drag_draws_one_object_selected_and_undone_in_one_step() -> Result<()> {
        let mut editor = editor("editor-draw")?;
        editor.run(Command::Tool(Tool::Arrow));
        drag(&mut editor, pos2(10.0, 10.0), pos2(80.0, 40.0));
        assert_eq!(editor.document().objects().len(), 1);
        assert_eq!(editor.selected, Some(ObjectId(1)));
        assert!(matches!(
            editor.document().objects()[0].annotation.kind,
            Kind::Line(_)
        ));
        editor.run(Command::Undo);
        assert!(editor.document().objects().is_empty());
        assert_eq!(
            editor.selected, None,
            "the undone object is no longer selected"
        );
        editor.run(Command::Redo);
        assert_eq!(editor.document().objects().len(), 1);
        Ok(())
    }

    fn box_of(editor: &Editor, at: usize) -> Option<emath::Rect> {
        crate::editor::shape::box_rect(&editor.document().objects().get(at)?.annotation.kind)
    }

    #[test]
    fn a_duplicate_lands_offset_and_selected_and_arrows_nudge_it() -> Result<()> {
        let mut editor = editor("editor-duplicate")?;
        editor.run(Command::Duplicate);
        editor.run(Command::Nudge(1, 0));
        assert!(
            editor.document().objects().is_empty(),
            "nothing selected, nothing done"
        );
        editor.run(Command::Tool(Tool::Rectangle));
        drag(&mut editor, pos2(10.0, 10.0), pos2(50.0, 50.0));
        editor.run(Command::Duplicate);
        assert_eq!(editor.document().objects().len(), 2);
        assert_eq!(editor.selected, Some(ObjectId(2)));
        let moved = emath::Rect::from_min_max(pos2(20.0, 20.0), pos2(60.0, 60.0));
        assert_eq!(box_of(&editor, 1), Some(moved));
        editor.run(Command::Nudge(-10, 1));
        let nudged = emath::Rect::from_min_max(pos2(10.0, 21.0), pos2(50.0, 61.0));
        assert_eq!(box_of(&editor, 1), Some(nudged));
        editor.run(Command::Undo);
        assert_eq!(box_of(&editor, 1), Some(moved), "a nudge is one undo step");
        Ok(())
    }

    #[test]
    fn the_zoom_commands_step_fit_and_show_pixels_one_to_one() -> Result<()> {
        let mut editor = editor("editor-zoom")?;
        editor.run(Command::ZoomIn);
        assert_eq!(editor.view.zoom, Zoom::Fit, "no frame yet, nothing to zoom");
        let canvas = emath::Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 400.0));
        let size = editor.document().base().size();
        editor.frame = Some(editor.view.frame(size, canvas, 1.0));
        editor.run(Command::ActualSize);
        assert_eq!(editor.view.zoom, Zoom::Scale(1.0));
        editor.frame = Some(editor.view.frame(size, canvas, 1.0));
        editor.run(Command::ZoomIn);
        assert_eq!(editor.view.zoom, Zoom::Scale(ZOOM_STEP));
        editor.frame = Some(editor.view.frame(size, canvas, 1.0));
        editor.run(Command::ZoomOut);
        assert_eq!(editor.view.zoom, Zoom::Scale(1.0));
        editor.run(Command::Fit);
        assert_eq!(editor.view.zoom, Zoom::Fit);
        Ok(())
    }

    #[test]
    fn save_as_and_save_project_write_their_files_and_say_where() -> Result<()> {
        let dir = scratch("editor-files")?;
        let mut editor = editor("editor-files")?;
        editor.run(Command::Tool(Tool::Line));
        drag(&mut editor, pos2(10.0, 10.0), pos2(50.0, 50.0));
        editor.run(Command::SaveProject);
        let project = std::fs::read_dir(&dir)?
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .find(|path| path.to_string_lossy().ends_with(".pvs.png"));
        assert!(project.is_some(), "a project in the screenshot folder");
        let chosen = dir.join("chosen.png");
        editor.save_as(&chosen);
        assert!(chosen.is_file());
        assert!(!editor.session.would_lose());
        assert_eq!(editor.toasts.open().len(), 2, "each save says where");
        editor.save_as(&dir.join("chosen.xcf"));
        assert!(!dir.join("chosen.xcf").exists());
        assert_eq!(editor.toasts.open().len(), 3, "the refusal is said too");
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn moving_an_object_is_one_replace_and_delete_removes_it() -> Result<()> {
        let mut editor = editor("editor-move")?;
        editor.run(Command::Tool(Tool::Rectangle));
        drag(&mut editor, pos2(10.0, 10.0), pos2(50.0, 50.0));
        editor.run(Command::Tool(Tool::Select));
        drag(&mut editor, pos2(20.0, 10.0), pos2(30.0, 30.0));
        let moved = emath::Rect::from_min_max(pos2(20.0, 30.0), pos2(60.0, 70.0));
        assert_eq!(box_of(&editor, 0), Some(moved));
        editor.run(Command::Undo);
        let drawn = emath::Rect::from_min_max(pos2(10.0, 10.0), pos2(50.0, 50.0));
        assert_eq!(box_of(&editor, 0), Some(drawn));
        editor.run(Command::Redo);
        editor.selected = Some(ObjectId(1));
        editor.run(Command::Delete);
        assert!(editor.document().objects().is_empty());
        Ok(())
    }

    #[test]
    fn escape_stops_a_drag_then_clears_the_selection_then_picks_select() -> Result<()> {
        let mut editor = editor("editor-escape")?;
        editor.run(Command::Tool(Tool::Ellipse));
        drag(&mut editor, pos2(10.0, 10.0), pos2(50.0, 50.0));
        editor.press(pos2(60.0, 60.0), 3.0);
        editor.run(Command::Escape);
        assert_eq!(editor.gesture, None);
        assert_eq!(editor.selected, Some(ObjectId(1)));
        editor.run(Command::Escape);
        assert_eq!(editor.selected, None);
        assert_eq!(editor.tool, Tool::Ellipse);
        editor.run(Command::Escape);
        assert_eq!(editor.tool, Tool::Select);
        Ok(())
    }

    #[test]
    fn typing_makes_a_text_and_the_panel_restyles_it() -> Result<()> {
        let mut editor = editor("editor-text")?;
        editor.run(Command::Tool(Tool::Text));
        editor.press(pos2(20.0, 20.0), 3.0);
        let draft = editor
            .draft
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("no draft"))?;
        draft.text.content = "Hello".to_owned();
        let (tool, mut look, title) = editor.styled();
        assert_eq!((tool, title.as_str()), (Tool::Text, "Text"));
        look.font.bold = true;
        editor.restyle(tool, look);
        assert!(
            editor.shown()?.objects().len() == 1,
            "the draft shows before it is done"
        );
        editor.run(Command::Tool(Tool::Select));
        assert_eq!(editor.draft, None);
        let Kind::Text(text) = &editor.document().objects()[0].annotation.kind else {
            panic!("not a text");
        };
        assert_eq!(text.content, "Hello");
        assert!(text.font.bold);
        assert!(
            editor.looks.get(Tool::Text).font.bold,
            "the tool keeps the look"
        );
        Ok(())
    }

    #[test]
    fn the_panel_restyles_the_selected_object_in_one_step() -> Result<()> {
        let mut editor = editor("editor-restyle")?;
        editor.run(Command::Tool(Tool::Line));
        drag(&mut editor, pos2(10.0, 10.0), pos2(60.0, 10.0));
        let (tool, mut look, title) = editor.styled();
        assert_eq!((tool, title.as_str()), (Tool::Line, "Selected line"));
        use crate::editor::style::Length;
        look.width = Length::clamped(9.0);
        editor.restyle(tool, look.clone());
        let Kind::Line(line) = &editor.document().objects()[0].annotation.kind else {
            panic!("not a line");
        };
        assert_eq!(line.stroke.width.get(), 9.0);
        editor.run(Command::Undo);
        assert_eq!(
            editor.document().objects().len(),
            1,
            "only the restyle is undone"
        );
        Ok(())
    }

    #[test]
    fn duplicate_and_nudge_change_the_selected_object() -> Result<()> {
        let mut editor = editor("editor-duplicate")?;
        editor.run(Command::Tool(Tool::Step));
        drag(&mut editor, pos2(30.0, 30.0), pos2(30.0, 30.0));
        editor.run(Command::Duplicate);
        assert_eq!(editor.selected, Some(ObjectId(2)));
        editor.run(Command::Nudge(-10, 1));
        let handles = |id: usize| match &editor.document().objects()[id].annotation.kind {
            Kind::Step(step) => step.center,
            _ => Pos2::ZERO,
        };
        assert_eq!(handles(1), pos2(30.0, 41.0));
        assert_eq!(handles(0), pos2(30.0, 30.0));
        Ok(())
    }

    #[test]
    fn a_crop_keeps_the_dragged_part_and_fits_it() -> Result<()> {
        let mut editor = editor("editor-crop")?;
        editor.run(Command::Tool(Tool::Crop));
        editor.view.zoom = Zoom::Scale(2.0);
        drag(&mut editor, pos2(10.0, 20.0), pos2(50.0, 60.0));
        let size = editor.document().base().size();
        assert_eq!((size.width(), size.height()), (40, 40));
        assert_eq!(editor.view.zoom, Zoom::Fit);
        Ok(())
    }

    #[test]
    fn save_and_copy_tell_the_user_and_keep_the_capture() -> Result<()> {
        let mut editor = editor("editor-save")?;
        editor.run(Command::Copy);
        assert!(!editor.session.would_lose());
        editor.run(Command::Save);
        assert_eq!(editor.toasts.open().len(), 2);
        editor.run(Command::SaveAs);
        assert_eq!(editor.ask_file, Some(FileAsk::SaveAs));
        std::fs::remove_dir_all(crate::test_support::scratch_path("editor-save"))?;
        Ok(())
    }

    #[test]
    fn pin_hands_the_image_over_and_says_so_without_keeping_the_capture() -> Result<()> {
        let mut editor = editor("editor-pin")?;
        editor.run(Command::Pin);
        assert_eq!(editor.toasts.open().len(), 1);
        assert!(editor.session.would_lose(), "a pin is not a saved copy");
        Ok(())
    }
}
