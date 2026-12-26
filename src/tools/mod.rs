//! The screen tools: the colour picker, the ruler and the magnifier over the frozen active monitor,
//! a pin that keeps an image over the other windows, and the capture history.

pub mod history;
pub mod magnify;
pub mod picker;
pub mod pin;
pub mod ruler;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use anyhow::Result;
use eframe::egui::{self, MouseWheelUnit, Ui, ViewportCommand};
use operator_ui_egui::core::units::{dim, du};

use crate::kwin;
use crate::mode::Tool;
use crate::overlay::open_fullscreen;
use crate::settings;

/// Points of smooth scrolling that make one wheel step.
const NOTCH: f32 = 6.0 * du(dim::GUTTER);

/// Turns wheel events into whole zoom steps: a wheel notch (a line or a page) is one step, and
/// smooth scrolling in points adds up to one step per [`NOTCH`], so a touchpad flick does not
/// run through every step at once.
#[derive(Debug, Default)]
pub struct Wheel {
    /// Smooth scrolling not yet turned into a step, in points.
    pending: f32,
}

impl Wheel {
    /// The steps a wheel event of `delta` (positive zooms in) in `unit` makes.
    pub fn steps(&mut self, unit: MouseWheelUnit, delta: f32) -> i32 {
        if unit != MouseWheelUnit::Point {
            return if delta > 0.0 {
                1
            } else if delta < 0.0 {
                -1
            } else {
                0
            };
        }
        self.pending += delta;
        let steps = (self.pending / NOTCH).trunc();
        self.pending -= steps * NOTCH;
        steps as i32
    }
}

/// A fullscreen screen that ends with a `Done` value.
pub trait Screen {
    type Done;
    /// Handles this frame's input and paints; the value it ends with, once it does.
    fn show(&mut self, ui: &mut Ui) -> Option<Self::Done>;
}

/// The window around a [`Screen`], which keeps the value it ended with.
struct ScreenApp<S: Screen> {
    screen: S,
    done: Rc<RefCell<Option<S::Done>>>,
}

impl<S: Screen> eframe::App for ScreenApp<S> {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.done.borrow().is_some() {
            return;
        }
        if let Some(done) = self.screen.show(ui) {
            self.done.replace(Some(done));
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
    }
}

/// Shows `screen` fullscreen until it ends; none when the window closed some other way, such as
/// by the compositor. `what` names the window in the error when it cannot open.
pub fn run_screen<S>(screen: S, what: &str) -> Result<Option<S::Done>>
where
    S: Screen + 'static,
    S::Done: 'static,
{
    let done = Rc::new(RefCell::new(None));
    let app = ScreenApp {
        screen,
        done: Rc::clone(&done),
    };
    open_fullscreen(app, what)?;
    Ok(done.take())
}

/// Runs `tool` over the active monitor, with guide lines tinted as `settings_file` says; `exe`
/// (pv_scatto itself) serves a picked colour on the clipboard.
pub fn run(tool: Tool, exe: &Path, settings_file: &Path) -> Result<()> {
    let tint = || Ok::<_, anyhow::Error>(settings::load(settings_file)?.guides);
    match tool {
        Tool::PickColor => picker::run(kwin::capture_active_screen()?, tint()?, exe),
        Tool::Ruler => {
            let ruler = ruler::Ruler::new(kwin::capture_active_screen()?, tint()?);
            run_screen(ruler, "the ruler").map(drop)
        }
        Tool::Magnify => {
            let magnify = magnify::Magnify::new(kwin::capture_active_screen()?);
            run_screen(magnify, "the magnifier").map(drop)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notch_is_one_step_and_smooth_scrolling_adds_up_to_steps() {
        let mut wheel = Wheel::default();
        assert_eq!(wheel.steps(MouseWheelUnit::Line, 3.0), 1);
        assert_eq!(wheel.steps(MouseWheelUnit::Page, -0.2), -1);
        assert_eq!(wheel.steps(MouseWheelUnit::Line, 0.0), 0);
        assert_eq!(wheel.steps(MouseWheelUnit::Point, 0.6 * NOTCH), 0);
        assert_eq!(wheel.steps(MouseWheelUnit::Point, 0.6 * NOTCH), 1);
        assert_eq!(wheel.steps(MouseWheelUnit::Point, -2.3 * NOTCH), -2);
        assert_eq!(wheel.steps(MouseWheelUnit::Point, 0.2 * NOTCH), 0);
    }
}
