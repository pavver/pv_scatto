# pv_scatto prototype findings

Test system: Arch Linux, KDE Plasma 6.8.4, KWin 6.8.4 (Wayland), one monitor
`HDMI-A-1` 1920x1080 @ 60 Hz, scale 1 (`kscreen-doctor -o`). Date: 2026-12-25.

All numbers below come from real runs of this prototype on that machine.
The prototype CLI (`screen`, `monitor`, `area`, `portal`, `scroll-test`, …) is kept under the git tag `prototype`;
the application on `main` has replaced it with `pv_scatto region`.

## 1. KWin `org.kde.KWin.ScreenShot2` (primary backend)

Service `org.kde.KWin`, path `/org/kde/KWin/ScreenShot2`, property `Version = 5`.

| Method | Signature | CLI |
|---|---|---|
| `CaptureWorkspace` | `a{sv} h -> a{sv}` | `pv_scatto screen` |
| `CaptureActiveScreen` | `a{sv} h -> a{sv}` | `pv_scatto monitor` |
| `CaptureScreen` | `s a{sv} h -> a{sv}` (connector name) | `pv_scatto monitor HDMI-A-1` |
| `CaptureActiveWindow` | `a{sv} h -> a{sv}` | `pv_scatto active` |
| `CaptureInteractive` | `u a{sv} h -> a{sv}` (kind 0 = window, 1 = screen) | `pv_scatto window`, `pv_scatto pick-monitor` |
| `CaptureArea` | `i i u u a{sv} h -> a{sv}` (logical coordinates) | `pv_scatto area X Y W H` |
| `CaptureWindow` | `s a{sv} h -> a{sv}` (window UUID handle) | not exposed yet |

### Options (`a{sv}`)

Taken from the KWin 6.8.4 source (`src/plugins/screenshot/screenshotdbusinterface2.cpp`):

| Key | KWin default | CLI |
|---|---|---|
| `include-cursor` | false | `--cursor` / `--no-cursor` |
| `include-decoration` | false | on by default, `--no-decoration` turns it off |
| `include-shadow` | **true** | off by default, `--shadow` turns it on |
| `native-resolution` | false | `--native-resolution` |
| `hide-caller-windows` | true | always true (hides windows of the calling PID) |

### Transfer protocol

1. The client makes a pipe and passes the write end as `h`.
2. KWin replies with metadata, then writes the raw `QImage` bytes from a worker
   thread and closes its fd. The client has to close its own copy of the write
   end after the call, or it never gets EOF. The prototype reads the pipe in a
   blocking task started before the call.
3. Reply keys: `type = "raw"`, `width`, `height`, `stride` (u32), `format` (u32,
   `QImage::Format`), `scale` (f64), plus `screen` (connector name) for screen
   captures or `windowId` (UUID string) for window captures.

### Pixel formats observed

| Capture | `format` | Meaning | Notes |
|---|---|---|---|
| screen, monitor, area | 16 | `Format_RGBX8888` | bytes R G B X, stride = width*4 |
| active / picked window | 18 | `Format_RGBA8888_Premultiplied` | needs un-premultiplying |

`src/pixel.rs` also decodes formats 4, 5, 6, 13, 17, 25, 26, 27 and 29, has unit
tests, honours the stride and un-premultiplies. Colours in the saved PNGs were
checked by eye and are correct.

**Translucent windows:** windows with a translucent background (Konsole and Kate
with the user's theme) come back with alpha down to 178/255. The real app needs an
option to flatten them onto a colour or onto what is behind them (an area
capture of the window rectangle), or users will get see-through window shots.

### Authorization: none needed on KWin 6.8.4

`pv_scatto screen` worked from the dev binary on the first try, with **no**
`.desktop` file installed. The KWin 6.8.4 source confirms it:

* The ScreenShot2 D-Bus handlers do no permission check. They only use the
  caller's PID for `hide-caller-windows`.
* Restricted Wayland globals (`org_kde_kwin_fake_input`,
  `org_kde_plasma_window_management`, `zkde_screencast_unstable_v1`,
  `ext_data_control_manager_v1`, …) are hidden **only from sandboxed clients**
  (`src/wayland_server.cpp`, `KWinDisplay::allowInterface`). A client counts as
  sandboxed if its systemd user unit is `app-flatpak-*` or `snap.*`, or if it
  connects through `wp_security_context_v1`.
* `X-KDE-DBUS-Restricted-Interfaces` and `X-KDE-Wayland-Interfaces` are not read
  anywhere in KWin 6.8.4. Earlier Plasma releases matched them against
  `/proc/<pid>/exe` and the `.desktop` `Exec=` path. Spectacle still ships them.

So a native package needs nothing special. A Flatpak or Snap build **cannot** use
ScreenShot2 or fake-input and would have to fall back to the portals.
`packaging/pv_scatto.desktop` (the packaged launcher) carries neither key; older
KWin releases that still check them are not supported. **No `.desktop` file was installed** in
`~/.local/share/applications/`.

### Latency (release build, `--repeat 20`, single 1920x1080 output)

| Capture | min | avg | max |
|---|---|---|---|
| `screen` (1920x1080) | 22.5 ms | 24.9 ms | 31.2 ms |
| `active` (Kate window, 1328x913) | 11.5 ms | 13.8 ms | 21.0 ms |
| `area 0 0 800 600` | 7.5 ms | 8.4 ms | 9.7 ms |
| `area 0 0 200 100` (1 run) | 2.2 ms | | |
| interactive `window` (human click) | 12.1 s | | |

"Capture" means D-Bus call, pipe transfer and RGBA conversion. PNG encoding
(`png` crate, `Compression::Fast`) adds about 11 ms for 1920x1080. In a **debug**
build the per-pixel conversion and encoding are much slower (208 ms capture,
1068 ms encode), so measure in release.

### HiDPI / multi-monitor

Only one 1x monitor is attached, so scaling and multi-monitor were **not tested**.
On this setup `scale = 1.0`, and `--native-resolution` gives the same
1920x1080 image. From the source: area and workspace captures use logical
coordinates. `native-resolution` renders at the output's device-pixel scale.
`scale` in the reply is the device pixel ratio of the image. Things to check on a
mixed-DPI setup: workspace size, the `scale` value, and how area captures that
span outputs with different scales come out.

### Edge cases

* `monitor BOGUS` -> `org.kde.KWin.ScreenShot2.Error.InvalidScreen: Invalid screen requested`
* `area 0 0 0 0` -> `org.kde.KWin.ScreenShot2.Error.InvalidArea`
* An area partly off-screen (`area 1800 1000 400 300`) returns the full 400x300.
  The off-screen part is opaque black.
* A maximized window has no shadow, so `--shadow` changes nothing for it.
  `--no-decoration` on maximized Konsole: 1920x1048 -> 1920x1016.
* Interactive pick: KWin shows an on-screen hint ("Select window to screen shot
  with left click or enter. Escape or right click to cancel."). Cancelling gives
  `Error.Cancelled`. If the client times out and gives up, KWin **stays** in pick
  mode until the user clicks or presses Escape. The real app should not abandon
  a pick call.

## 2. Clipboard

`--clipboard` re-runs the binary as a detached `serve-clipboard` child, which
offers `image/png` with `wl-clipboard-rs` (data-control protocol). This is needed
because on Wayland the owning process serves clipboard data, and the child exits
when someone else takes the clipboard. Checked with the hidden `paste-test`
command (no `wl-paste` is installed): the clipboard offered `["image/png"]`, and
the pasted bytes were identical to the saved PNG (10424 bytes, `cmp` OK). The real
GUI app can serve the clipboard itself as long as it keeps running.

## 3. xdg-desktop-portal Screenshot (fallback)

`pv_scatto portal` (`ashpd`, `interactive=false`):

* First call: about 4.7 s. KDE asked for permission once and the user approved.
  Next calls: about 217-220 ms, with no dialog.
* `xdg-desktop-portal-kde` **writes a PNG into `~/Pictures`** and returns its
  `file://` URI. The prototype deletes that file after decoding (use
  `--keep-portal-file` to keep it).
* It always captures the whole workspace and **includes the cursor**. There is no
  window/area/cursor/decoration control without `interactive=true`, which opens
  KDE's own dialog (not tested).
* About 10x slower than ScreenShot2 and much less flexible. Only useful as a
  fallback for Flatpak or non-KDE desktops.

## 4. Scroll injection spike (`pv_scatto scroll-test N`)

How the test checks itself: capture the workspace before and after sending N
wheel clicks, then report the changed-pixel count and its bounding box. Both PNGs
are saved under `out/`. `--at X Y` first moves the pointer (with fake-input).

### `org_kde_kwin_fake_input` (KWin Wayland protocol): works, no prompt

* The global is advertised to unsandboxed clients (the prototype binds it
  requesting version 1..=4). `authenticate()` shows **no dialog**.
* `axis(0, ±15.0)` per wheel click scrolls the window under the pointer.
  With `--at 960 500 --up`, 3 clicks: changed pixels 175589 (8.47%), bbox
  x 356..=1630, y 326..=999. In the before/after images Kate's view moved from
  line 189 to line 176. Scrolling down again restored it.
* `pointer_motion_absolute` works (`--at`).
* Possible downside: the protocol has no discrete-axis request (only
  `axis(axis, fixed value)`), so apps may see it as smooth scrolling. This is
  not checked in the KWin source. It worked in Kate and Konsole. Apps that only
  react to discrete clicks still need checking.

### RemoteDesktop portal: works only with smooth axis events

* First `Start` shows the KDE dialog "Allow Konsole to get remote control
  privileges?". The app is named after the terminal's app id. A "allow without
  asking next time" checkbox is ticked by default. The user approved it. Every
  session also shows a "Remote control started" notification and a tray icon.
* `PersistMode::ExplicitlyRevoked` returns a restore token (portal version 2,
  saved to `out/remote-desktop.token`). Later runs reuse it with **no dialog**,
  about 2.1 s per test run, which includes a 1.5 s settle wait.
* **`NotifyPointerAxisDiscrete` did not scroll** Kate: only the notification
  area changed (214 pixels, bbox x 1752..=1812).
* **`NotifyPointerAxis` (smooth, dy = ±15, finish=true) did scroll**:
  255569 pixels (12.32%) changed in the editor area.
* A dialog or notification on screen spoils the pixel diff. The test waits 1.5 s
  after `Start`.

### Chromium-based browser (checked by the lead with the user, 2026-12-25)

* Page: a long local HTML page in a Chromium-based browser, pointer moved to (960, 600) over the page.
* fake-input, 5 clicks down: the page scrolled down by about two content blocks (12.27% of pixels changed).
* RemoteDesktop portal, `--smooth`, 5 clicks "down" (`dy = +15` each): the page scrolled **up** by the same distance, back to the starting view (13.03% changed).
  The smooth axis sign of the portal is the opposite of fake-input here, so the real app must calibrate the direction (scroll, compare frames, flip the sign if the content moved the wrong way) instead of trusting the sign.
* The portal also shows a "Remote control started" notification on every session, which would end up in a screenshot taken right after.

### Sticky header in a browser (checked by the lead with the user, 2026-12-25)

* Page: a product page on a real site in a Chromium-based browser, with a sticky block on top (announcement bar, logo bar, breadcrumbs, filter buttons, about 190 logical pixels high).
* fake-input, 5 clicks down: 23.58% of pixels changed, and the changed bounding box starts at `y = 323`, right below the sticky block.
  Everything above stays pixel-identical between frames, so a sticky header shows up as rows that never change while the content moves.
  This is the signal the stitcher can use: rows that are identical in two frames with a non-zero content shift are fixed chrome; keep them once (top of the first frame) and stitch only the moving band.
* A second trap: a floating "back to top" button appeared in the lower part of the page after scrolling.
  Floating elements that appear or move during scrolling would be repeated too; the stitcher should prefer the moving band's content from where it matches the overlap, and could mask small regions that do not follow the content shift.
* 5 wheel clicks moved the content by more than a screen-height of short sections, so the step must be small enough to keep an overlap between frames (or adapt: scroll, measure the shift, reduce clicks if no overlap is found).

### Sticky headers

The first fake-input test scrolled Claude Code's TUI in Konsole and a sticky
header line appeared at the top. That is exactly the "repeated fixed panel"
problem FastStone has. The stitcher has to find the moving region and leave
static or sticky bands out, for example by comparing rows between frames.

## 5. Needs a human to check

* `pv_scatto pick-monitor`: not run.
* `pv_scatto portal --interactive` (KDE dialog): not run.
* `--shadow` on a non-maximized window: not run, because the active window was
  maximized and picking another window needs a click.
* HiDPI and multi-monitor behaviour: needs other hardware.
* Scroll injection into Firefox/Chromium/GTK apps: only Kate and Konsole were
  tested.

## 6. Recommendation for the real app

1. Primary backend on KDE: **KWin ScreenShot2** through the `CaptureBackend`
   trait (`src/capture/`). It is fast (10-30 ms), has every capture mode
   FastStone has (window, area, monitor, all screens), handles cursor,
   decoration and shadow, and needs no permission for native packages.
   Ship native packages (AUR/deb/rpm), not Flatpak.
2. Fallback for other desktops or Flatpak: the Screenshot portal, with a known
   ~200 ms latency, the cursor always included and a file to clean up.
   For region selection, take a full workspace capture and crop it in our own
   overlay. FastStone works the same way: freeze the screen first, then select.
3. Scrolling capture: use **fake-input** on KDE (no prompt, absolute pointer
   positioning, smooth axis). Use the RemoteDesktop portal with
   `NotifyPointerAxis` (not the discrete call) plus a restore token as the
   portable path. Stitch from area captures of the target window rectangle.
4. Handle translucent windows with an option to flatten onto a solid colour.
5. Never abandon a `CaptureInteractive` call (KWin keeps pick mode on).
   Better still, build our own window picker on top of window geometry.

## 7. Scrolling capture: decided behaviour

Agreed with the user on 2026-12-25:

* **Start from the top by default.** Before capturing, scroll up fast until two consecutive frames are identical (the top is reached), and only then capture while scrolling down step by step. The result never starts in the middle of a page.
  * Scroll up with large wheel steps, since no frames are kept on the way up; check the frame after each burst.
  * The `Home` key (fake-input can send keys) is a faster alternative, but in a focused text field it only moves the caret, so wheel scrolling stays the reliable path and `Home` is at most a first try.
  * Cap the upward scroll (time or number of bursts) for feeds that load more content at the top (chats), and then start from wherever it stopped.
* **Mode "from here"** (for chats, feeds and any page): skip the upward scroll and capture downward from the current position to the end.
  The user scrolls up by hand to where the capture should begin and presses the hotkey; the result goes down to the newest message.
  No stop key and no guessing of a scroll count is needed, because the end is found automatically (the frame stops changing).
  The chat header and input box are fixed chrome and are kept once, like sticky headers.
  Wait for a stable frame after each step, since chats may load or animate content.
* **Remember the clicks sent upward** so the app can offer to scroll the window back to where the user was.
* Stop at the bottom when a frame no longer changes after a scroll step, or at a user-set maximum height.
