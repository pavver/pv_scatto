# record

The screen recorder: what to record, frames from KWin at the chosen rate, the pointer halo, the ffmpeg encoder.
Owns choosing the source, pacing frames, pause and stop requests on stdin, and saving into the Videos folder.
Not here: the KWin capture calls (`kwin.rs`), the region overlay (`overlay/`), the process that runs it (`launcher.rs`).

- `encoder.rs` - the ffmpeg child: codec choice, raw frames in, exact repeats dropped, even video sizes
- `frames.rs` - the frame loop: grab, write as often as the rate needs, wait for the next frame or a request
- `marks.rs` - the pointer halo drawn over each frame with the editor's renderer, and the highlight's lifetime
- `mod.rs` - one recording: choose the source, record into a new video until stopped, save and notify
- `pace.rs` - constant-rate pacing: how often a grabbed frame is written; recording time without pauses
- `pointer.rs` - the KWin script that reports the pointer over D-Bus, and KWin's click rings effect
- `requests.rs` - stop and pause requests read from stdin, one a line, forwarded over a channel
- `source.rs` - where frames come from: a monitor's rectangle or a window, each frame the video's size
