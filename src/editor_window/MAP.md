# editor_window

The editor window over the editor core (`../editor/`): what the user sees and does after a capture or on an opened file.
It owns input, the view, tool looks, the session's files and the composed stand-ins for design-system parts not
ready yet (toolbar, colour picker, font dropdown). Drawing, editing rules, rendering and file formats stay in the core.

- `canvas.rs` - the canvas: pointer and wheel input, the rendered image, selection marks, the text typing box
- `color.rs` - stand-in colour picker: a swatch button with a palette popover and a hex field
- `command.rs` - the window's commands and the keys that give them (FastStone-like F-keys, Ctrl shortcuts)
- `editor.rs` - the editor state: tool, selection, drag or typing in progress, view, and what each command does
- `file_question.rs` - asking the file chooser off the window's thread and picking up its answer later
- `font_picker.rs` - stand-in font family dropdown: a button with a filtered list in a popover
- `gesture.rs` - a press and drag turned into a preview and one edit; the text draft being typed
- `icons.rs` - the toolbar's own SVG icons and their loading
- `look.rs` - the look each tool draws with (colour, width, font...): the objects it makes, restyling them
- `mod.rs` - the window: panels, keyboard, Save as, ask before closing, title, `run`
- `panel.rs` - the style panel: the controls each tool or selected object shows
- `session.rs` - the open document, its history and files: Save, Save as, Save project, Copy, Pin, unsaved state
- `tests.rs` - behaviour tests of the whole window through egui_kittest
- `tool.rs` - the tools and their keys
- `toolbar.rs` - stand-in toolbar: groups of icon buttons for outputs (with Pin), history, tools and zoom
- `view.rs` - zoom and pan: the mapping between image pixels and the screen
