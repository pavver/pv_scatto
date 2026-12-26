# scroll

Scrolling capture: the user clicks a window, its wheel is turned through KWin fake input, and the frames are stitched.
Owns the scroll steps, the end and stop detection, the overlap search and the stitching; not the KWin calls (`kwin.rs`).

- `fixtures.rs` - synthetic scrolling pages and a fake window for the tests
- `mod.rs` - the real capture: pick the window, turn its wheel, stop on a line from stdin
- `rows.rs` - row signatures in column segments, and the search for where one frame's rows sit in another
- `session.rs` - one capture over a window: to the top, step down adaptively, stop, scroll back
- `stitch.rs` - stitching frames into one image, sticky headers, footers and floating patches kept once
