//! Whole-pixel geometry of images: sizes, pixels and non-empty pixel rectangles.
//!
//! Everything here counts image pixels, never logical points, so a crop is exact.

/// The size of an image in pixels; both sides are at least one pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    width: u32,
    height: u32,
}

impl Size {
    /// A size, or `None` when a side is zero.
    pub const fn new(width: u32, height: u32) -> Option<Self> {
        if width > 0 && height > 0 {
            Some(Self { width, height })
        } else {
            None
        }
    }

    pub fn width(self) -> u32 {
        self.width
    }

    pub fn height(self) -> u32 {
        self.height
    }

    /// The number of pixels.
    pub fn area(self) -> usize {
        self.width as usize * self.height as usize
    }
}

/// One image pixel by its column and row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pixel {
    pub x: u32,
    pub y: u32,
}

/// A side of a rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Top,
    Right,
    Bottom,
}

/// A corner of a rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
}

impl Corner {
    /// The next corner clockwise.
    pub fn next(self) -> Self {
        match self {
            Self::TopLeft => Self::TopRight,
            Self::TopRight => Self::BottomRight,
            Self::BottomRight => Self::BottomLeft,
            Self::BottomLeft => Self::TopLeft,
        }
    }

    /// The vertical side this corner lies on: `Left` or `Right`.
    pub fn x_edge(self) -> Edge {
        match self {
            Self::TopLeft | Self::BottomLeft => Edge::Left,
            Self::TopRight | Self::BottomRight => Edge::Right,
        }
    }

    /// The horizontal side this corner lies on: `Top` or `Bottom`.
    pub fn y_edge(self) -> Edge {
        match self {
            Self::TopLeft | Self::TopRight => Edge::Top,
            Self::BottomLeft | Self::BottomRight => Edge::Bottom,
        }
    }
}

/// A rectangle of whole pixels with both corners inclusive, so it is never empty: a rectangle
/// spanning one pixel is 1x1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
}

impl PixelRect {
    /// The rectangle with `a` and `b` as opposite corners, in any order.
    pub fn spanning(a: Pixel, b: Pixel) -> Self {
        Self {
            left: a.x.min(b.x),
            top: a.y.min(b.y),
            right: a.x.max(b.x),
            bottom: a.y.max(b.y),
        }
    }

    /// The rectangle of every pixel of an image of `size`.
    pub fn covering(size: Size) -> Self {
        Self {
            left: 0,
            top: 0,
            right: size.width - 1,
            bottom: size.height - 1,
        }
    }

    pub fn left(self) -> u32 {
        self.left
    }

    pub fn top(self) -> u32 {
        self.top
    }

    /// The last column inside the rectangle.
    pub fn right(self) -> u32 {
        self.right
    }

    /// The last row inside the rectangle.
    pub fn bottom(self) -> u32 {
        self.bottom
    }

    pub fn width(self) -> u32 {
        self.right - self.left + 1
    }

    pub fn height(self) -> u32 {
        self.bottom - self.top + 1
    }

    /// The size of the rectangle, never empty.
    pub fn size(self) -> Size {
        Size {
            width: self.width(),
            height: self.height(),
        }
    }

    pub fn contains(self, p: Pixel) -> bool {
        (self.left..=self.right).contains(&p.x) && (self.top..=self.bottom).contains(&p.y)
    }

    /// Whether the whole rectangle lies inside an image of `size`.
    pub fn fits(self, size: Size) -> bool {
        self.right < size.width && self.bottom < size.height
    }

    /// The corner nearest to `p`; on a tie the right and bottom sides win, so the corner a drag
    /// ended on is found even for a rectangle one pixel wide.
    pub fn nearest_corner(self, p: Pixel) -> Corner {
        let right = 2 * u64::from(p.x) >= u64::from(self.left) + u64::from(self.right);
        let bottom = 2 * u64::from(p.y) >= u64::from(self.top) + u64::from(self.bottom);
        match (right, bottom) {
            (false, false) => Corner::TopLeft,
            (true, false) => Corner::TopRight,
            (true, true) => Corner::BottomRight,
            (false, true) => Corner::BottomLeft,
        }
    }

    /// The rectangle moved by `dx`, `dy`, stopped at the sides of an image of `bounds`.
    pub fn translated(self, dx: i64, dy: i64, bounds: Size) -> Self {
        let left = clamped(self.left, dx, 0, bounds.width.saturating_sub(self.width()));
        let top = clamped(self.top, dy, 0, bounds.height.saturating_sub(self.height()));
        Self {
            left,
            top,
            right: left + self.width() - 1,
            bottom: top + self.height() - 1,
        }
    }

    /// The rectangle with one side moved by `delta`. The side stops at the image border and at
    /// the opposite side, so the rectangle stays at least one pixel wide and never flips.
    pub fn edge_moved(self, edge: Edge, delta: i64, bounds: Size) -> Self {
        let mut rect = self;
        match edge {
            Edge::Left => rect.left = clamped(self.left, delta, 0, self.right),
            Edge::Top => rect.top = clamped(self.top, delta, 0, self.bottom),
            Edge::Right => rect.right = clamped(self.right, delta, self.left, bounds.width - 1),
            Edge::Bottom => rect.bottom = clamped(self.bottom, delta, self.top, bounds.height - 1),
        }
        rect
    }
}

/// `value + delta`, kept within `min..=max`.
fn clamped(value: u32, delta: i64, min: u32, max: u32) -> u32 {
    let moved = (i64::from(value) + delta).clamp(i64::from(min), i64::from(max.max(min)));
    // Clamped between two u32 values, so the cast is exact.
    moved as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{px, size};

    #[test]
    fn a_size_needs_both_sides() {
        assert_eq!(Size::new(0, 5), None);
        assert_eq!(Size::new(5, 0), None);
        assert_eq!(Size::new(3, 2).map(Size::area), Some(6));
    }

    #[test]
    fn spanning_orders_the_corners_and_counts_both_ends() {
        let rect = PixelRect::spanning(px(50, 30), px(10, 10));
        assert_eq!((rect.left(), rect.top()), (10, 10));
        assert_eq!((rect.right(), rect.bottom()), (50, 30));
        assert_eq!((rect.width(), rect.height()), (41, 21));
    }

    #[test]
    fn one_pixel_spans_a_one_by_one_rectangle() {
        let rect = PixelRect::spanning(px(7, 9), px(7, 9));
        assert_eq!((rect.width(), rect.height()), (1, 1));
        assert!(rect.contains(px(7, 9)));
        assert!(!rect.contains(px(8, 9)));
        assert!(!rect.contains(px(7, 8)));
    }

    #[test]
    fn contains_includes_the_last_row_and_column() {
        let rect = PixelRect::spanning(px(2, 3), px(4, 6));
        assert!(rect.contains(px(2, 3)));
        assert!(rect.contains(px(4, 6)));
        assert!(!rect.contains(px(5, 6)));
        assert!(!rect.contains(px(4, 7)));
        assert!(!rect.contains(px(1, 3)));
        assert!(!rect.contains(px(2, 2)));
    }

    #[test]
    fn fits_checks_the_last_pixel_against_the_image() {
        let rect = PixelRect::spanning(px(0, 0), px(9, 4));
        assert!(rect.fits(size(10, 5)));
        assert!(!rect.fits(size(9, 5)));
        assert!(!rect.fits(size(10, 4)));
    }

    #[test]
    fn corners_turn_clockwise_and_know_their_sides() {
        let mut corner = Corner::TopLeft;
        let mut seen = Vec::new();
        for _ in 0..4 {
            seen.push((corner, corner.x_edge(), corner.y_edge()));
            corner = corner.next();
        }
        assert_eq!(corner, Corner::TopLeft);
        assert_eq!(
            seen,
            vec![
                (Corner::TopLeft, Edge::Left, Edge::Top),
                (Corner::TopRight, Edge::Right, Edge::Top),
                (Corner::BottomRight, Edge::Right, Edge::Bottom),
                (Corner::BottomLeft, Edge::Left, Edge::Bottom),
            ]
        );
    }

    #[test]
    fn the_nearest_corner_follows_the_point() {
        let rect = PixelRect::spanning(px(10, 10), px(20, 20));
        assert_eq!(rect.nearest_corner(px(10, 10)), Corner::TopLeft);
        assert_eq!(rect.nearest_corner(px(20, 10)), Corner::TopRight);
        assert_eq!(rect.nearest_corner(px(20, 20)), Corner::BottomRight);
        assert_eq!(rect.nearest_corner(px(10, 20)), Corner::BottomLeft);
        assert_eq!(rect.nearest_corner(px(14, 16)), Corner::BottomLeft);
        let line = PixelRect::spanning(px(5, 5), px(5, 9));
        assert_eq!(line.nearest_corner(px(5, 9)), Corner::BottomRight);
    }

    #[test]
    fn translated_moves_and_stops_at_the_image_sides() {
        let rect = PixelRect::spanning(px(10, 10), px(19, 14));
        let bounds = size(100, 50);
        let moved = rect.translated(5, -3, bounds);
        assert_eq!((moved.left(), moved.top(), moved.width()), (15, 7, 10));
        let far = rect.translated(1000, 1000, bounds);
        assert_eq!((far.right(), far.bottom()), (99, 49));
        assert_eq!((far.width(), far.height()), (10, 5));
        let back = rect.translated(-1000, -1000, bounds);
        assert_eq!((back.left(), back.top()), (0, 0));
    }

    #[test]
    fn edge_moved_grows_and_shrinks_one_side() {
        let rect = PixelRect::spanning(px(10, 10), px(19, 19));
        let bounds = size(30, 30);
        assert_eq!(rect.edge_moved(Edge::Right, 1, bounds).width(), 11);
        assert_eq!(rect.edge_moved(Edge::Left, -2, bounds).left(), 8);
        assert_eq!(rect.edge_moved(Edge::Top, 3, bounds).top(), 13);
        assert_eq!(rect.edge_moved(Edge::Bottom, -4, bounds).bottom(), 15);
    }

    #[test]
    fn edge_moved_never_flips_or_leaves_the_image() {
        let rect = PixelRect::spanning(px(10, 10), px(12, 12));
        let bounds = size(20, 20);
        let thin = rect.edge_moved(Edge::Right, -50, bounds);
        assert_eq!((thin.left(), thin.right()), (10, 10));
        let thin = rect.edge_moved(Edge::Left, 50, bounds);
        assert_eq!((thin.left(), thin.right()), (12, 12));
        let flat = rect.edge_moved(Edge::Bottom, -50, bounds);
        assert_eq!((flat.top(), flat.bottom()), (10, 10));
        let flat = rect.edge_moved(Edge::Top, 50, bounds);
        assert_eq!((flat.top(), flat.bottom()), (12, 12));
        assert_eq!(rect.edge_moved(Edge::Left, -50, bounds).left(), 0);
        assert_eq!(rect.edge_moved(Edge::Top, -50, bounds).top(), 0);
        assert_eq!(rect.edge_moved(Edge::Right, 50, bounds).right(), 19);
        assert_eq!(rect.edge_moved(Edge::Bottom, 50, bounds).bottom(), 19);
    }
}
