//! A font family choice composed from design-system parts until it has a DropdownMenu: a button
//! with the family's name that opens a Popover with a filter TextField and a scrolling list.

use eframe::egui::{ScrollArea, Ui};
use operator_ui_egui::components::action_button::{ActionButton, ButtonVariant};
use operator_ui_egui::components::field::{FieldProps, InputProps};
use operator_ui_egui::components::popover::{Placement, Popover, PopoverAnchor};
use operator_ui_egui::components::text_field::TextField;
use operator_ui_egui::core::button::ButtonProps;
use operator_ui_egui::core::units::{dim, du};
use operator_ui_egui::icons;

/// How many rows of the list show at once.
const ROWS: f32 = 12.0;

/// The families whose name holds every word of `filter`, ignoring case.
pub fn matching<'a>(families: &'a [String], filter: &str) -> Vec<&'a str> {
    let words: Vec<String> = filter.split_whitespace().map(str::to_lowercase).collect();
    families
        .iter()
        .filter(|family| {
            let name = family.to_lowercase();
            words.iter().all(|word| name.contains(word.as_str()))
        })
        .map(String::as_str)
        .collect()
}

/// What the picker keeps between frames: whether the list is open, and the filter.
#[derive(Clone, Debug, Default)]
struct Memory {
    open: bool,
    filter: String,
}

/// A button naming `family` that opens the list of `families`; returns whether a pick changed
/// `family` this frame.
pub fn font_button(ui: &mut Ui, families: &[String], family: &mut String) -> bool {
    let id = ui.make_persistent_id("pv-font-family");
    let mut memory: Memory = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let button = ActionButton::new(family)
        .icon(&icons::ARROW_DROP_DOWN)
        .selected(memory.open)
        .show(ui);
    if button.clicked() {
        memory.open = !memory.open;
        memory.filter.clear();
    }
    let focus = button.clicked() && memory.open;
    let mut picked = None;
    Popover::new(id, PopoverAnchor::Rect(button.rect))
        .placement(Placement::BelowStart)
        .label("Font family")
        .show(ui.ctx(), &mut memory.open, |ui, _| {
            picked = list(ui, families, family, &mut memory.filter, focus);
        });
    let changed = picked.as_ref().is_some_and(|name| name != family);
    if let Some(name) = picked {
        *family = name;
        memory.open = false;
    }
    ui.data_mut(|d| d.insert_temp(id, memory));
    changed
}

/// The filter, focused when `focus`, and the matching families; returns the one clicked.
fn list(
    ui: &mut Ui,
    families: &[String],
    current: &str,
    filter: &mut String,
    focus: bool,
) -> Option<String> {
    let field = TextField::new(filter)
        .label("Filter")
        .placeholder("Family name")
        .show(ui);
    if focus {
        field.request_focus();
    }
    let shown = matching(families, filter);
    let row = du(dim::ROW_COMPACT);
    let mut picked = None;
    ScrollArea::vertical()
        .max_height(row * ROWS)
        .auto_shrink([false, true])
        .show_rows(ui, row, shown.len(), |ui, rows| {
            for &name in &shown[rows] {
                let button = ActionButton::new(name)
                    .variant(ButtonVariant::Ghost)
                    .selected(name == current)
                    .show(ui);
                if button.clicked() {
                    picked = Some(name.to_owned());
                }
            }
        });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_filter_keeps_families_holding_every_word() {
        let families =
            ["Noto Sans", "Noto Serif", "DejaVu Sans Mono", "Cantarell"].map(str::to_owned);
        assert_eq!(
            matching(&families, ""),
            ["Noto Sans", "Noto Serif", "DejaVu Sans Mono", "Cantarell"]
        );
        assert_eq!(
            matching(&families, "sans"),
            ["Noto Sans", "DejaVu Sans Mono"]
        );
        assert_eq!(matching(&families, "  MONO  sans "), ["DejaVu Sans Mono"]);
        assert!(matching(&families, "comic").is_empty());
    }
}
