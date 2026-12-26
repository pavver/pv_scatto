# Screen recorder findings

Test system: Arch Linux, KDE Plasma 6.8.4, KWin 6.8.4 (Wayland), one monitor `HDMI-A-1` 1920x1080, scale 1,
8 CPU threads, an NVIDIA GPU (VA-API through the NVDEC driver only, no hardware encoder through VA-API).
Date: 2026-12-26. The session was locked during these runs, so every live frame shows the lock screen.

## 1. System packages

```
$ pacman -Q ffmpeg gstreamer gst-plugins-base gst-plugins-good gst-plugins-bad pipewire xdg-desktop-portal-kde kpipewire libinput svt-av1 x264 libvpx aom
ffmpeg 2:9.1-3
gstreamer 1.28.10-2
gst-plugins-base 1.28.10-2
gst-plugins-good 1.28.10-2
gst-plugins-bad 1.28.10-2
pipewire 1:1.6.12-1
xdg-desktop-portal-kde 6.8.4-1
kpipewire 6.8.4-1
libinput 1.32.0-2
svt-av1 4.3.0-1
x264 3:0.165.r3222.b35605a-2
libvpx 1.17.0-1
aom 3.15.3-1
$ pacman -Q gst-plugins-ugly gst-plugin-pipewire wf-recorder
error: package "gst-plugins-ugly" was not found   (and the same for the other two)
$ gst-inspect-1.0 pipewiresrc
No such element or plugin 'pipewiresrc'
$ ffmpeg -hide_banner -devices    # input devices: alsa fbdev iec61883 jack kmsgrab lavfi oss x11grab ... no PipeWire
```

ffmpeg 9.1 has the encoders `libsvtav1`, `libaom-av1`, `librav1e`, `libx264`, `libx265`, `libvpx-vp9` and the filter
`mpdecimate`, but no PipeWire input; GStreamer has no `pipewiresrc` (that is the separate `gst-plugin-pipewire` package).

## 2. Where the frames come from

| Source | Dialog | What it needs | Verdict |
| :--- | :--- | :--- | :--- |
| ScreenCast portal + PipeWire | KDE asks once per session (a restore token can skip it later) | a PipeWire consumer: `gst-plugin-pipewire`, or libpipewire bindings (bindgen, a large dependency) | not used yet |
| KWin `zkde_screencast_unstable_v1` + PipeWire | none for an unsandboxed client (KWin hides the global only from Flatpak/Snap, see `prototype-findings.md`) | the same PipeWire consumer | the best later upgrade: damage-driven frames, cursor as metadata |
| KWin `org.kde.KWin.ScreenShot2`, one call a frame | none | nothing new: pv_scatto already uses it for screenshots | **chosen** |

ScreenShot2 needs no new package and no prompt, takes the pointer when asked (`include-cursor`), records a window by its
id wherever it is (`CaptureWindow`) and a monitor by its connector name (`CaptureScreen`).
Its cost is one GPU read-back and pipe transfer a frame:

```
# Python + Gio, 30 calls each, include-cursor on, native-resolution on
area 800x600    min 12.5 avg 25.4 max 59.5 ms
area 1920x1080  min 21.7 avg 33.0 max 95.6 ms
screen HDMI-A-1 min 23.3 avg 29.8 max 46.7 ms   {'format': 16, 'scale': 1.0, 'screen': 'HDMI-A-1', 'stride': 7680, ...}

# pv_scatto release build, kwin::Frames::screen on one kept D-Bus connection, 60 calls, three runs
Frames::screen 1920x1080: 27.17ms per frame, 36.8 fps max
Frames::screen 1920x1080: 27.52ms per frame, 36.3 fps max
Frames::screen 1920x1080: 27.36ms per frame, 36.5 fps max
```

So a 1080p monitor gives about 36 new frames a second; at a higher frame rate the recorder repeats frames to keep the
timing right (and the encoder drops the repeats).
A region is cropped from its monitor's frame, so it costs the same; `CaptureArea` would be faster for small regions
but takes logical workspace coordinates, which need the monitor's position and scale.

## 3. Encoder and file size

Sample: 30 s, 1920x1080, 30 fps, a dark editor-like window of source code that scrolls by 6 lines every 3 s, with a
12x18 pointer moving half of the time (307 distinct frames of 900).
Made with ffmpeg's `drawtext` and `overlay` filters, stored lossless (`target/rec-bench/sample2.mkv`), then encoded:

```
x264_vf_crf28.mp4             661873 bytes   5795 ms  frames 900   (no decimate)
x264_vf_crf28_exd.mp4         619496 bytes   3736 ms  frames 307
x264_vf_crf23_exd.mp4         802880 bytes   4104 ms  frames 307
x264_slow_crf28_exd.mp4       693722 bytes   6256 ms  frames 307
svtav1_p10_crf35.mp4          849169 bytes   6416 ms  frames 900   (no decimate)
svtav1_p10_crf35_exd.mp4      457264 bytes   4085 ms  frames 307
svtav1_p8_crf35_exd.mp4       342884 bytes   5656 ms  frames 307
svtav1_p8_crf40_exd.mp4       302486 bytes   5616 ms  frames 307
vp9_rt_crf40_exd.webm         937877 bytes   4376 ms  frames 307
```

`exd` is `mpdecimate=hi=0:lo=0:frac=0`: only frames identical to the one before are dropped, and the output keeps a
variable frame rate (`-fps_mode vfr`).
Times include decoding the lossless sample; every encoder runs far faster than real time on this machine.

Quality against the source (SSIM over all frames, PSNR in brackets):

```
x264 veryfast crf 28, decimated   All:0.998197 (27.44)
SVT-AV1 preset 8 crf 35, decimated All:0.999355 (31.91)
SVT-AV1 preset 8 crf 40, decimated All:0.999098 (30.45)
```

**Chosen: SVT-AV1 preset 8, CRF 35, in MP4**: about half the size of x264 at better quality; small text stays crisp.
H.264 (x264 veryfast, CRF 23) is the `record_codec = h264` choice for players without AV1.

**A trap:** `mpdecimate` with its default thresholds (`hi=768:lo=320:frac=0.33`) treats a moving pointer and a scrolled
line as "near duplicates" and dropped all but 10 of 900 frames of the first sample; screen recordings need the exact
thresholds above.
The recorder also sets `max=<fps>` so at most a second of repeats is dropped in a row, so a still ending keeps its
length within a second.

A real recording (`pv_scatto record-screen`, 30 fps, AV1, lock screen, pointer halo on):

```
$ (sleep 30; echo stop) | pv_scatto record-screen
.../Videos/pv_scatto/pv_scatto_2026-12-26_09-25-11.mp4
real 0m30,695s  user 0m22,487s  sys 0m4,756s      (pv_scatto and ffmpeg together)
-rw-r--r-- 1703 pv_scatto_2026-12-26_09-25-11.mp4
codec_name=av1 width=1920 height=1080 nb_read_frames=29 duration=28.966667
```

A still screen costs almost nothing: 1.7 kB for 30 s.

## 4. Pointer, highlight and clicks

* The pointer is drawn by KWin into each frame (`include-cursor`).
  Not yet checked on an unlocked screen: whether `CaptureWindow` draws it over a window.
* **Position** for the halo: a KWin script (loaded through `org.kde.KWin /Scripting loadScript`, no permission needed)
  calls back over D-Bus on `workspace.cursorPosChanged` with the pointer relative to the recorded monitor or window
  and the output's `devicePixelRatio`.
  KWin passes whole numbers as integers: the report arrived as `(iii)`, not `(ddd)`, so the recorder takes either.
  `org.freedesktop.a11y.PointerLocator.QueryPointer` exists too (`a{sv} 1 "pid" i 3505 175.129 87.7423`), but it gives the
  position relative to the window under the pointer only.
* **Clicks:** neither KWin scripts nor any D-Bus interface report mouse buttons.
  KWin's own "Mouse Click Animation" effect (`mouseclick`, in `listOfEffects`) draws rings at clicks on screen; the
  recorder loads it for the recording (`org.kde.kwin.Effects.loadEffect`) when it is not on, and unloads it after.
  The rings are on the real screen too. Whether ScreenShot2 frames show them was not checked (locked session).

## 5. Key presses

* `/dev/input/event*` are `root:input 0660`; the user is in `docker uucp`, not `input`. Reading evdev would need
  `usermod -aG input` (a system change, and every program of the user could then read every key).
* KWin 6.8 has `org.freedesktop.a11y.KeyboardMonitor` (`WatchKeyboard`, signal `KeyEvent(b released, u state,
  u keysym, u unichar, q keycode)`), meant for the Orca screen reader:

  ```
  $ busctl --user call org.freedesktop.a11y.Manager /org/freedesktop/a11y/Manager org.freedesktop.a11y.KeyboardMonitor WatchKeyboard
  Call failed: Access denied
  ```

  KWin's check (`src/a11ymanager.cpp`, v6.8.4) only compares the caller with the owner of the bus name
  `org.gnome.Orca.KeyboardMonitor`. A client that takes that name while Orca is not running would get every key.
  Using it means pretending to be the screen reader; it was **not** tried and is not built: it needs the user's
  explicit decision.
* KWin scripts and effects get no key events; KDE has no "show key presses" effect.

So the key overlay is not built. What the user can choose:

1. Allow pv_scatto to take the `org.gnome.Orca.KeyboardMonitor` name while recording (no system change; conflicts with
   Orca while a recording runs; relies on how KWin 6.8 checks the caller).
2. Join the `input` group and let pv_scatto read evdev (system change: `sudo usermod -aG input $USER`, then log in
   again).
3. Go without key presses.

## 6. Not measured

* An unlocked desktop: the halo over real content, KWin's click rings in the frames, the pointer in window frames.
* HiDPI or a second monitor: the pointer mapping uses `devicePixelRatio`, untested above 1.
* A window that is resized, minimised or closed while recorded (closing ends the recording and keeps the video; a
  resized window is cut or padded to its first size).
