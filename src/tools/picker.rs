//! The screen colour picker: the frozen monitor with the guide lines and the magnifier; a click
//! copies the colour of the pixel under the pointer as text, in the notation the user chose with
//! H (HEX), R (RGB), L (HSL) or Tab, and shows it in a notification in all three. Esc or a right
//! click cancels.

use std::path::Path;

use anyhow::Result;
use eframe::egui::{self, CursorIcon, Event, PointerButton, Ui};
use operator_ui_egui::Theme;

use crate::clipboard;
use crate::colour::Notation;
use crate::geometry::Pixel;
use crate::image::RgbImage;
use crate::notify;
use crate::overlay::frozen::{Frozen, Input};
use crate::overlay::guides::Tint;
use crate::overlay::layout::Mapping;
use crate::overlay::view::{near_pointer, paint_label};

use super::{Screen, run_screen};

/// A picked colour and the notation it is copied in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picked {
    pub rgb: [u8; 3],
    pub notation: Notation,
}

impl Picked {
    /// The text put on the clipboard.
    pub fn text(self) -> String {
        self.notation.text(self.rgb)
    }

    /// The notification: what was copied, then the colour in every notation, one per line.
    pub fn report(self) -> (String, String) {
        let all = Notation::ALL.map(|notation| notation.text(self.rgb));
        (format!("Copied {}", self.text()), all.join("\n"))
    }
}

/// How the picker ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Done {
    Picked(Picked),
    Cancelled,
}

/// The picker screen.
pub struct Picker {
    frozen: Frozen,
    notation: Notation,
}

impl Picker {
    pub fn new(image: RgbImage, tint: Tint) -> Self {
        Self {
            frozen: Frozen::new(image, tint),
            notation: Notation::default(),
        }
    }

    /// The notation a click copies in now.
    #[cfg(test)]
    fn notation(&self) -> Notation {
        self.notation
    }

    /// What `event` does: ends the picker, changes the notation, or nothing.
    fn handle(&mut self, event: &Event, mapping: &Mapping, hover: Option<Pixel>) -> Option<Done> {
        if self.frozen.take_key(event) {
            return None;
        }
        let pick = |at: Pixel| -> Option<Done> {
            let rgb = self.frozen.image().pixel(at)?;
            Some(Done::Picked(Picked {
                rgb,
                notation: self.notation,
            }))
        };
        match event {
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                ..
            } => pick(mapping.pixel_at(*pos)),
            Event::PointerButton {
                button: PointerButton::Secondary,
                pressed: true,
                ..
            } => Some(Done::Cancelled),
            Event::Key {
                key: egui::Key::Escape,
                pressed: true,
                ..
            } => Some(Done::Cancelled),
            Event::Key {
                key: egui::Key::Enter,
                pressed: true,
                ..
            } => hover.and_then(pick),
            Event::Key {
                key, pressed: true, ..
            } => {
                self.notation = notation_key(*key, self.notation).unwrap_or(self.notation);
                None
            }
            _ => None,
        }
    }
}

/// The notation a key press switches to from `now`, if it is one of the picker's keys.
fn notation_key(key: egui::Key, now: Notation) -> Option<Notation> {
    match key {
        egui::Key::H => Some(Notation::Hex),
        egui::Key::R => Some(Notation::Rgb),
        egui::Key::L => Some(Notation::Hsl),
        egui::Key::Tab => Some(now.next()),
        _ => None,
    }
}

/// The label beside the pointer: the colour as a click would copy it, and the keys.
fn hint(notation: Notation, rgb: [u8; 3]) -> String {
    format!(
        "{}   {}  \u{b7}  H R L or Tab: format  \u{b7}  Esc",
        notation.text(rgb),
        notation.name()
    )
}

impl Screen for Picker {
    type Done = Done;

    fn show(&mut self, ui: &mut Ui) -> Option<Done> {
        let Input {
            view,
            mapping,
            events,
            hover,
            ..
        } = self.frozen.input(ui.ctx());
        let at = hover.map(|pos| mapping.pixel_at(pos));
        for event in &events {
            if let Some(done) = self.handle(event, &mapping, at) {
                return Some(done);
            }
        }
        let painter = self.frozen.painter(ui, view);
        if let Some(pos) = hover {
            self.frozen.paint_guides(&painter, &mapping, pos);
            if let Some(rgb) = at.and_then(|at| self.frozen.image().pixel(at)) {
                let theme = Theme::get(ui.ctx());
                let hint = hint(self.notation, rgb);
                paint_label(ui, &painter, hint, near_pointer(pos), &theme);
            }
            self.frozen.paint_magnifier(ui, &painter, &mapping, pos);
            ui.ctx().set_cursor_icon(CursorIcon::None);
        }
        None
    }
}

/// Shows the picker over `image`; a picked colour goes on the clipboard through `exe`
/// (pv_scatto itself), into a notification and onto stdout.
pub fn run(image: RgbImage, tint: Tint, exe: &Path) -> Result<()> {
    let Some(Done::Picked(picked)) = run_screen(Picker::new(image, tint), "the colour picker")?
    else {
        return Ok(());
    };
    clipboard::hand_off_text(exe, &picked.text())?;
    let (summary, body) = picked.report();
    notify::info(&summary, &body)?;
    println!("{}", picked.text());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::size;
    use eframe::egui::{Key, Modifiers, Pos2, pos2, vec2};
    use egui_kittest::Harness;

    /// A 20x10 image whose pixel (x, y) is (x, y, 7).
    fn image() -> Result<RgbImage> {
        let rgb = (0..10u8)
            .flat_map(|y| (0..20u8).flat_map(move |x| [x, y, 7]))
            .collect();
        RgbImage::new(size(20, 10), rgb)
    }

    /// The picker under test and how it ended, if it did.
    struct Probe {
        picker: Picker,
        done: Option<Done>,
    }

    fn harness() -> Result<Harness<'static, Probe>> {
        let probe = Probe {
            picker: Picker::new(image()?, Tint::default()),
            done: None,
        };
        Ok(Harness::builder()
            .with_size(vec2(20.0, 10.0))
            .with_context_setup(operator_ui_egui::install_fonts)
            .build_ui_state(
                |ui, probe: &mut Probe| {
                    if let Some(done) = probe.picker.show(ui) {
                        probe.done.get_or_insert(done);
                    }
                },
                probe,
            ))
    }

    fn click(harness: &mut Harness<'_, Probe>, at: Pos2, button: PointerButton) {
        harness.hover_at(at);
        harness.event(Event::PointerButton {
            pos: at,
            button,
            pressed: true,
            modifiers: Modifiers::NONE,
        });
        harness.step();
    }

    #[test]
    fn a_click_picks_the_pixel_under_the_pointer_in_hex() -> Result<()> {
        let mut harness = harness()?;
        click(&mut harness, pos2(3.5, 4.5), PointerButton::Primary);
        let picked = Picked {
            rgb: [3, 4, 7],
            notation: Notation::Hex,
        };
        assert_eq!(harness.state().done, Some(Done::Picked(picked)));
        Ok(())
    }

    #[test]
    fn a_key_chooses_the_notation_before_the_click() -> Result<()> {
        let mut harness = harness()?;
        harness.key_press(Key::L);
        harness.step();
        assert_eq!(harness.state().picker.notation(), Notation::Hsl);
        harness.key_press(Key::H);
        harness.step();
        assert_eq!(harness.state().picker.notation(), Notation::Hex);
        harness.key_press(Key::L);
        harness.step();
        harness.key_press(Key::Tab);
        harness.step();
        click(&mut harness, pos2(1.5, 1.5), PointerButton::Primary);
        let picked = Picked {
            rgb: [1, 1, 7],
            notation: Notation::Hex,
        };
        assert_eq!(harness.state().done, Some(Done::Picked(picked)));
        Ok(())
    }

    #[test]
    fn enter_picks_where_the_pointer_is() -> Result<()> {
        let mut harness = harness()?;
        harness.hover_at(pos2(9.5, 2.5));
        harness.step();
        harness.key_press(Key::R);
        harness.key_press(Key::Enter);
        harness.step();
        let picked = Picked {
            rgb: [9, 2, 7],
            notation: Notation::Rgb,
        };
        assert_eq!(harness.state().done, Some(Done::Picked(picked)));
        Ok(())
    }

    #[test]
    fn esc_or_a_right_click_cancels() -> Result<()> {
        let mut harness = harness()?;
        harness.key_press(Key::Escape);
        harness.step();
        assert_eq!(harness.state().done, Some(Done::Cancelled));
        let mut harness = self::harness()?;
        click(&mut harness, pos2(1.0, 1.0), PointerButton::Secondary);
        assert_eq!(harness.state().done, Some(Done::Cancelled));
        Ok(())
    }

    #[test]
    fn the_notification_names_the_copied_text_and_every_notation() {
        let picked = Picked {
            rgb: [10, 171, 255],
            notation: Notation::Rgb,
        };
        assert_eq!(picked.text(), "rgb(10, 171, 255)");
        assert_eq!(
            picked.report(),
            (
                "Copied rgb(10, 171, 255)".to_owned(),
                "#0AABFF\nrgb(10, 171, 255)\nhsl(201, 100%, 52%)".to_owned()
            )
        );
    }

    #[test]
    fn the_hint_shows_the_colour_as_a_click_would_copy_it() {
        assert_eq!(
            hint(Notation::Hsl, [128, 128, 128]),
            "hsl(0, 0%, 50%)   HSL  \u{b7}  H R L or Tab: format  \u{b7}  Esc"
        );
    }
}
