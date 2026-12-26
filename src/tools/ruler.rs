//! The screen ruler: the frozen monitor with the guide lines and the magnifier; a drag measures
//! from the pixel pressed to the pixel released, and a label gives the width and height spanned
//! in pixels (both ends counted, as the selection's size label counts them), then the length of
//! the line between the two pixels' centres and its angle. Shift keeps the line level or upright; a new drag measures again; Esc or a
//! right click closes.

use eframe::egui::{CursorIcon, Event, Painter, PointerButton, Rect, Stroke, Ui, vec2};
use operator_ui_egui::Theme;
use operator_ui_egui::core::units::{BORDER, dim, du};

use crate::geometry::{Pixel, PixelRect};
use crate::image::RgbImage;
use crate::overlay::frozen::{Frozen, Input};
use crate::overlay::guides::Tint;
use crate::overlay::layout::Mapping;
use crate::overlay::view::{near_pointer, paint_label};

use super::Screen;

/// The side of an end mark, in points.
const END: f32 = du(dim::PAD_SMALL);

/// The end of a line from `from` towards `to`; `level` keeps it horizontal or vertical,
/// whichever is nearer.
fn snapped(from: Pixel, to: Pixel, level: bool) -> Pixel {
    if !level {
        return to;
    }
    if from.x.abs_diff(to.x) >= from.y.abs_diff(to.y) {
        Pixel { x: to.x, y: from.y }
    } else {
        Pixel { x: from.x, y: to.y }
    }
}

/// The label of a line from `from` to `to`: the width and height spanned, both ends counted;
/// then the line's length between the two pixels' centres and its angle counterclockwise from the
/// right, as on a protractor.
fn measure(from: Pixel, to: Pixel) -> String {
    let (width, height) = (from.x.abs_diff(to.x) + 1, from.y.abs_diff(to.y) + 1);
    let rise = f64::from(from.y) - f64::from(to.y);
    let run = f64::from(to.x) - f64::from(from.x);
    let length = run.hypot(rise);
    let angle = rise.atan2(run).to_degrees();
    format!("{width} \u{d7} {height} px   length {length:.1} px   {angle:.1}\u{b0}")
}

/// A line being drawn or drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Line {
    from: Pixel,
    /// The pixel under the pointer, before Shift keeps the line level.
    pointer: Pixel,
    /// Whether the button is still down.
    drawing: bool,
    /// Whether the line is kept level or upright.
    level: bool,
}

impl Line {
    fn to(self) -> Pixel {
        snapped(self.from, self.pointer, self.level)
    }
}

/// The ruler screen.
pub struct Ruler {
    frozen: Frozen,
    line: Option<Line>,
}

impl Ruler {
    pub fn new(image: RgbImage, tint: Tint) -> Self {
        Self {
            frozen: Frozen::new(image, tint),
            line: None,
        }
    }

    /// The line measured now: its first and last pixels.
    #[cfg(test)]
    fn measured(&self) -> Option<(Pixel, Pixel)> {
        self.line.map(|line| (line.from, line.to()))
    }

    /// Acts on `event`; true when it closes the ruler.
    fn handle(&mut self, event: &Event, mapping: &Mapping) -> bool {
        if self.frozen.take_key(event) {
            return false;
        }
        let drawn = self.line.filter(|line| line.drawing);
        match event {
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                ..
            } => self.button(mapping.pixel_at(*pos), *pressed),
            Event::PointerMoved(pos) => {
                if let Some(line) = drawn {
                    self.line = Some(Line {
                        pointer: mapping.pixel_at(*pos),
                        ..line
                    });
                }
            }
            Event::PointerButton {
                button: PointerButton::Secondary,
                pressed: true,
                ..
            } => return true,
            Event::Key {
                key: eframe::egui::Key::Escape,
                pressed: true,
                ..
            } => return true,
            _ => {}
        }
        false
    }

    /// A press at `at` starts a line, unless one is being drawn; a release ends the one drawn.
    fn button(&mut self, at: Pixel, pressed: bool) {
        match (self.line.filter(|line| line.drawing), pressed) {
            (Some(line), _) => {
                self.line = Some(Line {
                    pointer: at,
                    drawing: pressed,
                    ..line
                });
            }
            (None, true) => {
                self.line = Some(Line {
                    from: at,
                    pointer: at,
                    drawing: true,
                    level: false,
                });
            }
            (None, false) => {}
        }
    }

    /// Paints the line with its end marks and its label.
    fn paint_line(&self, ui: &Ui, painter: &Painter, mapping: &Mapping, theme: &Theme) {
        let Some(line) = self.line else {
            return;
        };
        let (from, to) = (line.from, line.to());
        let centre = |p: Pixel| mapping.rect_of(PixelRect::spanning(p, p)).center();
        let ends = [centre(from), centre(to)];
        let palette = theme.palette;
        painter.line_segment(ends, Stroke::new(3.0 * BORDER, palette.background));
        painter.line_segment(ends, Stroke::new(BORDER, palette.accent));
        for end in ends {
            painter.rect_filled(
                Rect::from_center_size(end, vec2(END, END)),
                0.0,
                palette.accent,
            );
        }
        let spanned = mapping.rect_of(PixelRect::spanning(from, to));
        paint_label(ui, painter, measure(from, to), spanned, theme);
    }
}

impl Screen for Ruler {
    type Done = ();

    fn show(&mut self, ui: &mut Ui) -> Option<()> {
        let Input {
            view,
            mapping,
            events,
            hover,
            shift,
        } = self.frozen.input(ui.ctx());
        for event in &events {
            if self.handle(event, &mapping) {
                return Some(());
            }
        }
        if let Some(line) = self.line.as_mut().filter(|line| line.drawing) {
            line.level = shift;
        }
        let painter = self.frozen.painter(ui, view);
        if let Some(pos) = hover {
            self.frozen.paint_guides(&painter, &mapping, pos);
        }
        let theme = Theme::get(ui.ctx());
        self.paint_line(ui, &painter, &mapping, &theme);
        if let Some(pos) = hover {
            if self.line.is_none() {
                paint_label(ui, &painter, HINT.to_owned(), near_pointer(pos), &theme);
            }
            self.frozen.paint_magnifier(ui, &painter, &mapping, pos);
            ui.ctx().set_cursor_icon(CursorIcon::None);
        }
        None
    }
}

/// The label beside the pointer before the first line.
const HINT: &str = "Drag to measure  \u{b7}  Shift: level or upright  \u{b7}  Esc";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{px, size};
    use anyhow::Result;
    use eframe::egui::{Key, Modifiers, Pos2, pos2};
    use egui_kittest::Harness;

    #[test]
    fn shift_keeps_the_line_on_the_nearer_axis() {
        let from = px(10, 10);
        assert_eq!(snapped(from, px(20, 13), false), px(20, 13));
        assert_eq!(snapped(from, px(20, 13), true), px(20, 10));
        assert_eq!(snapped(from, px(8, 30), true), px(10, 30));
        assert_eq!(snapped(from, px(14, 6), true), px(14, 10));
    }

    #[test]
    fn the_label_gives_the_span_the_length_and_the_angle() {
        assert_eq!(
            measure(px(0, 0), px(2, 3)),
            "3 \u{d7} 4 px   length 3.6 px   -56.3\u{b0}"
        );
        assert_eq!(
            measure(px(10, 5), px(1, 5)),
            "10 \u{d7} 1 px   length 9.0 px   180.0\u{b0}"
        );
        assert_eq!(
            measure(px(4, 9), px(4, 0)),
            "1 \u{d7} 10 px   length 9.0 px   90.0\u{b0}"
        );
        assert_eq!(
            measure(px(4, 4), px(4, 4)),
            "1 \u{d7} 1 px   length 0.0 px   0.0\u{b0}"
        );
    }

    fn harness() -> Result<Harness<'static, (Ruler, bool)>> {
        let image = RgbImage::new(size(40, 20), vec![90; 3 * 40 * 20])?;
        Ok(Harness::builder()
            .with_size(vec2(40.0, 20.0))
            .with_context_setup(operator_ui_egui::install_fonts)
            .build_ui_state(
                |ui, (ruler, closed): &mut (Ruler, bool)| {
                    *closed |= ruler.show(ui).is_some();
                },
                (Ruler::new(image, Tint::default()), false),
            ))
    }

    fn button(harness: &Harness<'_, (Ruler, bool)>, at: Pos2, pressed: bool) {
        harness.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }

    #[test]
    fn a_drag_measures_from_press_to_release_and_a_new_one_starts_over() -> Result<()> {
        let mut harness = harness()?;
        harness.hover_at(pos2(2.5, 3.5));
        button(&harness, pos2(2.5, 3.5), true);
        harness.hover_at(pos2(12.5, 8.5));
        button(&harness, pos2(12.5, 8.5), false);
        harness.hover_at(pos2(30.5, 1.5));
        harness.step();
        assert_eq!(harness.state().0.measured(), Some((px(2, 3), px(12, 8))));
        button(&harness, pos2(5.5, 5.5), true);
        harness.step();
        assert_eq!(harness.state().0.measured(), Some((px(5, 5), px(5, 5))));
        Ok(())
    }

    #[test]
    fn shift_while_drawing_keeps_the_line_level() -> Result<()> {
        let mut harness = harness()?;
        harness.hover_at(pos2(2.5, 3.5));
        button(&harness, pos2(2.5, 3.5), true);
        harness.step();
        harness.event(Event::ModifiersChanged(Modifiers::SHIFT));
        harness.hover_at(pos2(20.5, 6.5));
        harness.step();
        assert_eq!(harness.state().0.measured(), Some((px(2, 3), px(20, 3))));
        button(&harness, pos2(20.5, 6.5), false);
        harness.step();
        harness.step();
        assert_eq!(
            harness.state().0.measured(),
            Some((px(2, 3), px(20, 3))),
            "the released line keeps its end"
        );
        Ok(())
    }

    #[test]
    fn esc_or_a_right_click_closes() -> Result<()> {
        let mut harness = harness()?;
        harness.step();
        assert!(!harness.state().1);
        harness.key_press(Key::Escape);
        harness.step();
        assert!(harness.state().1);
        let mut harness = self::harness()?;
        harness.event(Event::PointerButton {
            pos: pos2(5.5, 5.5),
            button: PointerButton::Secondary,
            pressed: true,
            modifiers: Modifiers::NONE,
        });
        harness.step();
        assert!(harness.state().1);
        Ok(())
    }

    #[test]
    fn the_line_ends_where_the_button_is_released_without_a_move() -> Result<()> {
        let mut harness = harness()?;
        button(&harness, pos2(2.5, 3.5), true);
        button(&harness, pos2(9.5, 3.5), false);
        harness.step();
        harness.step();
        assert_eq!(harness.state().0.measured(), Some((px(2, 3), px(9, 3))));
        Ok(())
    }
}
