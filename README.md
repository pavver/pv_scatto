# pv_scatto

An open-source screenshot tool for Linux, written in Rust, inspired by FastStone Capture.

**Status:** early prototype. It is a CLI that proves how to capture the screen on KDE Plasma (Wayland) through KWin's `org.kde.KWin.ScreenShot2` interface.
The GUI (egui with the [Operator Design System](https://github.com/pavver/operator-design-system)) comes next.

## Goals

* Region, window, monitor and full-screen capture with a quick capture toolbar.
* An editor with annotations: arrows, text, highlight, blur, numbered steps.
* Scrolling capture that does not repeat sticky headers.
* Flexible outputs: clipboard, file name templates, editor.
* Screen recording.

KDE Plasma on Wayland is supported first; other desktops will follow behind a capture backend trait.

## Try the prototype

```sh
cargo build --release
./target/release/pv_scatto screen --out shot.png
./target/release/pv_scatto area 0 0 800 600 --clipboard
./target/release/pv_scatto --help
```

Findings so far are in [docs/prototype-findings.md](docs/prototype-findings.md); the full feature plan is in [docs/roadmap.md](docs/roadmap.md).

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE) at your option.
