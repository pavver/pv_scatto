# src

The application crate: KWin capture, the frozen-screen overlay, the editor core, delivery to file and clipboard,
the tray, settings.
`main.rs` is the command line; everything else is the library it and the dev examples use.

- `capture.rs` - one capture from mode to delivery: delay, KWin image, selection, remembering it for repeat
- `clipboard.rs` - the clipboard hand-off to a detached child that serves the PNG
- `editor/` - the image editor's core: annotation objects, editing with undo, rendering, project file
- `export.rs` - delivering a confirmed selection: crop, save, copy, retry without a second file
- `geometry.rs` - whole-pixel sizes, pixels and pixel rectangles
- `icon.rs` - the app icon: its theme names, the SVGs to install and the tray's fallback pixmaps
- `image.rs` - the opaque RGB image: pixel lookup and exact crops
- `install.rs` - `pv_scatto install`: the desktop entry for the portal, the XDG autostart entry and the icons
- `kwin.rs` - capture of the active monitor, the active window or a clicked window through KWin ScreenShot2
- `launcher.rs` - the capture processes: one at a time, a new request stops the running one
- `lib.rs` - the library module list
- `main.rs` - the `pv_scatto` command and its subcommands
- `mode.rs` - the capture modes: their subcommand words and menu labels
- `notify.rs` - desktop notifications: the delay countdown and tray failures
- `overlay/` - the fullscreen selection overlay: window, screen, selection model, magnifier
- `pixel.rs` - QImage buffer decoding into opaque RGB
- `save.rs` - PNG encoding (with extra chunks), the screenshot folder, clash-free file names, whole-file replacement
- `settings.rs` - the user's settings file (region release, guide tint): the model, its text format, load and save
- `shortcuts.rs` - global shortcuts through the XDG GlobalShortcuts portal
- `state.rs` - the last capture in the XDG state folder, for repeat
- `test_support.rs` - helpers the unit tests share: pixels, sizes, a sample image, scratch folders, stub servers
- `tray.rs` - the single-instance tray icon and menu, and its restart after an upgrade
- `upgrade.rs` - noticing the running executable was replaced, and re-executing the new one
