//! The frozen screen every fullscreen screen shows: the captured image at 1:1, the contrast guide
//! lines that stand in for the pointer, and the magnifier in the far corner. The selection
//! overlay and the screen tools (colour picker, ruler) draw their own parts over it.

use eframe::egui::{
    self, ColorImage, Context, Event, Painter, Pos2, Rect, TextureHandle, TextureId,
    TextureOptions, Ui, pos2,
};
use operator_ui_egui::Theme;

use crate::image::RgbImage;

use super::guides::{self, Lines, Tint};
use super::layout::Mapping;
use super::magnifier;

/// The frozen screen and what is worked out over it, kept from frame to frame.
pub struct Frozen {
    image: RgbImage,
    texture: Option<TextureHandle>,
    /// How the guide lines get their colours; G switches it.
    tint: Tint,
    /// The guide lines last worked out.
    lines: Option<Lines>,
    /// The magnifier's crosshair last worked out.
    crosshair: Option<magnifier::Crosshair>,
}

impl Frozen {
    pub fn new(image: RgbImage, tint: Tint) -> Self {
        Self {
            image,
            texture: None,
            tint,
            lines: None,
            crosshair: None,
        }
    }

    /// The frozen screen.
    pub fn image(&self) -> &RgbImage {
        &self.image
    }

    /// How the guide lines get their colours now.
    pub fn tint(&self) -> Tint {
        self.tint
    }

    /// Switches the tint on a G press; returns whether `event` was that press.
    pub fn take_key(&mut self, event: &Event) -> bool {
        let switch = matches!(
            event,
            Event::Key {
                key: egui::Key::G,
                pressed: true,
                repeat: false,
                ..
            }
        );
        if switch {
            self.tint = self.tint.toggled();
        }
        switch
    }

    /// Where the frozen screen is shown, the whole window whatever margins a `Ui` has, and how
    /// its points map to the image's pixels.
    pub fn mapping(&self, ctx: &Context) -> (Rect, Mapping) {
        let view = ctx.content_rect();
        (view, Mapping::new(self.image.size(), view))
    }

    /// This frame's input, read once for a screen over the frozen image.
    pub fn input(&self, ctx: &Context) -> Input {
        let (view, mapping) = self.mapping(ctx);
        let (events, hover, shift) = ctx.input(|input| {
            (
                input.events.clone(),
                input.pointer.hover_pos(),
                input.modifiers.shift,
            )
        });
        Input {
            view,
            mapping,
            events,
            hover,
            shift,
        }
    }

    /// A painter over the whole `view` of `ui`, with the frozen screen painted on it.
    pub fn painter(&mut self, ui: &Ui, view: Rect) -> Painter {
        let painter = Painter::new(ui.ctx().clone(), ui.layer_id(), view);
        self.paint_screen(ui.ctx(), &painter, view);
        painter
    }

    /// Paints the frozen screen over `view`.
    pub fn paint_screen(&mut self, ctx: &Context, painter: &Painter, view: Rect) {
        let texture = self.texture(ctx);
        painter.image(texture, view, WHOLE, egui::Color32::WHITE);
    }

    /// The texture holding the frozen screen at full size, made on first use.
    pub fn texture(&mut self, ctx: &Context) -> TextureId {
        self.texture
            .get_or_insert_with(|| {
                let image = color_image(&self.image);
                ctx.load_texture("frozen-screen", image, TextureOptions::NEAREST)
            })
            .id()
    }

    /// Paints the guide lines crossing at the pixel under `pos`.
    pub fn paint_guides(&mut self, painter: &Painter, mapping: &Mapping, pos: Pos2) {
        let key = guides::Key {
            tint: self.tint,
            segments: guides::arms(mapping.pixel_at(pos), self.image.size()),
        };
        let image = &self.image;
        traced(&mut self.lines, key, |key| Lines::new(image, key)).paint(painter, mapping);
    }

    /// Paints the magnifier of the pixel under `pos` in the corner farthest from it.
    pub fn paint_magnifier(&mut self, ui: &Ui, painter: &Painter, mapping: &Mapping, pos: Pos2) {
        let theme = Theme::get(ui.ctx());
        let texture = self.texture(ui.ctx());
        let at = mapping.pixel_at(pos);
        let [r, g, b, _] = theme.palette.background.to_array();
        let key = magnifier::Key {
            at,
            tint: self.tint,
            empty: [r, g, b],
        };
        let image = &self.image;
        let crosshair = traced(&mut self.crosshair, key, |key| {
            magnifier::Crosshair::new(image, key)
        });
        let zoom = magnifier::Zoom {
            image,
            texture,
            at,
            crosshair,
        };
        magnifier::paint(ui, painter, &zoom, pos, &theme);
    }
}

/// One frame's input to a screen over the frozen image.
pub struct Input {
    /// Where the frozen screen is shown: the whole window.
    pub view: Rect,
    pub mapping: Mapping,
    pub events: Vec<Event>,
    pub hover: Option<Pos2>,
    /// Whether Shift is held.
    pub shift: bool,
}

/// The whole of a texture, in texture coordinates.
pub const WHOLE: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

/// `image` as an egui texture takes it.
pub fn color_image(image: &RgbImage) -> ColorImage {
    let size = image.size();
    ColorImage::from_rgb([size.width() as usize, size.height() as usize], image.rgb())
}

/// Something worked out for a key, kept for as long as the same key is asked for.
pub trait Traced {
    type For: PartialEq;
    /// What this was worked out for.
    fn key(&self) -> &Self::For;
}

impl Traced for Lines {
    type For = guides::Key;
    fn key(&self) -> &guides::Key {
        Lines::key(self)
    }
}

impl Traced for magnifier::Crosshair {
    type For = magnifier::Key;
    fn key(&self) -> &magnifier::Key {
        magnifier::Crosshair::key(self)
    }
}

/// What `key` asks for: what `cache` holds while it was worked out for the same key, else what
/// `fresh` works out for it, which `cache` keeps for the next frame.
pub fn traced<T: Traced>(
    cache: &mut Option<T>,
    key: T::For,
    fresh: impl FnOnce(T::For) -> T,
) -> &T {
    let kept = cache
        .take()
        .filter(|kept| *kept.key() == key)
        .unwrap_or_else(|| fresh(key));
    cache.insert(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A value worked out for a number, with how many values were worked out before it.
    #[derive(Debug, PartialEq)]
    struct Worked {
        number: u32,
        before: u32,
    }

    impl Traced for Worked {
        type For = u32;
        fn key(&self) -> &u32 {
            &self.number
        }
    }

    #[test]
    fn a_traced_value_is_kept_while_asked_for_the_same_key_and_redone_for_another() {
        let mut cache = None;
        let mut count = 0;
        let mut ask = |cache: &mut Option<Worked>, number| {
            let worked = traced(cache, number, |number| Worked {
                number,
                before: count,
            });
            let seen = (worked.number, worked.before);
            count += 1;
            seen
        };
        assert_eq!(ask(&mut cache, 7), (7, 0));
        assert_eq!(ask(&mut cache, 7), (7, 0));
        assert_eq!(ask(&mut cache, 8), (8, 2));
    }

    #[test]
    fn g_switches_the_tint_and_other_keys_pass() {
        let image = crate::test_support::counting();
        let mut frozen = Frozen::new(image, Tint::Lightness);
        let press = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        assert!(!frozen.take_key(&press(egui::Key::H)));
        assert_eq!(frozen.tint(), Tint::Lightness);
        assert!(frozen.take_key(&press(egui::Key::G)));
        assert_eq!(frozen.tint(), Tint::Hue);
    }
}
