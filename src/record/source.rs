//! Where a recording's frames come from: a rectangle of a monitor, or a window, captured by KWin
//! with the pointer, every frame the size of the video.

use anyhow::{Result, anyhow};
use emath::{Pos2, pos2};

use super::encoder::video_size;
use super::pointer::{Frame, Pointer};
use crate::geometry::{Pixel, PixelRect, Size};
use crate::image::RgbImage;
use crate::kwin::Frames;

/// What a recording shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// This rectangle (device pixels) of the monitor of this connector name.
    Monitor { screen: String, area: PixelRect },
    /// The window of this KWin id, with its title bar.
    Window(String),
}

impl Target {
    /// What the pointer is reported against: the monitor or the window.
    fn frame(&self) -> Frame<'_> {
        match self {
            Self::Monitor { screen, .. } => Frame::Monitor(screen),
            Self::Window(id) => Frame::Window(id),
        }
    }
}

/// The part of `area` a video shows: its top-left part with even sides; none when a side is
/// under two pixels.
fn video_area(area: PixelRect) -> Option<PixelRect> {
    let size = video_size(area.size())?;
    let far = Pixel {
        x: area.left() + size.width() - 1,
        y: area.top() + size.height() - 1,
    };
    Some(PixelRect::spanning(
        Pixel {
            x: area.left(),
            y: area.top(),
        },
        far,
    ))
}

/// `target` with the size of its video: a monitor's area cut to even sides, or the size
/// `window_size` gives for a window now, cut the same way.
fn sized(target: Target, window_size: impl FnOnce(&str) -> Result<Size>) -> Result<(Target, Size)> {
    let too_small = || anyhow!("the recorded area is too small for a video");
    match target {
        Target::Monitor { screen, area } => {
            let area = video_area(area).ok_or_else(too_small)?;
            Ok((Target::Monitor { screen, area }, area.size()))
        }
        Target::Window(id) => {
            let size = video_size(window_size(&id)?).ok_or_else(too_small)?;
            Ok((Target::Window(id), size))
        }
    }
}

/// Where `pointer`, reported against the monitor or window of `target`, is in its frames.
fn place(target: &Target, pointer: Pointer) -> Pos2 {
    let (x, y) = (pointer.x * pointer.scale, pointer.y * pointer.scale);
    match target {
        Target::Monitor { area, .. } => pos2(
            (x - f64::from(area.left())) as f32,
            (y - f64::from(area.top())) as f32,
        ),
        Target::Window(_) => pos2(x as f32, y as f32),
    }
}

/// Frames of one target, all of the video's size.
pub struct Source {
    frames: Frames,
    target: Target,
    size: Size,
}

impl Source {
    /// Opens `target` for recording; a window's video takes the size the window has now.
    pub fn open(target: Target) -> Result<Self> {
        let frames = Frames::connect()?;
        let (target, size) = sized(target, |id| Ok(frames.window(id)?.size()))?;
        Ok(Self {
            frames,
            target,
            size,
        })
    }

    /// The size of every frame.
    pub fn size(&self) -> Size {
        self.size
    }

    /// What the pointer is reported against.
    pub fn frame(&self) -> Frame<'_> {
        self.target.frame()
    }

    /// Where `pointer` is in the frames, in frame pixels; it may be off them.
    pub fn place(&self, pointer: Pointer) -> Pos2 {
        place(&self.target, pointer)
    }

    /// The target as it looks now.
    pub fn grab(&self) -> Result<RgbImage> {
        match &self.target {
            Target::Monitor { screen, area } => self.frames.screen(screen)?.crop(*area),
            Target::Window(id) => self.frames.window(id)?.fitted(self.size),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{rect, size};

    #[test]
    fn a_video_shows_the_top_left_of_an_area_with_even_sides() {
        assert_eq!(
            video_area(rect((10, 20), (110, 70))),
            Some(rect((10, 20), (109, 69)))
        );
        assert_eq!(video_area(rect((0, 0), (1, 1))), Some(rect((0, 0), (1, 1))));
        assert_eq!(video_area(rect((5, 5), (5, 9))), None);
    }

    #[test]
    fn a_video_takes_the_even_size_of_the_area_or_of_the_window_now() -> Result<()> {
        let monitor = Target::Monitor {
            screen: "DP-1".to_owned(),
            area: rect((1, 1), (5, 4)),
        };
        let (target, video) = sized(monitor, |_| Err(anyhow!("no window")))?;
        assert_eq!(video, size(4, 4));
        assert_eq!(
            target,
            Target::Monitor {
                screen: "DP-1".to_owned(),
                area: rect((1, 1), (4, 4)),
            }
        );
        let window = Target::Window("{1}".to_owned());
        let (_, video) = sized(window.clone(), |id| {
            assert_eq!(id, "{1}");
            Ok(size(801, 601))
        })?;
        assert_eq!(video, size(800, 600));
        assert!(sized(window.clone(), |_| Ok(size(1, 600))).is_err());
        assert!(sized(window, |_| Err(anyhow!("gone"))).is_err());
        let thin = Target::Monitor {
            screen: "DP-1".to_owned(),
            area: rect((1, 1), (1, 9)),
        };
        assert!(sized(thin, |_| Ok(size(9, 9))).is_err());
        Ok(())
    }

    #[test]
    fn the_pointer_is_reported_against_the_recorded_monitor_or_window() {
        let monitor = Target::Monitor {
            screen: "DP-1".to_owned(),
            area: rect((0, 0), (1, 1)),
        };
        assert_eq!(monitor.frame(), Frame::Monitor("DP-1"));
        let window = Target::Window("{1}".to_owned());
        assert_eq!(window.frame(), Frame::Window("{1}"));
    }

    #[test]
    fn the_pointer_lands_in_device_pixels_of_the_recorded_area() {
        let pointer = Pointer {
            x: 100.0,
            y: 50.0,
            scale: 1.5,
        };
        let monitor = Target::Monitor {
            screen: "HDMI-A-1".to_owned(),
            area: rect((20, 10), (400, 300)),
        };
        assert_eq!(place(&monitor, pointer), pos2(130.0, 65.0));
        let window = Target::Window("{1}".to_owned());
        assert_eq!(place(&window, pointer), pos2(150.0, 75.0));
    }
}
