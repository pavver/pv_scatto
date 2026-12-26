//! A colour choice composed from design-system parts until it has a ColorPicker: a swatch
//! button that opens a Popover with a palette of swatches and a hex TextField.

use eframe::egui::{Color32, Response, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, vec2};
use operator_ui_egui::Theme;
use operator_ui_egui::components::field::{FieldProps, InputProps};
use operator_ui_egui::components::popover::{Placement, Popover, PopoverAnchor};
use operator_ui_egui::components::text_field::TextField;
use operator_ui_egui::components::tooltip::Tooltip;
use operator_ui_egui::core::units::{BORDER, BORDER_THICK, dim, du};

use crate::editor::style::Color;

/// The colours offered at a click, FastStone's basic set: greys, then the hues.
const PALETTE: [Color; 20] = [
    Color::rgb(0, 0, 0),
    Color::rgb(64, 64, 64),
    Color::rgb(128, 128, 128),
    Color::rgb(192, 192, 192),
    Color::rgb(255, 255, 255),
    Color::rgb(230, 30, 30),
    Color::rgb(255, 128, 0),
    Color::rgb(255, 235, 0),
    Color::rgb(128, 200, 0),
    Color::rgb(0, 160, 60),
    Color::rgb(0, 200, 200),
    Color::rgb(0, 120, 255),
    Color::rgb(30, 50, 200),
    Color::rgb(130, 60, 220),
    Color::rgb(230, 0, 160),
    Color::rgb(255, 160, 180),
    Color::rgb(140, 80, 30),
    Color::rgb(255, 220, 150),
    Color::rgb(160, 220, 255),
    Color::rgb(180, 255, 180),
];
/// Swatches per palette row.
const COLUMNS: usize = 5;

/// `color` as `#rrggbb`, or `#rrggbbaa` when it is see-through.
pub fn hex(color: Color) -> String {
    let Color { r, g, b, a } = color;
    match a {
        255 => format!("#{r:02x}{g:02x}{b:02x}"),
        a => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
    }
}

/// The colour a hex text names: `rgb`, `rrggbb` or `rrggbbaa`, with or without `#`.
pub fn parse_hex(text: &str) -> Option<Color> {
    let digits = text.trim().trim_start_matches('#');
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |at: usize| u8::from_str_radix(digits.get(at..at + 2)?, 16).ok();
    let short = |at: usize| {
        let nibble = u8::from_str_radix(digits.get(at..=at)?, 16).ok()?;
        Some(nibble * 17)
    };
    match digits.len() {
        3 => Some(Color::rgb(short(0)?, short(1)?, short(2)?)),
        6 => Some(Color::rgb(byte(0)?, byte(2)?, byte(4)?)),
        8 => Some(Color::rgba(byte(0)?, byte(2)?, byte(4)?, byte(6)?)),
        _ => None,
    }
}

fn color32(color: Color) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r, color.g, color.b, color.a)
}

/// A square button filled with `color`, outlined in the accent when `selected`.
fn swatch(ui: &mut Ui, color: Color, label: &str, selected: bool) -> Response {
    let theme = Theme::get(ui.ctx());
    let side = du(dim::ICON_LARGE);
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, label));
    let palette = &theme.palette;
    let (width, outline) = if selected {
        (BORDER_THICK, palette.accent)
    } else if response.hovered() {
        (BORDER, palette.border_strong)
    } else {
        (BORDER, palette.border)
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, color32(color));
    painter.rect_stroke(rect, 0.0, Stroke::new(width, outline), StrokeKind::Inside);
    Tooltip::new(label).show(ui, &response);
    response
}

/// What a colour button keeps between frames: whether its palette is open, and the hex text.
#[derive(Clone, Debug, Default)]
struct Memory {
    open: bool,
    text: String,
}

/// A button showing `color`, named `label`, that opens the palette; returns whether the colour
/// changed this frame.
pub fn color_button(ui: &mut Ui, label: &str, color: &mut Color) -> bool {
    let id = ui.make_persistent_id(("pv-color", label));
    let mut memory: Memory = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let button = swatch(ui, *color, label, memory.open);
    if button.clicked() {
        memory.open = !memory.open;
        memory.text = hex(*color);
    }
    let before = *color;
    Popover::new(id, PopoverAnchor::Rect(button.rect))
        .placement(Placement::BelowStart)
        .label(label)
        .show(ui.ctx(), &mut memory.open, |ui, _| {
            palette(ui, color, &mut memory.text);
        });
    ui.data_mut(|d| d.insert_temp(id, memory));
    *color != before
}

/// The palette grid and the hex field; a pick, or a valid hex once entered, sets `color`.
fn palette(ui: &mut Ui, color: &mut Color, text: &mut String) {
    let gap = du(dim::GAP_MICRO);
    ui.spacing_mut().item_spacing = vec2(gap, gap);
    for row in PALETTE.chunks(COLUMNS) {
        ui.horizontal(|ui| {
            for &choice in row {
                let opaque = Color { a: 255, ..*color };
                if swatch(ui, choice, &hex(choice), opaque == choice).clicked() {
                    *color = Color {
                        a: color.a,
                        ..choice
                    };
                    *text = hex(*color);
                }
            }
        });
    }
    ui.add_space(du(dim::PAD_TIGHT));
    let field = TextField::new(text)
        .label("Hex")
        .placeholder("#rrggbb")
        .show(ui);
    // Taken on Enter or when the field is left, so one typed colour is one undo step.
    if field.lost_focus() {
        if let Some(typed) = parse_hex(text) {
            *color = typed;
        }
        *text = hex(*color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_reads_back_what_it_writes() {
        for color in [
            Color::BLACK,
            Color::rgb(18, 52, 86),
            Color::rgba(1, 2, 3, 4),
        ] {
            assert_eq!(parse_hex(&hex(color)), Some(color));
        }
        assert_eq!(hex(Color::rgb(255, 0, 16)), "#ff0010");
        assert_eq!(hex(Color::rgba(255, 0, 16, 128)), "#ff001080");
    }

    #[test]
    fn hex_takes_short_and_bare_forms_and_refuses_the_rest() {
        assert_eq!(parse_hex("#f80"), Some(Color::rgb(255, 136, 0)));
        assert_eq!(parse_hex(" 00FF00 "), Some(Color::rgb(0, 255, 0)));
        assert_eq!(
            parse_hex("#12345678"),
            Some(Color::rgba(0x12, 0x34, 0x56, 0x78))
        );
        for bad in [
            "", "#", "#12", "#1234", "#12345", "#gg0000", "#1234567", "red", "#+1+2+3",
        ] {
            assert_eq!(parse_hex(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_palette_is_opaque_and_has_no_repeats() {
        let mut seen = PALETTE.to_vec();
        seen.sort_by_key(|c| (c.r, c.g, c.b));
        seen.dedup();
        assert_eq!(seen.len(), PALETTE.len());
        assert!(PALETTE.iter().all(|c| c.a == 255));
    }
}
