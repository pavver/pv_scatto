//! The magnifier in the screen corner farthest from the pointer: the zoomed pixels around the
//! pointer with a crosshair on the pixel under it, that pixel's colour in HEX and RGB, and its
//! coordinates.

use eframe::egui::{Color32, Painter, Pos2, Rect, Stroke, StrokeKind, TextureId, Ui, pos2, vec2};
use operator_ui_egui::Theme;
use operator_ui_egui::core::elevation::{paint_raised_outline, paint_raised_shadow};
use operator_ui_egui::core::text::galley;
use operator_ui_egui::core::typography::{TextStyle, Type};
use operator_ui_egui::core::units::{BORDER, dim, du};

use crate::geometry::{Pixel, PixelRect, Size};
use crate::image::RgbImage;

use super::layout::far_corner;

/// Pixels across the zoomed square; odd, so one cell sits in the middle.
pub const CELLS: u32 = 15;

/// The part of the image the magnifier shows around `center`: the pixels that exist, and the
/// column and row of the first one in the grid. Near the image border part of the grid is empty.
pub fn window(center: Pixel, image: Size) -> (PixelRect, (u32, u32)) {
    let half = CELLS / 2;
    let start = |c: u32| c.saturating_sub(half);
    let end = |c: u32, pixels: u32| (c + half).min(pixels - 1);
    let first = |c: u32| half.saturating_sub(c);
    let shown = PixelRect::spanning(
        Pixel {
            x: start(center.x),
            y: start(center.y),
        },
        Pixel {
            x: end(center.x, image.width()),
            y: end(center.y, image.height()),
        },
    );
    (shown, (first(center.x), first(center.y)))
}

/// The three lines under the zoomed square: position, HEX colour, RGB colour.
pub fn readout(at: Pixel, [r, g, b]: [u8; 3]) -> [String; 3] {
    [
        format!("{}, {}", at.x, at.y),
        format!("#{r:02X}{g:02X}{b:02X}"),
        format!("RGB {r}, {g}, {b}"),
    ]
}

/// The readout type: the largest regular token, in scale with the zoomed square.
const READOUT: Type = Type::ScreenTitle;

/// Points per zoomed pixel: twice the gutter, so the square is large enough to read pixels at.
const CELL: f32 = 2.0 * du(dim::GUTTER);

/// What the magnifier shows: the pixel `at` of `image`, which `texture` holds at full size.
pub struct Zoom<'a> {
    pub image: &'a RgbImage,
    pub texture: TextureId,
    pub at: Pixel,
}

/// Paints the magnifier in the corner of the painter's clip rectangle farthest from `pointer`.
pub fn paint(ui: &Ui, painter: &Painter, zoom: &Zoom<'_>, pointer: Pos2, theme: &Theme) {
    let Some(rgb) = zoom.image.pixel(zoom.at) else {
        return;
    };
    let palette = theme.palette;
    let lines = readout(zoom.at, rgb).map(|line| {
        let text = theme.rich(line, TextStyle::of(READOUT), palette.text_primary);
        galley(ui, text)
    });
    let heights = lines.each_ref().map(|line| line.size().y);
    let panel = panel_layout(pointer, heights, painter.clip_rect());
    paint_raised_shadow(painter, panel.outer, dim::RAISED_SHADOW, &palette);
    painter.rect_filled(panel.outer, 0.0, palette.surface);
    paint_raised_outline(painter, panel.outer, &palette);
    painter.rect_filled(panel.grid, 0.0, palette.background);
    let (target, uv) = zoom_rects(panel.grid, zoom.at, zoom.image.size());
    painter.image(zoom.texture, target, uv, Color32::WHITE);
    let (cell, segments) = crosshair(panel.grid);
    let stroke = Stroke::new(BORDER, palette.accent);
    for segment in segments {
        painter.line_segment(segment, stroke);
    }
    painter.rect_stroke(cell, 0.0, stroke, StrokeKind::Outside);
    for (line, at) in lines.into_iter().zip(panel.lines) {
        painter.galley(at, line, palette.text_primary);
    }
}

/// Where the magnifier panel and its parts sit, in points.
#[derive(Debug, PartialEq)]
struct Panel {
    /// The whole raised panel.
    outer: Rect,
    /// The zoomed square.
    grid: Rect,
    /// The top-left corner of each readout line.
    lines: [Pos2; 3],
}

/// The panel in the corner of `bounds` farthest from `pointer`, for readout lines `heights`
/// points tall: the zoomed square, then the lines under it, all inside a padding.
fn panel_layout(pointer: Pos2, heights: [f32; 3], bounds: Rect) -> Panel {
    let pad = du(dim::PAD_SMALL);
    let square = vec2(CELLS as f32 * CELL, CELLS as f32 * CELL);
    let text_height: f32 = heights.iter().sum();
    let size = vec2(square.x + 2.0 * pad, square.y + text_height + 3.0 * pad);
    let outer = far_corner(size, du(dim::MARGIN_SCREEN), bounds, pointer);
    let grid = Rect::from_min_size(outer.min + vec2(pad, pad), square);
    let mut top = grid.bottom() + pad;
    let lines = heights.map(|height| {
        let at = pos2(grid.left(), top);
        top += height;
        at
    });
    Panel { outer, grid, lines }
}

/// Where the pixels around `at` go in `grid`, each a `CELL` square, and which part of the
/// full-size texture of an `image` they are, in texture coordinates.
fn zoom_rects(grid: Rect, at: Pixel, image: Size) -> (Rect, Rect) {
    let (shown, (column, row)) = window(at, image);
    let cells = |n: u32| n as f32 * CELL;
    let target = Rect::from_min_size(
        grid.min + vec2(cells(column), cells(row)),
        vec2(cells(shown.width()), cells(shown.height())),
    );
    let (w, h) = (image.width() as f32, image.height() as f32);
    let uv = Rect::from_min_max(
        pos2(shown.left() as f32 / w, shown.top() as f32 / h),
        pos2(
            (shown.right() + 1) as f32 / w,
            (shown.bottom() + 1) as f32 / h,
        ),
    );
    (target, uv)
}

/// The middle cell of `grid` and the four lines from the grid's sides to it, leaving the cell
/// itself clear.
fn crosshair(grid: Rect) -> (Rect, [[Pos2; 2]; 4]) {
    let half = (CELLS / 2) as f32 * CELL;
    let cell = Rect::from_min_size(grid.min + vec2(half, half), vec2(CELL, CELL));
    let (x, y) = (cell.center().x, cell.center().y);
    let segments = [
        [pos2(grid.left(), y), pos2(cell.left(), y)],
        [pos2(cell.right(), y), pos2(grid.right(), y)],
        [pos2(x, grid.top()), pos2(x, cell.top())],
        [pos2(x, cell.bottom()), pos2(x, grid.bottom())],
    ];
    (cell, segments)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{px, size};

    fn image() -> Size {
        size(100, 50)
    }

    #[test]
    fn the_window_is_centred_on_the_pointer_pixel() {
        let (shown, first) = window(px(50, 25), image());
        assert_eq!(shown, PixelRect::spanning(px(43, 18), px(57, 32)));
        assert_eq!(first, (0, 0));
    }

    #[test]
    fn the_window_is_clipped_at_the_top_left_and_starts_later_in_the_grid() {
        let (shown, first) = window(px(2, 0), image());
        assert_eq!(shown, PixelRect::spanning(px(0, 0), px(9, 7)));
        assert_eq!(first, (5, 7));
    }

    #[test]
    fn the_window_is_clipped_at_the_bottom_right() {
        let (shown, first) = window(px(99, 49), image());
        assert_eq!(shown, PixelRect::spanning(px(92, 42), px(99, 49)));
        assert_eq!(first, (0, 0));
    }

    #[test]
    fn the_readout_gives_position_hex_and_rgb() {
        assert_eq!(
            readout(px(12, 345), [10, 171, 255]),
            [
                "12, 345".to_owned(),
                "#0AABFF".to_owned(),
                "RGB 10, 171, 255".to_owned()
            ]
        );
    }

    fn screen() -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 800.0))
    }

    // CELL is 16 points, the padding 6 and the screen margin 16, so the square is 240.

    #[test]
    fn the_panel_holds_the_square_then_the_lines_inside_its_padding() {
        let panel = panel_layout(pos2(990.0, 790.0), [10.0, 11.0, 12.0], screen());
        let expected = Panel {
            outer: Rect::from_min_size(pos2(16.0, 16.0), vec2(252.0, 291.0)),
            grid: Rect::from_min_size(pos2(22.0, 22.0), vec2(240.0, 240.0)),
            lines: [pos2(22.0, 268.0), pos2(22.0, 278.0), pos2(22.0, 289.0)],
        };
        assert_eq!(panel, expected);
    }

    #[test]
    fn the_panel_moves_to_the_corner_farthest_from_the_pointer() {
        let panel = panel_layout(pos2(100.0, 100.0), [10.0, 10.0, 10.0], screen());
        assert_eq!(
            panel.outer,
            Rect::from_min_size(pos2(732.0, 496.0), vec2(252.0, 288.0))
        );
    }

    fn grid() -> Rect {
        Rect::from_min_size(pos2(10.0, 20.0), vec2(240.0, 240.0))
    }

    #[test]
    fn the_zoom_fills_the_grid_from_the_matching_part_of_the_texture() {
        let (target, uv) = zoom_rects(grid(), px(50, 25), image());
        assert_eq!(target, grid());
        assert_eq!(uv, Rect::from_min_max(pos2(0.43, 0.36), pos2(0.58, 0.66)));
    }

    #[test]
    fn near_the_image_corner_the_zoom_starts_later_in_the_grid() {
        let (target, uv) = zoom_rects(grid(), px(2, 0), image());
        assert_eq!(
            target,
            Rect::from_min_size(pos2(90.0, 132.0), vec2(160.0, 128.0))
        );
        assert_eq!(uv, Rect::from_min_max(pos2(0.0, 0.0), pos2(0.1, 0.16)));
    }

    #[test]
    fn the_crosshair_meets_the_middle_cell_and_leaves_it_clear() {
        let (cell, segments) = crosshair(grid());
        assert_eq!(
            cell,
            Rect::from_min_size(pos2(122.0, 132.0), vec2(16.0, 16.0))
        );
        assert_eq!(
            segments,
            [
                [pos2(10.0, 140.0), pos2(122.0, 140.0)],
                [pos2(138.0, 140.0), pos2(250.0, 140.0)],
                [pos2(130.0, 20.0), pos2(130.0, 132.0)],
                [pos2(130.0, 148.0), pos2(130.0, 260.0)],
            ]
        );
    }
}
