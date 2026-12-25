# overlay

The selection overlay: a borderless fullscreen window showing the frozen screen 1:1, where a rectangle is chosen.
Owns input handling, painting and the selection logic; delivery of the result lives in `export.rs`.

- `layout.rs` - points to pixels mapping, handles and hit tests, placement of floating panels
- `magnifier.rs` - the zoomed pixels around the pointer, in the far corner, with colour and position readout
- `mod.rs` - the eframe window and how a capture ends
- `selection.rs` - the pure selection model: draw or position a fixed frame, adjust, keyboard, confirm or cancel
- `tests.rs` - behaviour tests of the overlay screen through egui_kittest
- `view.rs` - the overlay screen: events to selection inputs, painting, error toasts
