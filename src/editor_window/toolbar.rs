//! The editor's toolbar, composed from design-system parts until it has a Toolbar: groups of
//! IconButtons (each names itself in its tooltip) for the outputs, history, the Image, Effects
//! and Share menus, tools and zoom.

use eframe::egui::Ui;
use operator_ui_egui::components::button_group::ButtonGroup;
use operator_ui_egui::components::icon_button::IconButton;
use operator_ui_egui::core::button::ButtonProps;
use operator_ui_egui::core::units::{dim, du};
use operator_ui_egui::{Icon, icons};

use super::command::Command;
use super::icons::Icons;
use super::tool::Tool;

/// What the toolbar shows besides its buttons.
pub struct State {
    pub tool: Tool,
    pub can_undo: bool,
    pub can_redo: bool,
    /// The zoom in percent.
    pub zoom: f32,
}

/// One button: its icon, its tooltip, whether it can be pressed and its command.
struct Button {
    icon: Icon,
    label: &'static str,
    enabled: bool,
    command: Command,
}

/// A group of `buttons`; returns the command of the one pressed.
fn group(ui: &mut Ui, id: &str, buttons: &[Button]) -> Option<Command> {
    let mut pressed = None;
    ButtonGroup::new(id).exclusive(false).show(ui, |ui| {
        for button in buttons {
            let shown = IconButton::new(button.icon, button.label)
                .enabled(button.enabled)
                .show(ui);
            if shown.clicked() {
                pressed = Some(button.command);
            }
        }
    });
    pressed
}

/// The tool buttons; the current tool shows selected.
fn tools(ui: &mut Ui, icons: &Icons, current: Tool) -> Option<Command> {
    let mut pressed = None;
    ButtonGroup::new("pv-tools")
        .exclusive(false)
        .show(ui, |ui| {
            for tool in Tool::ALL {
                let tooltip = tool.tooltip();
                let shown = IconButton::new(icons.tool(tool), &tooltip)
                    .selected(tool == current)
                    .show(ui);
                if shown.clicked() {
                    pressed = Some(Command::Tool(tool));
                }
            }
        });
    pressed
}

/// Shows the toolbar; returns the command of the button pressed.
pub fn show(ui: &mut Ui, icons: &Icons, state: &State) -> Option<Command> {
    let gap = du(dim::GUTTER);
    let mut pressed = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        let outputs = [
            Button {
                icon: Icon::system(&icons::CONTENT_COPY),
                label: "Copy to the clipboard (Ctrl+C)",
                enabled: true,
                command: Command::Copy,
            },
            Button {
                icon: Icon::system(&icons::SAVE),
                label: "Save (Ctrl+S)",
                enabled: true,
                command: Command::Save,
            },
            Button {
                icon: icons.save_as,
                label: "Save as (Ctrl+Shift+S)",
                enabled: true,
                command: Command::SaveAs,
            },
            Button {
                icon: icons.project,
                label: "Save project (Ctrl+Alt+S)",
                enabled: true,
                command: Command::SaveProject,
            },
            Button {
                icon: icons.pin,
                label: "Pin to the screen",
                enabled: true,
                command: Command::Pin,
            },
        ];
        pressed = pressed.or(group(ui, "pv-outputs", &outputs));
        let history = [
            Button {
                icon: icons.undo,
                label: "Undo (Ctrl+Z)",
                enabled: state.can_undo,
                command: Command::Undo,
            },
            Button {
                icon: icons.redo,
                label: "Redo (Ctrl+Y)",
                enabled: state.can_redo,
                command: Command::Redo,
            },
        ];
        pressed = pressed.or(group(ui, "pv-history", &history));
        pressed = pressed.or(super::menus::show(ui, icons));
        pressed = pressed.or(tools(ui, icons, state.tool));
        let zoom = [
            Button {
                icon: icons.zoom_out,
                label: "Zoom out (Ctrl+-)",
                enabled: true,
                command: Command::ZoomOut,
            },
            Button {
                icon: icons.fit,
                label: "Fit to window (Ctrl+0)",
                enabled: true,
                command: Command::Fit,
            },
            Button {
                icon: icons.actual,
                label: "Actual size (Ctrl+1)",
                enabled: true,
                command: Command::ActualSize,
            },
            Button {
                icon: icons.zoom_in,
                label: "Zoom in (Ctrl++)",
                enabled: true,
                command: Command::ZoomIn,
            },
        ];
        pressed = pressed.or(group(ui, "pv-zoom", &zoom));
        ui.label(format!("{:.0} %", state.zoom));
    });
    pressed
}
