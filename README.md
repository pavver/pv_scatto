# pv_scatto

An open-source screenshot tool for Linux, written in Rust, inspired by FastStone Capture.

**Status:** early. It runs in the tray and captures a region, a fixed-size region, the active monitor, the active window or a clicked window, with an optional delay.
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
Its menu lists every function: the capture modes, fixed sizes, repeat, a delay (none, 3, 5 or 10 seconds), the screenshot folder and Quit; planned functions are greyed out.
A left click on the icon captures a region.
Only one tray runs per session: launching it again prints `pv_scatto is already running in the tray` and exits.
Each capture runs as its own `pv_scatto <mode>` process; a failed one shows a notification.

Global hotkeys come through the XDG GlobalShortcuts portal, which KDE Plasma 6 implements.
pv_scatto asks for FastStone Capture's defaults:

| Hotkey | Capture |
| :--- | :--- |
| Print | the active monitor |
| Alt+Print | the active window |
| Shift+Print | a window you click |
| Ctrl+Print | a region |
| Ctrl+Shift+Alt+Print | a fixed 640 x 480 region |
| (none) | repeat the last capture |

Change them in System Settings > Keyboard > Shortcuts, under pv_scatto.
The portal knows pv_scatto only through its desktop entry `pv_scatto.desktop`: the package installs it, and `pv_scatto install` writes it for a build run from the source tree.
Spectacle holds Print (launch Spectacle) and Shift+Print (full screen) by default, and a key another app holds stays unassigned for pv_scatto: clear it under Spectacle in the same settings page, then set it for pv_scatto.

`pv_scatto install` writes `~/.local/share/applications/pv_scatto.desktop` and `~/.config/autostart/pv_scatto.desktop`, both running the binary it was started from, so the tray starts with the session.
To stop that, delete the autostart file.

## Capture modes

```sh
cargo build --release
./target/release/pv_scatto region          # select on the frozen monitor
./target/release/pv_scatto fixed 800 600   # position an 800 x 600 frame
./target/release/pv_scatto full            # the active monitor
./target/release/pv_scatto window          # the active window, with its title bar
./target/release/pv_scatto pick            # click a window; Esc cancels
./target/release/pv_scatto repeat          # the last area, or the last whole capture
```

Every mode takes `--delay SECONDS`: a notification counts down and closes before the capture.
A countdown window would take the focus on Wayland and so change the active window and monitor; a notification does not.
`repeat` takes the last region or fixed frame again as the same rectangle of the active monitor, without the overlay, or runs the last `full`, `window` or `pick` again.
The last capture is kept in `~/.local/state/pv_scatto/last`.
A translucent window comes out composited onto black.

### Region and fixed frame

`region` freezes the active monitor and shows it fullscreen at 1:1:

* drag to select; the size and position show beside the selection, and a magnifier in the screen corner farthest from the pointer shows the pixels around it, their HEX and RGB colour and the coordinates;
* drag the 8 handles to resize (a dragged corner becomes the one Shift+arrows move), drag inside to move, arrows move by 1 px, Shift+arrows resize, Tab picks the corner Shift+arrows move;
* Ctrl+Z or a right click discards the selection; a right click with no selection or Esc cancels, which saves nothing, prints nothing and exits with status 0;
* Enter or a double click inside takes the selection.

`fixed W H` starts with a W x H frame in the middle of the frozen monitor: a click moves its centre there, dragging moves it, arrows move it by 1 px, Shift+arrows resize it, Enter or a double click takes it, and Esc or a right click cancels.

The capture is saved to `~/Pictures/pv_scatto/pv_scatto_YYYY-MM-DD_HH-MM-SS.png` and copied to the clipboard as PNG; the command prints the path.
It can still be pasted after pv_scatto closes: a small `pv_scatto serve-clipboard` process keeps serving it until something else is copied.
Errors are printed and the command exits with status 1; a failure inside the overlay shows a toast, and the overlay stays open so you can retry or cancel.
If the file was saved but the clipboard failed, the message names the saved file, also when you cancel after it.

`cargo run --release --example e2e_region -- target/release/pv_scatto` drives the overlay through KWin fake input and checks the file and the clipboard (it needs an unlocked session and moves the pointer).

Findings so far are in [docs/prototype-findings.md](docs/prototype-findings.md); the full feature plan is in [docs/roadmap.md](docs/roadmap.md).

## Install on Arch Linux

`packaging/arch/PKGBUILD` builds the package `pv_scatto-git` from the latest commit on GitHub.
To build and install the last commit of a local checkout instead:

```sh
scripts/repackage.sh
```

It runs `makepkg` in `target/pkgbuild/` and installs the result with `sudo pacman -U`.
Uncommitted changes are not packaged.

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE) at your option.
