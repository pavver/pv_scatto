//! The image editor's core: the document of a capture and its annotation objects, editing with
//! undo, rendering to the final image, and the outputs. It has no user interface; the editor
//! window drives it through [`history::History`] and [`render::render`].

pub mod adjust;
pub mod annotation;
pub mod document;
pub mod edge;
pub mod effects;
pub mod fonts;
pub mod history;
pub mod output;
pub mod picture;
pub mod project;
pub mod render;
pub mod select;
pub mod shape;
pub mod stamp;
pub mod style;
pub mod text;

#[cfg(test)]
pub(crate) mod fixtures;
