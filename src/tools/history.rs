//! The capture history: a window listing the newest images in the screenshot folder with
//! thumbnails, each of which opens in the editor, goes on the clipboard or moves to the trash;
//! the folder itself opens in the file manager.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::SystemTime;

use anyhow::{Context as _, Result};
use chrono::{DateTime, Local};
use eframe::egui::{
    self, CentralPanel, ColorImage, Context, Frame, Margin, Panel, ScrollArea, TextureHandle,
    TextureOptions, Ui, ViewportBuilder, vec2,
};
use operator_ui_egui::components::action_button::ActionButton;
use operator_ui_egui::components::icon_button::IconButton;
use operator_ui_egui::components::toast::{Toasts, Tone};
use operator_ui_egui::core::typography::{TextStyle, Type};
use operator_ui_egui::core::units::{dim, du};
use operator_ui_egui::{Icon, Theme, icons};

use crate::clipboard;
use crate::detached;
use crate::export::EDIT_STDIN;
use crate::install::APP_ID;
use crate::output::format::{self, Format};
use crate::overlay::frozen::{WHOLE, color_image};
use crate::save::encode_png;
use crate::trash;
use crate::window::{self, Shade};

/// The `pv_scatto` subcommand that opens the history.
pub const WORD: &str = "history";
/// How many of the newest images the window lists.
const LIMIT: usize = 100;
/// The longer side of a thumbnail, in points.
const THUMB: f32 = 12.0 * du(dim::GUTTER);

/// An image in the screenshot folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub modified: SystemTime,
}

/// The newest image files in `folder`, newest first, at most [`LIMIT`]; none when the folder is
/// not there yet.
pub fn recent(folder: &Path) -> Result<Vec<Entry>> {
    let listing = match std::fs::read_dir(folder) {
        Ok(listing) => listing,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(error).with_context(|| format!("cannot list {}", folder.display()));
        }
    };
    let mut entries = Vec::new();
    for item in listing {
        let item = item.with_context(|| format!("cannot list {}", folder.display()))?;
        entries.extend(image_entry(&item)?);
    }
    entries.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.path.cmp(&b.path))
    });
    entries.truncate(LIMIT);
    Ok(entries)
}

/// The entry of a listed `item` when it is an image file of a format pv_scatto opens.
fn image_entry(item: &std::fs::DirEntry) -> Result<Option<Entry>> {
    let path = item.path();
    if Format::of_path(&path).is_err() {
        return Ok(None);
    }
    let metadata = match item.metadata() {
        Ok(metadata) => metadata,
        // Gone since the folder was listed.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("cannot read {}", path.display())),
    };
    if !metadata.is_file() {
        return Ok(None);
    }
    let modified = metadata
        .modified()
        .with_context(|| format!("cannot read the time of {}", path.display()))?;
    Ok(Some(Entry { path, modified }))
}

/// The thumbnail of the image at `path`, `side` pixels on its longer side at most.
fn load_thumbnail(path: &Path, side: u32) -> Result<ColorImage> {
    Ok(color_image(&format::read(path)?.shrunk(side)?))
}

/// The line under a file name: when it was taken.
fn taken_at(modified: SystemTime) -> String {
    DateTime::<Local>::from(modified)
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

/// A listed image and its thumbnail once loaded.
struct Row {
    entry: Entry,
    thumb: Option<TextureHandle>,
}

/// What the user asks of an image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Edit,
    Copy,
    Trash,
}

/// The history window's state.
pub struct History {
    folder: PathBuf,
    /// The pv_scatto executable: the editor and the clipboard server.
    exe: PathBuf,
    /// The trash folder images move to.
    trash: PathBuf,
    rows: Vec<Row>,
    /// Thumbnails as a thread loads them, by path.
    loading: Option<Receiver<(PathBuf, Result<ColorImage, String>)>>,
    toasts: Toasts,
}

impl History {
    pub fn new(folder: PathBuf, exe: PathBuf, trash: PathBuf) -> Self {
        Self {
            folder,
            exe,
            trash,
            rows: Vec::new(),
            loading: None,
            toasts: Toasts::default(),
        }
    }

    /// Lists the folder again and starts loading its thumbnails at `side` pixels.
    fn refresh(&mut self, ctx: &Context) {
        let entries = match recent(&self.folder) {
            Ok(entries) => entries,
            Err(error) => {
                self.toasts.message(Tone::Error, format!("{error:#}"));
                Vec::new()
            }
        };
        let side = (THUMB * ctx.pixels_per_point()).round() as u32;
        let paths: Vec<PathBuf> = entries.iter().map(|entry| entry.path.clone()).collect();
        self.rows = entries
            .into_iter()
            .map(|entry| Row { entry, thumb: None })
            .collect();
        let (sender, receiver) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for path in paths {
                let thumb = load_thumbnail(&path, side).map_err(|error| format!("{error:#}"));
                if sender.send((path, thumb)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        self.loading = Some(receiver);
    }

    /// Makes textures of the thumbnails loaded since the last frame.
    fn take_thumbnails(&mut self, ctx: &Context) {
        let Some(loading) = &self.loading else {
            return;
        };
        for (path, image) in loading.try_iter() {
            let image = match image {
                Ok(image) => image,
                // The row stays, with no thumbnail; the toast says why.
                Err(reason) => {
                    self.toasts.message(Tone::Error, reason);
                    continue;
                }
            };
            if let Some(row) = self.rows.iter_mut().find(|row| row.entry.path == path) {
                let name = format!("history-{}", path.display());
                row.thumb = Some(ctx.load_texture(name, image, TextureOptions::LINEAR));
            }
        }
    }

    /// Does `action` to the image of row `index`, saying in a toast what happened.
    fn act(&mut self, index: usize, action: Action) {
        let Some(row) = self.rows.get(index) else {
            return;
        };
        let path = row.entry.path.clone();
        let done = match action {
            Action::Edit => {
                let edit = Path::new(EDIT_STDIN[0]);
                detached::launch(&self.exe, &[edit, &path], "the editor");
                return;
            }
            Action::Copy => format::read(&path)
                .and_then(|image| encode_png(&image))
                .and_then(|png| clipboard::hand_off(&self.exe, &png))
                .map(|()| "Copied to the clipboard".to_owned()),
            Action::Trash => {
                trash::trash(&path, &self.trash, Local::now().naive_local()).map(|_| {
                    self.rows.remove(index);
                    "Moved to the trash".to_owned()
                })
            }
        };
        window::tell(&mut self.toasts, done);
    }

    /// Draws a frame of the window.
    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.loading.is_none() {
            self.refresh(&ctx);
        }
        self.take_thumbnails(&ctx);
        let theme = Theme::get(&ctx);
        let bar = Frame::new()
            .fill(theme.palette.surface)
            .inner_margin(Margin::same(du(dim::PAD_CONTENT) as i8));
        Panel::top("pv-history-bar").frame(bar).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = du(dim::GUTTER);
                let count = format!(
                    "{} recent captures in {}",
                    self.rows.len(),
                    self.folder.display()
                );
                ui.label(theme.rich(count, TextStyle::of(Type::Body), theme.palette.text_primary));
                if IconButton::new(Icon::system(&icons::REFRESH), "List again")
                    .show(ui)
                    .clicked()
                {
                    self.refresh(&ctx);
                }
                if ActionButton::new("Open the folder").show(ui).clicked() {
                    detached::open_folder(&self.folder);
                }
            });
        });
        let page = Frame::new().inner_margin(Margin::same(du(dim::PAD_CONTENT) as i8));
        CentralPanel::default().frame(page).show(ui, |ui| {
            if self.rows.is_empty() {
                let empty = "No captures yet: they appear here once saved.";
                ui.label(theme.rich(
                    empty,
                    TextStyle::of(Type::Body),
                    theme.palette.text_secondary,
                ));
            }
            let mut asked = None;
            ScrollArea::vertical().show(ui, |ui| {
                for (index, row) in self.rows.iter().enumerate() {
                    if let Some(action) = show_row(ui, row, &theme) {
                        asked = Some((index, action));
                    }
                }
            });
            if let Some((index, action)) = asked {
                self.act(index, action);
            }
        });
        self.toasts.show(&ctx);
    }
}

/// One row: the thumbnail, the name and time, and the buttons; the action of the one pressed.
fn show_row(ui: &mut Ui, row: &Row, theme: &Theme) -> Option<Action> {
    let mut asked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = du(dim::GUTTER);
        let (slot, _) = ui.allocate_exact_size(vec2(THUMB, THUMB), egui::Sense::hover());
        ui.painter()
            .rect_filled(slot, 0.0, theme.palette.background);
        if let Some(thumb) = &row.thumb {
            let size = thumb.resolution_vec2();
            let fitted = size * (THUMB / size.x.max(size.y));
            let rect = egui::Rect::from_center_size(slot.center(), fitted);
            ui.painter()
                .image(thumb.id(), rect, WHOLE, egui::Color32::WHITE);
        }
        ui.vertical(|ui| {
            let name = row
                .entry
                .path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            ui.label(theme.rich(name, TextStyle::of(Type::Body), theme.palette.text_primary));
            let when = taken_at(row.entry.modified);
            ui.label(theme.rich(
                when,
                TextStyle::of(Type::Caption),
                theme.palette.text_secondary,
            ));
            ui.horizontal(|ui| {
                let buttons = [
                    (&icons::EDIT, "Open in the editor", Action::Edit),
                    (&icons::CONTENT_COPY, "Copy to the clipboard", Action::Copy),
                    (&icons::DELETE, "Move to the trash", Action::Trash),
                ];
                for (icon, label, action) in buttons {
                    if IconButton::new(Icon::system(icon), label)
                        .show(ui)
                        .clicked()
                    {
                        asked = Some(action);
                    }
                }
            });
        });
    });
    asked
}

/// The window around the history.
struct App {
    history: History,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.history.show(ui);
    }
}

/// Opens the history of `folder` and runs it until it closes; `exe` is pv_scatto itself.
pub fn run(folder: PathBuf, exe: PathBuf) -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("pv_scatto history")
            .with_app_id(APP_ID)
            .with_inner_size([90.0 * du(dim::GUTTER), 80.0 * du(dim::GUTTER)])
            .with_min_inner_size([50.0 * du(dim::GUTTER), 40.0 * du(dim::GUTTER)]),
        ..eframe::NativeOptions::default()
    };
    let history = History::new(folder, exe, trash::home_trash()?);
    window::run(options, App { history }, "the history", Shade::System)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::RgbImage;
    use crate::save::encode_png;
    use crate::test_support::{Stub, counting, scratch, size, stub_server};
    use std::time::Duration;

    /// Writes a PNG of `image` at `name` in `dir`, modified `age` seconds before a fixed time.
    fn write(dir: &Path, name: &str, age: u64) -> Result<PathBuf> {
        let path = dir.join(name);
        std::fs::write(&path, encode_png(&counting())?)?;
        let file = std::fs::File::options().write(true).open(&path)?;
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 - age))?;
        Ok(path)
    }

    #[test]
    fn the_newest_images_come_first_and_other_files_stay_out() -> Result<()> {
        let dir = scratch("history-recent")?;
        std::fs::create_dir_all(dir.join("folder.png"))?;
        let old = write(&dir, "old.png", 50)?;
        let new = write(&dir, "new.PNG", 10)?;
        let middle = write(&dir, "middle.jpg", 30)?;
        write(&dir, "notes.txt", 0)?;
        let paths: Vec<_> = recent(&dir)?.into_iter().map(|e| e.path).collect();
        assert_eq!(paths, [new, middle, old.clone()]);
        assert_eq!(recent(&dir.join("missing"))?, []);
        let error = recent(&old).err().map(|e| e.to_string());
        assert_eq!(error, Some(format!("cannot list {}", old.display())));
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    /// Takes the thumbnails loaded so far until `done` holds, for five seconds at most.
    fn settle(history: &mut History, ctx: &Context, done: impl Fn(&History) -> bool) {
        for _ in 0..500 {
            history.take_thumbnails(ctx);
            if done(history) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn history(dir: &Path, stub: Stub) -> Result<History> {
        Ok(History::new(
            dir.join("shots"),
            stub_server(stub)?,
            dir.join("Trash"),
        ))
    }

    #[test]
    fn trash_moves_the_image_out_of_the_list_and_the_folder() -> Result<()> {
        let dir = scratch("history-trash")?;
        let shots = dir.join("shots");
        std::fs::create_dir_all(&shots)?;
        let shot = write(&shots, "a.png", 1)?;
        let mut history = history(&dir, Stub::Ready)?;
        history.refresh(&Context::default());
        assert_eq!(history.rows.len(), 1);
        history.act(0, Action::Copy);
        history.act(0, Action::Trash);
        assert!(history.rows.is_empty());
        assert!(!shot.exists());
        assert!(dir.join("Trash/files/a.png").exists());
        assert_eq!(history.toasts.open().len(), 2);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn thumbnails_arrive_from_the_loading_thread() -> Result<()> {
        let dir = scratch("history-thumbs")?;
        let shots = dir.join("shots");
        std::fs::create_dir_all(&shots)?;
        write(&shots, "a.png", 1)?;
        let mut history = history(&dir, Stub::Ready)?;
        let ctx = Context::default();
        history.refresh(&ctx);
        settle(&mut history, &ctx, |history| {
            history.rows[0].thumb.is_some()
        });
        let size = history.rows[0]
            .thumb
            .as_ref()
            .map(|thumb| thumb.resolution());
        assert_eq!(size, Some([4, 3]));
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn the_window_lists_the_images_and_its_trash_button_moves_one_away() -> Result<()> {
        use egui_kittest::kittest::Queryable;
        let dir = scratch("history-window")?;
        let shots = dir.join("shots");
        std::fs::create_dir_all(&shots)?;
        let shot = write(&shots, "a.png", 1)?;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(vec2(600.0, 400.0))
            .with_context_setup(operator_ui_egui::install_fonts)
            .build_ui_state(
                |ui, history: &mut History| history.show(ui),
                history(&dir, Stub::Ready)?,
            );
        harness.run_steps(3);
        assert!(harness.query_by_label("a.png").is_some());
        assert!(
            harness
                .query_by_label_contains("1 recent captures")
                .is_some()
        );
        harness.get_by_label("Move to the trash").click();
        harness.run_steps(3);
        assert!(!shot.exists());
        assert!(harness.query_by_label("a.png").is_none());
        assert!(harness.query_by_label_contains("No captures yet").is_some());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_large_image_shrinks_to_the_thumbnail_in_screen_pixels() -> Result<()> {
        let dir = scratch("history-large")?;
        let shots = dir.join("shots");
        std::fs::create_dir_all(&shots)?;
        let side = (2.0 * THUMB).round() as u32;
        let large = RgbImage::new(size(2 * side, side), vec![200; 6 * (side * side) as usize])?;
        std::fs::write(shots.join("large.png"), encode_png(&large)?)?;
        let mut history = history(&dir, Stub::Ready)?;
        let ctx = Context::default();
        ctx.set_pixels_per_point(2.0);
        let mut frame = ctx.run_ui(egui::RawInput::default(), |_| {});
        frame.textures_delta.clear();
        assert_eq!(frame.pixels_per_point, 2.0);
        history.refresh(&ctx);
        settle(&mut history, &ctx, |history| {
            history.rows[0].thumb.is_some()
        });
        let shown = history.rows[0].thumb.as_ref().map(|t| t.resolution());
        assert_eq!(shown, Some([side as usize, side as usize / 2]));
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_damaged_image_keeps_its_row_and_says_why_it_has_no_thumbnail() -> Result<()> {
        let dir = scratch("history-damaged")?;
        let shots = dir.join("shots");
        std::fs::create_dir_all(&shots)?;
        std::fs::write(shots.join("bad.png"), b"not a png")?;
        let mut history = history(&dir, Stub::Ready)?;
        let ctx = Context::default();
        history.refresh(&ctx);
        settle(&mut history, &ctx, |history| {
            !history.toasts.open().is_empty()
        });
        assert_eq!(history.toasts.open().len(), 1);
        assert_eq!(history.rows.len(), 1);
        assert!(history.rows[0].thumb.is_none());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn taken_at_shows_the_local_date_and_time() {
        let text = taken_at(SystemTime::UNIX_EPOCH);
        assert_eq!(text.len(), "1970-01-01 00:00:00".len());
        assert!(text.starts_with("19"));
    }
}
