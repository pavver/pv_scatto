# Roadmap

The feature list of FastStone Capture 11.3 (from its official feature page), mapped to pv_scatto, plus pv_scatto's own additions (marked **new**).
Windows-only integrations are adapted to Linux or left out, with the reason given.

Status: ✅ done (prototype), 🔬 partly proven, ⬜ planned, ➖ left out.
Phase: the milestone where the feature is planned, see [Milestones](#milestones).

## 1. Capture modes

| Feature | Phase | Status |
| :--- | :--- | :--- |
| Full screen: all screens or the active monitor | M1 | ✅ |
| Active window, with or without decoration and shadow | M1 | ✅ |
| Pick a window or monitor with a click | M1 | ✅ |
| Rectangular region | M1 | 🔬 (area by coordinates works; the overlay is missing) |
| Freehand region | M1 | ⬜ |
| Fixed-size region, customizable standard sizes, Shift+arrows to resize | M1 | ⬜ |
| Objects and menus (controls, multi-level menus) | Later | ⬜ (KWin exposes windows, not controls; menus are popups and can be captured as windows) |
| Several windows or objects in one capture (Ctrl) | M4 | ⬜ |
| Repeat last capture | M1 | ⬜ |
| Delay before capture with a countdown | M1 | ⬜ |
| Auto capture at intervals | M5 | ⬜ |
| Re-select or undo while selecting (Ctrl+Z), Tab to switch the dragged corner | M1 | ⬜ |
| Very small captures (5x5 and less) | M1 | ⬜ |
| Include or hide the mouse pointer | M1 | ✅ |
| Flatten translucent windows onto a solid colour (**new**) | M1 | ⬜ |
| Capture text (OCR), e.g. with Tesseract | M5 | ⬜ |
| Import from clipboard | M3 | ⬜ |
| Acquire from scanner (SANE) | Later | ⬜ |

## 2. Scrolling capture

| Feature | Phase | Status |
| :--- | :--- | :--- |
| Wheel injection through KWin fake input, no prompt | M2 | ✅ |
| Scroll direction calibration (the portal's sign differs) | M2 | ⬜ |
| Mode "Page": scroll to the top first, then capture down to the end | M2 | ⬜ |
| Mode "From here": capture from the current position down to the end (chats, feeds) (**new**) | M2 | ⬜ |
| Sticky headers, footers and input boxes kept only once (**new**, FastStone repeats them) | M2 | 🔬 (fixed rows are visible in the frame diff) |
| Masking floating elements such as "back to top" buttons (**new**) | M2 | ⬜ |
| Adaptive scroll step that keeps an overlap | M2 | ⬜ |
| Scroll refresh time setting | M2 | ⬜ |
| Custom scroll mode: scroll by hand while pv_scatto captures | M2 | ⬜ |
| Scroll the window back to where the user was (**new**) | M2 | ⬜ |
| Maximum height limit | M2 | ⬜ |

## 3. Capture toolbar and tray

| Feature | Phase | Status |
| :--- | :--- | :--- |
| Tray icon with capture menu | M1 | ⬜ |
| Global hotkeys for every capture mode and tool | M1 | ⬜ |
| Floating capture toolbar | M1 | ⬜ |
| Toolbar: choose visible buttons, bigger buttons, lock position, auto-hide at the top edge, hotkey to show it | M4 | ⬜ |
| Output selector on the toolbar (editor, clipboard, file, …) | M1 | ⬜ |
| Open file in the editor, drag and drop images onto the toolbar | M3 | ⬜ |
| Reset toolbar position to the primary screen | M1 | ⬜ |
| Start with the session, start minimized to tray | M1 | ⬜ |

## 4. Editor and annotation

| Feature | Phase | Status |
| :--- | :--- | :--- |
| Tabs for several captures; workspaces to group tabs | M3 | ⬜ |
| Text: shadow, outline, tails, curved text, oval text box, font preview, large sizes | M3 | ⬜ |
| Lines: straight, curved, pencil, polyline, L-line, dash styles, fancy styles | M3 | ⬜ |
| Arrows, including 3D arrows | M3 | ⬜ |
| Highlighter (rectangle, rounded, oval) and line highlighter | M3 | ⬜ |
| Rectangle, ellipse, filled polygon, outline effect | M3 | ⬜ |
| Callouts and brackets | M3 | ⬜ |
| Number and letter stamps, steps 0–999 | M3 | ⬜ |
| Emoji | M3 | ⬜ |
| Insert mouse pointer or icon (left/right click marks) | M3 | ⬜ |
| Blur and pixelate | M3 | ⬜ |
| Magnifier object (zoomed inset) | M3 | ⬜ |
| Spotlight (dim everything but a region) | M3 | ⬜ |
| Caption (bar with text above or below the image) | M3 | ⬜ |
| Watermark image | M5 | ⬜ |
| Date and time stamp | M3 | ⬜ |
| Eraser, clone tool, fill with colour (tolerance, transparent fill) | M3 | ⬜ |
| Select canvas: crop, copy, cut, paste, delete, fill | M3 | ⬜ |
| Multi-select, align, bring to front or send to back, flip, rotate objects | M3 | ⬜ |
| Copy, cut, paste and drag annotation objects (Ctrl to copy) | M3 | ⬜ |
| Undo and redo | M3 | ⬜ |
| Zoom 1%–5000%, Ctrl+wheel, fit to width, zoom to selection | M3 | ⬜ |
| Keyboard shortcuts for every tool, Tab to cycle tools | M3 | ⬜ |
| Statistics: size, pixel count, unique colours of a selection | M3 | ⬜ |
| Make background transparent (tolerance, anti-aliasing) | M5 | ⬜ |
| Re-editable project format that keeps annotation objects (like FSC) | M3 | ⬜ |
| Ask to save changes on close; recent files | M3 | ⬜ |

## 5. Image editing

| Feature | Phase | Status |
| :--- | :--- | :--- |
| Resize by pixels or percent, quick 25/50/75/200% | M3 | ⬜ |
| Crop, canvas size, expand canvas | M3 | ⬜ |
| Remove or insert a horizontal or vertical strip | M5 | ⬜ |
| Rotate by 90° steps and by any angle, flip | M3 | ⬜ |
| Adjust colours and lighting, sharpen, blur, sepia, negative, grayscale | M5 | ⬜ |
| Edge effects: drop shadow, frame, torn edge, fade edge, reflection | M5 | ⬜ |
| Artistic effects: oil painting, sketch | Later | ⬜ |
| Reduce to 256 colours | Later | ⬜ |
| Join images side by side, combine several images into one | M5 | ⬜ |

## 6. Outputs

| Feature | Phase | Status |
| :--- | :--- | :--- |
| Clipboard | M1 | ✅ |
| File, with auto save to a folder and folder history | M1 | ✅ (fixed path); auto save ⬜ |
| File name templates: date, time, counter reset per day, random characters, user and host name | M1 | ⬜ |
| Formats: PNG, JPEG (quality, subsampling), WebP, BMP, GIF, TIFF, PDF | M1 (PNG, JPEG, WebP), M5 (rest) | ⬜ |
| Open in the editor, or skip the editor and go straight to drawing | M1 | ⬜ |
| Pin to screen (always-on-top floating capture) | M4 | ⬜ |
| Open with an external program ("Edit with" list) | M3 | ⬜ |
| Print: preview, header and footer, copies, split long images over pages, batch | M5 | ⬜ |
| Several captures into one PDF; page size, margins, quality | M5 | ⬜ |
| Upload: FTP/SFTP or a custom upload command, keep a local copy | M5 | ⬜ |
| Email: attach to a new message through the mail client (`xdg-email`) | M5 | ⬜ |
| Word, Excel, PowerPoint, OneNote | ➖ | Windows Office integrations; LibreOffice users can paste from the clipboard |
| Capture history with search (**new**) | M4 | ⬜ |

## 7. Screen tools

| Feature | Phase | Status |
| :--- | :--- | :--- |
| Magnifier in the selection overlay | M1 | ⬜ |
| Screen magnifier as a standalone tool: zoom levels, smooth, negative, arrow-key panning | M4 | ⬜ |
| Screen colour picker: zoom, RGB, HEX and decimal formats, custom prefix and suffix, copy to clipboard | M4 | ⬜ (the overlay picker is in M1) |
| Eye dropper in every colour dialog | M3 | ⬜ |
| Screen ruler: horizontal and vertical, pixels or calibrated units, protractor | M4 | ⬜ |
| Screen crosshair with magnifier | M4 | ⬜ |
| Screen focus: dim everything except a region | M4 | ⬜ |
| Multi-monitor and HiDPI | M1 | 🔬 (one 1x monitor tested) |

## 8. Screen recorder

| Feature | Phase | Status |
| :--- | :--- | :--- |
| Record full screen, window or region through PipeWire (ScreenCast portal) | M6 | ⬜ |
| MP4 (H.264), WebM; audio-only MP3 | M6 | ⬜ |
| Audio: microphone, system sound, both; quality options; auto gain | M6 | ⬜ |
| Webcam overlay | M6 | ⬜ |
| Mouse clicks highlighted, click sound | M6 | ⬜ |
| Pause and resume | M6 | ⬜ |
| Follow the mouse pointer, move the region while recording, fixed-size region | M6 | ⬜ |
| Zoom in and out while recording | M6 | ⬜ |
| Control bar that is never recorded, customizable | M6 | ⬜ |
| Scheduled recordings with start and end time | Later | ⬜ |
| Repeat last recording; recover after a crash | M6 | ⬜ |

## 9. Video editor

| Feature | Phase | Status |
| :--- | :--- | :--- |
| Trim and cut sections, step frame by frame | M7 | ⬜ |
| Annotations on video (text, arrows, shapes), re-editable | M7 | ⬜ |
| Zoom effects, title clip | M7 | ⬜ |
| Save a frame to file or clipboard | M7 | ⬜ |
| Export to animated GIF; convert and resize MP4; extract audio | M7 | ⬜ |

## 10. Settings and platform

| Feature | Phase | Status |
| :--- | :--- | :--- |
| Settings window with reset and apply | M1 | ⬜ |
| UI languages: English and Ukrainian first | M1 | ⬜ |
| Dark and light theme (Operator UI) | M1 | ⬜ |
| KDE Plasma on Wayland | M1 | 🔬 |
| GNOME, Sway, Hyprland, X11 backends | Later | ⬜ |
| Flatpak (portals only) | Later | ⬜ |
| Touch input | Later | ⬜ |

## Milestones

* **M1 — Everyday capture:** tray, hotkeys, capture toolbar, selection overlay with magnifier and colour readout, all capture modes, clipboard and file outputs with name templates, settings.
* **M2 — Scrolling capture:** both modes, stitching without repeated sticky parts.
* **M3 — Editor:** tabs, all annotation tools, basic image editing, re-editable project format.
* **M4 — Screen tools:** magnifier, colour picker, ruler, crosshair, screen focus, pin to screen, history.
* **M5 — More outputs and effects:** print, PDF, upload, email, OCR, effects, more formats.
* **M6 — Screen recorder.**
* **M7 — Video editor.**
* **Later:** other desktops, Flatpak, scanner, scheduled recordings, artistic effects.
