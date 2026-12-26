//! The dialogs of the Image and Effects entries that need numbers or text first: resize,
//! canvas size, border, brightness and contrast, watermark text and caption. A form holds what
//! the user typed; the editor turns it into an edit when the user applies it.

use eframe::egui::Ui;
use operator_ui_egui::components::checkbox::Checkbox;
use operator_ui_egui::components::field::FieldProps;
use operator_ui_egui::components::segmented_control::{SegmentItem, SegmentedControl};
use operator_ui_egui::components::text_field::TextField;
use operator_ui_egui::components::value_fields::NumberField;

use super::color::color_button;
use crate::editor::adjust::{Adjustment, MAX_LIGHT};
use crate::editor::edge::EdgeEffect;
use crate::editor::picture::{MAX_SIDE, Margins, Operation, Rgb};
use crate::editor::stamp::Place;
use crate::editor::style::{Color, Opacity};
use crate::geometry::Size;

/// The widest border or margin a form takes, in pixels.
const MAX_MARGIN: u32 = 2000;

/// A new size for a picture of `original`: width and height, tied by the original's shape
/// while `keep_aspect` is set.
#[derive(Clone, Debug, PartialEq)]
pub struct Resize {
    original: Size,
    width: u32,
    height: u32,
    pub keep_aspect: bool,
}

impl Resize {
    pub fn new(original: Size) -> Self {
        Self {
            original,
            width: original.width(),
            height: original.height(),
            keep_aspect: true,
        }
    }

    /// The width as a percentage of the original's.
    pub fn percent(&self) -> f64 {
        f64::from(self.width) * 100.0 / f64::from(self.original.width())
    }

    /// Both sides at `percent` of the original's.
    pub fn set_percent(&mut self, percent: f64) {
        let scaled = |side: u32| scale(side, percent / 100.0);
        self.width = scaled(self.original.width());
        self.height = scaled(self.original.height());
    }

    /// The width `width`; the height follows while the aspect is kept.
    pub fn set_width(&mut self, width: u32) {
        self.width = width.clamp(1, MAX_SIDE);
        if self.keep_aspect {
            let ratio = f64::from(self.width) / f64::from(self.original.width());
            self.height = scale(self.original.height(), ratio);
        }
    }

    /// The height `height`; the width follows while the aspect is kept.
    pub fn set_height(&mut self, height: u32) {
        self.height = height.clamp(1, MAX_SIDE);
        if self.keep_aspect {
            let ratio = f64::from(self.height) / f64::from(self.original.height());
            self.width = scale(self.original.width(), ratio);
        }
    }

    pub fn size(&self) -> Option<Size> {
        Size::new(self.width, self.height)
    }
}

/// `side` times `ratio`, rounded and at least one pixel; a side too long is left for the
/// operation to refuse, so the shape never changes silently.
fn scale(side: u32, ratio: f64) -> u32 {
    (f64::from(side) * ratio)
        .round()
        .clamp(1.0, f64::from(u32::MAX)) as u32
}

/// What a dialog asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Form {
    Resize(Resize),
    Canvas {
        margins: Margins,
        colour: Color,
    },
    Frame {
        width: u32,
        colour: Color,
        shadow: bool,
    },
    Light {
        brightness: i8,
        contrast: i8,
    },
    WatermarkText {
        text: String,
        opacity: Opacity,
    },
    Caption {
        text: String,
        place: Place,
    },
}

/// The opaque colour of `color`.
pub fn rgb(color: Color) -> Rgb {
    [color.r, color.g, color.b]
}

impl Form {
    /// The dialog's title.
    pub fn title(&self) -> &'static str {
        match self {
            Self::Resize(_) => "Resize",
            Self::Canvas { .. } => "Canvas size",
            Self::Frame { .. } => "Border",
            Self::Light { .. } => "Brightness and contrast",
            Self::WatermarkText { .. } => "Watermark text",
            Self::Caption { .. } => "Caption",
        }
    }

    /// The picture operation the form asks for; none for the forms that add a text.
    pub fn operation(&self) -> Option<Operation> {
        Some(match self {
            Self::Resize(resize) => Operation::Resize(resize.size()?),
            Self::Canvas { margins, colour } => Operation::Canvas(*margins, rgb(*colour)),
            Self::Frame {
                width,
                colour,
                shadow,
            } => Operation::Edge(EdgeEffect::Frame {
                width: *width,
                colour: rgb(*colour),
                shadow: *shadow,
            }),
            Self::Light {
                brightness,
                contrast,
            } => Operation::Adjust(Adjustment::Light {
                brightness: *brightness,
                contrast: *contrast,
            }),
            Self::WatermarkText { .. } | Self::Caption { .. } => return None,
        })
    }
}

/// A whole-number field from `min` to `max`; the number typed once committed.
fn number(ui: &mut Ui, label: &str, value: f64, min: f64, max: f64, unit: &str) -> Option<f64> {
    let mut typed = Some(value);
    let response = NumberField::new(&mut typed)
        .label(label)
        .min(min)
        .max(max)
        .step(1.0)
        .decimals(0)
        .unit(unit)
        .steppers(true)
        .show(ui);
    typed
        .filter(|_| response.committed)
        .map(|n| n.round().clamp(min, max))
}

/// A field of pixels from 0 to [`MAX_MARGIN`].
fn pixels(ui: &mut Ui, label: &str, value: &mut u32) {
    if let Some(typed) = number(
        ui,
        label,
        f64::from(*value),
        0.0,
        f64::from(MAX_MARGIN),
        "px",
    ) {
        *value = typed as u32;
    }
}

/// A field from -[`MAX_LIGHT`] to [`MAX_LIGHT`].
fn light(ui: &mut Ui, label: &str, value: &mut i8) {
    let most = f64::from(MAX_LIGHT);
    if let Some(typed) = number(ui, label, f64::from(*value), -most, most, "") {
        *value = typed as i8;
    }
}

fn resize_fields(ui: &mut Ui, resize: &mut Resize) {
    if let Some(percent) = number(ui, "Percent", resize.percent(), 1.0, 1000.0, "%") {
        resize.set_percent(percent);
    }
    let most = f64::from(MAX_SIDE);
    if let Some(width) = number(ui, "Width", f64::from(resize.width), 1.0, most, "px") {
        resize.set_width(width as u32);
    }
    if let Some(height) = number(ui, "Height", f64::from(resize.height), 1.0, most, "px") {
        resize.set_height(height as u32);
    }
    Checkbox::new(&mut resize.keep_aspect)
        .text("Keep the aspect ratio")
        .show(ui);
}

const PLACE_ITEMS: [SegmentItem<'static>; 2] =
    [SegmentItem::text("Top"), SegmentItem::text("Bottom")];

/// Draws the fields of `form`.
pub fn fields(ui: &mut Ui, form: &mut Form) {
    match form {
        Form::Resize(resize) => resize_fields(ui, resize),
        Form::Canvas { margins, colour } => {
            pixels(ui, "Left", &mut margins.left);
            pixels(ui, "Top", &mut margins.top);
            pixels(ui, "Right", &mut margins.right);
            pixels(ui, "Bottom", &mut margins.bottom);
            color_button(ui, "Canvas colour", colour);
        }
        Form::Frame {
            width,
            colour,
            shadow,
        } => {
            pixels(ui, "Width", width);
            color_button(ui, "Border colour", colour);
            Checkbox::new(shadow).text("Drop shadow").show(ui);
        }
        Form::Light {
            brightness,
            contrast,
        } => {
            light(ui, "Brightness", brightness);
            light(ui, "Contrast", contrast);
        }
        Form::WatermarkText { text, opacity } => {
            TextField::new(text).label("Text").show(ui);
            super::panel::opacity(ui, opacity);
        }
        Form::Caption { text, place } => {
            TextField::new(text).label("Caption").show(ui);
            let mut index = usize::from(*place == Place::Bottom);
            SegmentedControl::new(&PLACE_ITEMS, &mut index)
                .label("Where")
                .show(ui);
            *place = if index == 0 {
                Place::Top
            } else {
                Place::Bottom
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::size;

    #[test]
    fn resize_keeps_the_aspect_until_told_not_to() {
        let mut resize = Resize::new(size(400, 200));
        assert_eq!(resize.percent(), 100.0);
        resize.set_percent(50.0);
        assert_eq!((resize.width, resize.height), (200, 100));
        resize.set_width(300);
        assert_eq!((resize.width, resize.height), (300, 150));
        resize.set_height(50);
        assert_eq!((resize.width, resize.height), (100, 50));
        resize.keep_aspect = false;
        resize.set_width(333);
        assert_eq!((resize.width, resize.height), (333, 50));
        resize.set_height(7);
        assert_eq!((resize.width, resize.height), (333, 7));
        resize.set_width(0);
        assert_eq!(resize.width, 1);
        resize.set_percent(0.01);
        assert_eq!(resize.size(), Some(size(1, 1)));
        resize.set_height(MAX_SIDE + 5);
        assert_eq!(resize.height, MAX_SIDE);
        let mut wide = Resize::new(size(20_000, 10));
        wide.set_percent(1000.0);
        assert_eq!(
            (wide.width, wide.height),
            (200_000, 100),
            "the shape is kept"
        );
    }

    #[test]
    fn each_form_names_its_operation() {
        let resize = Form::Resize(Resize::new(size(10, 20)));
        assert_eq!(resize.title(), "Resize");
        assert_eq!(resize.operation(), Some(Operation::Resize(size(10, 20))));
        let canvas = Form::Canvas {
            margins: Margins::even(4),
            colour: Color::rgb(1, 2, 3),
        };
        assert_eq!(
            canvas.operation(),
            Some(Operation::Canvas(Margins::even(4), [1, 2, 3]))
        );
        let frame = Form::Frame {
            width: 5,
            colour: Color::BLACK,
            shadow: true,
        };
        let expected = EdgeEffect::Frame {
            width: 5,
            colour: [0, 0, 0],
            shadow: true,
        };
        assert_eq!(frame.operation(), Some(Operation::Edge(expected)));
        let light = Form::Light {
            brightness: 10,
            contrast: -5,
        };
        let adjustment = Adjustment::Light {
            brightness: 10,
            contrast: -5,
        };
        assert_eq!(light.operation(), Some(Operation::Adjust(adjustment)));
        let caption = Form::Caption {
            text: "x".to_owned(),
            place: Place::Top,
        };
        assert_eq!(caption.operation(), None);
        assert_eq!(caption.title(), "Caption");
        let mark = Form::WatermarkText {
            text: "x".to_owned(),
            opacity: Opacity::FULL,
        };
        assert_eq!((mark.operation(), mark.title()), (None, "Watermark text"));
        assert_eq!(canvas.title(), "Canvas size");
        assert_eq!(frame.title(), "Border");
        assert_eq!(light.title(), "Brightness and contrast");
    }
}
