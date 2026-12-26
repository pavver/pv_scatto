# src

The application crate: KWin capture, the frozen-screen overlay, the editor and its window, the screen tools,
the screen recorder, delivery to file and clipboard, other outputs, the tray, settings.
`main.rs` is the command line; everything else is the library it and the dev examples use.

- `capture.rs` - one capture from mode to delivery: settings, delay, KWin image, selection, remembering it for repeat
- `clipboard.rs` - the clipboard hand-off to a detached child that serves a PNG or a line of text
- `colour.rs` - colour notations: HSL numbers, and a colour written as HEX, RGB or HSL text
- `detached.rs` - starting pv_scatto windows (editor, pin, history) and the file manager so they outlive the caller
- `editor/` - the image editor's core: annotation objects, editing with undo, rendering, project file
- `editor_window/` - the editor window: toolbar, canvas, style panel, save, copy, ask before closing
- `export.rs` - delivering a confirmed selection: crop, then hand it to the editor or save (save format) and copy it
- `fake_input.rs` - pointer, wheel and keyboard input through KWin's fake-input protocol
- `geometry.rs` - whole-pixel sizes, pixels and pixel rectangles
- `handoff.rs` - giving bytes to a detached child process on stdin and waiting for its one-line reply
- `icon.rs` - the app icon: its theme names, the SVGs to install and the tray's fallback pixmaps
- `image.rs` - the opaque RGB image: pixel lookup and blending, exact crops, pasting, fitting, shrinking for thumbnails
- `install.rs` - `pv_scatto install`: the desktop entry for the portal, the XDG autostart entry and the icons
- `kwin.rs` - KWin ScreenShot2 captures: monitor, active or clicked window, window by id, recording frames; pick an id
- `launcher.rs` - capture, tool and recording processes: one at a time, a new one stops the running one; stop, pause
- `lib.rs` - the library module list
- `main.rs` - the `pv_scatto` command and its subcommands
- `mode.rs` - the capture modes, screen tools and recording sources the launcher runs: subcommands and labels
- `notify.rs` - desktop notifications: the delay countdown, a picked colour, a saved recording, failures
- `output/` - image formats, PDF, printing, mail, Open with, OCR
- `overlay/` - the fullscreen selection overlay: window, screen, selection model, magnifier
- `pixel.rs` - QImage buffer decoding into opaque RGB
- `portal.rs` - XDG desktop portal requests and the file chooser for an image (or another file) to open or save
- `record/` - the screen recorder: frames from KWin, pointer halo and click rings, ffmpeg encoding, pause
- `save.rs` - PNG encoding and decoding, screenshot and video folders, clash-free file names, whole-file replacement
- `scroll/` - scrolling capture: wheel through fake input, end detection, stitching without repeated sticky parts
- `settings.rs` - the settings file (capture, region, guides, scroll, recording, save format): model, load, save
- `shortcuts.rs` - global shortcuts through the XDG GlobalShortcuts portal: captures, tools, recordings, pause
- `state.rs` - the last capture in the XDG state folder, for repeat
- `test_support.rs` - helpers the unit tests share: pixels, sizes, a sample image, scratch folders, stub servers, waits
- `tools/` - the screen tools: colour picker, ruler, magnifier, pin to screen, capture history
- `trash.rs` - moving a file to the freedesktop home trash with its info file
- `tray.rs` - the single-instance tray icon and menu (captures, tools, recording, settings), restart after upgrade
- `upgrade.rs` - noticing the running executable was replaced, and re-executing the new one
- `window.rs` - running a window with the design-system fonts and theme; the toast saying what an action did
