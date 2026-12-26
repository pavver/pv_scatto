# editor_window

The editor window over the editor core (`../editor/`): what the user sees and does after a capture or on an opened file.
It owns input, the view, tool looks, the session's files and the composed stand-ins for design-system parts not
ready yet (toolbar, colour picker, font dropdown). Drawing, editing rules, rendering and file formats stay in the core.

- `canvas.rs` - the canvas: pointer and wheel input, the rendered image, selection marks, the text typing box
- `color.rs` - stand-in colour picker: a swatch button with a palette popover and a hex field
- `command.rs` - the window's commands and the keys that give them (FastStone-like F-keys, Ctrl shortcuts)
- `editor.rs` - the editor state: tool, selection, drag or typing in progress, view, and what each command does
- `file_question.rs` - work off the window's thread (the file chooser, Share jobs) and picking up its answer
- `form.rs` - the dialogs of Image and Effects entries that ask for numbers or text first
- `font_picker.rs` - stand-in font family dropdown: a button with a filtered list in a popover
- `gesture.rs` - a press and drag turned into a preview and one edit; the text draft being typed
- `icons.rs` - the toolbar's own SVG icons and their loading
- `menus.rs` - the toolbar's Image, Effects and Share menus and their entries
- `look.rs` - the look each tool draws with (colour, width, font...): the objects it makes, restyling them
- `mod.rs` - the window: panels, keyboard, file choosers, jobs, dialogs, ask before closing, title, `run`
- `operate.rs` - what Image, Effects and Share entries do: picture edits, text marks, PDF, print, mail, OCR
- `panel.rs` - the style panel: the controls each tool or selected object shows
- `session.rs` - the open document, its history and files: Save, Save as, Save project, Copy, Pin, shared file
- `tests.rs` - behaviour tests of the whole window through egui_kittest
- `tool.rs` - the tools and their keys
- `toolbar.rs` - stand-in toolbar: icon button groups for outputs (with Pin), history, menus, tools and zoom
- `view.rs` - zoom and pan: the mapping between image pixels and the screen
