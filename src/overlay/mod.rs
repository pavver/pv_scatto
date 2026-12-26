//! The selection overlay: a borderless fullscreen window showing the frozen screen at 1:1, where
//! the user selects a rectangle; a confirmed selection is delivered before the window closes.

pub mod frozen;
pub mod guides;
pub mod layout;
pub mod magnifier;
pub mod selection;
pub mod view;

#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::rc::Rc;

use anyhow::{Result, anyhow};
use eframe::egui::{self, ViewportBuilder, ViewportCommand};

use crate::export::{Delivered, Export};
use crate::geometry::PixelRect;
use crate::image::RgbImage;
use crate::install::APP_ID;
use crate::window::{self, Shade};

use guides::Tint;
use selection::{Start, Step};
use view::Overlay;

/// How a capture ended.
#[derive(Debug)]
pub enum Outcome {
    /// The `area` of the image was delivered.
    Taken {
        area: PixelRect,
        delivered: Delivered,
    },
    Cancelled,
}

/// The single result the window leaves behind for [`run`].
type Slot = Rc<RefCell<Option<Result<Outcome>>>>;

/// Shows the overlay over `image`, its selection starting as `start`, until the user confirms or
/// cancels; `export` delivers a confirmed selection. A cancel after a failed delivery returns
/// that failure.
pub fn run(image: RgbImage, start: Start, tint: Tint, export: Export) -> Result<Outcome> {
    let slot: Slot = Rc::default();
    let app = App::new(image, start, tint, export, Rc::clone(&slot));
    open_fullscreen(app, "the overlay")?;
    take_result(&slot)
}

/// Runs `app` in a borderless fullscreen window in the dark theme until it closes; `what` names
/// the window in the error when it cannot open.
pub fn open_fullscreen(app: impl eframe::App + 'static, what: &str) -> Result<()> {
    window::run(native_options(), app, what, Shade::Dark)
}

/// A borderless fullscreen window.
fn native_options() -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(APP_ID)
            .with_app_id(APP_ID)
            .with_decorations(false)
            .with_fullscreen(true),
        ..eframe::NativeOptions::default()
    }
}

/// The result the window left behind.
fn take_result(slot: &Slot) -> Result<Outcome> {
    slot.take()
        .ok_or_else(|| anyhow!("the overlay window closed without a result"))?
}

struct App {
    overlay: Overlay,
    export: Export,
    /// The last delivery failure, reported when the user gives up.
    failure: Option<anyhow::Error>,
    slot: Slot,
}

impl App {
    fn new(image: RgbImage, start: Start, tint: Tint, export: Export, slot: Slot) -> Self {
        Self {
            overlay: Overlay::new(image, start, tint),
            export,
            failure: None,
            slot,
        }
    }

    /// Acts on what the overlay said this frame.
    fn after(&mut self, ctx: &egui::Context, step: Step) {
        match step {
            Step::Continue => {}
            Step::Cancel => {
                let result = self.given_up();
                self.finish(ctx, result);
            }
            Step::Confirm(rect) => self.confirm(ctx, rect),
        }
    }

    /// Delivers the selection and closes, or shows the failure and stays open.
    fn confirm(&mut self, ctx: &egui::Context, rect: PixelRect) {
        match self.export.deliver(self.overlay.image(), rect) {
            Ok(delivered) => {
                let outcome = Outcome::Taken {
                    area: rect,
                    delivered,
                };
                self.finish(ctx, Ok(outcome));
            }
            Err(error) => {
                self.overlay.report_error(ctx, &error);
                self.failure = Some(error);
            }
        }
    }

    fn finish(&mut self, ctx: &egui::Context, result: Result<Outcome>) {
        self.slot.replace(Some(result));
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    /// The result of giving up: the last failure, or a plain cancel.
    fn given_up(&mut self) -> Result<Outcome> {
        self.failure.take().map_or(Ok(Outcome::Cancelled), Err)
    }

    /// The window closed some other way, such as by the compositor: that counts as giving up.
    fn closed(&mut self) {
        if self.slot.borrow().is_none() {
            let result = self.given_up();
            self.slot.replace(Some(result));
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let step = self.overlay.show(ui);
        self.after(&ui.ctx().clone(), step);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.closed();
    }
}

#[cfg(test)]
mod app_tests {
    use super::*;
    use crate::overlay::selection::OnRelease;
    use crate::test_support::{Stub, rect, scratch, scratch_path, size, stub_server};

    /// An app over a 4x4 image saving into the scratch folder `dir`, and its result slot.
    fn app(server: Stub, dir: &str) -> Result<(App, Slot)> {
        let image = RgbImage::new(size(4, 4), vec![7; 48])?;
        let export = Export::new(scratch(dir)?, stub_server(server)?);
        let slot: Slot = Rc::default();
        Ok((
            App::new(
                image,
                Start::Draw(OnRelease::Adjust),
                Tint::default(),
                export,
                Rc::clone(&slot),
            ),
            slot,
        ))
    }

    fn remove(dir: &str) -> Result<()> {
        std::fs::remove_dir_all(scratch_path(dir))?;
        Ok(())
    }

    #[test]
    fn continue_leaves_no_result() -> Result<()> {
        let (mut app, slot) = app(Stub::Ready, "app-continue")?;
        app.after(&egui::Context::default(), Step::Continue);
        assert!(slot.borrow().is_none());
        Ok(())
    }

    #[test]
    fn cancel_ends_as_cancelled() -> Result<()> {
        let (mut app, slot) = app(Stub::Ready, "app-cancel")?;
        app.after(&egui::Context::default(), Step::Cancel);
        assert!(matches!(take_result(&slot)?, Outcome::Cancelled));
        Ok(())
    }

    #[test]
    fn confirm_ends_with_the_saved_file() -> Result<()> {
        let (mut app, slot) = app(Stub::Ready, "app-confirm")?;
        app.after(
            &egui::Context::default(),
            Step::Confirm(rect((0, 0), (1, 1))),
        );
        let Outcome::Taken {
            area,
            delivered: Delivered::Saved(path),
        } = take_result(&slot)?
        else {
            return Err(anyhow!("not saved"));
        };
        assert!(path.exists());
        assert_eq!(area, rect((0, 0), (1, 1)));
        remove("app-confirm")
    }

    #[test]
    fn a_failed_delivery_stays_open_and_a_cancel_returns_the_failure() -> Result<()> {
        let (mut app, slot) = app(Stub::Fails, "app-failed")?;
        let ctx = egui::Context::default();
        app.after(&ctx, Step::Confirm(rect((0, 0), (1, 1))));
        assert!(slot.borrow().is_none(), "the overlay stays open");
        app.after(&ctx, Step::Cancel);
        let error = take_result(&slot).err().map(|e| e.root_cause().to_string());
        assert_eq!(error, Some("boom".to_owned()));
        remove("app-failed")
    }

    #[test]
    fn closing_the_window_counts_as_giving_up() -> Result<()> {
        let (mut app, slot) = app(Stub::Ready, "app-closed")?;
        app.closed();
        assert!(matches!(take_result(&slot)?, Outcome::Cancelled));
        Ok(())
    }

    #[test]
    fn closing_after_a_result_keeps_it() -> Result<()> {
        let (mut app, slot) = app(Stub::Ready, "app-kept")?;
        app.slot.replace(Some(Err(anyhow!("kept"))));
        app.closed();
        let error = take_result(&slot).err().map(|e| e.to_string());
        assert_eq!(error, Some("kept".to_owned()));
        Ok(())
    }

    #[test]
    fn no_result_is_an_error() {
        assert!(take_result(&Slot::default()).is_err());
    }
}
