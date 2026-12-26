//! The screen magnifier: the frozen monitor under a lens that follows the pointer, showing the
//! pixels around it zoomed by one of a few whole factors, which the wheel or + and - change. Esc
//! or a right click closes.
//!
//! Frozen, not live: on Wayland a client learns where the pointer is only over its own windows,
//! and any window of its own over the screen would be in every KWin capture it took, so a live
//! lens would need a KWin script or input polling.

use eframe::egui::{self, CursorIcon, Event, Painter, PointerButton, Pos2, Rect, Stroke, Ui, vec2};
use operator_ui_egui::Theme;
use operator_ui_egui::core::elevation::{paint_raised_outline, paint_raised_shadow};
use operator_ui_egui::core::units::{BORDER, dim, du};

use crate::geometry::{Pixel, PixelRect};
use crate::image::RgbImage;
use crate::overlay::frozen::{Frozen, Input};
use crate::overlay::guides::Tint;
use crate::overlay::layout::Mapping;
use crate::overlay::magnifier::{Grid, zoom_rects};
use crate::overlay::view::paint_label;

use super::{Screen, Wheel};

/// The zoom factors, in screen pixels per image pixel.
const ZOOMS: [u32; 7] = [2, 3, 4, 6, 8, 12, 16];
/// The zoom the magnifier starts at: 4x.
const START: usize = 2;
/// The lens side it aims at, in points; the lens is a whole odd number of zoomed pixels, so the
/// pixel under the pointer sits in its middle.
const LENS: f32 = 40.0 * du(dim::GUTTER);

/// The lens grid at `zoom` when one image pixel is `point_size` points: as many cells as fit in
/// [`LENS`], made odd.
fn lens(zoom: u32, point_size: f32) -> Grid {
    let cell = zoom as f32 * point_size;
    let fit = ((LENS / cell).floor() as u32).max(1);
    Grid {
        cells: if fit.is_multiple_of(2) { fit - 1 } else { fit },
        cell,
    }
}

/// The zoom index `steps` away (positive zooms in) from `index`, kept in [`ZOOMS`].
fn stepped(index: usize, steps: i32) -> usize {
    let moved = index as i64 + i64::from(steps);
    moved.clamp(0, ZOOMS.len() as i64 - 1) as usize
}

/// The magnifier screen.
pub struct Magnify {
    frozen: Frozen,
    /// Which of [`ZOOMS`] is shown.
    zoom: usize,
    wheel: Wheel,
}

impl Magnify {
    pub fn new(image: RgbImage) -> Self {
        Self {
            // The lens hides the guide lines' crossing, so they never show; the tint is moot.
            frozen: Frozen::new(image, Tint::default()),
            zoom: START,
            wheel: Wheel::default(),
        }
    }

    /// The zoom factor shown now.
    pub fn zoom(&self) -> u32 {
        ZOOMS[self.zoom]
    }

    /// Acts on `event`; true when it closes the magnifier.
    fn handle(&mut self, event: &Event) -> bool {
        match event {
            Event::MouseWheel { unit, delta, .. } => {
                self.zoom = stepped(self.zoom, self.wheel.steps(*unit, delta.y));
            }
            Event::Key {
                key, pressed: true, ..
            } => match key {
                egui::Key::Escape => return true,
                egui::Key::Plus | egui::Key::Equals => self.zoom = stepped(self.zoom, 1),
                egui::Key::Minus => self.zoom = stepped(self.zoom, -1),
                _ => {}
            },
            Event::PointerButton {
                button: PointerButton::Secondary,
                pressed: true,
                ..
            } => return true,
            _ => {}
        }
        false
    }

    /// Paints the lens centred on the pixel under `pos`, and its label.
    fn paint_lens(&mut self, ui: &Ui, painter: &Painter, mapping: &Mapping, pos: Pos2) {
        let theme = Theme::get(ui.ctx());
        let palette = theme.palette;
        let at = mapping.pixel_at(pos);
        let pixel = mapping.rect_of(PixelRect::spanning(at, at));
        let grid = lens(self.zoom(), pixel.width());
        let side = grid.cells as f32 * grid.cell;
        let area = Rect::from_center_size(pixel.center(), vec2(side, side));
        paint_raised_shadow(painter, area, dim::RAISED_SHADOW, &palette);
        painter.rect_filled(area, 0.0, palette.background);
        let texture = self.frozen.texture(ui.ctx());
        let (target, uv) = zoom_rects(area, at, self.frozen.image().size(), grid);
        painter.image(texture, target, uv, egui::Color32::WHITE);
        paint_raised_outline(painter, area, &palette);
        let middle = Rect::from_center_size(area.center(), vec2(grid.cell, grid.cell));
        painter.rect_stroke(
            middle.expand(BORDER),
            0.0,
            Stroke::new(BORDER, palette.accent),
            egui::StrokeKind::Inside,
        );
        let label = label(self.zoom(), at, self.frozen.image().pixel(at));
        paint_label(ui, painter, label, area, &theme);
    }
}

/// The lens label: the zoom, the pixel and its colour, and the keys.
fn label(zoom: u32, at: Pixel, rgb: Option<[u8; 3]>) -> String {
    let colour = rgb.map_or_else(String::new, |rgb| {
        format!("   {}", crate::colour::Notation::Hex.text(rgb))
    });
    format!(
        "{zoom}\u{d7}   {}, {}{colour}  \u{b7}  wheel or + -: zoom  \u{b7}  Esc",
        at.x, at.y
    )
}

impl Screen for Magnify {
    type Done = ();

    fn show(&mut self, ui: &mut Ui) -> Option<()> {
        let Input {
            view,
            mapping,
            events,
            hover,
            ..
        } = self.frozen.input(ui.ctx());
        if events.iter().any(|event| self.handle(event)) {
            return Some(());
        }
        let painter = self.frozen.painter(ui, view);
        if let Some(pos) = hover {
            self.paint_lens(ui, &painter, &mapping, pos);
            ui.ctx().set_cursor_icon(CursorIcon::None);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{px, size, wheel_notches};
    use anyhow::Result;
    use eframe::egui::{Key, pos2};
    use egui_kittest::Harness;

    #[test]
    fn the_lens_is_an_odd_number_of_whole_zoomed_pixels() {
        // LENS is 320 points.
        assert_eq!(
            lens(4, 1.0),
            Grid {
                cells: 79,
                cell: 4.0
            }
        );
        assert_eq!(
            lens(16, 1.0),
            Grid {
                cells: 19,
                cell: 16.0
            }
        );
        assert_eq!(
            lens(3, 0.5),
            Grid {
                cells: 213,
                cell: 1.5
            }
        );
        assert_eq!(lens(16, 400.0).cells, 1);
    }

    #[test]
    fn a_step_zooms_in_or_out_within_the_levels() {
        assert_eq!(stepped(2, 1), 3);
        assert_eq!(stepped(2, -1), 1);
        assert_eq!(stepped(2, 0), 2);
        assert_eq!(stepped(2, 3), 5);
        assert_eq!(stepped(0, -1), 0);
        assert_eq!(stepped(ZOOMS.len() - 1, 1), ZOOMS.len() - 1);
    }

    #[test]
    fn the_label_gives_zoom_pixel_and_colour() {
        assert_eq!(
            label(4, px(12, 3), Some([255, 0, 16])),
            "4\u{d7}   12, 3   #FF0010  \u{b7}  wheel or + -: zoom  \u{b7}  Esc"
        );
    }

    fn harness() -> Result<Harness<'static, (Magnify, bool)>> {
        let image = RgbImage::new(size(40, 20), vec![90; 3 * 40 * 20])?;
        Ok(Harness::builder()
            .with_size(vec2(40.0, 20.0))
            .with_context_setup(operator_ui_egui::install_fonts)
            .build_ui_state(
                |ui, (magnify, closed): &mut (Magnify, bool)| {
                    *closed |= magnify.show(ui).is_some();
                },
                (Magnify::new(image), false),
            ))
    }

    fn wheel(harness: &Harness<'_, (Magnify, bool)>, y: f32) {
        harness.event(wheel_notches(y));
    }

    #[test]
    fn the_wheel_and_keys_change_the_zoom_and_esc_closes() -> Result<()> {
        let mut harness = harness()?;
        harness.hover_at(pos2(20.0, 10.0));
        harness.step();
        assert_eq!(harness.state().0.zoom(), 4);
        wheel(&harness, 1.0);
        harness.step();
        assert_eq!(harness.state().0.zoom(), 6);
        harness.key_press(Key::Minus);
        harness.key_press(Key::Minus);
        harness.step();
        assert_eq!(harness.state().0.zoom(), 3);
        harness.key_press(Key::Equals);
        harness.key_press(Key::Plus);
        harness.step();
        assert_eq!(harness.state().0.zoom(), 6);
        assert!(!harness.state().1);
        harness.key_press(Key::Escape);
        harness.step();
        assert!(harness.state().1);
        Ok(())
    }

    #[test]
    fn a_right_click_closes() -> Result<()> {
        let mut harness = harness()?;
        harness.event(Event::PointerButton {
            pos: pos2(5.0, 5.0),
            button: PointerButton::Secondary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.step();
        assert!(harness.state().1);
        Ok(())
    }
}
