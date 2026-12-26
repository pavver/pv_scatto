//! The overlay screen: the frozen image, undimmed, with the guide lines that stand in for the
//! pointer, the selection's frame, handles and size, and the magnifier. It turns pointer and
//! key events into selection inputs.

use eframe::egui::{
    self, ColorImage, Context, CursorIcon, Event, Modifiers, Order, Painter, PointerButton, Pos2,
    Rect, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2,
};
use operator_ui_egui::components::toast::Toasts;
use operator_ui_egui::core::text::galley;
use operator_ui_egui::core::typography::{TextStyle, Type};
use operator_ui_egui::core::units::{BORDER, dim, du};
use operator_ui_egui::{ActionResult, Palette, Theme};

use crate::geometry::{Corner, Edge, PixelRect};
use crate::image::RgbImage;

use super::guides::{self, Lines, Tint};
use super::layout::{Mapping, beside_rect, handles, hit_test};
use super::magnifier;
use super::selection::{Direction, Grab, Handle, Input, Key, Selection, Start, Step};

/// How far from a corner or side, in points, a press still takes hold of it.
const REACH: f32 = du(dim::GUTTER);
/// The side of a drawn handle square, in points.
const HANDLE: f32 = du(dim::PAD_SMALL);

/// The state of the overlay screen.
pub struct Overlay {
    image: RgbImage,
    texture: Option<TextureHandle>,
    selection: Selection,
    toasts: Toasts,
    /// How the guide lines get their colours; G switches it.
    tint: Tint,
    /// The guide lines last worked out.
    lines: Option<Lines>,
    /// The selection's frame last worked out.
    frame: Option<Lines>,
    /// The magnifier's crosshair last worked out.
    crosshair: Option<magnifier::Crosshair>,
}

impl Overlay {
    pub fn new(image: RgbImage, start: Start, tint: Tint) -> Self {
        let selection = Selection::new(image.size(), start);
        Self {
            image,
            texture: None,
            selection,
            toasts: Toasts::default(),
            tint,
            lines: None,
            frame: None,
            crosshair: None,
        }
    }

    /// How the guide lines get their colours now.
    pub fn tint(&self) -> Tint {
        self.tint
    }

    /// The frozen screen.
    pub fn image(&self) -> &RgbImage {
        &self.image
    }

    /// The selection on screen now, in image pixels.
    pub fn selection(&self) -> Option<PixelRect> {
        self.selection.rect()
    }

    /// Shows an error toast; the overlay stays open so the user can retry or cancel.
    pub fn report_error(&mut self, ctx: &Context, error: &anyhow::Error) {
        let result = ActionResult::Error(Some(format!("{error:#}")));
        self.toasts.report(ctx, &result, "Capture");
    }

    /// Handles this frame's input, paints the overlay and says what happens next.
    pub fn show(&mut self, ui: &mut Ui) -> Step {
        // The frozen screen fills the whole window, whatever margins the `ui` has.
        let view = ui.ctx().content_rect();
        let mapping = Mapping::new(self.image.size(), view);
        let step = self.handle_input(ui.ctx(), &mapping);
        let painter = Painter::new(ui.ctx().clone(), ui.layer_id(), view);
        self.paint(ui, &painter, &mapping, view);
        self.toasts.show(ui.ctx());
        step
    }

    /// Feeds this frame's events to the selection; stops at the first step that ends it.
    fn handle_input(&mut self, ctx: &Context, mapping: &Mapping) -> Step {
        let (events, double_click, hover) = ctx.input(|input| {
            (
                input.events.clone(),
                input.pointer.button_double_clicked(PointerButton::Primary),
                input.pointer.hover_pos(),
            )
        });
        let double_click = double_click
            .then_some(hover)
            .flatten()
            .map(|pos| Input::DoubleClick(mapping.pixel_at(pos)));
        for event in &events {
            // A press on a toast or other floating UI is for that UI, not a new selection.
            if let Event::PointerButton {
                pos, pressed: true, ..
            } = event
                && over_floating_ui(ctx, *pos)
            {
                continue;
            }
            if let Event::Key {
                key: egui::Key::G,
                pressed: true,
                repeat: false,
                ..
            } = event
            {
                self.tint = self.tint.toggled();
                continue;
            }
            // What a press hits depends on the selection the events before it left.
            let shown = self.selection.rect().map(|rect| mapping.rect_of(rect));
            let Some(input) = to_input(event, mapping, shown) else {
                continue;
            };
            let step = self.selection.apply(input);
            if step != Step::Continue {
                return step;
            }
        }
        double_click.map_or(Step::Continue, |input| self.selection.apply(input))
    }

    fn paint(&mut self, ui: &Ui, painter: &Painter, mapping: &Mapping, view: Rect) {
        let theme = Theme::get(ui.ctx());
        let palette = theme.palette;
        let texture = self.texture.get_or_insert_with(|| {
            let size = self.image.size();
            let pixels = [size.width() as usize, size.height() as usize];
            let image = ColorImage::from_rgb(pixels, self.image.rgb());
            ui.ctx()
                .load_texture("frozen-screen", image, TextureOptions::NEAREST)
        });
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(texture.id(), view, full, egui::Color32::WHITE);
        let shown = self
            .selection
            .rect()
            .map(|rect| (rect, mapping.rect_of(rect)));
        let hover = ui.ctx().input(|input| input.pointer.hover_pos());
        if let Some(pos) = hover {
            // Under the frame, the labels and the magnifier, so the lines never hide them.
            let key = guides::Key {
                tint: self.tint,
                segments: guides::arms(mapping.pixel_at(pos), self.image.size()),
            };
            let fresh = |key| Lines::new(&self.image, key);
            traced(&mut self.lines, key, fresh).paint(painter, mapping);
        }
        if let Some((rect, on_screen)) = shown {
            let key = guides::Key {
                tint: self.tint,
                segments: guides::ring(rect, self.image.size()),
            };
            let fresh = |key| Lines::new(&self.image, key);
            traced(&mut self.frame, key, fresh).paint(painter, mapping);
            paint_handles(painter, on_screen, self.selection.active_corner(), &palette);
            paint_size(ui, painter, rect, on_screen, &theme);
        }
        if let Some(pos) = hover {
            let at = mapping.pixel_at(pos);
            let [r, g, b, _] = palette.background.to_array();
            let key = magnifier::Key {
                at,
                tint: self.tint,
                empty: [r, g, b],
            };
            let fresh = |key| magnifier::Crosshair::new(&self.image, key);
            let crosshair = traced(&mut self.crosshair, key, fresh);
            let zoom = magnifier::Zoom {
                image: &self.image,
                texture: texture.id(),
                at,
                crosshair,
            };
            magnifier::paint(ui, painter, &zoom, pos, &theme);
            // A toast keeps the pointer egui gives it. Move and resize arrows show only over a
            // finished selection (the one with an active corner); while drawing or dragging, the
            // guide lines alone mark the pixel.
            if !over_floating_ui(ui.ctx(), pos) {
                let finished = self.selection.active_corner().is_some();
                let grab = shown
                    .filter(|_| finished)
                    .and_then(|(_, on_screen)| hit_test(on_screen, pos, REACH));
                ui.ctx().set_cursor_icon(cursor_for(grab));
            }
        }
    }
}

/// Something worked out for a key, kept for as long as the same key is asked for.
trait Traced {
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
fn traced<T: Traced>(cache: &mut Option<T>, key: T::For, fresh: impl FnOnce(T::For) -> T) -> &T {
    let kept = cache
        .take()
        .filter(|kept| *kept.key() == key)
        .unwrap_or_else(|| fresh(key));
    cache.insert(kept)
}

/// Whether `pos` is over an egui area floating above the window's panels, such as a toast or a
/// popover.
pub fn over_floating_ui(ctx: &Context, pos: Pos2) -> bool {
    ctx.layer_id_at(pos)
        .is_some_and(|layer| layer.order != Order::Background)
}

/// The selection input an egui event stands for; `shown` is the selection on screen, in points.
fn to_input(event: &Event, mapping: &Mapping, shown: Option<Rect>) -> Option<Input> {
    match event {
        Event::PointerMoved(pos) => Some(Input::Move(mapping.pixel_at(*pos))),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            ..
        } => Some(Input::Press {
            at: mapping.pixel_at(*pos),
            grab: shown.and_then(|rect| hit_test(rect, *pos, REACH)),
        }),
        Event::PointerButton {
            button: PointerButton::Primary,
            pressed: false,
            ..
        } => Some(Input::Release),
        Event::PointerButton {
            button: PointerButton::Secondary,
            pressed: true,
            ..
        } => Some(Input::SecondaryClick),
        Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } => key_command(*key, *modifiers).map(Input::Key),
        _ => None,
    }
}

/// The overlay command of a key press, if it has one.
fn key_command(key: egui::Key, modifiers: Modifiers) -> Option<Key> {
    if let Some(direction) = arrow(key) {
        return Some(Key::Arrow {
            direction,
            resize: modifiers.shift,
        });
    }
    match key {
        egui::Key::Tab => Some(Key::NextCorner),
        egui::Key::Z if modifiers.command => Some(Key::Undo),
        egui::Key::Enter => Some(Key::Confirm),
        egui::Key::Escape => Some(Key::Cancel),
        _ => None,
    }
}

/// The direction of an arrow key.
fn arrow(key: egui::Key) -> Option<Direction> {
    match key {
        egui::Key::ArrowLeft => Some(Direction::Left),
        egui::Key::ArrowRight => Some(Direction::Right),
        egui::Key::ArrowUp => Some(Direction::Up),
        egui::Key::ArrowDown => Some(Direction::Down),
        _ => None,
    }
}

/// The pointer shape over what a press would take hold of; none elsewhere, where the guide
/// lines are the pointer.
fn cursor_for(grab: Option<Grab>) -> CursorIcon {
    match grab {
        None => CursorIcon::None,
        Some(Grab::Body) => CursorIcon::Move,
        Some(Grab::Handle(Handle::Corner(Corner::TopLeft | Corner::BottomRight))) => {
            CursorIcon::ResizeNwSe
        }
        Some(Grab::Handle(Handle::Corner(Corner::TopRight | Corner::BottomLeft))) => {
            CursorIcon::ResizeNeSw
        }
        Some(Grab::Handle(Handle::Side(Edge::Left | Edge::Right))) => CursorIcon::ResizeHorizontal,
        Some(Grab::Handle(Handle::Side(Edge::Top | Edge::Bottom))) => CursorIcon::ResizeVertical,
    }
}

/// The text beside the selection: its size and the position of its top-left pixel.
fn size_label(rect: PixelRect) -> String {
    format!(
        "{} \u{d7} {}   {}, {}",
        rect.width(),
        rect.height(),
        rect.left(),
        rect.top()
    )
}

/// The handles of a selection shown at `rect`; the active corner's handle is filled.
fn paint_handles(painter: &Painter, rect: Rect, active: Option<Corner>, palette: &Palette) {
    let stroke = Stroke::new(BORDER, palette.accent);
    for (square, filled) in handle_squares(rect, active) {
        let fill = if filled {
            palette.accent
        } else {
            palette.surface
        };
        painter.rect_filled(square, 0.0, fill);
        painter.rect_stroke(square, 0.0, stroke, StrokeKind::Inside);
    }
}

/// The handle squares of a selection shown at `rect`, each with whether it is filled, which only
/// the `active` corner's is. A selection too small for side handles shows only its corners.
fn handle_squares(rect: Rect, active: Option<Corner>) -> Vec<(Rect, bool)> {
    let roomy = rect.width().min(rect.height()) > 3.0 * HANDLE;
    handles(rect)
        .into_iter()
        .filter(|(handle, _)| roomy || matches!(handle, Handle::Corner(_)))
        .map(|(handle, at)| {
            let square = Rect::from_center_size(at, vec2(HANDLE, HANDLE));
            let filled = matches!(handle, Handle::Corner(corner) if Some(corner) == active);
            (square, filled)
        })
        .collect()
}

/// The size label on a surface panel beside the selection.
fn paint_size(ui: &Ui, painter: &Painter, rect: PixelRect, on_screen: Rect, theme: &Theme) {
    let palette = theme.palette;
    let text = theme.rich(
        size_label(rect),
        TextStyle::of(Type::Caption),
        palette.text_primary,
    );
    let text = galley(ui, text);
    let (panel, at) = size_panel(text.size(), on_screen, painter.clip_rect());
    painter.rect_filled(panel, 0.0, palette.surface);
    painter.galley(at, text, palette.text_primary);
}

/// The panel for a size label of `text` points beside a selection shown at `on_screen`, clear
/// of its handles and inside `bounds`, and where the text starts in it.
fn size_panel(text: Vec2, on_screen: Rect, bounds: Rect) -> (Rect, Pos2) {
    let pad = du(dim::PAD_TIGHT);
    let size = text + vec2(2.0 * pad, 2.0 * pad);
    let gap = du(dim::PAD_TIGHT) + HANDLE;
    let panel = beside_rect(on_screen, size, gap, bounds);
    (panel, panel.min + vec2(pad, pad))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{px, rect, size};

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
    fn keys_map_to_overlay_commands() {
        let none = Modifiers::NONE;
        let arrow = |direction, resize| Some(Key::Arrow { direction, resize });
        assert_eq!(
            key_command(egui::Key::ArrowLeft, none),
            arrow(Direction::Left, false)
        );
        assert_eq!(
            key_command(egui::Key::ArrowUp, Modifiers::SHIFT),
            arrow(Direction::Up, true)
        );
        assert_eq!(
            key_command(egui::Key::ArrowRight, none),
            arrow(Direction::Right, false)
        );
        assert_eq!(
            key_command(egui::Key::ArrowDown, Modifiers::SHIFT),
            arrow(Direction::Down, true)
        );
        assert_eq!(key_command(egui::Key::Tab, none), Some(Key::NextCorner));
        assert_eq!(
            key_command(egui::Key::Z, Modifiers::COMMAND),
            Some(Key::Undo)
        );
        assert_eq!(key_command(egui::Key::Z, none), None);
        assert_eq!(key_command(egui::Key::Enter, none), Some(Key::Confirm));
        assert_eq!(key_command(egui::Key::Escape, none), Some(Key::Cancel));
        assert_eq!(key_command(egui::Key::A, none), None);
    }

    #[test]
    fn the_label_gives_size_then_position() {
        assert_eq!(
            size_label(rect((10, 20), (50, 30))),
            "41 \u{d7} 11   10, 20"
        );
    }

    #[test]
    fn the_cursor_shows_what_a_press_would_do() {
        assert_eq!(cursor_for(None), CursorIcon::None);
        assert_eq!(cursor_for(Some(Grab::Body)), CursorIcon::Move);
        let side = |edge| Some(Grab::Handle(Handle::Side(edge)));
        assert_eq!(cursor_for(side(Edge::Left)), CursorIcon::ResizeHorizontal);
        assert_eq!(cursor_for(side(Edge::Bottom)), CursorIcon::ResizeVertical);
        let corner = |corner| Some(Grab::Handle(Handle::Corner(corner)));
        assert_eq!(cursor_for(corner(Corner::TopLeft)), CursorIcon::ResizeNwSe);
        assert_eq!(
            cursor_for(corner(Corner::BottomLeft)),
            CursorIcon::ResizeNeSw
        );
    }

    #[test]
    fn a_pointer_position_maps_to_a_move() {
        let view = Rect::from_min_size(Pos2::ZERO, vec2(10.0, 10.0));
        let mapping = Mapping::new(size(10, 10), view);
        let moved = to_input(&Event::PointerMoved(pos2(3.5, 4.0)), &mapping, None);
        assert_eq!(moved, Some(Input::Move(px(3, 4))));
    }

    // A handle is 6 points across, so side handles need a selection over 18 points each way.

    fn on_screen(width: f32, height: f32) -> Rect {
        Rect::from_min_size(pos2(100.0, 100.0), vec2(width, height))
    }

    #[test]
    fn a_roomy_selection_has_eight_handles_and_only_the_active_corner_is_filled() {
        let squares = handle_squares(on_screen(19.0, 40.0), Some(Corner::BottomRight));
        let filled: Vec<bool> = squares.iter().map(|(_, filled)| *filled).collect();
        assert_eq!(
            filled,
            [false, false, true, false, false, false, false, false]
        );
        assert_eq!(
            squares[0].0,
            Rect::from_min_size(pos2(97.0, 97.0), vec2(6.0, 6.0))
        );
    }

    #[test]
    fn a_narrow_selection_keeps_only_its_corner_handles() {
        let squares = handle_squares(on_screen(18.0, 40.0), None);
        assert_eq!(squares.len(), 4);
        assert!(squares.iter().all(|(_, filled)| !filled));
    }

    #[test]
    fn the_size_panel_sits_above_the_selection_clear_of_its_handles() {
        let bounds = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 800.0));
        let (panel, at) = size_panel(vec2(50.0, 10.0), on_screen(200.0, 100.0), bounds);
        assert_eq!(
            panel,
            Rect::from_min_size(pos2(100.0, 72.0), vec2(58.0, 18.0))
        );
        assert_eq!(at, pos2(104.0, 76.0));
    }
}
