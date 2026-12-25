//! Where things are on the overlay: the mapping between logical points and image pixels, the
//! handles of the selection and what a press hits, and the placement of floating panels.
//!
//! The frozen image fills the whole window, so on a monitor with scale factor `s` the image has
//! `s` pixels per point and is shown 1:1 on the physical pixels.

use eframe::egui::{Align2, Pos2, Rect, Vec2, pos2, vec2};

use crate::geometry::{Corner, Edge, Pixel, PixelRect, Size};

use super::selection::{Grab, Handle};

/// Added to a position in pixels before rounding down; far below a pixel, above float error.
const PIXEL_BIAS: f32 = 1e-3;

/// Converts between window points and image pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mapping {
    image: Size,
    view: Rect,
}

impl Mapping {
    /// The mapping of an image of `image` pixels shown over `view`, in points.
    pub fn new(image: Size, view: Rect) -> Self {
        Self { image, view }
    }

    /// The image pixel under `pos`, clamped to the image.
    pub fn pixel_at(&self, pos: Pos2) -> Pixel {
        let scale = self.scale();
        let along = |offset: f32, scale: f32, pixels: u32| {
            // A point that starts a physical pixel can come back a hair short of it after the
            // division by the scale factor, so a tiny bias keeps it on that pixel.
            let pixel = (offset * scale + PIXEL_BIAS).floor();
            pixel.clamp(0.0, (pixels - 1) as f32) as u32
        };
        Pixel {
            x: along(pos.x - self.view.min.x, scale.x, self.image.width()),
            y: along(pos.y - self.view.min.y, scale.y, self.image.height()),
        }
    }

    /// The area `rect` covers on screen, from the top-left of its first pixel to the
    /// bottom-right of its last one.
    pub fn rect_of(&self, rect: PixelRect) -> Rect {
        let scale = self.scale();
        let at = |x: u32, y: u32| self.view.min + vec2(x as f32 / scale.x, y as f32 / scale.y);
        Rect::from_min_max(
            at(rect.left(), rect.top()),
            at(rect.right() + 1, rect.bottom() + 1),
        )
    }

    /// Image pixels per point on each axis.
    fn scale(&self) -> Vec2 {
        vec2(
            self.image.width() as f32 / self.view.width(),
            self.image.height() as f32 / self.view.height(),
        )
    }
}

/// The eight handles of `rect` and where they sit: the corners, then the middle of each side.
pub fn handles(rect: Rect) -> [(Handle, Pos2); 8] {
    [
        (Handle::Corner(Corner::TopLeft), rect.left_top()),
        (Handle::Corner(Corner::TopRight), rect.right_top()),
        (Handle::Corner(Corner::BottomRight), rect.right_bottom()),
        (Handle::Corner(Corner::BottomLeft), rect.left_bottom()),
        (Handle::Side(Edge::Top), rect.center_top()),
        (Handle::Side(Edge::Right), rect.right_center()),
        (Handle::Side(Edge::Bottom), rect.center_bottom()),
        (Handle::Side(Edge::Left), rect.left_center()),
    ]
}

/// What a press at `pos` takes hold of on a selection shown at `rect`: the nearest corner within
/// `reach` points, else the nearest side within `reach`, else the inside. A press inside a
/// selection less than two reaches across always takes the inside, so it can still be moved.
pub fn hit_test(rect: Rect, pos: Pos2, reach: f32) -> Option<Grab> {
    if rect.contains(pos) && rect.width().min(rect.height()) < 2.0 * reach {
        return Some(Grab::Body);
    }
    let nearest = |handles: &[(Handle, f32)]| {
        handles
            .iter()
            .filter(|(_, distance)| *distance <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(handle, _)| Grab::Handle(*handle))
    };
    let corners = handles(rect)
        .map(|(handle, point)| (handle, (point - pos).abs().max_elem()))
        .into_iter()
        .take(4)
        .collect::<Vec<_>>();
    let (along_x, along_y) = (
        rect.x_range().contains(pos.x),
        rect.y_range().contains(pos.y),
    );
    let across = |along: bool, distance: f32| if along { distance } else { f32::INFINITY };
    let sides = [
        (Edge::Top, across(along_x, (pos.y - rect.top()).abs())),
        (Edge::Right, across(along_y, (pos.x - rect.right()).abs())),
        (Edge::Bottom, across(along_x, (pos.y - rect.bottom()).abs())),
        (Edge::Left, across(along_y, (pos.x - rect.left()).abs())),
    ]
    .map(|(edge, distance)| (Handle::Side(edge), distance));
    nearest(&corners)
        .or_else(|| nearest(&sides))
        .or_else(|| rect.contains(pos).then_some(Grab::Body))
}

/// The first of `candidates` that lies wholly inside `bounds`; when none does, the first one
/// pushed inside.
pub fn first_fit(candidates: &[Rect], bounds: Rect) -> Rect {
    let inside = candidates.iter().find(|rect| bounds.contains_rect(**rect));
    match (inside, candidates.first()) {
        (Some(rect), _) => *rect,
        (None, Some(first)) => {
            let max = (bounds.max - first.size()).max(bounds.min);
            Rect::from_min_size(first.min.clamp(bounds.min, max), first.size())
        }
        (None, None) => Rect::NOTHING,
    }
}

/// A panel of `size` in the corner of `bounds` farthest from `pointer`, `margin` in from its
/// edges.
pub fn far_corner(size: Vec2, margin: f32, bounds: Rect, pointer: Pos2) -> Rect {
    let inner = bounds.shrink(margin);
    [
        Align2::LEFT_TOP,
        Align2::RIGHT_TOP,
        Align2::LEFT_BOTTOM,
        Align2::RIGHT_BOTTOM,
    ]
    .map(|align| align.align_size_within_rect(size, inner))
    .into_iter()
    .max_by(|a, b| {
        let distance = |panel: &Rect| panel.center().distance_sq(pointer);
        distance(a).total_cmp(&distance(b))
    })
    .unwrap_or(Rect::NOTHING)
}

/// A label of `size` for a selection shown at `rect`: above its top-left corner, else below its
/// bottom-left corner, else inside its top-left corner.
pub fn beside_rect(rect: Rect, size: Vec2, gap: f32, bounds: Rect) -> Rect {
    let candidates = [
        pos2(rect.left(), rect.top() - gap - size.y),
        pos2(rect.left(), rect.bottom() + gap),
        rect.min + vec2(gap, gap),
    ]
    .map(|min| Rect::from_min_size(min, size));
    first_fit(&candidates, bounds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{px, size};

    fn screen(width: f32, height: f32) -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(width, height))
    }

    #[test]
    fn at_scale_one_a_point_is_a_pixel() {
        let mapping = Mapping::new(size(1920, 1080), screen(1920.0, 1080.0));
        assert_eq!(mapping.pixel_at(pos2(100.0, 200.0)), px(100, 200));
        assert_eq!(mapping.pixel_at(pos2(100.9, 200.5)), px(100, 200));
        let rect = PixelRect::spanning(px(10, 20), px(10, 20));
        assert_eq!(
            mapping.rect_of(rect),
            Rect::from_min_max(pos2(10.0, 20.0), pos2(11.0, 21.0))
        );
    }

    #[test]
    fn at_scale_two_a_point_holds_two_pixels() {
        let mapping = Mapping::new(size(3840, 2160), screen(1920.0, 1080.0));
        assert_eq!(mapping.pixel_at(pos2(100.0, 200.0)), px(200, 400));
        assert_eq!(mapping.pixel_at(pos2(100.5, 200.5)), px(201, 401));
        let rect = PixelRect::spanning(px(200, 400), px(201, 401));
        assert_eq!(
            mapping.rect_of(rect),
            Rect::from_min_max(pos2(100.0, 200.0), pos2(101.0, 201.0))
        );
    }

    #[test]
    fn a_fractional_scale_lands_on_the_pixel_the_point_starts() {
        // 1.25: physical pixel 125 starts at point 100.
        let mapping = Mapping::new(size(2400, 1350), screen(1920.0, 1080.0));
        assert_eq!(mapping.pixel_at(pos2(100.0, 0.0)), px(125, 0));
        assert_eq!(mapping.pixel_at(pos2(126.0 / 1.25, 0.0)), px(126, 0));
        assert_eq!(mapping.pixel_at(pos2(125.9 / 1.25, 0.0)), px(125, 0));
    }

    #[test]
    fn positions_off_the_image_clamp_to_its_border() {
        let mapping = Mapping::new(size(100, 50), screen(100.0, 50.0));
        assert_eq!(mapping.pixel_at(pos2(-5.0, -1.0)), px(0, 0));
        assert_eq!(mapping.pixel_at(pos2(100.0, 50.0)), px(99, 49));
        assert_eq!(mapping.pixel_at(pos2(5000.0, 20.0)), px(99, 20));
    }

    #[test]
    fn a_view_with_an_offset_is_respected() {
        let view = Rect::from_min_size(pos2(10.0, 20.0), vec2(100.0, 50.0));
        let mapping = Mapping::new(size(100, 50), view);
        assert_eq!(mapping.pixel_at(pos2(10.0, 20.0)), px(0, 0));
        let rect = PixelRect::spanning(px(0, 0), px(0, 0));
        assert_eq!(mapping.rect_of(rect).min, pos2(10.0, 20.0));
    }

    #[test]
    fn handles_sit_on_the_corners_and_the_middles_of_the_sides() {
        let rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(10.0, 20.0));
        let found = handles(rect);
        assert_eq!(
            found,
            [
                (Handle::Corner(Corner::TopLeft), pos2(0.0, 0.0)),
                (Handle::Corner(Corner::TopRight), pos2(10.0, 0.0)),
                (Handle::Corner(Corner::BottomRight), pos2(10.0, 20.0)),
                (Handle::Corner(Corner::BottomLeft), pos2(0.0, 20.0)),
                (Handle::Side(Edge::Top), pos2(5.0, 0.0)),
                (Handle::Side(Edge::Right), pos2(10.0, 10.0)),
                (Handle::Side(Edge::Bottom), pos2(5.0, 20.0)),
                (Handle::Side(Edge::Left), pos2(0.0, 10.0)),
            ]
        );
    }

    #[test]
    fn a_press_hits_corners_then_sides_then_the_inside() {
        let rect = Rect::from_min_max(pos2(100.0, 100.0), pos2(200.0, 160.0));
        let hit = |x, y| hit_test(rect, pos2(x, y), 8.0);
        assert_eq!(
            hit(94.0, 107.0),
            Some(Grab::Handle(Handle::Corner(Corner::TopLeft)))
        );
        assert_eq!(
            hit(206.0, 165.0),
            Some(Grab::Handle(Handle::Corner(Corner::BottomRight)))
        );
        assert_eq!(
            hit(208.0, 92.0),
            Some(Grab::Handle(Handle::Corner(Corner::TopRight)))
        );
        assert_eq!(
            hit(100.0, 168.0),
            Some(Grab::Handle(Handle::Corner(Corner::BottomLeft)))
        );
        assert_eq!(
            hit(150.0, 95.0),
            Some(Grab::Handle(Handle::Side(Edge::Top)))
        );
        assert_eq!(
            hit(150.0, 166.0),
            Some(Grab::Handle(Handle::Side(Edge::Bottom)))
        );
        assert_eq!(
            hit(93.0, 130.0),
            Some(Grab::Handle(Handle::Side(Edge::Left)))
        );
        assert_eq!(
            hit(207.0, 130.0),
            Some(Grab::Handle(Handle::Side(Edge::Right)))
        );
        assert_eq!(hit(150.0, 130.0), Some(Grab::Body));
        assert_eq!(hit(150.0, 80.0), None);
        assert_eq!(hit(91.0, 130.0), None);
        assert_eq!(hit(150.0, 169.0), None);
    }

    #[test]
    fn a_small_selection_moves_from_inside_and_resizes_from_its_nearest_handle() {
        let corner = |corner| Some(Grab::Handle(Handle::Corner(corner)));
        let side = |edge| Some(Grab::Handle(Handle::Side(edge)));
        let tiny = Rect::from_min_max(pos2(100.0, 100.0), pos2(104.0, 104.0));
        let hit = |x, y| hit_test(tiny, pos2(x, y), 8.0);
        assert_eq!(hit(102.0, 102.0), Some(Grab::Body));
        assert_eq!(hit(106.0, 106.0), corner(Corner::BottomRight));
        assert_eq!(hit(98.0, 106.0), corner(Corner::BottomLeft));
        assert_eq!(hit(106.0, 98.0), corner(Corner::TopRight));
        let thin = Rect::from_min_max(pos2(100.0, 100.0), pos2(200.0, 104.0));
        let hit = |x, y| hit_test(thin, pos2(x, y), 8.0);
        assert_eq!(hit(150.0, 106.0), side(Edge::Bottom));
        assert_eq!(hit(150.0, 98.0), side(Edge::Top));
        assert_eq!(hit(150.0, 102.0), Some(Grab::Body));
        let narrow = Rect::from_min_max(pos2(100.0, 100.0), pos2(104.0, 200.0));
        let hit = |x, y| hit_test(narrow, pos2(x, y), 8.0);
        assert_eq!(hit(106.0, 150.0), side(Edge::Right));
        assert_eq!(hit(98.0, 150.0), side(Edge::Left));
    }

    #[test]
    fn only_a_selection_under_two_reaches_across_counts_as_small() {
        let side = |edge| Some(Grab::Handle(Handle::Side(edge)));
        let under = Rect::from_min_max(pos2(100.0, 100.0), pos2(112.0, 200.0));
        assert_eq!(hit_test(under, pos2(110.0, 150.0), 8.0), Some(Grab::Body));
        let two = Rect::from_min_max(pos2(100.0, 100.0), pos2(116.0, 200.0));
        assert_eq!(hit_test(two, pos2(110.0, 150.0), 8.0), side(Edge::Right));
    }

    #[test]
    fn first_fit_takes_the_first_candidate_inside() {
        let bounds = screen(100.0, 100.0);
        let outside = Rect::from_min_size(pos2(90.0, 0.0), vec2(20.0, 20.0));
        let inside = Rect::from_min_size(pos2(70.0, 0.0), vec2(20.0, 20.0));
        assert_eq!(first_fit(&[outside, inside], bounds), inside);
        assert_eq!(
            first_fit(&[outside], bounds),
            Rect::from_min_size(pos2(80.0, 0.0), vec2(20.0, 20.0))
        );
    }

    #[test]
    fn a_corner_panel_goes_to_the_corner_farthest_from_the_pointer() {
        let bounds = screen(200.0, 100.0);
        let at = |x, y| far_corner(vec2(40.0, 30.0), 10.0, bounds, pos2(x, y)).min;
        assert_eq!(at(190.0, 90.0), pos2(10.0, 10.0), "top-left");
        assert_eq!(at(20.0, 80.0), pos2(150.0, 10.0), "top-right");
        assert_eq!(at(180.0, 10.0), pos2(10.0, 60.0), "bottom-left");
        assert_eq!(at(5.0, 5.0), pos2(150.0, 60.0), "bottom-right");
    }

    #[test]
    fn a_label_sits_above_then_below_then_inside_the_selection() {
        let bounds = screen(200.0, 100.0);
        let label = vec2(50.0, 10.0);
        let place = |rect| beside_rect(rect, label, 2.0, bounds).min;
        let middle = Rect::from_min_max(pos2(20.0, 40.0), pos2(80.0, 60.0));
        assert_eq!(place(middle), pos2(20.0, 28.0));
        let top = Rect::from_min_max(pos2(20.0, 5.0), pos2(80.0, 60.0));
        assert_eq!(place(top), pos2(20.0, 62.0));
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(200.0, 100.0));
        assert_eq!(place(full), pos2(2.0, 2.0));
    }
}
