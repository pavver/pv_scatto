# Roadmap

The feature list of FastStone Capture 11.3 (from its official feature page), mapped to pv_scatto, plus pv_scatto's own additions (marked **new**).
Windows-only integrations are adapted to Linux or left out, with the reason given.

Status: ✅ done (prototype), 🔬 partly proven, ⬜ planned, ➖ left out.
Phase: the milestone where the feature is planned, see [Milestones](#milestones).

## 1. Capture modes

| Feature | Phase | Status |
| :--- | :--- | :--- |
| Full screen: all screens or the active monitor | M1 | 🔬 (`pv_scatto full`: the active monitor, run live; all screens ⬜) |
| Active window, with or without decoration and shadow | M1 | 🔬 (`pv_scatto window`: with title bar, no shadow, run live; the choice ⬜) |
| Pick a window or monitor with a click | M1 | 🔬 (`pv_scatto pick`: a window, Esc cancels; monitor ⬜) |
| Rectangular region | M1 | 🔬 (`pv_scatto region`: frozen screen, 8 handles, keyboard, magnifier; behaviour tests and the live end-to-end run pass on one 1920x1080 monitor at scale 1) |
| Region taken on mouse release, or adjusted before capture (user request, 2026-12-25) | M1 | 🔬 (`region = instant` by default, `adjust` keeps handles and Enter; Settings in the tray; behaviour tests) |
| Freehand region | M1 | ⬜ |
| Fixed-size region, customizable standard sizes, Shift+arrows to resize | M1 | 🔬 (`pv_scatto fixed W H`, five sizes in the tray; custom sizes ⬜) |
| Objects and menus (controls, multi-level menus) | Later | ⬜ (KWin exposes windows, not controls; menus are popups and can be captured as windows) |
| Several windows or objects in one capture (Ctrl) | M4 | ⬜ |
| Full-screen guide lines through the pointer, contrasting with every pixel under them (user request, 2026-12-25) | M1 | 🔬 (APCA Lc 60, by lightness or by hue, G switches; behaviour tests) |
| Region overlay without dimming, the selection frame contrasting with every pixel under it, and the guide lines as the only pointer, leaving the pointer pixel and one pixel each side free of the lines (user request, 2026-12-25) | M1 | 🔬 (same APCA colours as the guide lines; move and resize arrows only over a finished selection; behaviour tests, not run live yet) |
| Visual feedback when a capture is taken (a short flash or shrink-to-corner animation of the captured area; optional shutter sound), like FastStone (user request, 2026-12-25) | M1 | ⬜ |
| Repeat last capture | M1 | 🔬 (`pv_scatto repeat`: the same area, or the same whole capture) |
| Delay before capture with a countdown | M1 | 🔬 (`--delay SECONDS`, a notification counts down) |
| Auto capture at intervals | M5 | ⬜ |
| Re-select or undo while selecting (Ctrl+Z), Tab to switch the dragged corner | M1 | 🔬 (Ctrl+Z and right click discard; Tab picks the corner Shift+arrows move) |
| Very small captures (5x5 and less) | M1 | 🔬 (down to 1x1) |
| Include or hide the mouse pointer | M1 | ✅ |
| Flatten translucent windows onto a solid colour (**new**) | M1 | ⬜ (region captures are opaque already: they crop the composited monitor) |
| Capture text (OCR), e.g. with Tesseract | M5 | 🔬 (editor Share menu: the whole image through `tesseract` to the clipboard; a selected area ⬜) |
| Import from clipboard | M3 | ⬜ |
| Acquire from scanner (SANE) | Later | ⬜ |

## 2. Scrolling capture

| Feature | Phase | Status |
| :--- | :--- | :--- |
| Wheel injection through KWin fake input, no prompt | M2 | ✅ |
| Scroll direction calibration (the portal's sign differs) | M2 | ⬜ |
| Mode "Page": scroll to the top first, then capture down to the end | M2 | 🔬 (`scroll-page`, Ctrl+Alt+Print; window picked by a KWin click) |
| Mode "From here": capture from the current position down to the end (chats, feeds) (**new**) | M2 | 🔬 (`scroll-here`, Shift+Alt+Print) |
| Sticky headers, footers and input boxes kept only once (**new**, FastStone repeats them) | M2 | 🔬 (rows equal at either end of the first moving pair; tested on synthetic frames) |
| Masking floating elements such as "back to top" buttons (**new**) | M2 | 🔬 (column segments that stay put while content moves wait for a later frame) |
| Adaptive scroll step that keeps an overlap | M2 | 🔬 (learns rows per click, aims at 45% of the band, halves a step that loses the overlap) |
| Scroll refresh time setting | M2 | ⬜ |
| Custom scroll mode: scroll by hand while pv_scatto captures | M2 | ⬜ |
| Scroll the window back to where the user was (**new**) | M2 | 🔬 (by the measured rows per click: approximate where scrolling accelerates) |
| Stop early with the hotkey again, keeping what is captured | M2 | 🔬 (Esc is not caught: no window to take it without stealing focus) |
| Maximum height limit | M2 | 🔬 (`scroll_max_height` in the settings file, default 30000) |

## 3. Capture toolbar and tray

| Feature | Phase | Status |
| :--- | :--- | :--- |
| Tray icon with capture menu | M1 | 🔬 (StatusNotifierItem with its own icon, single instance, every function listed, planned ones greyed out; a new capture replaces a running one) |
| Global hotkeys for every capture mode and tool | M1 | 🔬 (XDG GlobalShortcuts portal, FastStone defaults; not run live yet) |
| Floating capture toolbar | M1 | ⬜ |
| Toolbar: choose visible buttons, bigger buttons, lock position, auto-hide at the top edge, hotkey to show it | M4 | ⬜ |
| Output selector on the toolbar (editor, clipboard, file, …) | M1 | ⬜ |
| Open file in the editor, drag and drop images onto the toolbar | M3 | 🔬 (tray: "Open an image in the editor..." through the portal file chooser, `pv_scatto edit FILE`; drag and drop ⬜) |
| Reset toolbar position to the primary screen | M1 | ⬜ |
| Start with the session, start minimized to tray | M1 | 🔬 (the package ships `/etc/xdg/autostart`, `pv_scatto install` writes the user entry; the app has no window to minimize) |
| Restart the tray by itself after a package upgrade (**new**) | M1 | 🔬 (re-execs a replaced executable; run live on a private bus) |

## 4. Editor and annotation

| Feature | Phase | Status |
| :--- | :--- | :--- |
| Tabs for several captures; workspaces to group tabs | M3 | ⬜ |
| Text: shadow, outline, tails, curved text, oval text box, font preview, large sizes | M3 | 🔬 (core: any system font with bold, italic, size, alignment, background, outline, shadow; missing font falls back and is reported; tails, curved and oval text ⬜; window: family, size, bold, italic, colour, box behind) |
| Lines: straight, curved, pencil, polyline, L-line, dash styles, fancy styles | M3 | 🔬 (core and window: straight lines, four dash styles; the rest ⬜) |
| Arrows, including 3D arrows | M3 | 🔬 (core and window: triangle, open and disc heads at either end or both; 3D ⬜) |
| Highlighter (rectangle, rounded, oval) and line highlighter | M3 | 🔬 (core: rectangle, multiplied like ink; rounded, oval, line ⬜) |
| Rectangle, ellipse, filled polygon, outline effect | M3 | 🔬 (core: rectangle and ellipse with stroke, fill or both; polygon, outline effect ⬜) |
| Callouts and brackets | M3 | ⬜ |
| Number and letter stamps, steps 0–999 | M3 | 🔬 (core: numbered discs, the next number one above the highest; letters ⬜) |
| Emoji | M3 | ⬜ |
| Insert mouse pointer or icon (left/right click marks) | M3 | ⬜ |
| Blur and pixelate | M3 | 🔬 (core: rectangular regions, blur radius and block size) |
| Magnifier object (zoomed inset) | M3 | ⬜ |
| Spotlight (dim everything but a region) | M3 | ⬜ |
| Caption (bar with text above or below the image) | M3 | 🔬 (Effects menu: a dark bar and an editable text object) |
| Watermark image | M5 | 🔬 (Effects menu: an image file blended into the bottom-right corner; watermark text too) |
| Date and time stamp | M3 | 🔬 (Effects menu: an editable text in the bottom-right corner) |
| Eraser, clone tool, fill with colour (tolerance, transparent fill) | M3 | ⬜ |
| Select canvas: crop, copy, cut, paste, delete, fill | M3 | 🔬 (core: crop, objects keep their place on the picture; the rest ⬜) |
| Multi-select, align, bring to front or send to back, flip, rotate objects | M3 | 🔬 (core: front, back, one step up or down; multi-select, align, flip, rotate ⬜) |
| Copy, cut, paste and drag annotation objects (Ctrl to copy) | M3 | 🔬 (core: move, reshape by handles, duplicate, hit tests; clipboard of objects ⬜) |
| Undo and redo | M3 | 🔬 (core: every edit) |
| Zoom 1%–5000%, Ctrl+wheel, fit to width, zoom to selection | M3 | 🔬 (window: 5%–3200%, Ctrl+wheel about the pointer, fit, 100 %, middle-drag pan; zoom to selection ⬜) |
| Keyboard shortcuts for every tool, Tab to cycle tools | M3 | 🔬 (window: F1–F10 and Esc, undo, redo, delete, duplicate, nudge, save, copy; Tab ⬜) |
| Statistics: size, pixel count, unique colours of a selection | M3 | ⬜ |
| Make background transparent (tolerance, anti-aliasing) | M5 | ⬜ |
| Re-editable project format that keeps annotation objects (like FSC) | M3 | 🔬 (core: a PNG of the result with the capture and the objects in private chunks) |
| Ask to save changes on close; recent files | M3 | 🔬 (window: asks when changes or a fresh capture would be lost; recent files ⬜) |

## 5. Image editing

| Feature | Phase | Status |
| :--- | :--- | :--- |
| Resize by pixels or percent, quick 25/50/75/200% | M3 | 🔬 (Image menu: percent or pixels, keep aspect; quick buttons ⬜) |
| Crop, canvas size, expand canvas | M3 | 🔬 (crop tool; Image menu: canvas size with margins in a colour) |
| Remove or insert a horizontal or vertical strip | M5 | ⬜ |
| Rotate by 90° steps and by any angle, flip | M3 | 🔬 (Image menu: 90° steps and flips; any angle ⬜) |
| Adjust colours and lighting, sharpen, blur, sepia, negative, grayscale | M5 | 🔬 (Effects menu: brightness and contrast, sharpen, negative, grayscale on the whole image; on a selected area, sepia ⬜) |
| Edge effects: drop shadow, frame, torn edge, fade edge, reflection | M5 | 🔬 (Effects menu: drop shadow, border with shadow, torn bottom edge, rounded corners; fade edge, reflection ⬜) |
| Artistic effects: oil painting, sketch | Later | ⬜ |
| Reduce to 256 colours | Later | ⬜ |
| Join images side by side, combine several images into one | M5 | ⬜ |

## 6. Outputs

| Feature | Phase | Status |
| :--- | :--- | :--- |
| Clipboard | M1 | ✅ |
| File, with auto save to a folder and folder history | M1 | 🔬 (`~/Pictures/pv_scatto/pv_scatto_YYYY-MM-DD_HH-MM-SS.png`); folder history ⬜ |
| File name templates: date, time, counter reset per day, random characters, user and host name | M1 | ⬜ |
| Formats: PNG, JPEG (quality, subsampling), WebP, BMP, GIF, TIFF, PDF | M1 (PNG, JPEG, WebP), M5 (rest) | 🔬 (save and open all, `save_format`, `jpeg_quality`; WebP lossless only; PDF one A4 page; subsampling ⬜) |
| Open in the editor, or skip the editor and go straight to drawing | M1 | 🔬 (`after_capture = editor` (default) or `save`; tray Settings) |
| Pin to screen (always-on-top floating capture) | M4 | 🔬 (`pv_scatto pin FILE`, editor toolbar, tray: move, zoom, opacity, Copy/Save/Edit menu; Plasma on Wayland keeps it on top only with a KWin window rule) |
| Open with an external program ("Edit with" list) | M3 | 🔬 (Share menu: the portal's Open with dialog; a kept list ⬜) |
| Print: preview, header and footer, copies, split long images over pages, batch | M5 | 🔬 (Share menu: the desktop's dialog through the XDG Print portal, one A4 page; header, footer, splitting, batch ⬜) |
| Several captures into one PDF; page size, margins, quality | M5 | ⬜ |
| Upload: FTP/SFTP or a custom upload command, keep a local copy | M5 | ⬜ |
| Email: attach to a new message through the mail client (`xdg-email`) | M5 | 🔬 (Share menu; also Copy the file path) |
| Word, Excel, PowerPoint, OneNote | ➖ | Windows Office integrations; LibreOffice users can paste from the clipboard |
| Capture history with search (**new**) | M4 | 🔬 (`pv_scatto history`: newest 100 images with thumbnails, open, copy, move to the trash; search ⬜) |

## 7. Screen tools

| Feature | Phase | Status |
| :--- | :--- | :--- |
| Magnifier in the selection overlay | M1 | 🔬 (15x15 pixels at 16 points each, in the screen corner farthest from the pointer, with HEX, RGB and pointer coordinates) |
| Screen magnifier as a standalone tool: zoom levels, smooth, negative, arrow-key panning | M4 | 🔬 (`pv_scatto magnify`: a lens over the frozen screen, 2x to 16x; live, smooth, negative, panning ⬜) |
| Screen colour picker: zoom, RGB, HEX and decimal formats, custom prefix and suffix, copy to clipboard | M4 | 🔬 (`pv_scatto pick-color`: HEX, RGB, HSL text to the clipboard and a notification; decimal, prefix, suffix ⬜) |
| Eye dropper in every colour dialog | M3 | ⬜ |
| Screen ruler: horizontal and vertical, pixels or calibrated units, protractor | M4 | 🔬 (`pv_scatto ruler`: drag in any direction, width, height, length, angle; Shift levels; calibrated units ⬜) |
| Screen crosshair with magnifier | M4 | ⬜ |
| Screen focus: dim everything except a region | M4 | ⬜ |
| Multi-monitor and HiDPI | M1 | 🔬 (one 1x monitor tested) |

## 8. Screen recorder

Requirements from the user (2026-12-25): the smallest possible files, visible key presses, cursor and cursor highlight, a window or a rectangle as the source, a chosen frame rate.
There is no video editor.

| Feature | Phase | Status |
| :--- | :--- | :--- |
| Record a window or a rectangle (full screen as a rectangle) | M6 | 🔬 (`record-region`, `record-window`, `record-screen`: KWin ScreenShot2 frames, no dialog; run live only on a locked screen; findings in `recorder-findings.md`) |
| Frame rate chosen by the user | M6 | 🔬 (`record_fps`, 1 to 60; about 36 new frames a second of a 1080p monitor) |
| Smallest files: an efficient codec tuned for screen content (AV1 or HEVC, chosen after measuring), frames that did not change are not encoded again | M6 | 🔬 (SVT-AV1 CRF 35 in MP4, exact repeats dropped; H.264 as a choice) |
| Key presses shown on the video | M6 | ⬜ (needs KWin's screen-reader key monitor or the `input` group: the user decides, see `recorder-findings.md`) |
| Cursor drawn, with an optional highlight around it and marks for mouse clicks | M6 | 🔬 (KWin draws the pointer; a halo from a KWin script's pointer reports; KWin's click rings effect while recording) |
| Audio: microphone, system sound, both | M6 | ⬜ |
| Pause and resume | M6 | 🔬 (pause hotkey and tray entry) |
| Control bar that is never recorded | M6 | ⬜ |
| Recover a recording after a crash | M6 | ⬜ |
| Webcam overlay, scheduled recordings | Later | ⬜ |

## 9. Settings and platform

| Feature | Phase | Status |
| :--- | :--- | :--- |
| Settings window with reset and apply | M1 | ⬜ (`~/.config/pv_scatto/settings.conf` and a Settings submenu in the tray for now) |
| UI languages: English and Ukrainian first | M1 | ⬜ |
| Dark and light theme (Operator UI) | M1 | ⬜ |
| KDE Plasma on Wayland | M1 | 🔬 |
| GNOME, Sway, Hyprland, X11 backends | Later | ⬜ |
| Flatpak (portals only) | Later | ⬜ |
| Touch input | Later | ⬜ |

## Milestones

* **M1 — Everyday capture:** tray, hotkeys, capture toolbar, selection overlay with magnifier and colour readout, all capture modes, clipboard and file outputs with name templates, settings.
* **M2 — Scrolling capture:** both modes, stitching without repeated sticky parts.
* **M3 — Editor:** tabs, all annotation tools, basic image editing, re-editable project format. The user wants a powerful editor, so it gets the most care after capture.
* **M4 — Screen tools:** magnifier, colour picker, ruler, crosshair, screen focus, pin to screen, history.
* **M5 — More outputs and effects:** print, PDF, upload, email, OCR, effects, more formats.
* **M6 — Screen recorder.**
* **Later:** other desktops, Flatpak, scanner, scheduled recordings, artistic effects.
