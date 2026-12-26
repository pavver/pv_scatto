//! The style panel: the controls of the look a tool draws with, or of the selected object, each
//! shown only for the tools that use it.

use eframe::egui::Ui;
use operator_ui_egui::Theme;
use operator_ui_egui::components::checkbox::Checkbox;
use operator_ui_egui::components::field::FieldProps;
use operator_ui_egui::components::segmented_control::{SegmentItem, SegmentedControl};
use operator_ui_egui::components::value_fields::NumberField;
use operator_ui_egui::core::typography::{TextStyle, Type};
use operator_ui_egui::core::units::{dim, du};

use super::color::color_button;
use super::font_picker::font_button;
use super::look::{Fill, HeadKind, Look};
use super::tool::Tool;
use crate::editor::style::{Color, Dash, Length, Opacity};

const DASHES: [Dash; 4] = [Dash::Solid, Dash::Dashed, Dash::Dotted, Dash::DashDot];
const DASH_ITEMS: [SegmentItem<'static>; 4] = [
    SegmentItem::text("Solid"),
    SegmentItem::text("Dash"),
    SegmentItem::text("Dot"),
    SegmentItem::text("Dash dot"),
];
const HEADS: [HeadKind; 4] = [
    HeadKind::None,
    HeadKind::Triangle,
    HeadKind::Open,
    HeadKind::Disc,
];
const HEAD_ITEMS: [SegmentItem<'static>; 4] = [
    SegmentItem::text("None"),
    SegmentItem::text("Arrow"),
    SegmentItem::text("Open"),
    SegmentItem::text("Dot"),
];
const FILLS: [Fill; 3] = [Fill::Outline, Fill::Filled, Fill::Both];
const FILL_ITEMS: [SegmentItem<'static>; 3] = [
    SegmentItem::text("Outline"),
    SegmentItem::text("Fill"),
    SegmentItem::text("Both"),
];

/// Which controls a tool's look shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Parts {
    color: bool,
    stroke: bool,
    heads: bool,
    fill: bool,
    font: bool,
    strength: Option<&'static str>,
    opacity: bool,
}

/// The controls `tool` uses with `look`.
fn parts(tool: Tool, look: &Look) -> Parts {
    let none = Parts {
        color: false,
        stroke: false,
        heads: false,
        fill: false,
        font: false,
        strength: None,
        opacity: false,
    };
    let shape = matches!(tool, Tool::Rectangle | Tool::Ellipse);
    match tool {
        Tool::Select | Tool::Crop => none,
        Tool::Line | Tool::Arrow => Parts {
            color: true,
            stroke: true,
            heads: true,
            opacity: true,
            ..none
        },
        _ if shape => Parts {
            color: look.paint != Fill::Filled,
            stroke: look.paint != Fill::Filled,
            fill: true,
            opacity: true,
            ..none
        },
        Tool::Text => Parts {
            color: true,
            font: true,
            opacity: true,
            ..none
        },
        Tool::Highlighter => Parts {
            color: true,
            ..none
        },
        Tool::Step => Parts {
            color: true,
            strength: Some("Size"),
            opacity: true,
            ..none
        },
        Tool::Blur => Parts {
            strength: Some("Blur radius"),
            ..none
        },
        _ => Parts {
            strength: Some("Block size"),
            ..none
        },
    }
}

/// A small heading over a group of controls.
fn caption(ui: &mut Ui, text: &str) {
    let theme = Theme::get(ui.ctx());
    let rich = theme.rich(
        text,
        TextStyle::of(Type::Caption),
        theme.palette.text_secondary,
    );
    ui.add_space(du(dim::PAD_TIGHT));
    ui.label(rich);
}

/// A segmented choice among `values`; returns whether the user changed `value`.
fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    label: &str,
    items: &[SegmentItem<'_>],
    values: &[T],
    value: &mut T,
) -> bool {
    caption(ui, label);
    let mut index = values.iter().position(|v| v == value).unwrap_or(0);
    SegmentedControl::new(items, &mut index)
        .label(label)
        .show(ui);
    let picked = values.get(index).copied().unwrap_or(*value);
    let changed = picked != *value;
    *value = picked;
    changed
}

/// A whole-number field for a length within `min..=max` pixels.
fn length(ui: &mut Ui, label: &str, value: &mut Length, min: f64, max: f64) -> bool {
    let mut number = Some(f64::from(value.get()));
    let response = NumberField::new(&mut number)
        .label(label)
        .min(min)
        .max(max)
        .step(1.0)
        .decimals(0)
        .unit("px")
        .steppers(true)
        .show(ui);
    let Some(typed) = number.filter(|_| response.committed) else {
        return false;
    };
    let typed = Length::clamped(typed as f32);
    let changed = typed != *value;
    *value = typed;
    changed
}

pub(super) fn opacity(ui: &mut Ui, value: &mut Opacity) -> bool {
    let mut number = Some(value.fraction() as f64 * 100.0);
    let response = NumberField::new(&mut number)
        .label("Opacity")
        .min(1.0)
        .max(100.0)
        .step(10.0)
        .decimals(0)
        .unit("%")
        .steppers(true)
        .show(ui);
    let typed = number
        .filter(|_| response.committed)
        .and_then(|n| Opacity::percent(n.round().clamp(1.0, 100.0) as u8));
    match typed {
        Some(typed) if typed != *value => {
            *value = typed;
            true
        }
        _ => false,
    }
}

fn colour(ui: &mut Ui, label: &str, value: &mut Color) -> bool {
    ui.horizontal(|ui| {
        let changed = color_button(ui, label, value);
        ui.label(label);
        changed
    })
    .inner
}

/// The controls of `look` for `tool`, titled `title`; returns whether the user changed it.
pub fn show(ui: &mut Ui, title: &str, tool: Tool, look: &mut Look, families: &[String]) -> bool {
    let theme = Theme::get(ui.ctx());
    ui.label(theme.rich(
        title,
        TextStyle::of(Type::SectionTitle),
        theme.palette.text_primary,
    ));
    let blank = parts(Tool::Select, look);
    let parts = parts(tool, look);
    let mut changed = false;
    if parts == blank {
        caption(ui, hint(tool));
        return false;
    }
    if parts.fill {
        changed |= choice(ui, "Paint", &FILL_ITEMS, &FILLS, &mut look.paint);
    }
    if parts.color {
        let label = if parts.stroke {
            "Line colour"
        } else {
            "Colour"
        };
        changed |= colour(ui, label, &mut look.color);
    }
    if parts.fill && look.paint != Fill::Outline {
        changed |= colour(ui, "Fill colour", &mut look.fill);
    }
    if parts.stroke && (!parts.fill || look.paint != Fill::Filled) {
        changed |= length(ui, "Width", &mut look.width, 1.0, 100.0);
        changed |= choice(ui, "Dash", &DASH_ITEMS, &DASHES, &mut look.dash);
    }
    if parts.heads {
        changed |= choice(ui, "Start", &HEAD_ITEMS, &HEADS, &mut look.start);
        changed |= choice(ui, "End", &HEAD_ITEMS, &HEADS, &mut look.end);
    }
    if parts.font {
        changed |= font(ui, look, families);
    }
    if let Some(label) = parts.strength {
        changed |= length(ui, label, &mut look.strength, 1.0, 200.0);
    }
    if parts.opacity {
        changed |= opacity(ui, &mut look.opacity);
    }
    changed
}

/// The text controls: family, size, bold, italic and the box behind.
fn font(ui: &mut Ui, look: &mut Look, families: &[String]) -> bool {
    caption(ui, "Font");
    let mut changed = font_button(ui, families, &mut look.font.family);
    changed |= length(ui, "Size", &mut look.font.size, 4.0, 400.0);
    ui.horizontal(|ui| {
        changed |= Checkbox::new(&mut look.font.bold)
            .text("Bold")
            .show(ui)
            .clicked();
        changed |= Checkbox::new(&mut look.font.italic)
            .text("Italic")
            .show(ui)
            .clicked();
    });
    let mut boxed = look.background.is_some();
    if Checkbox::new(&mut boxed)
        .text("Box behind")
        .show(ui)
        .clicked()
    {
        look.background = boxed.then_some(Color::WHITE);
        changed = true;
    }
    if let Some(background) = &mut look.background {
        changed |= colour(ui, "Box colour", background);
    }
    changed
}

/// What to do with a tool that has no look.
fn hint(tool: Tool) -> &'static str {
    match tool {
        Tool::Crop => "Drag over the part of the image to keep.",
        _ => "Click an object to select it; drag it or its handles to change it.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_tool_shows_only_the_controls_it_uses() {
        let look = |tool| Look::default_for(tool);
        let line = parts(Tool::Line, &look(Tool::Line));
        assert!(line.stroke && line.heads && line.color && !line.fill && !line.font);
        let text = parts(Tool::Text, &look(Tool::Text));
        assert!(text.font && text.color && !text.stroke);
        assert_eq!(
            parts(Tool::Blur, &look(Tool::Blur)).strength,
            Some("Blur radius")
        );
        assert_eq!(
            parts(Tool::Pixelate, &look(Tool::Pixelate)).strength,
            Some("Block size")
        );
        assert_eq!(parts(Tool::Step, &look(Tool::Step)).strength, Some("Size"));
        let marker = parts(Tool::Highlighter, &look(Tool::Highlighter));
        assert!(marker.color && !marker.opacity);
        assert_eq!(
            parts(Tool::Crop, &look(Tool::Crop)),
            parts(Tool::Select, &look(Tool::Select))
        );
    }

    #[test]
    fn a_filled_shape_has_no_line_controls() {
        let mut look = Look::default_for(Tool::Rectangle);
        assert!(parts(Tool::Rectangle, &look).stroke);
        look.paint = Fill::Filled;
        let filled = parts(Tool::Ellipse, &look);
        assert!(filled.fill && !filled.stroke && !filled.color);
    }
}
