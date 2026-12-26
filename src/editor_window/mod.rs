//! The editor window: the toolbar, the canvas, the style panel and the status line over the
//! editor core; it opens after a capture or on a file, saves and copies, and asks before it
//! closes with something unsaved.
//!
//! Composed stand-ins for design-system components that are not ready yet, each in one module so
//! it can be swapped for the real one: the toolbar (`toolbar.rs`), the colour picker (`color.rs`)
//! and the font family dropdown (`font_picker.rs`).

pub mod canvas;
pub mod color;
pub mod command;
pub mod editor;
pub mod file_question;
pub mod font_picker;
pub mod form;
pub mod gesture;
pub mod icons;
pub mod look;
pub mod menus;
pub mod operate;
pub mod panel;
pub mod session;
pub mod tool;
pub mod toolbar;
pub mod view;

#[cfg(test)]
mod tests;

use std::cell::Cell;

use chrono::Local;

use anyhow::{Result, anyhow};
use eframe::egui::{
    self, CentralPanel, Frame, Margin, Panel, Ui, ViewportBuilder, ViewportCommand,
};
use operator_ui_egui::components::action_button::{ActionButton, ButtonVariant};
use operator_ui_egui::components::dialog::Dialog;
use operator_ui_egui::core::button::ButtonProps;
use operator_ui_egui::core::typography::{TextStyle, Type};
use operator_ui_egui::core::units::{dim, du};
use operator_ui_egui::{ActionResult, Theme, apply, install_fonts};

use crate::editor::fonts::Fonts;
use crate::install::APP_ID;
use crate::portal::{Choose, choose_file, choose_image};
use crate::save::stamp;

use canvas::Canvas;
use command::{Command, commands};
use editor::Editor;
use file_question::{FileAsk, FileQuestion, Waiting};
use icons::Icons;
use operate::PDF;
use session::{Opened, Outputs, Session};

/// The width of the style panel, in points.
const PANEL_WIDTH: f32 = du(70.0);

/// Asks the portal's file chooser for the file `ask` wants, proposing the image name `name`.
fn choose(ask: FileAsk, name: &str) -> file_question::Answer {
    match ask {
        FileAsk::SaveAs => choose_image(Choose::Save(name), "Save the image as"),
        FileAsk::Pdf => {
            let name = std::path::Path::new(name).with_extension(PDF);
            let globs = [format!("*.{PDF}"), format!("*.{}", PDF.to_uppercase())];
            let name = name.to_string_lossy();
            choose_file(Choose::Save(&name), "Save as PDF", "PDF documents", &globs)
        }
        FileAsk::Watermark => choose_image(Choose::Open, "Choose the watermark image"),
    }
}

/// Opens the editor window on `opened` and runs it until it closes.
pub fn run(opened: Opened, outputs: Outputs) -> Result<()> {
    let icons = Icons::load()?;
    let editor = Editor::new(Session::new(opened, outputs), Fonts::system());
    let mut app = Some(App::new(editor, icons));
    eframe::run_native(
        APP_ID,
        native_options(),
        Box::new(move |cc| {
            install_fonts(&cc.egui_ctx);
            // Ctrl+plus, Ctrl+minus and Ctrl+0 zoom the image, not the whole window.
            cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
            let dark = cc.egui_ctx.system_theme() != Some(egui::Theme::Light);
            apply(&cc.egui_ctx, &Theme::operator(dark));
            let app = app
                .take()
                .ok_or_else(|| anyhow!("the editor window opened twice"))?;
            Ok(Box::new(app))
        }),
    )
    .map_err(|error| anyhow!("cannot open the editor window: {error}"))
}

fn native_options() -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("pv_scatto")
            .with_app_id(APP_ID)
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([640.0, 400.0]),
        ..eframe::NativeOptions::default()
    }
}

/// The window around the editor.
pub struct App {
    editor: Editor,
    icons: Icons,
    canvas: Canvas,
    /// The title last given to the window.
    title: String,
    /// The ask-before-closing dialog is open.
    asking: bool,
    /// The user chose to close; the next frame closes the window.
    closing: bool,
    /// The file chooser, while it is open, and what it asks for.
    file: Option<(FileAsk, FileQuestion)>,
    /// The Share menu's jobs still running, each with what its failure says.
    running: Vec<(&'static str, Waiting<String>)>,
}

impl App {
    pub fn new(editor: Editor, icons: Icons) -> Self {
        Self {
            editor,
            icons,
            canvas: Canvas::default(),
            title: String::new(),
            asking: false,
            closing: false,
            file: None,
            running: Vec::new(),
        }
    }

    /// The editor behind the window.
    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    /// Draws a frame of the window into `ui` and acts on its input.
    pub fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.keyboard(&ctx);
        self.close_request(&ctx);
        let theme = Theme::get(&ctx);
        let bar = Frame::new()
            .fill(theme.palette.surface)
            .inner_margin(Margin::same(du(dim::PAD_TIGHT) as i8));
        Panel::top("pv-toolbar").frame(bar).show(ui, |ui| {
            let state = toolbar::State {
                tool: self.editor.tool,
                can_undo: self.editor.session.history.can_undo(),
                can_redo: self.editor.session.history.can_redo(),
                zoom: self
                    .editor
                    .frame
                    .map_or(100.0, |f| f.percent(self.editor.ppp)),
            };
            if let Some(command) = toolbar::show(ui, &self.icons, &state) {
                self.editor.run(command);
            }
        });
        Panel::bottom("pv-status")
            .frame(bar)
            .show(ui, |ui| self.status(ui));
        let side = bar.inner_margin(Margin::same(du(dim::PAD_CONTENT) as i8));
        Panel::right("pv-style")
            .frame(side)
            .resizable(false)
            .exact_size(PANEL_WIDTH)
            .show(ui, |ui| self.panel(ui));
        CentralPanel::no_frame().show(ui, |ui| self.canvas.show(ui, &mut self.editor));
        self.editor.forget_missing();
        self.ask_file(&ctx);
        self.run_jobs(&ctx);
        self.form(&ctx);
        self.ask_before_closing(&ctx);
        self.editor.toasts.show(&ctx);
        self.retitle(&ctx);
        if self.closing {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    /// Runs the commands of this frame's keys, unless a text field or the close dialog takes them.
    fn keyboard(&mut self, ctx: &egui::Context) {
        if self.asking || self.editor.form.is_some() || ctx.egui_wants_keyboard_input() {
            return;
        }
        let events = ctx.input(|input| input.events.clone());
        for command in commands(&events) {
            self.editor.run(command);
        }
    }

    /// Opens the portal's file chooser when a file was asked for, and acts on its answer.
    fn ask_file(&mut self, ctx: &egui::Context) {
        if self.file.is_none()
            && let Some(ask) = self.editor.ask_file.take()
        {
            let name = self
                .editor
                .session
                .proposed_name(&stamp(Local::now().naive_local()));
            self.file = Some((ask, FileQuestion::ask(ctx, move || choose(ask, &name))));
        }
        let Some((ask, answer)) = self
            .file
            .as_ref()
            .and_then(|(ask, question)| Some((*ask, question.answer()?)))
        else {
            return;
        };
        self.file = None;
        match answer {
            Ok(Some(path)) => self.editor.chosen(ask, &path),
            Ok(None) => {}
            Err(error) => self.editor.fail(ask.failure(), &error),
        }
    }

    /// Starts the jobs the editor asked for, and says how the finished ones ended.
    fn run_jobs(&mut self, ctx: &egui::Context) {
        for job in std::mem::take(&mut self.editor.jobs) {
            let waiting = Waiting::start(ctx, "the job stopped", job.work);
            self.running.push((job.failure, waiting));
        }
        let mut still = Vec::new();
        for (failure, waiting) in std::mem::take(&mut self.running) {
            match waiting.answer() {
                None => still.push((failure, waiting)),
                Some(Ok(said)) => self.editor.tell(said),
                Some(Err(error)) => self.editor.fail(failure, &error),
            }
        }
        self.running = still;
    }

    /// The dialog of the Image or Effects entry being asked for.
    fn form(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.editor.form.take() else {
            return;
        };
        let apply = Cell::new(false);
        let mut open = true;
        Dialog::new("pv-form", form.title())
            .confirm_text("Apply")
            .on_confirm(|(), done| {
                apply.set(true);
                done.finish(ActionResult::Success);
            })
            .show(ctx, &mut open, |ui| form::fields(ui, &mut form), |_| {});
        if apply.get() {
            self.editor.apply_form(form);
        } else if open {
            self.editor.form = Some(form);
        }
    }

    /// Keeps the window open when it would lose something, and asks instead.
    fn close_request(&mut self, ctx: &egui::Context) {
        let requested = ctx.input(|input| input.viewport().close_requested());
        if requested && !self.closing && self.editor.session.would_lose() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.asking = true;
        }
    }

    /// The dialog that asks whether to save before closing.
    fn ask_before_closing(&mut self, ctx: &egui::Context) {
        let save = Cell::new(false);
        let discard = Cell::new(false);
        let body = if self.editor.session.unsaved() {
            "The image has changes that are not saved."
        } else {
            "This capture is not saved or copied anywhere yet."
        };
        Dialog::new("pv-close", "Save before closing?")
            .confirm_text("Save")
            .on_confirm(|(), done| {
                save.set(true);
                done.finish(ActionResult::Success);
            })
            .show(
                ctx,
                &mut self.asking,
                |ui| {
                    ui.label(body);
                },
                |ui| {
                    let button = ActionButton::new("Close without saving")
                        .variant(ButtonVariant::Danger)
                        .show(ui);
                    if button.clicked() {
                        discard.set(true);
                    }
                },
            );
        if save.get() {
            self.editor.run(Command::Save);
            self.closing = !self.editor.session.would_lose();
        }
        if discard.get() {
            self.asking = false;
            self.closing = true;
        }
    }

    /// The style panel of the text being typed, the selected object or the current tool.
    fn panel(&mut self, ui: &mut Ui) {
        let (tool, mut look, title) = self.editor.styled();
        let families = std::mem::take(&mut self.editor.families);
        if panel::show(ui, &title, tool, &mut look, &families) {
            self.editor.restyle(tool, look);
        }
        self.editor.families = families;
    }

    /// The image size, the pointer and what the fonts of the texts need saying.
    fn status(&self, ui: &mut Ui) {
        let theme = Theme::get(ui.ctx());
        let size = self.editor.document().base().size();
        let mut line = format!("{} \u{d7} {} px", size.width(), size.height());
        if let Some(pointer) = self.canvas.pointer {
            line.push_str(&format!(
                "   {:.0}, {:.0}",
                pointer.x.floor(),
                pointer.y.floor()
            ));
        }
        for note in &self.canvas.notes {
            line.push_str("   ");
            line.push_str(note);
        }
        let style = TextStyle::of(Type::Caption);
        ui.label(theme.rich(line, style, theme.palette.text_secondary));
    }

    /// Gives the window the session's title when it changed.
    fn retitle(&mut self, ctx: &egui::Context) {
        let title = self.editor.session.title();
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }
}
