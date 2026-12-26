//! The editor's tools and their keyboard shortcuts.

use eframe::egui::Key;

use crate::editor::annotation::{Head, Kind};

/// What the pointer does on the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    /// Picks objects, moves them and drags their handles.
    Select,
    Text,
    Line,
    Arrow,
    Rectangle,
    Ellipse,
    Highlighter,
    /// Numbered steps: 1, 2, 3 at each click.
    Step,
    Blur,
    Pixelate,
    /// Keeps only the dragged rectangle of the image.
    Crop,
}

impl Tool {
    /// Every tool in toolbar order.
    pub const ALL: [Self; 11] = [
        Self::Select,
        Self::Text,
        Self::Line,
        Self::Arrow,
        Self::Rectangle,
        Self::Ellipse,
        Self::Highlighter,
        Self::Step,
        Self::Blur,
        Self::Pixelate,
        Self::Crop,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::Text => "Text",
            Self::Line => "Line",
            Self::Arrow => "Arrow",
            Self::Rectangle => "Rectangle",
            Self::Ellipse => "Ellipse",
            Self::Highlighter => "Highlighter",
            Self::Step => "Step number",
            Self::Blur => "Blur",
            Self::Pixelate => "Pixelate",
            Self::Crop => "Crop",
        }
    }

    /// The key that picks the tool; Select has none, Esc with nothing selected picks it.
    pub fn key(self) -> Option<Key> {
        Some(match self {
            Self::Select => return None,
            Self::Text => Key::F1,
            Self::Line => Key::F2,
            Self::Arrow => Key::F3,
            Self::Rectangle => Key::F4,
            Self::Ellipse => Key::F5,
            Self::Highlighter => Key::F6,
            Self::Step => Key::F7,
            Self::Blur => Key::F8,
            Self::Pixelate => Key::F9,
            Self::Crop => Key::F10,
        })
    }

    /// The tool `key` picks.
    pub fn for_key(key: Key) -> Option<Self> {
        Self::ALL.into_iter().find(|tool| tool.key() == Some(key))
    }

    /// The tooltip of the tool's button: its name and key.
    pub fn tooltip(self) -> String {
        match self.key() {
            Some(key) => format!("{} ({})", self.name(), key.name()),
            None => format!("{} (Esc)", self.name()),
        }
    }

    /// The tool that draws `kind`: a line with a head is an arrow.
    pub fn of(kind: &Kind) -> Self {
        match kind {
            Kind::Line(line) if line.start == Head::None && line.end == Head::None => Self::Line,
            Kind::Line(_) => Self::Arrow,
            Kind::Rectangle(_) => Self::Rectangle,
            Kind::Ellipse(_) => Self::Ellipse,
            Kind::Highlighter { .. } => Self::Highlighter,
            Kind::Blur { .. } => Self::Blur,
            Kind::Pixelate { .. } => Self::Pixelate,
            Kind::Step(_) => Self::Step,
            Kind::Text(_) => Self::Text,
        }
    }

    /// Whether the tool draws by dragging a line or a box.
    pub fn drags(self) -> bool {
        !matches!(self, Self::Select | Self::Text | Self::Step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_tool_but_select_has_its_own_function_key() {
        let keys: Vec<_> = Tool::ALL.iter().filter_map(|tool| tool.key()).collect();
        assert_eq!(keys.len(), Tool::ALL.len() - 1);
        for tool in Tool::ALL {
            if let Some(key) = tool.key() {
                assert_eq!(Tool::for_key(key), Some(tool));
            }
        }
        assert_eq!(Tool::for_key(Key::F1), Some(Tool::Text));
        assert_eq!(Tool::for_key(Key::F2), Some(Tool::Line));
        assert_eq!(Tool::for_key(Key::A), None);
        assert_eq!(Tool::Text.tooltip(), "Text (F1)");
        assert_eq!(Tool::Select.tooltip(), "Select (Esc)");
    }
}
