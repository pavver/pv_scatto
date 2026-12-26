//! What the user asks the editor to do, from the toolbar or the keyboard, and the keyboard
//! shortcuts that ask it.

use eframe::egui::{Event, Key, Modifiers};

use super::menus::{ImageAction, Share};
use super::tool::Tool;

/// One request to the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Tool(Tool),
    Undo,
    Redo,
    /// Esc: stops a drag, else clears the selection, else picks the Select tool.
    Escape,
    Delete,
    Duplicate,
    /// Moves the selected object by whole image pixels.
    Nudge(i8, i8),
    ZoomIn,
    ZoomOut,
    Fit,
    ActualSize,
    Save,
    SaveAs,
    SaveProject,
    Copy,
    /// Shows the image in a pin window of its own.
    Pin,
    /// An entry of the Image or Effects menu.
    Image(ImageAction),
    /// An entry of the Share menu.
    Share(Share),
}

/// How far Shift+arrow nudges, in image pixels.
const BIG_NUDGE: i8 = 10;

/// The command a key press with `modifiers` stands for, if any.
fn key_command(key: Key, modifiers: Modifiers) -> Option<Command> {
    let ctrl = modifiers.command;
    let step = if modifiers.shift { BIG_NUDGE } else { 1 };
    Some(match key {
        Key::Z if ctrl && modifiers.shift => Command::Redo,
        Key::Z if ctrl => Command::Undo,
        Key::Y if ctrl => Command::Redo,
        Key::S if ctrl && modifiers.alt => Command::SaveProject,
        Key::S if ctrl && modifiers.shift => Command::SaveAs,
        Key::S if ctrl => Command::Save,
        Key::D if ctrl => Command::Duplicate,
        Key::Num0 if ctrl => Command::Fit,
        Key::Num1 if ctrl => Command::ActualSize,
        Key::Plus | Key::Equals if ctrl => Command::ZoomIn,
        Key::Minus if ctrl => Command::ZoomOut,
        Key::Escape => Command::Escape,
        Key::Delete | Key::Backspace => Command::Delete,
        Key::ArrowLeft => Command::Nudge(-step, 0),
        Key::ArrowRight => Command::Nudge(step, 0),
        Key::ArrowUp => Command::Nudge(0, -step),
        Key::ArrowDown => Command::Nudge(0, step),
        key if !ctrl && !modifiers.alt => Command::Tool(Tool::for_key(key)?),
        _ => return None,
    })
}

/// The commands this frame's `events` ask for. The window turns Ctrl+C into a copy event of its
/// own, so that is the image copy.
pub fn commands(events: &[Event]) -> Vec<Command> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Copy => Some(Command::Copy),
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => key_command(*key, *modifiers),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn one(key: Key, modifiers: Modifiers) -> Option<Command> {
        commands(&[press(key, modifiers)]).first().copied()
    }

    #[test]
    fn the_usual_shortcuts_ask_for_their_commands() {
        let ctrl = Modifiers::COMMAND;
        let ctrl_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        assert_eq!(one(Key::Z, ctrl), Some(Command::Undo));
        assert_eq!(one(Key::Z, ctrl_shift), Some(Command::Redo));
        assert_eq!(one(Key::Y, ctrl), Some(Command::Redo));
        assert_eq!(one(Key::S, ctrl), Some(Command::Save));
        assert_eq!(one(Key::S, ctrl_shift), Some(Command::SaveAs));
        assert_eq!(
            one(Key::S, Modifiers::COMMAND | Modifiers::ALT),
            Some(Command::SaveProject)
        );
        assert_eq!(one(Key::D, ctrl), Some(Command::Duplicate));
        assert_eq!(one(Key::Num0, ctrl), Some(Command::Fit));
        assert_eq!(one(Key::Num1, ctrl), Some(Command::ActualSize));
        assert_eq!(one(Key::Equals, ctrl), Some(Command::ZoomIn));
        assert_eq!(one(Key::Plus, ctrl), Some(Command::ZoomIn));
        assert_eq!(one(Key::Minus, ctrl), Some(Command::ZoomOut));
        assert_eq!(one(Key::Escape, Modifiers::NONE), Some(Command::Escape));
        assert_eq!(one(Key::Delete, Modifiers::NONE), Some(Command::Delete));
        assert_eq!(commands(&[Event::Copy]), [Command::Copy]);
    }

    #[test]
    fn function_keys_pick_tools_and_arrows_nudge() {
        assert_eq!(
            one(Key::F1, Modifiers::NONE),
            Some(Command::Tool(Tool::Text))
        );
        assert_eq!(
            one(Key::F3, Modifiers::NONE),
            Some(Command::Tool(Tool::Arrow))
        );
        assert_eq!(one(Key::F1, Modifiers::COMMAND), None);
        assert_eq!(
            one(Key::ArrowLeft, Modifiers::NONE),
            Some(Command::Nudge(-1, 0))
        );
        assert_eq!(
            one(Key::ArrowDown, Modifiers::SHIFT),
            Some(Command::Nudge(0, 10))
        );
        assert_eq!(one(Key::A, Modifiers::NONE), None);
        assert_eq!(one(Key::S, Modifiers::NONE), None);
        assert_eq!(
            one(Key::ArrowRight, Modifiers::NONE),
            Some(Command::Nudge(1, 0))
        );
        assert_eq!(
            one(Key::ArrowUp, Modifiers::SHIFT),
            Some(Command::Nudge(0, -10))
        );
        let plain = [
            Key::Z,
            Key::Y,
            Key::D,
            Key::Num0,
            Key::Num1,
            Key::Equals,
            Key::Plus,
            Key::Minus,
        ];
        for key in plain {
            assert_eq!(one(key, Modifiers::NONE), None, "{key:?} needs Ctrl");
        }
    }

    #[test]
    fn releases_and_other_events_ask_nothing() {
        let release = Event::Key {
            key: Key::F1,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        assert!(commands(&[release, Event::Text("a".to_owned())]).is_empty());
    }
}
