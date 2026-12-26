//! The editor's document: the captured image and the annotation objects over it, bottom to top,
//! changed only by [`Edit`]s.

use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use emath::Vec2;
use serde::{Deserialize, Serialize};

use super::annotation::{Annotation, Kind};
use super::shape::translated;
use crate::geometry::PixelRect;
use crate::image::RgbImage;

/// The name of an object within its document; never reused by that document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ObjectId(pub u64);

/// An annotation with its name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Object {
    pub id: ObjectId,
    pub annotation: Annotation,
}

/// Where [`Edit::Restack`] moves an object in the drawing order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stack {
    /// Above every other object.
    Front,
    /// Below every other object.
    Back,
    /// One place up.
    Forward,
    /// One place down.
    Backward,
}

/// One change to a document; undo and redo step over whole edits.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Puts a new object on top.
    Add(Annotation),
    Remove(ObjectId),
    /// Gives an object another look, place or content: a move, a resize, a style or text change.
    Replace(ObjectId, Annotation),
    Restack(ObjectId, Stack),
    /// Puts a copy of an object, moved by the offset, on top.
    Duplicate(ObjectId, Vec2),
    /// Keeps only these pixels of the image; the objects keep their place on the picture.
    Crop(PixelRect),
    /// Replaces the picture with a new one, made from the rendered document by an image
    /// operation or effect, so the objects are drawn into it and gone; then puts these new
    /// objects on top.
    Picture(RgbImage, Vec<Annotation>),
}

/// The image and its objects. Cloning is cheap: the image is shared.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    base: Arc<RgbImage>,
    objects: Vec<Object>,
    next_id: u64,
}

impl Document {
    /// A document of `base` with no objects.
    pub fn new(base: RgbImage) -> Self {
        Self {
            base: Arc::new(base),
            objects: Vec::new(),
            next_id: 1,
        }
    }

    /// A document read back from its parts. Fails when two objects share a name, a name is not
    /// below `next_id`, or an annotation is not valid.
    pub fn from_parts(base: RgbImage, objects: Vec<Object>, next_id: u64) -> Result<Self> {
        let mut seen = std::collections::HashSet::new();
        for object in &objects {
            let ObjectId(id) = object.id;
            ensure!(seen.insert(id), "two objects are named {id}");
            ensure!(
                id < next_id,
                "object {id} is not below the next name {next_id}"
            );
            ensure!(
                object.annotation.is_valid(),
                "object {id} has an invalid shape"
            );
        }
        Ok(Self {
            base: Arc::new(base),
            objects,
            next_id,
        })
    }

    pub fn base(&self) -> &RgbImage {
        &self.base
    }

    /// The objects in drawing order: the first is at the bottom.
    pub fn objects(&self) -> &[Object] {
        &self.objects
    }

    /// The name the next new object gets.
    pub fn next_id(&self) -> u64 {
        self.next_id
    }

    /// Makes sure no name below `next_id` is given again.
    pub(super) fn skip_names_below(&mut self, next_id: u64) {
        self.next_id = self.next_id.max(next_id);
    }

    pub fn object(&self, id: ObjectId) -> Option<&Object> {
        self.objects.iter().find(|object| object.id == id)
    }

    /// The number a new step stamp gets: one above the highest step, or 1.
    pub fn next_step_number(&self) -> u32 {
        let highest = self
            .objects
            .iter()
            .filter_map(|object| match &object.annotation.kind {
                Kind::Step(step) => Some(step.number),
                _ => None,
            });
        highest.max().map_or(1, |n| n.saturating_add(1))
    }

    /// Applies `edit`; returns the name of the object it made, if any. A failed edit changes
    /// nothing; an annotation that is not valid is refused.
    pub fn apply(&mut self, edit: Edit) -> Result<Option<ObjectId>> {
        if let Edit::Add(annotation) | Edit::Replace(_, annotation) = &edit {
            ensure!(annotation.is_valid(), "the object has an invalid shape");
        }
        if let Edit::Picture(_, added) = &edit {
            ensure!(
                added.iter().all(Annotation::is_valid),
                "the object has an invalid shape"
            );
        }
        match edit {
            Edit::Add(annotation) => return Ok(Some(self.push(annotation))),
            Edit::Duplicate(id, offset) => {
                let copy = translated(&self.get(id)?.annotation, offset);
                return Ok(Some(self.push(copy)));
            }
            Edit::Remove(id) => {
                let at = self.index(id)?;
                self.objects.remove(at);
            }
            Edit::Replace(id, annotation) => {
                let at = self.index(id)?;
                self.objects[at].annotation = annotation;
            }
            Edit::Restack(id, stack) => self.restack(id, stack)?,
            Edit::Crop(rect) => self.crop(rect)?,
            Edit::Picture(picture, added) => {
                self.base = Arc::new(picture);
                self.objects.clear();
                for annotation in added {
                    self.push(annotation);
                }
            }
        }
        Ok(None)
    }

    fn push(&mut self, annotation: Annotation) -> ObjectId {
        let id = ObjectId(self.next_id);
        self.next_id += 1;
        self.objects.push(Object { id, annotation });
        id
    }

    /// The object `id`, or an error naming it.
    pub fn get(&self, id: ObjectId) -> Result<&Object> {
        self.object(id).with_context(|| no_object(id))
    }

    fn index(&self, id: ObjectId) -> Result<usize> {
        self.objects
            .iter()
            .position(|object| object.id == id)
            .with_context(|| no_object(id))
    }

    fn restack(&mut self, id: ObjectId, stack: Stack) -> Result<()> {
        let at = self.index(id)?;
        let top = self.objects.len() - 1;
        let to = match stack {
            Stack::Front => top,
            Stack::Back => 0,
            Stack::Forward => (at + 1).min(top),
            Stack::Backward => at.saturating_sub(1),
        };
        let object = self.objects.remove(at);
        self.objects.insert(to, object);
        Ok(())
    }

    fn crop(&mut self, rect: PixelRect) -> Result<()> {
        let cropped = self.base.crop(rect)?;
        let shift = -Vec2::new(rect.left() as f32, rect.top() as f32);
        for object in &mut self.objects {
            object.annotation = translated(&object.annotation, shift);
        }
        self.base = Arc::new(cropped);
        Ok(())
    }
}

fn no_object(ObjectId(id): ObjectId) -> String {
    format!("there is no object {id}")
}

#[cfg(test)]
mod tests {
    use emath::{pos2, vec2};

    use super::*;
    use crate::editor::fixtures::{counting, line, opaque, rectangle, step};
    use crate::editor::shape::handles;
    use crate::editor::style::{Color, Paint};
    use crate::test_support::rect;

    fn ids(document: &Document) -> Vec<u64> {
        document.objects().iter().map(|o| o.id.0).collect()
    }

    /// A document with three lines named 1, 2, 3 from the bottom.
    fn three() -> Result<Document> {
        let mut document = Document::new(counting());
        for x in [1.0, 2.0, 3.0] {
            document.apply(Edit::Add(opaque(line(pos2(x, 0.0), pos2(x, 1.0)))))?;
        }
        Ok(document)
    }

    #[test]
    fn added_objects_go_on_top_with_fresh_names() -> Result<()> {
        let mut document = three()?;
        assert_eq!(ids(&document), [1, 2, 3]);
        document.apply(Edit::Remove(ObjectId(3)))?;
        let made = document.apply(Edit::Add(opaque(line(pos2(0.0, 0.0), pos2(1.0, 1.0)))))?;
        assert_eq!(made, Some(ObjectId(4)));
        assert_eq!(ids(&document), [1, 2, 4]);
        assert_eq!(document.next_id(), 5);
        Ok(())
    }

    #[test]
    fn replace_changes_one_object_in_place() -> Result<()> {
        let mut document = three()?;
        let new = opaque(rectangle(Paint::Fill(Color::WHITE)));
        assert_eq!(
            document.apply(Edit::Replace(ObjectId(2), new.clone()))?,
            None
        );
        assert_eq!(ids(&document), [1, 2, 3]);
        assert_eq!(
            document.object(ObjectId(2)).map(|o| &o.annotation),
            Some(&new)
        );
        Ok(())
    }

    #[test]
    fn edits_of_a_missing_object_fail_and_change_nothing() -> Result<()> {
        let mut document = three()?;
        let before = document.clone();
        let missing = ObjectId(9);
        let edits = [
            Edit::Remove(missing),
            Edit::Replace(missing, opaque(rectangle(Paint::Fill(Color::WHITE)))),
            Edit::Restack(missing, Stack::Front),
            Edit::Duplicate(missing, vec2(1.0, 1.0)),
        ];
        for edit in edits {
            let error = document.apply(edit).err().map(|e| e.to_string());
            assert_eq!(error.as_deref(), Some("there is no object 9"));
        }
        assert_eq!(document, before);
        Ok(())
    }

    #[test]
    fn an_object_with_an_invalid_shape_is_refused() -> Result<()> {
        let mut document = three()?;
        let before = document.clone();
        let mut inverted = rectangle(Paint::Fill(Color::WHITE));
        if let Kind::Rectangle(shape) = &mut inverted {
            shape.rect = emath::Rect::from_min_max(pos2(5.0, 5.0), pos2(1.0, 1.0));
        }
        let error = document.apply(Edit::Add(opaque(inverted.clone()))).err();
        assert_eq!(
            error.map(|e| e.to_string()).as_deref(),
            Some("the object has an invalid shape")
        );
        let error = document
            .apply(Edit::Replace(ObjectId(1), opaque(inverted)))
            .err();
        assert_eq!(
            error.map(|e| e.to_string()).as_deref(),
            Some("the object has an invalid shape")
        );
        assert_eq!(document, before);
        Ok(())
    }

    #[test]
    fn restack_moves_through_the_drawing_order() -> Result<()> {
        let mut document = three()?;
        document.apply(Edit::Restack(ObjectId(1), Stack::Front))?;
        assert_eq!(ids(&document), [2, 3, 1]);
        document.apply(Edit::Restack(ObjectId(1), Stack::Back))?;
        assert_eq!(ids(&document), [1, 2, 3]);
        document.apply(Edit::Restack(ObjectId(1), Stack::Forward))?;
        assert_eq!(ids(&document), [2, 1, 3]);
        document.apply(Edit::Restack(ObjectId(3), Stack::Forward))?;
        assert_eq!(ids(&document), [2, 1, 3]);
        document.apply(Edit::Restack(ObjectId(3), Stack::Backward))?;
        assert_eq!(ids(&document), [2, 3, 1]);
        document.apply(Edit::Restack(ObjectId(2), Stack::Backward))?;
        assert_eq!(ids(&document), [2, 3, 1]);
        Ok(())
    }

    #[test]
    fn duplicate_puts_a_moved_copy_on_top() -> Result<()> {
        let mut document = three()?;
        let made = document.apply(Edit::Duplicate(ObjectId(1), vec2(10.0, 5.0)))?;
        assert_eq!(made, Some(ObjectId(4)));
        assert_eq!(ids(&document), [1, 2, 3, 4]);
        let copy = document
            .object(ObjectId(4))
            .map(|o| handles(&o.annotation.kind));
        assert_eq!(copy.map(|h| h[0].1), Some(pos2(11.0, 5.0)));
        Ok(())
    }

    #[test]
    fn crop_keeps_the_pixels_and_moves_the_objects_with_the_picture() -> Result<()> {
        let mut document = three()?;
        document.apply(Edit::Crop(rect((1, 1), (2, 2))))?;
        assert_eq!(document.base(), &counting().crop(rect((1, 1), (2, 2)))?);
        let first = document
            .object(ObjectId(1))
            .map(|o| handles(&o.annotation.kind));
        assert_eq!(first.map(|h| h[0].1), Some(pos2(0.0, -1.0)));
        Ok(())
    }

    #[test]
    fn a_crop_outside_the_image_fails_and_changes_nothing() -> Result<()> {
        let mut document = three()?;
        let before = document.clone();
        assert!(document.apply(Edit::Crop(rect((2, 1), (4, 2)))).is_err());
        assert_eq!(document, before);
        Ok(())
    }

    #[test]
    fn a_new_picture_replaces_the_image_and_the_objects_and_keeps_names_fresh() -> Result<()> {
        let mut document = three()?;
        let picture = crate::editor::fixtures::plain(5, 4, [1, 2, 3]);
        let caption = opaque(line(pos2(0.0, 0.0), pos2(1.0, 1.0)));
        let made = document.apply(Edit::Picture(picture.clone(), vec![caption.clone()]))?;
        assert_eq!(made, None);
        assert_eq!(document.base(), &picture);
        assert_eq!(
            ids(&document),
            [4],
            "the old objects are drawn into the picture"
        );
        assert_eq!(
            document.object(ObjectId(4)).map(|o| &o.annotation),
            Some(&caption)
        );
        let before = document.clone();
        let bad = opaque(line(pos2(f32::NAN, 0.0), pos2(1.0, 1.0)));
        let error = document.apply(Edit::Picture(picture, vec![bad])).err();
        assert_eq!(
            error.map(|e| e.to_string()).as_deref(),
            Some("the object has an invalid shape")
        );
        assert_eq!(document, before);
        Ok(())
    }

    #[test]
    fn steps_count_on_from_the_highest() -> Result<()> {
        let mut document = Document::new(counting());
        assert_eq!(document.next_step_number(), 1);
        document.apply(Edit::Add(opaque(step(pos2(0.0, 0.0), 4))))?;
        document.apply(Edit::Add(opaque(step(pos2(0.0, 0.0), 2))))?;
        document.apply(Edit::Add(opaque(line(pos2(0.0, 0.0), pos2(1.0, 1.0)))))?;
        assert_eq!(document.next_step_number(), 5);
        document.apply(Edit::Add(opaque(step(pos2(0.0, 0.0), u32::MAX))))?;
        assert_eq!(document.next_step_number(), u32::MAX);
        Ok(())
    }

    #[test]
    fn from_parts_checks_names_and_shapes() -> Result<()> {
        let object = |id, annotation| Object {
            id: ObjectId(id),
            annotation,
        };
        let good = opaque(line(pos2(0.0, 0.0), pos2(1.0, 1.0)));
        let document = Document::from_parts(counting(), vec![object(1, good.clone())], 2)?;
        assert_eq!(ids(&document), [1]);
        let twice = vec![object(1, good.clone()), object(1, good.clone())];
        let error = Document::from_parts(counting(), twice, 2)
            .err()
            .map(|e| e.to_string());
        assert_eq!(error.as_deref(), Some("two objects are named 1"));
        let error = Document::from_parts(counting(), vec![object(2, good.clone())], 2).err();
        assert_eq!(
            error.map(|e| e.to_string()).as_deref(),
            Some("object 2 is not below the next name 2")
        );
        let bad = opaque(line(pos2(f32::NAN, 0.0), pos2(1.0, 1.0)));
        let error = Document::from_parts(counting(), vec![object(1, bad)], 2).err();
        assert_eq!(
            error.map(|e| e.to_string()).as_deref(),
            Some("object 1 has an invalid shape")
        );
        Ok(())
    }
}
