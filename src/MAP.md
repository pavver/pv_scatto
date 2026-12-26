# src

The application crate: KWin capture, the frozen-screen overlay, the editor and its window, the screen tools,
delivery to file and clipboard, the tray, settings.
`main.rs` is the command line; everything else is the library it and the dev examples use.

- `capture.rs` - one capture from mode to delivery: settings, delay, KWin image, selection, remembering it for repeat
- `clipboard.rs` - the clipboard hand-off to a detached child that serves a PNG or a line of text
- `colour.rs` - colour notations: HSL numbers, and a colour written as HEX, RGB or HSL text
- `detached.rs` - starting pv_scatto windows (editor, pin, history) and the file manager so they outlive the caller
- `editor/` - the image editor's core: annotation objects, editing with undo, rendering, project file
- `editor_window/` - the editor window: toolbar, canvas, style panel, save, copy, ask before closing
- `export.rs` - delivering a confirmed selection: crop, then hand it to the editor or save and copy it
- `fake_input.rs` - pointer, wheel and keyboard input through KWin's fake-input protocol
- `geometry.rs` - whole-pixel sizes, pixels and pixel rectangles
- `handoff.rs` - giving bytes to a detached child process on stdin and waiting for its one-line reply
- `icon.rs` - the app icon: its theme names, the SVGs to install and the tray's fallback pixmaps
- `image.rs` - the opaque RGB image: pixel lookup, exact crops, averaged shrinking for thumbnails
- `install.rs` - `pv_scatto install`: the desktop entry for the portal, the XDG autostart entry and the icons
- `kwin.rs` - KWin ScreenShot2 captures: active monitor, active or clicked window, a window by id; picking an id
- `launcher.rs` - the capture and screen tool processes: one at a time, a new one stops the running one or ends a scroll
- `lib.rs` - the library module list
- `main.rs` - the `pv_scatto` command and its subcommands
- `mode.rs` - the capture modes and screen tools the launcher runs: their subcommand words and menu labels
- `notify.rs` - desktop notifications: the delay countdown, a picked colour and tray failures
- `overlay/` - the fullscreen selection overlay: window, screen, selection model, magnifier
- `pixel.rs` - QImage buffer decoding into opaque RGB
- `portal.rs` - XDG desktop portal requests and the file chooser for a PNG to open or save
- `save.rs` - PNG encoding and decoding, the screenshot folder, clash-free file names, whole-file replacement
- `scroll/` - scrolling capture: wheel through fake input, end detection, stitching without repeated sticky parts
- `settings.rs` - the user's settings file (after capture, region, guides, scroll height): model, format, load, save
- `shortcuts.rs` - global shortcuts through the XDG GlobalShortcuts portal
- `state.rs` - the last capture in the XDG state folder, for repeat
- `test_support.rs` - helpers the unit tests share: pixels, sizes, a sample image, scratch folders, stub servers
- `tools/` - the screen tools: colour picker, ruler, magnifier, pin to screen, capture history
- `trash.rs` - moving a file to the freedesktop home trash with its info file
- `tray.rs` - the single-instance tray icon and menu (captures, screen tools, settings), restart after an upgrade
- `upgrade.rs` - noticing the running executable was replaced, and re-executing the new one
- `window.rs` - running a window with the design-system fonts and theme; the toast saying what an action did
