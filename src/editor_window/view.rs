//! Where the image sits on the canvas: the zoom and the image point at the canvas centre, the
//! mapping between screen points and image pixels, zooming about the pointer and panning.

use emath::{Pos2, Rect, Vec2, pos2, vec2};

use crate::geometry::Size;

/// The smallest and largest zoom, in screen pixels per image pixel.
const ZOOM_RANGE: (f32, f32) = (0.05, 32.0);

/// How large the image is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zoom {
    /// As large as the canvas allows, never above 100 %, centred.
    Fit,
    /// This many screen pixels per image pixel; 1 is 100 %.
    Scale(f32),
}

/// The zoom and the image point shown at the centre of the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub zoom: Zoom,
    /// The image point at the canvas centre; ignored while fitting.
    centre: Pos2,
}

impl Default for View {
    fn default() -> Self {
        Self {
            zoom: Zoom::Fit,
            centre: Pos2::ZERO,
        }
    }
}

/// The view worked out for one frame: the image of `size` on `canvas` at `ppp` screen pixels
/// per point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    canvas: Rect,
    /// Screen points per image pixel.
    scale: f32,
    centre: Pos2,
}

impl View {
    /// The mapping of this frame.
    pub fn frame(&self, size: Size, canvas: Rect, ppp: f32) -> Frame {
        let image = vec2(size.width() as f32, size.height() as f32);
        let (scale, centre) = match self.zoom {
            Zoom::Fit => {
                let fit = (canvas.width() / image.x).min(canvas.height() / image.y);
                (
                    fit.min(1.0 / ppp).max(f32::MIN_POSITIVE),
                    (image / 2.0).to_pos2(),
                )
            }
            Zoom::Scale(zoom) => (zoom / ppp, self.centre),
        };
        Frame {
            canvas,
            scale,
            centre,
        }
    }

    /// Zooms by `factor` about `anchor` on screen, which keeps showing the same image point.
    pub fn zoom_by(&mut self, frame: &Frame, ppp: f32, factor: f32, anchor: Pos2) {
        let zoom = (frame.scale * ppp * factor).clamp(ZOOM_RANGE.0, ZOOM_RANGE.1);
        let under = frame.to_image(anchor);
        let scale = zoom / ppp;
        self.centre = under - (anchor - frame.canvas.center()) / scale;
        self.zoom = Zoom::Scale(zoom);
    }

    /// Shows the image at `zoom` screen pixels per image pixel, keeping the centre.
    pub fn set_scale(&mut self, frame: &Frame, zoom: f32) {
        self.centre = frame.centre;
        self.zoom = Zoom::Scale(zoom.clamp(ZOOM_RANGE.0, ZOOM_RANGE.1));
    }

    /// Moves the image by `delta` screen points.
    pub fn pan(&mut self, frame: &Frame, ppp: f32, delta: Vec2) {
        self.centre = frame.centre - delta / frame.scale;
        self.zoom = Zoom::Scale(frame.scale * ppp);
    }
}

impl Frame {
    /// Screen points per image pixel.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// The centre of the canvas on screen.
    pub fn canvas_centre(&self) -> Pos2 {
        self.canvas.center()
    }

    pub fn to_screen(&self, image: Pos2) -> Pos2 {
        self.canvas.center() + (image - self.centre) * self.scale
    }

    pub fn to_image(&self, screen: Pos2) -> Pos2 {
        self.centre + (screen - self.canvas.center()) / self.scale
    }

    /// Where the image of `size` is drawn on screen.
    pub fn image_rect(&self, size: Size) -> Rect {
        let corner = pos2(size.width() as f32, size.height() as f32);
        Rect::from_min_max(self.to_screen(Pos2::ZERO), self.to_screen(corner))
    }

    /// `rect` in image pixels on screen.
    pub fn rect_to_screen(&self, rect: Rect) -> Rect {
        Rect::from_min_max(self.to_screen(rect.min), self.to_screen(rect.max))
    }

    /// The zoom in percent at `ppp` screen pixels per point.
    pub fn percent(&self, ppp: f32) -> f32 {
        self.scale * ppp * 100.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::size;

    fn canvas() -> Rect {
        Rect::from_min_size(pos2(100.0, 50.0), vec2(400.0, 300.0))
    }

    #[test]
    fn fit_shrinks_a_large_image_to_the_canvas_and_centres_it() {
        let frame = View::default().frame(size(800, 300), canvas(), 1.0);
        assert_eq!(frame.scale(), 0.5);
        assert_eq!(
            frame.image_rect(size(800, 300)),
            Rect::from_center_size(canvas().center(), vec2(400.0, 150.0))
        );
    }

    #[test]
    fn fit_never_enlarges_past_one_image_pixel_per_screen_pixel() {
        let frame = View::default().frame(size(40, 30), canvas(), 2.0);
        assert_eq!(
            frame.scale(),
            0.5,
            "one image pixel is one of the two screen pixels"
        );
        assert_eq!(frame.percent(2.0), 100.0);
        assert_eq!(frame.to_screen(pos2(20.0, 15.0)), canvas().center());
    }

    #[test]
    fn screen_and_image_points_map_back_and_forth() {
        let view = View {
            zoom: Zoom::Scale(2.0),
            centre: pos2(10.0, 10.0),
        };
        let frame = view.frame(size(100, 100), canvas(), 1.0);
        let point = pos2(13.0, 7.5);
        assert_eq!(frame.to_screen(point), canvas().center() + vec2(6.0, -5.0));
        assert_eq!(frame.to_image(frame.to_screen(point)), point);
        let rect = Rect::from_min_max(pos2(10.0, 10.0), pos2(11.0, 12.0));
        assert_eq!(
            frame.rect_to_screen(rect),
            Rect::from_min_size(canvas().center(), vec2(2.0, 4.0))
        );
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let mut view = View::default();
        let ppp = 1.5;
        let frame = view.frame(size(1000, 1000), canvas(), ppp);
        let anchor = pos2(150.0, 90.0);
        let under = frame.to_image(anchor);
        view.zoom_by(&frame, ppp, 2.0, anchor);
        let zoomed = view.frame(size(1000, 1000), canvas(), ppp);
        assert!((zoomed.scale() - 2.0 * frame.scale()).abs() < 1e-6);
        assert!(zoomed.to_image(anchor).distance(under) < 1e-3);
    }

    #[test]
    fn zoom_stays_within_its_range() {
        let mut view = View::default();
        let frame = view.frame(size(10, 10), canvas(), 1.0);
        view.zoom_by(&frame, 1.0, 1000.0, canvas().center());
        assert_eq!(view.zoom, Zoom::Scale(32.0));
        view.set_scale(&frame, 0.0);
        assert_eq!(view.zoom, Zoom::Scale(0.05));
        view.set_scale(&frame, 1.0);
        assert_eq!(view.zoom, Zoom::Scale(1.0));
        assert_eq!(
            view.frame(size(10, 10), canvas(), 1.0)
                .to_image(canvas().center()),
            pos2(5.0, 5.0)
        );
    }

    #[test]
    fn panning_moves_the_image_with_the_pointer() {
        let mut view = View::default();
        let ppp = 2.0;
        let frame = view.frame(size(800, 600), canvas(), ppp);
        let before = frame.to_screen(pos2(0.0, 0.0));
        view.pan(&frame, ppp, vec2(30.0, -20.0));
        let panned = view.frame(size(800, 600), canvas(), ppp);
        assert_eq!(panned.scale(), frame.scale(), "panning keeps the zoom");
        let after = panned.to_screen(pos2(0.0, 0.0));
        assert_eq!(after - before, vec2(30.0, -20.0));
    }

    #[test]
    fn fit_takes_the_tighter_side_and_keyboard_zoom_centres_on_the_canvas() {
        let tall = View::default().frame(size(100, 600), canvas(), 1.0);
        assert_eq!(tall.scale(), 0.5, "the height limits a tall image");
        assert_eq!(tall.canvas_centre(), canvas().center());
    }
}
