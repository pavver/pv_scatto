# overlay

The selection overlay: a borderless fullscreen window showing the frozen screen 1:1, where a rectangle is chosen.
Owns input handling, painting and the selection logic; delivery of the result lives in `export.rs`.

- `frozen.rs` - the frozen screen the overlay and screen tools share: image, guide lines, magnifier, G for the tint
- `guides.rs` - contrast lines: guide lines, selection frame, magnifier crosshair colours; APCA by lightness or hue
- `layout.rs` - points to pixels mapping, handles and hit tests, placement of floating panels
- `magnifier.rs` - the zoomed pixels and contrast crosshair around the pointer, in the far corner, with a readout
- `mod.rs` - the eframe window and how a selection ends (exported or handed back); the fullscreen window tools reuse
- `selection.rs` - the pure selection model: draw (taken on release or adjusted) or position a frame, keys, confirm
- `tests.rs` - behaviour tests of the overlay screen through egui_kittest
- `view.rs` - the overlay screen: events to selection inputs, selection painting, labels, pointer shape, error toasts
