//! The canvas: the rendered image at the view's zoom, the selection's frame and handles, the crop
//! rectangle, the box a text is typed in, and the pointer input that drives them.

use anyhow::Result;
use eframe::egui::{
    self, Color32, ColorImage, Context, CursorIcon, Event, Painter, PointerButton, Pos2, Rect,
    Response, Sense, Stroke, StrokeKind, TextEdit, TextureFilter, TextureHandle, TextureOptions,
    Ui, vec2,
};
use operator_ui_egui::Theme;
use operator_ui_egui::components::field::{Field, FieldProps};
use operator_ui_egui::components::popover::{Placement, Popover, PopoverAnchor};
use operator_ui_egui::core::units::{BORDER, BORDER_THICK, dim, du};

use super::editor::Editor;
use super::gesture::{Preview, Typing};
use super::tool::Tool;
use crate::editor::annotation::Kind;
use crate::editor::document::Document;
use crate::editor::fonts::{FontNote, Fonts};
use crate::editor::render::render;
use crate::editor::shape::{box_rect, handles};
use crate::editor::text::layout;
use crate::overlay::view::over_floating_ui;

/// How far from a handle or a stroke, in points, a press still takes hold of it.
const REACH: f32 = du(dim::GUTTER);
/// The side of a drawn handle square, in points.
const HANDLE: f32 = du(dim::PAD_SMALL);
/// The width of the box a text is typed in, in points.
const TYPING_WIDTH: f32 = du(80.0);

/// What the canvas keeps between frames: the texture of the image and the document it shows.
#[derive(Default)]
pub struct Canvas {
    texture: Option<TextureHandle>,
    shown: Option<Document>,
    /// What the last render said about the fonts of its texts.
    pub notes: Vec<String>,
    /// Where the middle button, panning the image, was last.
    pan_from: Option<Pos2>,
    /// The text whose box got the keyboard; until it has, the box asks for it each frame.
    focused_draft: Option<Typing>,
    /// The pointer over the image, in image pixels.
    pub pointer: Option<Pos2>,
    /// Why the selection could not be framed, as last said; said again only when it changes.
    marks_failure: Option<String>,
}

impl Canvas {
    /// Shows the canvas in the rest of `ui` and feeds the pointer to `editor`.
    pub fn show(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        let ctx = ui.ctx().clone();
        editor.ppp = ctx.pixels_per_point();
        let size = editor.document().base().size();
        editor.frame = Some(editor.view.frame(size, rect, editor.ppp));
        self.input(&ctx, &response, rect, editor);
        let size = editor.document().base().size();
        let frame = editor.view.frame(size, rect, editor.ppp);
        editor.frame = Some(frame);
        self.refresh(&ctx, editor);
        let painter = ui.painter_at(rect);
        let theme = Theme::get(&ctx);
        painter.rect_filled(rect, 0.0, theme.palette.surface_alt);
        if let Some(texture) = &self.texture {
            let uv = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
            painter.image(texture.id(), frame.image_rect(size), uv, Color32::WHITE);
        }
        let marked = self.paint_marks(&painter, editor);
        self.say_marks_failure(marked, editor);
        self.typing_box(&ctx, editor);
        ctx.set_cursor_icon(self.cursor(editor, response.hovered()));
    }

    /// Feeds this frame's pointer events, wheel and zoom to the editor.
    fn input(&mut self, ctx: &Context, response: &Response, rect: Rect, editor: &mut Editor) {
        let Some(frame) = editor.frame else {
            return;
        };
        let reach = REACH / frame.scale();
        let events = ctx.input(|input| input.events.clone());
        let mut pan = egui::Vec2::ZERO;
        for event in &events {
            pan += self.pointer_event(ctx, event, rect, editor, reach);
        }
        if pan != egui::Vec2::ZERO {
            editor.view.pan(&frame, editor.ppp, pan);
            let size = editor.document().base().size();
            editor.frame = Some(editor.view.frame(size, rect, editor.ppp));
        }
        self.pointer = ctx
            .input(|i| i.pointer.hover_pos())
            .filter(|pos| rect.contains(*pos))
            .map(|pos| frame.to_image(pos));
        if response.double_clicked() && editor.tool == Tool::Select {
            self.edit_text_under_pointer(editor);
        }
        if response.hovered() {
            self.wheel(ctx, editor);
        }
    }

    /// Acts on one pointer event over the canvas at `rect`; returns how far it pans the view.
    fn pointer_event(
        &mut self,
        ctx: &Context,
        event: &Event,
        rect: Rect,
        editor: &mut Editor,
        reach: f32,
    ) -> egui::Vec2 {
        let Some(frame) = editor.frame else {
            return egui::Vec2::ZERO;
        };
        match event {
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                ..
            } if rect.contains(*pos) && !over_floating_ui(ctx, *pos) => {
                editor.press(frame.to_image(*pos), reach);
            }
            Event::PointerButton {
                button: PointerButton::Primary,
                pressed: false,
                pos,
                ..
            } => {
                if let Some(gesture) = &mut editor.gesture {
                    gesture.drag_to(frame.to_image(*pos));
                }
                editor.release();
            }
            Event::PointerButton {
                pos,
                button: PointerButton::Middle,
                pressed,
                ..
            } => self.pan_from = (*pressed && rect.contains(*pos)).then_some(*pos),
            Event::PointerMoved(pos) => {
                if let Some(gesture) = &mut editor.gesture {
                    gesture.drag_to(frame.to_image(*pos));
                }
                if let Some(from) = self.pan_from {
                    self.pan_from = Some(*pos);
                    return *pos - from;
                }
            }
            _ => {}
        }
        egui::Vec2::ZERO
    }

    /// A double click on a text with the Select tool types into it.
    fn edit_text_under_pointer(&self, editor: &mut Editor) {
        if let Some(id) = editor.selected
            && let Some(object) = editor.document().object(id)
            && matches!(object.annotation.kind, Kind::Text(_))
        {
            editor.gesture = None;
            editor.start_typing(Typing::Existing(id));
        }
    }

    /// Ctrl+wheel zooms about the pointer; the wheel alone scrolls the image.
    fn wheel(&self, ctx: &Context, editor: &mut Editor) {
        let Some(frame) = editor.frame else {
            return;
        };
        let (zoom, scroll, pointer) = ctx.input(|i| {
            (
                i.zoom_delta(),
                i.smooth_scroll_delta(),
                i.pointer.hover_pos(),
            )
        });
        if zoom != 1.0
            && let Some(pointer) = pointer
        {
            editor.view.zoom_by(&frame, editor.ppp, zoom, pointer);
        } else if scroll != egui::Vec2::ZERO {
            editor.view.pan(&frame, editor.ppp, scroll);
        }
    }

    /// Renders the document again when what it shows changed, and uploads it.
    fn refresh(&mut self, ctx: &Context, editor: &mut Editor) {
        let shown = match editor.shown() {
            Ok(shown) => shown,
            Err(error) => {
                editor.fail("Cannot show the change", &error);
                editor.gesture = None;
                return;
            }
        };
        if self.shown.as_ref() == Some(&shown) {
            return;
        }
        match render(&shown, &editor.fonts) {
            Ok(rendered) => {
                let size = rendered.image.size();
                let size = [size.width() as usize, size.height() as usize];
                let image = ColorImage::from_rgb(size, rendered.image.rgb());
                let options = TextureOptions {
                    magnification: TextureFilter::Nearest,
                    ..TextureOptions::LINEAR
                };
                match &mut self.texture {
                    Some(texture) => texture.set(image, options),
                    None => {
                        self.texture = Some(ctx.load_texture("pv-editor-image", image, options))
                    }
                }
                self.notes = rendered
                    .notes
                    .iter()
                    .map(|(_, note)| describe(note))
                    .collect();
                self.notes.dedup();
            }
            Err(error) => editor.fail("Cannot draw the image", &error),
        }
        self.shown = Some(shown);
    }

    /// Shows why the selection cannot be framed, once for each new reason.
    fn say_marks_failure(&mut self, marked: Result<()>, editor: &mut Editor) {
        let failure = marked.err();
        let reason = failure.as_ref().map(|error| format!("{error:#}"));
        if let Some(error) = &failure
            && reason != self.marks_failure
        {
            editor.fail("Cannot frame the selection", error);
        }
        self.marks_failure = reason;
    }

    /// The selection's frame and handles in the document last shown, and the crop rectangle.
    fn paint_marks(&self, painter: &Painter, editor: &Editor) -> Result<()> {
        let Some(frame) = editor.frame else {
            return Ok(());
        };
        let theme = Theme::get(painter.ctx());
        let palette = &theme.palette;
        if let Some(Preview::Crop(crop)) = editor.preview() {
            let image = frame.image_rect(editor.document().base().size());
            let keep = frame.rect_to_screen(crop).intersect(image);
            for part in outside(image, keep) {
                painter.rect_filled(part, 0.0, palette.overlay_scrim);
            }
            painter.rect_stroke(
                keep,
                0.0,
                Stroke::new(BORDER_THICK, palette.accent),
                StrokeKind::Outside,
            );
            return Ok(());
        }
        let Some(id) = editor.selected.filter(|_| editor.draft.is_none()) else {
            return Ok(());
        };
        let Some(object) = self.shown.as_ref().and_then(|doc| doc.object(id)) else {
            return Ok(());
        };
        if let Some(bounds) = bounds(&object.annotation.kind, &editor.fonts)? {
            let outline = frame.rect_to_screen(bounds).expand(BORDER_THICK);
            painter.rect_stroke(
                outline,
                0.0,
                Stroke::new(BORDER, palette.accent),
                StrokeKind::Outside,
            );
        }
        for (_, at) in handles(&object.annotation.kind) {
            let square = Rect::from_center_size(frame.to_screen(at), vec2(HANDLE, HANDLE));
            painter.rect_filled(square, 0.0, palette.surface);
            painter.rect_stroke(
                square,
                0.0,
                Stroke::new(BORDER_THICK, palette.accent),
                StrokeKind::Inside,
            );
        }
        Ok(())
    }

    /// The box the text being typed is edited in, beside the text; closing it ends typing.
    fn typing_box(&mut self, ctx: &Context, editor: &mut Editor) {
        let (Some(frame), Some(draft)) = (editor.frame, editor.draft.as_mut()) else {
            self.focused_draft = None;
            return;
        };
        let typing = draft
            .id
            .map_or(Typing::New(draft.text.at), Typing::Existing);
        let focus = self.focused_draft != Some(typing);
        let mut focused = false;
        let anchor = Rect::from_min_size(frame.to_screen(draft.text.at), vec2(1.0, 1.0));
        let mut open = true;
        Popover::new("pv-typing", PopoverAnchor::Rect(anchor))
            .placement(Placement::BelowStart)
            .label("Text")
            .show(ctx, &mut open, |ui, _| {
                let field = Field::new()
                    .label("Text")
                    .hint("Click outside or press Esc when done")
                    .show(ui, |ui| {
                        ui.add(
                            TextEdit::multiline(&mut draft.text.content)
                                .frame(egui::Frame::NONE)
                                .desired_rows(3)
                                .desired_width(TYPING_WIDTH),
                        )
                    });
                if focus {
                    field.control.request_focus();
                }
                focused = field.control.has_focus();
            });
        // The click that started typing takes the focus away again when it ends, so the box
        // holds the keyboard only once no button is pressed or let go.
        let clicking = ctx.input(|i| i.pointer.any_down() || i.pointer.any_released());
        if focused && !clicking {
            self.focused_draft = Some(typing);
        }
        if !open {
            editor.finish_typing();
        }
    }

    /// The pointer over the canvas: a cross to draw, a text bar to type, a hand to pan.
    fn cursor(&self, editor: &Editor, hovered: bool) -> CursorIcon {
        if self.pan_from.is_some() {
            return CursorIcon::Grabbing;
        }
        if !hovered {
            return CursorIcon::Default;
        }
        match editor.tool {
            Tool::Select if editor.gesture.is_some() => CursorIcon::Grabbing,
            Tool::Select => CursorIcon::Default,
            Tool::Text => CursorIcon::Text,
            _ => CursorIcon::Crosshair,
        }
    }
}

/// The box `kind` takes up in image pixels, to frame it when selected.
pub fn bounds(kind: &Kind, fonts: &Fonts) -> Result<Option<Rect>> {
    Ok(match kind {
        Kind::Line(line) => Some(Rect::from_two_pos(line.from, line.to)),
        Kind::Step(step) => Some(Rect::from_center_size(
            step.center,
            egui::Vec2::splat(step.diameter.get()),
        )),
        Kind::Text(text) => Some(layout(text, fonts)?.bounds),
        boxed => box_rect(boxed),
    })
}

/// The four parts of `image` around `keep`.
fn outside(image: Rect, keep: Rect) -> [Rect; 4] {
    [
        Rect::from_min_max(image.min, egui::pos2(image.max.x, keep.min.y)),
        Rect::from_min_max(egui::pos2(image.min.x, keep.max.y), image.max),
        Rect::from_min_max(
            egui::pos2(image.min.x, keep.min.y),
            egui::pos2(keep.min.x, keep.max.y),
        ),
        Rect::from_min_max(
            egui::pos2(keep.max.x, keep.min.y),
            egui::pos2(image.max.x, keep.max.y),
        ),
    ]
}

/// What the user is told about a font.
fn describe(note: &FontNote) -> String {
    match note {
        FontNote::Fallback(fallback) => {
            format!(
                "{} is not installed; {} stands in",
                fallback.wanted, fallback.used
            )
        }
        FontNote::Missing { family, chars } => format!("{family} has no letters for {chars}"),
    }
}

#[cfg(test)]
mod tests {
    use emath::pos2;

    use super::*;
    use crate::editor::fonts::Fallback;

    #[test]
    fn the_parts_around_a_kept_rectangle_cover_the_rest_of_the_image() {
        let image = Rect::from_min_max(pos2(0.0, 0.0), pos2(10.0, 10.0));
        let keep = Rect::from_min_max(pos2(2.0, 3.0), pos2(6.0, 8.0));
        let area: f32 = outside(image, keep).iter().map(|r| r.area()).sum();
        assert_eq!(area + keep.area(), image.area());
        assert!(
            outside(image, keep)
                .iter()
                .all(|part| !part.intersects(keep.shrink(0.01)))
        );
    }

    #[test]
    fn font_notes_read_as_sentences() {
        let fallback = FontNote::Fallback(Fallback {
            wanted: "Comic".to_owned(),
            used: "Noto Sans".to_owned(),
        });
        let missing = FontNote::Missing {
            family: "Noto Sans".to_owned(),
            chars: "字".to_owned(),
        };
        assert_eq!(
            describe(&fallback),
            "Comic is not installed; Noto Sans stands in"
        );
        assert_eq!(describe(&missing), "Noto Sans has no letters for 字");
    }
}
