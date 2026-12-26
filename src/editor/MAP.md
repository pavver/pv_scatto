# editor

The image editor's core, with no user interface yet: the document of a capture and its annotation objects.
Owns the object model, editing with undo, hit tests, rendering to the final image, text in system fonts,
and the editor's outputs (PNG, clipboard, the re-editable project file).
Not here: PNG encoding and file writing (`save.rs`), the clipboard hand-off (`clipboard.rs`).

- `annotation.rs` - the object kinds: line and arrow, rectangle, ellipse, highlighter, blur, pixelate, step, text
- `document.rs` - the document: the capture and its objects bottom to top, changed by edits; crop
- `effects.rs` - blur and pixelate of the pixels under a rectangle, and the whole pixels a rectangle covers
- `fixtures.rs` - annotations, images and the system fonts the editor's unit tests share
- `fonts.rs` - the system font list (families and styles) and the face for a text, with a named fallback
- `history.rs` - undo and redo over whole edits
- `mod.rs` - the editor module list
- `output.rs` - saving the rendered image as a PNG in the folder or at a path, and copying it to the clipboard
- `project.rs` - the project file: a PNG of the result carrying the capture and the objects for re-editing
- `render.rs` - rendering a document into the final anti-aliased image, and the font fallbacks it used
- `select.rs` - the topmost object under a press and the grip a press takes on the selected object
- `shape.rs` - pure object geometry: moving, handles, reshaping by a handle, hit tests
- `style.rs` - colours, lengths, strokes and dashes, fill and stroke paint, opacity
- `text.rs` - text layout: shaping lines in a face into outlines, alignment, the text box
