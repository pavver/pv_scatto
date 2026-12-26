# pv_scatto

An open-source screenshot tool for Linux, written in Rust, inspired by FastStone Capture.

**Status:** early. It runs in the tray and captures a region, a fixed-size region, the active monitor, the active window, a clicked window or a scrolling window, with an optional delay, then opens the capture in an editor to annotate, save and copy.
It also records a region, a window or the active monitor to a small video.
The UI is egui with the [Operator Design System](https://github.com/pavver/operator-design-system).
The prototype that proved the capture paths is kept under the git tag `prototype`.

## Goals

* Region, window, monitor and full-screen capture with a quick capture toolbar.
* An editor with annotations: arrows, text, highlight, blur, numbered steps.
* Scrolling capture that does not repeat sticky headers.
* Flexible outputs: clipboard, file name templates, editor.
* Screen recording.

KDE Plasma on Wayland is supported first; other desktops will follow behind a capture backend trait.

## Tray and hotkeys

`pv_scatto` with no command (or `pv_scatto tray`) stays in the tray.
Its menu lists every function: the capture modes, fixed sizes, repeat, recording the screen, the screen tools, a delay (none, 3, 5 or 10 seconds), Settings, opening an image in the editor, the screenshot folder and Quit; planned functions are greyed out.
"Open an image in the editor..." asks for an image (PNG, JPEG, WebP, BMP, GIF or TIFF) through the desktop's file chooser (the XDG portal).
A left click on the icon captures a region.
Only one tray runs per session: launching it again prints `pv_scatto is already running in the tray` and exits.
Each capture runs as its own `pv_scatto <mode>` process; a failed one shows a notification.
A new capture request stops the running capture and starts: a forgotten overlay or pick never blocks the hotkeys.
The exception is a scrolling capture: another scrolling request asks it to finish and keep what it has, and starts nothing.
While KWin waits for a window to be picked (Shift+Print), it takes every key and click itself, hotkeys included, until you click a window, or cancel with Esc or a right click.

When its executable is replaced on disk, as a package upgrade does, the running tray restarts itself into the new version within a few seconds (after the running capture ends), so the icon and the hotkeys come back without logging out.

The icon is `assets/pv_scatto.svg` (full colour: the desktop entry and notifications) and `assets/pv_scatto-symbolic.svg` (the tray: brackets in the panel's text colour around an amber shutter).
The tray also carries `assets/pv_scatto-{16,22,32,48}.png`, so the icon shows when the icon theme has no pv_scatto icon; `scripts/render-icons.sh` renders them from the SVG.

Global hotkeys come through the XDG GlobalShortcuts portal, which KDE Plasma 6 implements.
pv_scatto asks for FastStone Capture's defaults:

| Hotkey | Capture |
| :--- | :--- |
| Print | the active monitor |
| Alt+Print | the active window |
| Shift+Print | a window you click |
| Ctrl+Print | a region |
| Ctrl+Shift+Alt+Print | a fixed 640 x 480 region |
| Ctrl+Alt+Print | a scrolling window from the top (FastStone's scrolling hotkey) |
| Shift+Alt+Print | a scrolling window from where it is |
| (none) | repeat the last capture |
| Meta+Shift+R | record a region (again: stop and save) |
| Meta+Ctrl+R | record a window you click (again: stop and save) |
| Meta+Alt+R | record the active monitor (again: stop and save) |
| (none) | pause or resume the recording |

Change them in System Settings > Keyboard > Shortcuts, under pv_scatto.
The portal knows pv_scatto only through its desktop entry `pv_scatto.desktop`: the package installs it, and `pv_scatto install` writes it for a build run from the source tree.
Spectacle holds Print (launch Spectacle) and Shift+Print (full screen) by default, and a key another app holds stays unassigned for pv_scatto: clear it under Spectacle in the same settings page, then set it for pv_scatto.
The recording keys are Spectacle's own recording keys, so the same applies to them.

`pv_scatto install` writes `~/.local/share/applications/pv_scatto.desktop` and `~/.config/autostart/pv_scatto.desktop`, both running the binary it was started from, so the tray starts with the session, and the two icons into `~/.local/share/icons/hicolor/scalable/apps/`.
To stop that, delete the autostart file.

## Capture modes

```sh
cargo build --release
./target/release/pv_scatto region          # select on the frozen monitor
./target/release/pv_scatto fixed 800 600   # position an 800 x 600 frame
./target/release/pv_scatto full            # the active monitor
./target/release/pv_scatto window          # the active window, with its title bar
./target/release/pv_scatto pick            # click a window; Esc cancels
./target/release/pv_scatto scroll-page     # click a window: scroll it to the top, capture down to the end
./target/release/pv_scatto scroll-here     # click a window: capture from where it is down to the end
./target/release/pv_scatto repeat          # the last area, or the last whole capture
```

Every mode takes `--delay SECONDS`: a notification counts down and closes before the capture.
A countdown window would take the focus on Wayland and so change the active window and monitor; a notification does not.
`repeat` takes the last region or fixed frame again as the same rectangle of the active monitor, without the overlay, or runs the last `full`, `window` or `pick` again.
The last capture is kept in `~/.local/state/pv_scatto/last`.
A translucent window comes out composited onto black.

### Scrolling window

`scroll-page` and `scroll-here` (tray: "Capture a scrolling window from the top" / "from here") ask KWin to pick a window: click the part of it that scrolls, such as a page, a chat or an editor pane.
The click is KWin's own and does not reach the app; the pointer stays there, and pv_scatto turns the mouse wheel under it through KWin fake input, so leave the mouse still until it ends.
`scroll-page` first scrolls up until the content stops moving, then captures; `scroll-here` captures from where the window is now, for a chat or feed scrolled by hand to where the capture should begin.
Both step down until the content stops moving, then scroll the window back to about where it was (left at the end when `scroll-page` cannot find where it was) and hand the tall image on like any capture (editor, or save and copy).
If even a single wheel click moves the content too far to line up the frames, the capture keeps what it has and says so in a notification.
Each step scrolls about half of the moving part of the window and waits until the window stops changing, since apps animate their scrolling.
The frames come from KWin by the window's id, without its title bar, so other windows over it do not spoil them.

Rows that stay the same at the top and bottom of the window while the content moves (a sticky header, a chat's title and input box, a footer) are kept once: the top from the first frame, the bottom from the last.
A small patch that stays put while the content under it moves, such as a "back to top" button, is kept out of the middle and appears once, in the last frame (and in the first, if it shows there), as long as that leaves each step a third of the window to scroll.
A side panel that does not scroll is repeated down the image.

Pressing a scrolling hotkey (or tray entry) again stops early and keeps what was captured; run from a terminal, Enter does the same.
Esc does not stop it: pv_scatto has no window that could take the key without stealing the focus from the scrolled app.
The image is at most `scroll_max_height` pixels high (`scroll_max_height = 30000` by default in the settings file, from 100 to 100000), so an endless feed does not run away.
While KWin waits for the click it takes every key, hotkeys included; Esc or a right click cancels.
A scrolling capture is not taken again by `repeat`.

### Region and fixed frame

`region` freezes the active monitor and shows it fullscreen at 1:1:

* drag to select; the size and position show beside the selection, and a magnifier in the screen corner farthest from the pointer shows the pixels around it, their HEX and RGB colour and the coordinates;
* drag the 8 handles to resize (a dragged corner becomes the one Shift+arrows move), drag inside to move, arrows move by 1 px, Shift+arrows resize, Tab picks the corner Shift+arrows move;
* Ctrl+Z or a right click discards the selection; a right click with no selection or Esc cancels, which saves nothing, prints nothing and exits with status 0;
* Enter or a double click inside takes the selection.

The frozen screen is never dimmed: the selection shows only by a frame one physical pixel wide just outside it, and its handles.
There is no system pointer over the frozen screen (a toast keeps its own): two guide lines, one row and one column of physical pixels across the whole monitor, are the pointer.
They cross at the pointer pixel but leave it and one pixel on each side of it bare, so the pixel the pointer is on shows its real colour in the middle of the gap the four arms point to; the frame and handles, drawn above the lines, can still cover that gap when the pointer is on them (while drawing, the frame runs just outside the pixel under the pointer).
Only over a finished selection (adjust mode, fixed frame) the system pointer comes back as a move or resize arrow where a press would take hold of the selection.
Every pixel of the guide lines and of the frame, and each zoomed cell's piece of the magnifier's crosshair, is worked out from the frozen pixel under it to reach an APCA lightness contrast (Lc) of 50, in one of two ways: `lightness` keeps the hue and makes it lighter or darker, `hue` keeps the lightness and turns the hue in 15° steps both ways to the nearest hue that is enough; where none is (greys, many mid-tones), it takes the hue that stood out most and makes that lighter or darker.
G switches between the two while selecting; the default is set by Settings > Guide lines in the tray, or `guides = lightness` / `guides = hue` in `~/.config/pv_scatto/settings.conf`.

By default the region is taken as soon as the mouse button is released after drawing it.
A click that does not move, or a drag that selects less than 4 x 4 pixels, is taken for a slipped click: nothing is selected and the overlay keeps waiting.
To adjust the region before taking it, as described above, choose Settings > Region: adjust before capture in the tray, or put `region = adjust` in `~/.config/pv_scatto/settings.conf` (`region = instant` is the default).
The settings file holds `key = value` lines (`#` starts a comment); a damaged file stops every capture before it starts, and the error names the line.
If saving fails, the drawn region stays to adjust, and Enter tries again.
The fixed frame always waits for Enter or a double click.

`fixed W H` starts with a W x H frame in the middle of the frozen monitor: a click moves its centre there, dragging moves it, arrows move it by 1 px, Shift+arrows resize it, Enter or a double click takes it, and Esc or a right click cancels.

By default every capture then opens in the editor window (see [Editor](#editor)); nothing is saved until you save it there.
With Settings > After capture: save and copy in the tray, or `after_capture = save` in the settings file (`after_capture = editor` is the default), the capture is instead saved to `~/Pictures/pv_scatto/pv_scatto_YYYY-MM-DD_HH-MM-SS.png` and copied to the clipboard as PNG, and the command prints the path.
The file's format is Settings > Save as in the tray, or `save_format = png|jpeg|webp|bmp|gif|tiff` in the settings file (PNG by default), with `jpeg_quality = 1..100` (90 by default); WebP is written lossless.
A copy can still be pasted after pv_scatto closes: a small `pv_scatto serve-clipboard` process keeps serving it until something else is copied.
Errors are printed and the command exits with status 1; a failure inside the overlay shows a toast, and the overlay stays open so you can retry or cancel.
If the file was saved but the clipboard failed, the message names the saved file, also when you cancel after it.

`cargo run --release --example e2e_region -- target/release/pv_scatto` drives the overlay through KWin fake input and checks the file and the clipboard (it needs an unlocked session and moves the pointer).

Findings so far are in [docs/prototype-findings.md](docs/prototype-findings.md); the full feature plan is in [docs/roadmap.md](docs/roadmap.md).

## Editor

After a capture the editor window opens on it by itself.
It runs as its own `pv_scatto edit -` process, which gets the capture on stdin: the capture process ends at once, a new capture never closes an open editor, and several editors can be open.
`pv_scatto edit FILE` opens a PNG, JPEG, WebP, BMP, GIF or TIFF image, or a project file (`.pvs.png`) with every object still editable.

The toolbar holds, left to right: Copy, Save, Save as, Save project, Pin to the screen; Undo, Redo; the Image, Effects and Share menus; the tools; zoom out, fit, 100 %, zoom in and the zoom.

* Image: Resize (percent, or width and height with the aspect kept), Canvas size (margins on each side in a colour), Rotate right, left or 180°, Flip horizontally or vertically.
* Effects: Border (width, colour, drop shadow), Drop shadow, Rounded corners, Torn edge, Grayscale, Negative, Brightness and contrast, Sharpen, Watermark text, Watermark image (a file laid over the bottom-right corner), Caption (a dark bar above or below with the text), Date and time stamp.
* Share: Print (the desktop's print dialog through the XDG Print portal), Save as PDF (one A4 page), Email (a new message in the mail client with the image attached, through `xdg-email`), Open with (the portal's dialog of programs), Copy the file path, Copy the text in the image (OCR with `tesseract`, in English and Ukrainian when their data is installed).

Image operations and effects work on the finished image: the objects are drawn into it, and each is one undo step.
Watermark text, the caption text and the date stamp are text objects, so they stay editable; they use the Text tool's font.
Email, Open with and Copy the file path need the image in a file: a capture or a changed image is saved first, as Save does.
The panel on the right shows the style of the current tool, of the selected object or of the text being typed; changing it restyles the selection as one undo step.
The status line shows the image size, the pointer position in image pixels, and a font that was missing and replaced.

| Tool | Key | Draws |
| :--- | :--- | :--- |
| Select | Esc | click an object to select it, drag it or its handles; double click a text to edit it |
| Text | F1 | click to type; font family (searchable list of installed fonts), size, bold, italic, colour, box behind |
| Line | F2 | colour, width, dash, opacity |
| Arrow | F3 | as Line, plus the head at each end: none, triangle, open, disc |
| Rectangle | F4 | outline, filled or both; colours, width, dash, opacity |
| Ellipse | F5 | as Rectangle |
| Highlighter | F6 | a translucent marker box |
| Step | F7 | numbered discs counting up |
| Blur | F8 | blurs the box under it |
| Pixelate | F9 | pixelates the box under it |
| Crop | F10 | drag the part to keep |

Other keys: Ctrl+Z undo, Ctrl+Shift+Z or Ctrl+Y redo, Delete or Backspace removes the selection, Ctrl+D duplicates it, arrows move it by 1 px (Shift: 10 px), Esc ends a drag, then deselects, then picks Select.
Ctrl+wheel zooms about the pointer, the wheel scrolls, a middle drag pans; Ctrl+0 fits, Ctrl+1 is 100 %, Ctrl++ and Ctrl+- zoom.
Ctrl+C copies the image with every object drawn in, Ctrl+S saves it, Ctrl+Shift+S saves it as (the desktop's file chooser; the extension picks PNG, JPEG, WebP, BMP, GIF or TIFF, and a name without one gets the save format's), Ctrl+Alt+S saves the project.
Save writes back over the image that was opened or last saved, in its own format, over the project that was opened or last saved when no image file was, else a new file in the save format in `~/Pictures/pv_scatto/`; the window stays open and a toast names the file.
Closing with unsaved changes, or a capture not yet saved or copied, asks first.

The editor core is the library module `src/editor/`: objects over a capture, edits with undo, anti-aliased rendering at the image's resolution, picture operations and effects, image file and project output; `src/output/` holds the formats, PDF, printing, mail, Open with and OCR.
Text alignment, outline and shadow, bring to front and send back exist in the core but have no control in the window yet.

## Screen tools

The tray's Screen tools submenu runs them, and so do these commands; System Settings > Keyboard > Shortcuts lists the first three under pv_scatto with no key, as FastStone Capture gives them none.

```sh
./target/release/pv_scatto pick-color   # click a pixel: its colour goes on the clipboard as text
./target/release/pv_scatto ruler        # drag to measure
./target/release/pv_scatto magnify      # look at the screen zoomed in
./target/release/pv_scatto pin shot.png # keep an image in a small window; `-` reads a PNG from stdin
./target/release/pv_scatto history      # recent captures in ~/Pictures/pv_scatto
```

`pick-color`, `ruler` and `magnify` freeze the active monitor like `region`; the picker and the ruler show the guide lines (G switches their tint) and the magnifier panel; Esc or a right click closes any of them.
A new capture or tool replaces one that runs.

* Colour picker: H, R, L or Tab choose `#0AABFF`, `rgb(10, 171, 255)` or `hsl(201, 100%, 52%)` before the click (or Enter); a notification shows the colour in all three, and the command prints the copied text.
* Ruler: the label gives the width and height spanned in pixels, both ends counted as in the region's size label, then the line's length between the two pixels' centres and its angle counterclockwise from the right; Shift keeps the line level or upright; a new drag measures again.
* Magnifier: a lens follows the pointer over the frozen screen at 2, 3, 4, 6, 8, 12 or 16 times; the wheel or + and - change it.
  It is frozen, not live: on Wayland an app learns where the pointer is only over its own windows, and its own window would be in every capture it took.
* Pin: a borderless window with the image; drag it to move it, the wheel zooms, 1 to 9 make it 10 to 90 % opaque and 0 opaque again, Esc or a double click closes it, and a right click offers Copy, Save (a new file in `~/Pictures/pv_scatto/`), Edit and Close.
  KDE Plasma on Wayland does not keep it above other windows: an app cannot ask that there, only a KWin window rule the user sets can (the window's title is `pv_scatto pin`).
* History: the newest 100 image files of `~/Pictures/pv_scatto/` with thumbnails, newest first; each opens in the editor, goes on the clipboard, or moves to the trash (where the file manager can restore it).

## Screen recording

```sh
./target/release/pv_scatto record-region   # select on the frozen monitor, then record that rectangle
./target/release/pv_scatto record-window   # click a window (Esc cancels), then record it with its title bar
./target/release/pv_scatto record-screen   # record the active monitor
```

Each takes `--delay SECONDS`, counted down after choosing what to record; the tray's Delay applies too.
A recording runs until a line on its stdin stops it: Enter in a terminal, or from the tray the same hotkey again, any other recording hotkey, or the tray's Recording > Stop and save the recording.
A stop asked before the first frame (during the delay or while choosing) records nothing.
A line `pause` (the pause hotkey, or Recording > Pause or resume the recording) pauses it and resumes it; the paused time is left out of the video.
While a recording runs the tray icon turns into a red record mark, and captures and screen tools still work beside it.
The video is saved as `~/Videos/pv_scatto/pv_scatto_YYYY-MM-DD_HH-MM-SS.mp4`; the command prints the path and a notification names it.
If the recorded window closes, the recording ends and keeps what it has.

Videos are small: frames come from KWin at the chosen rate (`record_fps = 30` by default in the settings file, from 1 to 60; Settings in the tray offers 10, 15, 24, 30 and 60), a frame identical to the one before is not encoded again, and the codec is AV1 (SVT-AV1, preset 8, CRF 35) in MP4.
A 30-second 1080p screencast of scrolling code took 343 kB in the measurements; a still screen about 1.7 kB for 30 s.
`record_codec = h264` (Settings: H.264) gives larger files that play in every player.
KWin hands over about 36 frames a second of a 1080p monitor; at a higher rate frames are repeated, which costs nothing in the file.
The frames come from KWin's screenshot interface, so recording needs no permission dialog, and nothing is recorded while paused.

The pointer is in the video. With `record_highlight = on` (the default; Settings: highlight the pointer and clicks) a translucent yellow halo follows it, and KWin's Mouse Click Animation effect is turned on for the recording to draw rings at clicks (on the screen too; it is turned off again afterwards unless it was on before).
A small KWin script, loaded for the recording and removed after, tells pv_scatto where the pointer is.

Key presses are not shown yet: on Wayland only KWin sees every key, and it lets only the screen reader watch them; see [docs/recorder-findings.md](docs/recorder-findings.md) for what that would take.
There is no sound.

Recording needs `ffmpeg` with the SVT-AV1 and x264 encoders (Arch's `ffmpeg` package has both).

## Install on Arch Linux

`packaging/arch/PKGBUILD` builds the package `pv_scatto-git` from the latest commit on GitHub.
To build and install the last commit of a local checkout instead:

```sh
scripts/repackage.sh
```

It runs `makepkg` in `target/pkgbuild/` and installs the result with `sudo pacman -U`.
Uncommitted changes are not packaged.

The package installs the binary, the desktop entry, the icons under `/usr/share/icons/hicolor/scalable/apps/` and `/etc/xdg/autostart/pv_scatto.desktop`.
After the first install pv_scatto starts in the tray at the next login, or now from the application menu; it asks for its hotkeys when it starts.
After an upgrade the running tray restarts itself into the new version.

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE) at your option.
