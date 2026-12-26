//! The toolbar's three menus: Image (size, turns, flips), Effects (edges, colours, marks) and
//! Share (print, PDF, mail, another program, the file path, the text in the image).

use super::command::Command;
use super::icons::Icons;
use eframe::egui::Ui;
use operator_ui_egui::components::menu::{MenuButton, MenuItem};

/// One entry of the Image or Effects menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageAction {
    Resize,
    CanvasSize,
    RotateRight,
    RotateLeft,
    RotateHalf,
    FlipHorizontal,
    FlipVertical,
    Frame,
    DropShadow,
    RoundCorners,
    TornEdge,
    Grayscale,
    Invert,
    Light,
    Sharpen,
    WatermarkText,
    WatermarkImage,
    Caption,
    DateStamp,
}

/// One entry of the Share menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Share {
    Print,
    Pdf,
    Email,
    OpenWith,
    CopyPath,
    ReadText,
}

/// The Image menu: entries with their labels; a label ending in an ellipsis asks for more.
pub const IMAGE: [(ImageAction, &str); 7] = [
    (ImageAction::Resize, "Resize..."),
    (ImageAction::CanvasSize, "Canvas size..."),
    (ImageAction::RotateRight, "Rotate right"),
    (ImageAction::RotateLeft, "Rotate left"),
    (ImageAction::RotateHalf, "Rotate 180\u{b0}"),
    (ImageAction::FlipHorizontal, "Flip horizontally"),
    (ImageAction::FlipVertical, "Flip vertically"),
];

/// The Effects menu, as [`IMAGE`].
pub const EFFECTS: [(ImageAction, &str); 12] = [
    (ImageAction::Frame, "Border..."),
    (ImageAction::DropShadow, "Drop shadow"),
    (ImageAction::RoundCorners, "Rounded corners"),
    (ImageAction::TornEdge, "Torn edge"),
    (ImageAction::Grayscale, "Grayscale"),
    (ImageAction::Invert, "Negative"),
    (ImageAction::Light, "Brightness and contrast..."),
    (ImageAction::Sharpen, "Sharpen"),
    (ImageAction::WatermarkText, "Watermark text..."),
    (ImageAction::WatermarkImage, "Watermark image..."),
    (ImageAction::Caption, "Caption..."),
    (ImageAction::DateStamp, "Date and time stamp"),
];

/// The Share menu, as [`IMAGE`].
pub const SHARE: [(Share, &str); 6] = [
    (Share::Print, "Print..."),
    (Share::Pdf, "Save as PDF..."),
    (Share::Email, "Email..."),
    (Share::OpenWith, "Open with..."),
    (Share::CopyPath, "Copy the file path"),
    (Share::ReadText, "Copy the text in the image (OCR)"),
];

/// The menu items of `entries`, each named by its label.
fn items<T>(entries: &[(T, &str)]) -> Vec<MenuItem> {
    entries
        .iter()
        .map(|(_, label)| MenuItem::new(*label, *label))
        .collect()
}

/// The entry of `entries` the menu item `picked` names.
fn entry<T: Copy>(entries: &[(T, &str)], picked: &str) -> Option<T> {
    entries
        .iter()
        .find(|(_, label)| *label == picked)
        .map(|(entry, _)| *entry)
}

/// The command of the item `picked` in the menu named `menu`.
pub fn command(menu: &str, picked: &str) -> Option<Command> {
    match menu {
        "Image" => entry(&IMAGE, picked).map(Command::Image),
        "Effects" => entry(&EFFECTS, picked).map(Command::Image),
        _ => entry(&SHARE, picked).map(Command::Share),
    }
}

/// Shows the three menu buttons; returns the command of the entry picked.
pub fn show(ui: &mut Ui, icons: &Icons) -> Option<Command> {
    let menus = [
        ("Image", icons.image, items(&IMAGE)),
        ("Effects", icons.effects, items(&EFFECTS)),
        ("Share", icons.share, items(&SHARE)),
    ];
    let mut picked = None;
    for (name, icon, entries) in &menus {
        let chosen = MenuButton::new(("pv-menu", *name), entries)
            .icon(*icon)
            .label(name)
            .show(ui);
        if let Some(chosen) = chosen {
            picked = command(name, &chosen);
        }
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_menu_entry_gives_its_own_command() {
        assert_eq!(
            command("Image", "Resize..."),
            Some(Command::Image(ImageAction::Resize))
        );
        assert_eq!(
            command("Effects", "Date and time stamp"),
            Some(Command::Image(ImageAction::DateStamp))
        );
        assert_eq!(
            command("Share", "Print..."),
            Some(Command::Share(Share::Print))
        );
        assert_eq!(command("Image", "Print..."), None);
        let labels: Vec<&str> = IMAGE
            .iter()
            .map(|(_, l)| *l)
            .chain(EFFECTS.iter().map(|(_, l)| *l))
            .chain(SHARE.iter().map(|(_, l)| *l))
            .collect();
        let mut unique = labels.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), labels.len(), "every label is its own");
        assert_eq!(items(&SHARE).len(), 6);
    }
}
