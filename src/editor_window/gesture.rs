//! What a press on the canvas starts and what a drag ends in: a new object, a moved or reshaped
//! one, a crop, or a text to type. A whole drag ends in one edit, so it is one undo step.

use anyhow::Result;
use emath::{Pos2, Rect, Vec2};

use super::look::Look;
use super::tool::Tool;
use crate::editor::annotation::{Annotation, Kind, Text};
use crate::editor::document::{Document, Edit, ObjectId};
use crate::editor::effects::pixels_of;
use crate::editor::fonts::Fonts;
use crate::editor::select::{grip_on, object_at};
use crate::editor::shape::{Grip, handles, reshaped, translated};
use crate::geometry::{Pixel, PixelRect, Size};

/// A drag in progress, in image pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum Gesture {
    /// Draws a new object, or the crop rectangle, with `tool`.
    Draw { tool: Tool, from: Pos2, to: Pos2 },
    /// Moves the object `id` or drags one of its handles.
    Hold {
        id: ObjectId,
        grip: Grip,
        from: Pos2,
        to: Pos2,
    },
}

/// What a press on the canvas does.
#[derive(Clone, Debug, PartialEq)]
pub enum Press {
    /// Starts a drag.
    Drag(Gesture),
    /// Leaves nothing selected.
    Deselect,
    /// Starts typing into a text: an existing one, or a new one at a point.
    Type(Typing),
}

/// The text a press starts typing into.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Typing {
    Existing(ObjectId),
    New(Pos2),
}

/// What is shown in place of the document's own state while a gesture or typing goes on.
#[derive(Clone, Debug, PartialEq)]
pub enum Preview {
    /// An object as it would be: a new one, or the object `id` changed.
    Object(Option<ObjectId>, Annotation),
    /// The rectangle a crop would keep.
    Crop(Rect),
}

/// What a press at `pos` with `tool` does to `document`, with `selected` selected; `reach` is
/// how far from a handle or a stroke, in image pixels, a press still takes hold of it.
pub fn press(
    document: &Document,
    fonts: &Fonts,
    tool: Tool,
    selected: Option<ObjectId>,
    pos: Pos2,
    reach: f32,
) -> Result<Press> {
    if let Some(id) = selected
        && let Some(grip) = grip_on(document, fonts, id, pos, reach)?
        && (tool == Tool::Select || grip != Grip::Body)
    {
        return Ok(Press::Drag(hold(id, grip, pos)));
    }
    let under = object_at(document, fonts, pos, reach)?;
    Ok(match (tool, under) {
        (Tool::Select, Some(id)) => Press::Drag(hold(id, Grip::Body, pos)),
        (Tool::Select, None) => Press::Deselect,
        (Tool::Text, Some(id)) if is_text(document, id) => Press::Type(Typing::Existing(id)),
        (Tool::Text, _) => Press::Type(Typing::New(pos)),
        (tool, _) => Press::Drag(Gesture::Draw {
            tool,
            from: pos,
            to: pos,
        }),
    })
}

fn hold(id: ObjectId, grip: Grip, pos: Pos2) -> Gesture {
    Gesture::Hold {
        id,
        grip,
        from: pos,
        to: pos,
    }
}

fn is_text(document: &Document, id: ObjectId) -> bool {
    document
        .object(id)
        .is_some_and(|object| matches!(object.annotation.kind, Kind::Text(_)))
}

impl Gesture {
    /// The pointer moved to `pos`.
    pub fn drag_to(&mut self, pos: Pos2) {
        match self {
            Self::Draw { to, .. } | Self::Hold { to, .. } => *to = pos,
        }
    }

    /// The object being moved, if any.
    pub fn held(&self) -> Option<ObjectId> {
        match self {
            Self::Hold { id, .. } => Some(*id),
            Self::Draw { .. } => None,
        }
    }

    /// What the gesture shows now; `look` is the current tool's.
    pub fn preview(&self, document: &Document, look: &Look) -> Option<Preview> {
        match self {
            Self::Draw {
                tool: Tool::Crop,
                from,
                to,
            } => Some(Preview::Crop(Rect::from_two_pos(*from, *to))),
            Self::Draw { tool, from, to } => {
                let object = look.object(*tool, *from, *to, document.next_step_number())?;
                Some(Preview::Object(None, object))
            }
            Self::Hold { id, grip, from, to } => {
                let object = &document.object(*id)?.annotation;
                Some(Preview::Object(Some(*id), held(object, *grip, *to - *from)))
            }
        }
    }

    /// The edit the gesture ends in, if it changed anything.
    pub fn finish(&self, document: &Document, look: &Look) -> Option<Edit> {
        match self.preview(document, look)? {
            Preview::Crop(rect) => crop_of(rect, document.base().size()).map(Edit::Crop),
            Preview::Object(None, object) => Some(Edit::Add(object)),
            Preview::Object(Some(id), object) => {
                let unchanged = document.object(id).map(|o| &o.annotation) == Some(&object);
                (!unchanged).then_some(Edit::Replace(id, object))
            }
        }
    }
}

/// `object` with `grip` dragged by `by`: moved, or reshaped by that handle.
fn held(object: &Annotation, grip: Grip, by: Vec2) -> Annotation {
    if grip == Grip::Body {
        return translated(object, by);
    }
    let Some(at) = handles(&object.kind)
        .into_iter()
        .find(|(g, _)| *g == grip)
        .map(|(_, at)| at)
    else {
        return object.clone();
    };
    Annotation {
        kind: reshaped(&object.kind, grip, at + by),
        opacity: object.opacity,
    }
}

/// The whole pixels of `size` that `rect` covers at least partly; none when it covers none.
fn crop_of(rect: Rect, size: Size) -> Option<PixelRect> {
    let (left, top, right, bottom) = pixels_of(rect, size.width(), size.height())?;
    let corner = |x: usize, y: usize| Pixel {
        x: x as u32,
        y: y as u32,
    };
    Some(PixelRect::spanning(
        corner(left, top),
        corner(right - 1, bottom - 1),
    ))
}

/// A text being typed: a new one, or the text `id` of the document.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub id: Option<ObjectId>,
    pub text: Text,
    pub opacity: crate::editor::style::Opacity,
}

impl Draft {
    /// The draft `typing` starts: the existing text as it is, or an empty one in `look`.
    pub fn start(document: &Document, typing: Typing, look: &Look) -> Option<Self> {
        match typing {
            Typing::New(at) => Some(Self {
                id: None,
                text: look.text(at, ""),
                opacity: look.opacity,
            }),
            Typing::Existing(id) => {
                let object = &document.object(id)?.annotation;
                let Kind::Text(text) = &object.kind else {
                    return None;
                };
                Some(Self {
                    id: Some(id),
                    text: text.clone(),
                    opacity: object.opacity,
                })
            }
        }
    }

    /// The draft as an object.
    pub fn object(&self) -> Annotation {
        Annotation {
            kind: Kind::Text(self.text.clone()),
            opacity: self.opacity,
        }
    }

    /// What the draft shows: the text, unless it is still empty.
    pub fn preview(&self) -> Option<Preview> {
        (!self.text.content.is_empty()).then(|| Preview::Object(self.id, self.object()))
    }

    /// The edit typing ends in: a new text, a changed one, an emptied one removed, or none.
    pub fn finish(&self, document: &Document) -> Option<Edit> {
        let empty = self.text.content.trim().is_empty();
        match self.id {
            None if empty => None,
            None => Some(Edit::Add(self.object())),
            Some(id) if empty => Some(Edit::Remove(id)),
            Some(id) => {
                let unchanged = document.object(id).map(|o| &o.annotation) == Some(&self.object());
                (!unchanged).then(|| Edit::Replace(id, self.object()))
            }
        }
    }
}

/// `document` as `preview` shows it.
pub fn previewed(document: &Document, preview: &Preview) -> Result<Document> {
    let mut shown = document.clone();
    match preview {
        Preview::Object(None, object) => {
            shown.apply(Edit::Add(object.clone()))?;
        }
        Preview::Object(Some(id), object) => {
            shown.apply(Edit::Replace(*id, object.clone()))?;
        }
        Preview::Crop(_) => {}
    }
    Ok(shown)
}

#[cfg(test)]
mod tests {
    use emath::{pos2, vec2};

    use super::*;
    use crate::editor::fixtures::{counting, family, fonts, line, opaque, plain, text};
    use crate::editor::shape::box_rect;
    use crate::overlay::selection::Handle;
    use crate::test_support::rect;

    /// A 100x100 document with a line (1) from (10, 10) to (60, 10) and a text (2) at (20, 50).
    fn document() -> Result<Document> {
        let mut document = Document::new(plain(100, 100, [200, 200, 200]));
        document.apply(Edit::Add(opaque(line(pos2(10.0, 10.0), pos2(60.0, 10.0)))))?;
        let mut note = text("Note", &family(), 16.0);
        note.at = pos2(20.0, 50.0);
        document.apply(Edit::Add(opaque(Kind::Text(note))))?;
        Ok(document)
    }

    fn at(tool: Tool, selected: Option<u64>, pos: Pos2) -> Result<Press> {
        press(
            &document()?,
            fonts(),
            tool,
            selected.map(ObjectId),
            pos,
            3.0,
        )
    }

    #[test]
    fn select_takes_the_object_under_the_press_or_clears_the_selection() -> Result<()> {
        assert_eq!(
            at(Tool::Select, None, pos2(30.0, 11.0))?,
            Press::Drag(hold(ObjectId(1), Grip::Body, pos2(30.0, 11.0)))
        );
        assert_eq!(
            at(Tool::Select, Some(1), pos2(90.0, 90.0))?,
            Press::Deselect
        );
        assert_eq!(
            at(Tool::Select, Some(1), pos2(59.0, 10.0))?,
            Press::Drag(hold(ObjectId(1), Grip::End, pos2(59.0, 10.0))),
            "a handle of the selected object comes first"
        );
        Ok(())
    }

    #[test]
    fn a_drawing_tool_draws_even_over_an_object_but_takes_a_handle_of_the_selected_one()
    -> Result<()> {
        let draw = |from: Pos2| {
            Press::Drag(Gesture::Draw {
                tool: Tool::Rectangle,
                from,
                to: from,
            })
        };
        assert_eq!(
            at(Tool::Rectangle, None, pos2(30.0, 10.0))?,
            draw(pos2(30.0, 10.0))
        );
        assert_eq!(
            at(Tool::Rectangle, Some(1), pos2(30.0, 10.0))?,
            draw(pos2(30.0, 10.0))
        );
        assert_eq!(
            at(Tool::Rectangle, Some(1), pos2(10.0, 10.0))?,
            Press::Drag(hold(ObjectId(1), Grip::Start, pos2(10.0, 10.0)))
        );
        Ok(())
    }

    #[test]
    fn the_text_tool_types_into_a_text_under_it_or_a_new_one() -> Result<()> {
        assert_eq!(
            at(Tool::Text, None, pos2(25.0, 58.0))?,
            Press::Type(Typing::Existing(ObjectId(2)))
        );
        assert_eq!(
            at(Tool::Text, None, pos2(30.0, 10.0))?,
            Press::Type(Typing::New(pos2(30.0, 10.0)))
        );
        Ok(())
    }

    #[test]
    fn a_drawn_object_is_one_add_and_a_crop_one_crop() -> Result<()> {
        let document = document()?;
        let look = Look::default_for(Tool::Ellipse);
        let mut gesture = Gesture::Draw {
            tool: Tool::Ellipse,
            from: pos2(10.0, 20.0),
            to: pos2(10.0, 20.0),
        };
        assert_eq!(
            gesture.finish(&document, &look),
            None,
            "a click draws nothing"
        );
        gesture.drag_to(pos2(30.0, 25.0));
        gesture.drag_to(pos2(40.0, 30.0));
        let want = look.object(Tool::Ellipse, pos2(10.0, 20.0), pos2(40.0, 30.0), 1);
        assert_eq!(gesture.finish(&document, &look), want.map(Edit::Add));
        let crop = Gesture::Draw {
            tool: Tool::Crop,
            from: pos2(90.5, 120.0),
            to: pos2(-4.0, 10.2),
        };
        assert_eq!(
            crop.finish(&document, &look),
            Some(Edit::Crop(rect((0, 10), (90, 99))))
        );
        assert_eq!(
            crop.preview(&document, &look),
            Some(Preview::Crop(Rect::from_min_max(
                pos2(-4.0, 10.2),
                pos2(90.5, 120.0)
            )))
        );
        Ok(())
    }

    #[test]
    fn a_crop_outside_the_image_does_nothing() {
        let size = counting().size();
        assert_eq!(
            crop_of(Rect::from_min_max(pos2(5.0, 0.0), pos2(9.0, 2.0)), size),
            None
        );
        assert_eq!(
            crop_of(Rect::from_min_max(pos2(1.2, 1.2), pos2(1.4, 1.4)), size),
            Some(rect((1, 1), (1, 1)))
        );
        assert_eq!(
            crop_of(Rect::from_min_max(pos2(1.0, 1.0), pos2(1.0, 3.0)), size),
            None
        );
    }

    #[test]
    fn a_held_object_moves_or_reshapes_and_ends_in_one_replace() -> Result<()> {
        let document = document()?;
        let look = Look::default_for(Tool::Select);
        let mut moving = hold(ObjectId(1), Grip::Body, pos2(30.0, 10.0));
        assert_eq!(
            moving.finish(&document, &look),
            None,
            "a click moves nothing"
        );
        moving.drag_to(pos2(35.0, 30.0));
        let moved = translated(&document.objects()[0].annotation, vec2(5.0, 20.0));
        assert_eq!(
            moving.finish(&document, &look),
            Some(Edit::Replace(ObjectId(1), moved))
        );
        assert_eq!(moving.held(), Some(ObjectId(1)));
        let mut end = hold(ObjectId(1), Grip::End, pos2(58.0, 11.0));
        end.drag_to(pos2(78.0, 41.0));
        let Some(Edit::Replace(_, reshaped)) = end.finish(&document, &look) else {
            panic!("no reshape");
        };
        assert_eq!(
            handles(&reshaped.kind)[1].1,
            pos2(80.0, 40.0),
            "the end moves by the drag"
        );
        Ok(())
    }

    #[test]
    fn a_box_handle_resizes_the_box() -> Result<()> {
        let mut document = Document::new(plain(50, 50, [0, 0, 0]));
        let look = Look::default_for(Tool::Rectangle);
        let object = look.object(Tool::Rectangle, pos2(10.0, 10.0), pos2(20.0, 20.0), 1);
        document.apply(Edit::Add(object.ok_or_else(|| anyhow::anyhow!("none"))?))?;
        let mut corner = hold(
            ObjectId(1),
            Grip::Box(Handle::Corner(crate::geometry::Corner::BottomRight)),
            pos2(20.0, 20.0),
        );
        corner.drag_to(pos2(30.0, 25.0));
        let Some(Edit::Replace(_, grown)) = corner.finish(&document, &look) else {
            panic!("no resize");
        };
        assert_eq!(
            box_rect(&grown.kind),
            Some(Rect::from_min_max(pos2(10.0, 10.0), pos2(30.0, 25.0)))
        );
        Ok(())
    }

    #[test]
    fn a_draft_ends_in_an_add_a_replace_a_remove_or_nothing() -> Result<()> {
        let document = document()?;
        let look = Look::default_for(Tool::Text);
        let mut new = Draft::start(&document, Typing::New(pos2(5.0, 5.0)), &look)
            .ok_or_else(|| anyhow::anyhow!("no draft"))?;
        assert_eq!(new.preview(), None);
        assert_eq!(new.finish(&document), None, "nothing typed adds nothing");
        new.text.content = "Hi".to_owned();
        assert_eq!(new.finish(&document), Some(Edit::Add(new.object())));
        assert_eq!(new.preview(), Some(Preview::Object(None, new.object())));
        let mut old = Draft::start(&document, Typing::Existing(ObjectId(2)), &look)
            .ok_or_else(|| anyhow::anyhow!("no draft"))?;
        assert_eq!(old.text.content, "Note");
        assert_eq!(old.finish(&document), None, "an unchanged text");
        old.text.content = "Note 2".to_owned();
        assert_eq!(
            old.finish(&document),
            Some(Edit::Replace(ObjectId(2), old.object()))
        );
        old.text.content = "  ".to_owned();
        assert_eq!(old.finish(&document), Some(Edit::Remove(ObjectId(2))));
        assert_eq!(
            Draft::start(&document, Typing::Existing(ObjectId(1)), &look),
            None
        );
        Ok(())
    }

    #[test]
    fn a_preview_shows_the_document_with_the_object_changed_or_added() -> Result<()> {
        let document = document()?;
        let object = opaque(line(pos2(0.0, 0.0), pos2(5.0, 5.0)));
        let added = previewed(&document, &Preview::Object(None, object.clone()))?;
        assert_eq!(added.objects().len(), 3);
        let replaced = previewed(
            &document,
            &Preview::Object(Some(ObjectId(1)), object.clone()),
        )?;
        assert_eq!(replaced.objects()[0].annotation, object);
        let crop = previewed(&document, &Preview::Crop(Rect::NOTHING))?;
        assert_eq!(crop, document);
        Ok(())
    }
}
