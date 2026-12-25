# tests

Integration tests that run the built `pv_scatto` binary without a desktop session.
Owns the checks of its error messages and exit codes; the live-session run is `examples/e2e_region`.

- `cli.rs` - failures to reach D-Bus, KWin or Wayland, and an empty clipboard input
