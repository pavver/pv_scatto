# pv_scatto

An open-source screenshot tool for Linux, written in Rust, inspired by FastStone Capture.

**Status:** early. The first feature works: a region screenshot of the frozen screen.
The UI is egui with the [Operator Design System](https://github.com/pavver/operator-design-system).
The prototype that proved the capture paths is kept under the git tag `prototype`.

## Goals

* Region, window, monitor and full-screen capture with a quick capture toolbar.
* An editor with annotations: arrows, text, highlight, blur, numbered steps.
* Scrolling capture that does not repeat sticky headers.
* Flexible outputs: clipboard, file name templates, editor.
* Screen recording.

KDE Plasma on Wayland is supported first; other desktops will follow behind a capture backend trait.

## Region screenshot

```sh
cargo build --release
./target/release/pv_scatto region
```

Bind the command to a key in System Settings > Keyboard > Shortcuts (pv_scatto's own hotkeys come later).
It freezes the active monitor and shows it fullscreen at 1:1:

* drag to select; the size and position show beside the selection, and a magnifier in the screen corner farthest from the pointer shows the pixels around it, their HEX and RGB colour and the coordinates;
* drag the 8 handles to resize (a dragged corner becomes the one Shift+arrows move), drag inside to move, arrows move by 1 px, Shift+arrows resize, Tab picks the corner Shift+arrows move;
* Ctrl+Z or a right click discards the selection; a right click with no selection or Esc cancels, which saves nothing, prints nothing and exits with status 0;
* Enter or a double click inside takes the selection.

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
