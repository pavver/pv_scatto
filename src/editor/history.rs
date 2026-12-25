//! Undo and redo: the document as it was before each edit, and as it was before each undo.

use anyhow::Result;

use super::document::{Document, Edit, ObjectId};

/// A document with its history. Every change goes through [`History::apply`], so every change
/// can be undone; a new edit after an undo drops the undone edits.
#[derive(Clone, Debug)]
pub struct History {
    document: Document,
    undone: Vec<Document>,
    redone: Vec<Document>,
}

impl History {
    pub fn new(document: Document) -> Self {
        Self {
            document,
            undone: Vec::new(),
            redone: Vec::new(),
        }
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    /// Applies `edit` and remembers the document before it; returns the name of a new object.
    /// A failed edit changes nothing and leaves no step to undo.
    pub fn apply(&mut self, edit: Edit) -> Result<Option<ObjectId>> {
        let mut next = self.document.clone();
        let made = next.apply(edit)?;
        self.undone
            .push(std::mem::replace(&mut self.document, next));
        self.redone.clear();
        Ok(made)
    }

    /// Goes back one edit; false when there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        step(&mut self.document, &mut self.undone, &mut self.redone)
    }

    /// Goes forward one undone edit; false when there is nothing to redo.
    pub fn redo(&mut self) -> bool {
        step(&mut self.document, &mut self.redone, &mut self.undone)
    }

    pub fn can_undo(&self) -> bool {
        !self.undone.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redone.is_empty()
    }
}

/// Makes the last of `from` the document and keeps the current one on `to`. The names already
/// given stay used, so an object added after an undo never takes the name of an undone one.
fn step(document: &mut Document, from: &mut Vec<Document>, to: &mut Vec<Document>) -> bool {
    let Some(mut previous) = from.pop() else {
        return false;
    };
    previous.skip_names_below(document.next_id());
    to.push(std::mem::replace(document, previous));
    true
}

#[cfg(test)]
mod tests {
    use emath::pos2;

    use super::*;
    use crate::editor::fixtures::{counting, line, opaque};

    fn add(history: &mut History, x: f32) -> Result<Option<ObjectId>> {
        history.apply(Edit::Add(opaque(line(pos2(x, 0.0), pos2(x, 1.0)))))
    }

    #[test]
    fn undo_and_redo_step_over_whole_edits() -> Result<()> {
        let mut history = History::new(crate::editor::document::Document::new(counting()));
        assert!(!history.can_undo() && !history.can_redo());
        assert_eq!(add(&mut history, 1.0)?, Some(ObjectId(1)));
        add(&mut history, 2.0)?;
        let two = history.document().clone();
        assert!(history.undo());
        assert_eq!(history.document().objects().len(), 1);
        assert!(history.can_redo());
        assert!(history.undo());
        assert!(history.document().objects().is_empty());
        assert!(!history.undo());
        assert!(history.redo());
        assert!(history.redo());
        assert_eq!(history.document(), &two);
        assert!(!history.redo());
        Ok(())
    }

    #[test]
    fn a_new_edit_after_undo_drops_the_undone_edits() -> Result<()> {
        let mut history = History::new(crate::editor::document::Document::new(counting()));
        add(&mut history, 1.0)?;
        add(&mut history, 2.0)?;
        history.undo();
        assert_eq!(add(&mut history, 3.0)?, Some(ObjectId(3)));
        assert!(!history.can_redo());
        assert!(!history.redo());
        Ok(())
    }

    #[test]
    fn a_failed_edit_leaves_nothing_to_undo() -> Result<()> {
        let mut history = History::new(crate::editor::document::Document::new(counting()));
        assert!(history.apply(Edit::Remove(ObjectId(1))).is_err());
        assert!(!history.can_undo());
        add(&mut history, 1.0)?;
        history.undo();
        assert!(history.apply(Edit::Remove(ObjectId(7))).is_err());
        assert!(history.can_redo(), "a failed edit keeps the redo steps");
        Ok(())
    }
}
