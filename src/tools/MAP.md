# tools

The screen tools: what runs over the frozen active monitor besides a capture, and the windows that show images.
Owns each tool's input, painting and outcome; the frozen screen, guide lines and magnifier come from `../overlay/`.

- `history.rs` - the capture history window: newest images with thumbnails, open, copy, move to the trash
- `magnify.rs` - the screen magnifier: a lens over the frozen screen with whole zoom steps
- `mod.rs` - the fullscreen window a tool screen runs in, and starting a tool over the active monitor
- `picker.rs` - the colour picker: click a pixel, copy its colour as HEX, RGB or HSL text, notify
- `pin.rs` - pin to screen: a borderless window with an image, zoom, opacity, move, right-click menu
- `ruler.rs` - the screen ruler: drag to measure width, height, length and angle, Shift levels
