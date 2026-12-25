# src

The application crate: capture through KWin, the frozen-screen overlay, and delivery to file and clipboard.
`main.rs` is the command line; everything else is the library it and the dev examples use.

- `clipboard.rs` - the clipboard hand-off to a detached child that serves the PNG
- `export.rs` - delivering a confirmed selection: crop, save, copy, retry without a second file
- `geometry.rs` - whole-pixel sizes, pixels and pixel rectangles
- `image.rs` - the opaque RGB image: pixel lookup and exact crops
- `kwin.rs` - capture of the active monitor through KWin ScreenShot2
- `lib.rs` - the library module list
- `main.rs` - the `pv_scatto` command and its subcommands
- `overlay/` - the fullscreen selection overlay: window, screen, selection model, magnifier
- `pixel.rs` - QImage buffer decoding into opaque RGB
- `save.rs` - PNG encoding, the screenshot folder and clash-free file names
- `test_support.rs` - helpers the unit tests share: pixels, sizes, scratch folders, stub clipboard servers
