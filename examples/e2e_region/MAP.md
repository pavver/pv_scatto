# e2e_region

End-to-end check of `pv_scatto region`: drives the real overlay and checks the saved file and the clipboard.

- `fake_input.rs` - pointer and keyboard input through KWin's fake-input protocol
- `main.rs` - the checks: confirm, cancel, clipboard, lock guard
