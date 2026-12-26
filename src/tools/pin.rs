//! Pin to screen: an image in a small borderless window of its own. A drag moves it, the wheel
//! zooms it, 1 to 9 make it 10 to 90 % opaque and 0 opaque again, Esc or a double click closes
//! it, and a right click offers Copy, Save, Edit and Close.
//!
//! The window asks to stay above the others, but KDE Plasma on Wayland does not honour that for
//! an ordinary window: xdg-shell has no such request, and winit drops it there. Only a KWin
//! window rule, which the user sets, keeps it on top.

use std::path::Path;

use anyhow::Result;
use eframe::egui::{
    self, CentralPanel, Color32, Event, Frame, Key, PointerButton, Rect, Sense, TextureHandle,
    TextureOptions, Ui, Vec2, ViewportBuilder, ViewportCommand, WindowLevel, vec2,
};
use operator_ui_egui::components::menu::{ContextMenu, MenuItem};
use operator_ui_egui::components::toast::Toasts;

use crate::editor::output;
use crate::editor_window::session::Outputs;
use crate::export::EDIT_STDIN;
use crate::handoff;
use crate::image::RgbImage;
use crate::install::APP_ID;
use crate::overlay::frozen::{WHOLE, color_image};
use crate::save::encode_png;
use crate::window::{self, Shade};

use super::Wheel;

/// The `pv_scatto` subcommand that pins an image.
pub const WORD: &str = "pin";
/// The `pv_scatto` arguments of a pin that reads its PNG from stdin.
pub const PIN_STDIN: [&str; 2] = [WORD, "-"];

/// Pins `image` in a window of its own, run by `server` (pv_scatto itself); returns once it shows.
pub fn hand_off(server: &Path, image: &RgbImage) -> Result<()> {
    handoff::hand_off(server, &PIN_STDIN, "pin", &encode_png(image)?)
}

/// The zoom range, as a factor of the image's size in physical pixels.
const ZOOM_RANGE: (f32, f32) = (0.1, 8.0);
/// How much one wheel step zooms.
const ZOOM_STEP: f32 = 1.25;
/// The share of the monitor a pin takes at most when it opens.
const MOST_OF_THE_MONITOR: f32 = 0.8;

/// The zoom `steps` wheel steps (positive zooms in) from `zoom`.
fn zoomed(zoom: f32, steps: i32) -> f32 {
    (zoom * ZOOM_STEP.powi(steps)).clamp(ZOOM_RANGE.0, ZOOM_RANGE.1)
}

/// The opacity in percent a key sets: 1 to 9 for 10 to 90, 0 for 100.
fn opacity_key(key: Key) -> Option<u8> {
    let digit = match key {
        Key::Num0 => 10,
        Key::Num1 => 1,
        Key::Num2 => 2,
        Key::Num3 => 3,
        Key::Num4 => 4,
        Key::Num5 => 5,
        Key::Num6 => 6,
        Key::Num7 => 7,
        Key::Num8 => 8,
        Key::Num9 => 9,
        _ => return None,
    };
    Some(digit * 10)
}

/// The zoom a pin opens at: 1:1, or less so an `image` of that many points takes at most
/// [`MOST_OF_THE_MONITOR`] of a `monitor` of that many points.
fn opening_zoom(image: Vec2, monitor: Vec2) -> f32 {
    let room = monitor * MOST_OF_THE_MONITOR;
    (room.x / image.x).min(room.y / image.y).min(1.0)
}

/// What the user asks of the pin.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Close,
    /// Zoom this many steps in (positive) or out.
    Zoom(i32),
    Opacity(u8),
    Copy,
}

/// The action an event asks for, if any.
fn action(event: &Event) -> Option<Action> {
    match event {
        Event::Key {
            key: Key::Escape,
            pressed: true,
            ..
        } => Some(Action::Close),
        Event::Key {
            key, pressed: true, ..
        } => opacity_key(*key).map(Action::Opacity),
        Event::Copy => Some(Action::Copy),
        _ => None,
    }
}

/// The right-click menu's commands.
const COPY: &str = "copy";
const SAVE: &str = "save";
const EDIT: &str = "edit";
const CLOSE: &str = "close";

/// The pin: its image, how it is shown, and where it saves and copies.
pub struct Pin {
    image: RgbImage,
    outputs: Outputs,
    texture: Option<TextureHandle>,
    /// The zoom, as a factor of the image's size in physical pixels.
    zoom: f32,
    /// Whether the zoom is settled: fitted to the monitor once its size is known, or set by the
    /// user. Until then the pin shows at 1:1 and fits as soon as it learns the monitor.
    settled: bool,
    wheel: Wheel,
    /// The window size last asked for, in points.
    asked: Option<Vec2>,
    /// In percent.
    opacity: u8,
    toasts: Toasts,
    menu: Vec<MenuItem>,
}

impl Pin {
    pub fn new(image: RgbImage, outputs: Outputs) -> Self {
        Self {
            image,
            outputs,
            texture: None,
            zoom: 1.0,
            settled: false,
            wheel: Wheel::default(),
            asked: None,
            opacity: 100,
            toasts: Toasts::default(),
            menu: vec![
                MenuItem::new(COPY, "Copy").shortcut("Ctrl+C"),
                MenuItem::new(SAVE, "Save"),
                MenuItem::new(EDIT, "Edit"),
                MenuItem::new(CLOSE, "Close").shortcut("Esc").separated(),
            ],
        }
    }

    /// The opacity in percent.
    #[cfg(test)]
    fn opacity(&self) -> u8 {
        self.opacity
    }

    /// The image's size in points at `ppp` physical pixels per point.
    fn points(&self, ppp: f32) -> Vec2 {
        let size = self.image.size();
        vec2(size.width() as f32, size.height() as f32) / ppp
    }

    /// What a menu command other than Close does: what it says it did, or why it failed.
    fn perform(&self, command: &str) -> Option<Result<String>> {
        Some(match command {
            COPY => self.copy(),
            SAVE => self.save(),
            EDIT => self.edit(),
            _ => return None,
        })
    }

    /// Runs a menu command, saying in a toast what it did; whether the pin closes.
    fn run(&mut self, command: &str) -> bool {
        let Some(done) = self.perform(command) else {
            return command == CLOSE;
        };
        window::tell(&mut self.toasts, done);
        false
    }

    fn copy(&self) -> Result<String> {
        output::copy(&self.image, &self.outputs.server)?;
        Ok("Copied to the clipboard".to_owned())
    }

    fn save(&self) -> Result<String> {
        let path = output::save_in(&self.image, &self.outputs.folder, self.outputs.encoding)?;
        Ok(format!("Saved {}", path.display()))
    }

    fn edit(&self) -> Result<String> {
        let png = encode_png(&self.image)?;
        handoff::hand_off(&self.outputs.server, &EDIT_STDIN, "editor", &png)?;
        Ok("Opened in the editor".to_owned())
    }

    /// Acts on `action`; whether the pin closes.
    fn apply(&mut self, action: Action) -> bool {
        match action {
            Action::Close => return true,
            Action::Zoom(steps) => {
                self.zoom = zoomed(self.zoom, steps);
                self.settled = true;
            }
            Action::Opacity(percent) => self.opacity = percent,
            Action::Copy => return self.run(COPY),
        }
        false
    }

    /// Handles this frame's input and paints the image over the whole window; whether it closes.
    pub fn show(&mut self, ui: &mut Ui) -> bool {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let points = self.points(ppp);
        let monitor = ctx.input(|i| i.viewport().monitor_size);
        if let Some(monitor) = monitor.filter(|_| !self.settled) {
            self.zoom = opening_zoom(points, monitor);
            self.settled = true;
        }
        let wanted = points * self.zoom;
        if self.asked != Some(wanted) {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(wanted));
            self.asked = Some(wanted);
        }
        let events = ctx.input(|i| i.events.clone());
        let mut closing = false;
        for event in &events {
            let asked = match event {
                Event::MouseWheel { unit, delta, .. } => {
                    Some(Action::Zoom(self.wheel.steps(*unit, delta.y)))
                }
                event => action(event),
            };
            closing |= asked.is_some_and(|action| self.apply(action));
        }
        let view = ctx.content_rect();
        let response = ui.allocate_rect(view, Sense::click_and_drag());
        if response.drag_started_by(PointerButton::Primary) {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        closing |= response.double_clicked();
        if let Some(command) = ContextMenu::new("pin-menu", &self.menu).show_for(ui, &response) {
            closing |= self.run(&command);
        }
        self.paint(ui, view);
        self.toasts.show(&ctx);
        closing
    }

    fn paint(&mut self, ui: &Ui, view: Rect) {
        let texture = self.texture.get_or_insert_with(|| {
            let image = color_image(&self.image);
            ui.ctx()
                .load_texture("pinned", image, TextureOptions::LINEAR)
        });
        let alpha = (f32::from(self.opacity) / 100.0 * 255.0).round() as u8;
        ui.painter()
            .image(texture.id(), view, WHOLE, Color32::from_white_alpha(alpha));
    }
}

/// The window around a pin.
struct App {
    pin: Pin,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
            if self.pin.show(ui) {
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            }
        });
    }

    /// See-through where the image is not opaque.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
}

/// Pins `image` and runs the window until it closes; `outputs` say where Save and Copy go.
pub fn run(image: RgbImage, outputs: Outputs) -> Result<()> {
    let size = image.size();
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("pv_scatto pin")
            .with_app_id(APP_ID)
            .with_decorations(false)
            .with_transparent(true)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_inner_size([size.width() as f32, size.height() as f32]),
        ..eframe::NativeOptions::default()
    };
    window::run(
        options,
        App {
            pin: Pin::new(image, outputs),
        },
        "the pin",
        Shade::System,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::save::decode_png;
    use crate::test_support::{Stub, counting, scratch, size, stub_server, wheel_notches};
    use eframe::egui::pos2;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    #[test]
    fn the_wheel_zooms_in_steps_within_the_range() {
        assert_eq!(zoomed(1.0, 1), 1.25);
        assert_eq!(zoomed(1.25, -1), 1.0);
        assert_eq!(zoomed(1.0, 0), 1.0);
        assert_eq!(zoomed(1.0, 2), 1.5625);
        assert_eq!(zoomed(7.0, 1), 8.0);
        assert_eq!(zoomed(0.11, -1), 0.1);
    }

    #[test]
    fn digits_set_the_opacity_and_zero_makes_it_opaque() {
        let digits = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
            Key::Num0,
        ];
        let set: Vec<_> = digits.into_iter().filter_map(opacity_key).collect();
        assert_eq!(set, [10, 20, 30, 40, 50, 60, 70, 80, 90, 100]);
        assert_eq!(opacity_key(Key::A), None);
    }

    #[test]
    fn a_big_image_opens_at_most_at_four_fifths_of_the_monitor() {
        let monitor = vec2(1000.0, 500.0);
        assert_eq!(opening_zoom(vec2(200.0, 100.0), monitor), 1.0);
        assert_eq!(opening_zoom(vec2(2000.0, 100.0), monitor), 0.4);
        assert_eq!(opening_zoom(vec2(100.0, 800.0), monitor), 0.5);
    }

    #[test]
    fn the_image_covers_its_pixels_in_points() -> Result<()> {
        let pin = pin("pin-points", Stub::Ready)?;
        assert_eq!(pin.points(1.0), vec2(4.0, 3.0));
        assert_eq!(pin.points(2.0), vec2(2.0, 1.5));
        Ok(())
    }

    fn pin(dir: &str, stub: Stub) -> Result<Pin> {
        let outputs = Outputs {
            folder: scratch(dir)?,
            server: stub_server(stub)?,
            encoding: crate::output::format::Encoding::default(),
        };
        Ok(Pin::new(counting(), outputs))
    }

    fn harness(pin: Pin) -> Harness<'static, (Pin, bool)> {
        Harness::builder()
            .with_size(vec2(40.0, 30.0))
            .with_context_setup(operator_ui_egui::install_fonts)
            .build_ui_state(
                |ui, (pin, closed): &mut (Pin, bool)| *closed |= pin.show(ui),
                (pin, false),
            )
    }

    #[test]
    fn keys_and_the_wheel_change_how_it_shows_and_esc_closes() -> Result<()> {
        let mut harness = harness(pin("pin-keys", Stub::Ready)?);
        harness.step();
        assert_eq!(harness.state().0.zoom, 1.0);
        harness.key_press(Key::Num3);
        harness.event(wheel_notches(1.0));
        harness.step();
        assert_eq!(harness.state().0.opacity(), 30);
        assert_eq!(harness.state().0.zoom, 1.25);
        assert!(!harness.state().1);
        harness.key_press(Key::Escape);
        harness.step();
        assert!(harness.state().1);
        Ok(())
    }

    #[test]
    fn it_fits_the_monitor_once_and_then_keeps_the_chosen_zoom() -> Result<()> {
        let mut harness = harness(pin("pin-fit", Stub::Ready)?);
        harness.step();
        assert_eq!(harness.state().0.zoom, 1.0, "no monitor size known yet");
        let root = harness.input_mut().viewports.entry(egui::ViewportId::ROOT);
        root.or_default().monitor_size = Some(vec2(2.0, 2.0));
        harness.step();
        assert_eq!(harness.state().0.zoom, 0.4);
        assert_eq!(
            harness.state().0.asked,
            Some(vec2(4.0, 3.0) * 0.4),
            "the window fits it"
        );
        harness.event(wheel_notches(1.0));
        harness.step();
        harness.step();
        assert_eq!(harness.state().0.zoom, 0.5);
        Ok(())
    }

    #[test]
    fn save_writes_the_image_into_the_folder_and_says_so() -> Result<()> {
        let mut pin = pin("pin-save", Stub::Ready)?;
        assert!(!pin.run(SAVE));
        let saved: Vec<_> = std::fs::read_dir(&pin.outputs.folder)?.collect::<Result<_, _>>()?;
        assert_eq!(saved.len(), 1);
        let image = decode_png(&std::fs::read(saved[0].path())?)?;
        assert_eq!(image, counting());
        assert_eq!(pin.toasts.open().len(), 1);
        std::fs::remove_dir_all(&pin.outputs.folder)?;
        Ok(())
    }

    #[test]
    fn copy_and_edit_hand_the_png_to_pv_scatto_and_close_closes() -> Result<()> {
        let mut pin = pin("pin-copy", Stub::Ready)?;
        let said = |command| pin.perform(command).transpose().map_err(|e| e.to_string());
        assert_eq!(said(COPY), Ok(Some("Copied to the clipboard".to_owned())));
        assert_eq!(said(EDIT), Ok(Some("Opened in the editor".to_owned())));
        assert_eq!(said(CLOSE), Ok(None));
        assert!(!pin.run(COPY));
        assert_eq!(pin.toasts.open().len(), 1);
        assert!(pin.run(CLOSE));
        Ok(())
    }

    #[test]
    fn close_in_the_right_click_menu_closes() -> Result<()> {
        let outputs = Outputs {
            folder: scratch("pin-menu")?,
            server: stub_server(Stub::Ready)?,
            encoding: crate::output::format::Encoding::default(),
        };
        let image = RgbImage::new(size(300, 200), vec![90; 3 * 300 * 200])?;
        let mut harness = harness(Pin::new(image, outputs));
        harness.step();
        let at = pos2(20.0, 15.0);
        harness.input_mut().events.push(Event::PointerMoved(at));
        harness.run_steps(1);
        for pressed in [true, false] {
            harness.input_mut().events.push(Event::PointerButton {
                pos: at,
                button: PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            harness.run_steps(1);
        }
        harness.run_steps(3);
        assert!(!harness.state().1);
        harness.get_by_label("Close").click();
        harness.run_steps(3);
        assert!(harness.state().1);
        Ok(())
    }

    #[test]
    fn a_failure_shows_as_an_error_toast_and_the_pin_stays() -> Result<()> {
        let mut pin = pin("pin-fail", Stub::Fails)?;
        assert!(!pin.run(COPY));
        assert_eq!(pin.toasts.open().len(), 1);
        Ok(())
    }
}
