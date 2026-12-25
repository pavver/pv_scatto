//! Picking with the pointer: the topmost object under a press, and what a press takes hold of
//! on the selected object. Texts are measured in their fonts, so both need the font database.

use anyhow::Result;
use emath::{Pos2, Rect};

use super::annotation::Text;
use super::document::{Document, ObjectId};
use super::fonts::Fonts;
use super::shape::{Grip, grip_at, hits};
use super::text::layout;

/// The topmost object a press at `pos` lands on, within `reach` image pixels.
pub fn object_at(
    document: &Document,
    fonts: &Fonts,
    pos: Pos2,
    reach: f32,
) -> Result<Option<ObjectId>> {
    let text_box = text_box(fonts);
    for object in document.objects().iter().rev() {
        if hits(&object.annotation.kind, pos, reach, &text_box)? {
            return Ok(Some(object.id));
        }
    }
    Ok(None)
}

/// What a press at `pos` takes hold of on the object `id`: a handle, the object, or nothing.
pub fn grip_on(
    document: &Document,
    fonts: &Fonts,
    id: ObjectId,
    pos: Pos2,
    reach: f32,
) -> Result<Option<Grip>> {
    let object = document.get(id)?;
    grip_at(&object.annotation.kind, pos, reach, &text_box(fonts))
}

fn text_box(fonts: &Fonts) -> impl Fn(&Text) -> Result<Rect> + '_ {
    |text| Ok(layout(text, fonts)?.bounds)
}

#[cfg(test)]
mod tests {
    use emath::pos2;

    use super::*;
    use crate::editor::annotation::Kind;
    use crate::editor::document::Edit;
    use crate::editor::fixtures::{counting, family, fonts, line, opaque, rectangle, text};
    use crate::editor::style::{Color, Paint};

    /// A filled rectangle (1) under a line across it (2) and a text at (100, 100) (3).
    fn document() -> Result<Document> {
        let mut document = Document::new(counting());
        document.apply(Edit::Add(opaque(rectangle(Paint::Fill(Color::WHITE)))))?;
        document.apply(Edit::Add(opaque(line(pos2(0.0, 20.0), pos2(60.0, 20.0)))))?;
        let mut note = text("Note", &family(), 20.0);
        note.at = pos2(100.0, 100.0);
        document.apply(Edit::Add(opaque(Kind::Text(note))))?;
        Ok(document)
    }

    #[test]
    fn a_press_picks_the_topmost_object_under_it() -> Result<()> {
        let document = document()?;
        assert_eq!(
            object_at(&document, fonts(), pos2(30.0, 20.0), 2.0)?,
            Some(ObjectId(2))
        );
        assert_eq!(
            object_at(&document, fonts(), pos2(30.0, 27.0), 2.0)?,
            Some(ObjectId(1))
        );
        assert_eq!(
            object_at(&document, fonts(), pos2(110.0, 110.0), 2.0)?,
            Some(ObjectId(3))
        );
        assert_eq!(object_at(&document, fonts(), pos2(90.0, 50.0), 2.0)?, None);
        Ok(())
    }

    #[test]
    fn a_press_on_the_selected_object_finds_its_grip() -> Result<()> {
        let document = document()?;
        let end = grip_on(&document, fonts(), ObjectId(2), pos2(59.0, 20.0), 3.0)?;
        assert_eq!(end, Some(Grip::End));
        let body = grip_on(&document, fonts(), ObjectId(3), pos2(110.0, 110.0), 3.0)?;
        assert_eq!(body, Some(Grip::Body));
        assert_eq!(
            grip_on(&document, fonts(), ObjectId(3), pos2(0.0, 0.0), 3.0)?,
            None
        );
        let missing = grip_on(&document, fonts(), ObjectId(9), pos2(0.0, 0.0), 3.0).err();
        assert_eq!(
            missing.map(|e| e.to_string()).as_deref(),
            Some("there is no object 9")
        );
        Ok(())
    }
}
