# src

The application crate: capture through KWin, the frozen-screen overlay, delivery to file and clipboard, and the tray.
`main.rs` is the command line; everything else is the library it and the dev examples use.

- `capture.rs` - one capture from mode to delivery: delay, KWin image, selection, remembering it for repeat
- `clipboard.rs` - the clipboard hand-off to a detached child that serves the PNG
- `export.rs` - delivering a confirmed selection: crop, save, copy, retry without a second file
- `geometry.rs` - whole-pixel sizes, pixels and pixel rectangles
- `image.rs` - the opaque RGB image: pixel lookup and exact crops
- `install.rs` - `pv_scatto install`: the desktop entry for the portal and the XDG autostart entry
- `kwin.rs` - capture of the active monitor, the active window or a clicked window through KWin ScreenShot2
- `lib.rs` - the library module list
- `main.rs` - the `pv_scatto` command and its subcommands
- `mode.rs` - the capture modes: their subcommand words and menu labels
- `notify.rs` - desktop notifications: the delay countdown and tray failures
- `overlay/` - the fullscreen selection overlay: window, screen, selection model, magnifier
- `pixel.rs` - QImage buffer decoding into opaque RGB
- `save.rs` - PNG encoding, the screenshot folder, clash-free file names and whole-file replacement
- `shortcuts.rs` - global shortcuts through the XDG GlobalShortcuts portal
- `state.rs` - the last capture in the XDG state folder, for repeat
- `test_support.rs` - helpers the unit tests share: pixels, sizes, scratch folders, stub clipboard servers
- `tray.rs` - the single-instance tray icon and menu, and the launcher of capture processes
