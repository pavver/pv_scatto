# tests

Integration tests that run the built `pv_scatto` binary without a desktop session.
Owns the checks of its messages, exit codes and `install` output; the live-session run is `examples/e2e_region`.

- `cli.rs` - each mode's KWin call and other failures, usage and repeat errors, the tray without a panel, install
