# pv_scatto

An open-source screenshot tool for Linux (KDE Plasma on Wayland first), inspired by FastStone Capture.
Owns the capture backend, the selection overlay, the editor window and the outputs (file, clipboard).
Not here: the Operator Design System components (a git dependency) and the feature plan (`docs/`).

- `assets/` - the app icon: full-colour and symbolic SVGs, and the tray's fallback PNG renders
- `docs/` - the roadmap, the findings of the prototype and of the screen recorder
- `examples/` - dev-only tools run by hand against a live session
- `packaging/` - the desktop entry, the Arch Linux PKGBUILD and its install scriptlet
- `scripts/` - developer scripts: build and install the local pacman package
- `src/` - the application crate: library modules and the `pv_scatto` command
- `tests/` - integration tests of the built `pv_scatto` command: its error messages and exit codes
