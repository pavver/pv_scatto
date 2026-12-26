//! The magnifier in the screen corner farthest from the pointer: the zoomed pixels around the
//! pointer with a crosshair on the pixel under it, that pixel's colour in HEX and RGB, and its
//! coordinates. Each cell's piece of the crosshair gets the contrast colour of the guide lines
//! against that cell's pixel, so the crosshair stands out on any zoomed pixels.

use eframe::egui::{Color32, Painter, Pos2, Rect, TextureId, Ui, pos2, vec2};
use operator_ui_egui::Theme;
use operator_ui_egui::core::elevation::{paint_raised_outline, paint_raised_shadow};
use operator_ui_egui::core::text::galley;
use operator_ui_egui::core::typography::{TextStyle, Type};
use operator_ui_egui::core::units::{BORDER, dim, du};

use crate::colour::Notation;
use crate::geometry::{Pixel, PixelRect, Size};
use crate::image::RgbImage;

use super::guides::{Tint, mesh_of, runs, walk};
use super::layout::far_corner;

/// Pixels across the zoomed square; odd, so one cell sits in the middle.
pub const CELLS: u32 = 15;

/// A square of zoomed pixels: how many across, an odd number so one sits in the middle, and the
/// points each takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub cells: u32,
    pub cell: f32,
}

/// The magnifier's own grid.
const GRID: Grid = Grid {
    cells: CELLS,
    cell: CELL,
};

/// The part of the image a grid `cells` across shows around `center`: the pixels that exist, and
/// the column and row of the first one in the grid. Near the image border part of the grid is
/// empty.
pub fn window(center: Pixel, image: Size, cells: u32) -> (PixelRect, (u32, u32)) {
    let half = cells / 2;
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
pub fn readout(at: Pixel, rgb: [u8; 3]) -> [String; 3] {
    let [r, g, b] = rgb;
    [
        format!("{}, {}", at.x, at.y),
        Notation::Hex.text(rgb),
        format!("RGB {r}, {g}, {b}"),
    ]
}

/// The readout type: the largest regular token, in scale with the zoomed square.
const READOUT: Type = Type::ScreenTitle;

/// Points per zoomed pixel: twice the gutter, so the square is large enough to read pixels at.
const CELL: f32 = 2.0 * du(dim::GUTTER);

/// What the magnifier shows: the pixel `at` of `image`, which `texture` holds at full size, and
/// the crosshair worked out for it.
pub struct Zoom<'a> {
    pub image: &'a RgbImage,
    pub texture: TextureId,
    pub at: Pixel,
    pub crosshair: &'a Crosshair,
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
    let (target, uv) = zoom_rects(panel.grid, zoom.at, zoom.image.size(), GRID);
    painter.image(zoom.texture, target, uv, Color32::WHITE);
    zoom.crosshair.paint(painter, panel.grid);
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

/// Where the pixels around `at` go in the square `area` of a `grid`, and which part of the
/// full-size texture of an `image` they are, in texture coordinates.
pub fn zoom_rects(area: Rect, at: Pixel, image: Size, grid: Grid) -> (Rect, Rect) {
    let (shown, (column, row)) = window(at, image, grid.cells);
    let cells = |n: u32| n as f32 * grid.cell;
    let target = Rect::from_min_size(
        area.min + vec2(cells(column), cells(row)),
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

/// The straight bands of the crosshair, in points from the grid's top-left corner: the four arms
/// along the middle row and column from the grid's sides to the middle cell, leaving the cell
/// clear, then its frame just outside it (top and bottom with the corners, then left and right).
fn bands() -> [Rect; 8] {
    let at = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
    let (side, low) = (CELLS as f32 * CELL, (CELLS / 2) as f32 * CELL);
    let high = low + CELL;
    let middle = low + CELL / 2.0;
    let (thin0, thin1) = (middle - BORDER / 2.0, middle + BORDER / 2.0);
    let (out0, out1) = (low - BORDER, high + BORDER);
    [
        at(0.0, thin0, low, thin1),
        at(high, thin0, side, thin1),
        at(thin0, 0.0, thin1, low),
        at(thin0, high, thin1, side),
        at(out0, out0, out1, low),
        at(out0, high, out1, out1),
        at(out0, low, low, high),
        at(high, low, out1, high),
    ]
}

/// The cells (column, row) a crosshair `band` covers, in order along it.
fn cells_under(band: Rect) -> Vec<(u32, u32)> {
    let span = |from: f32, to: f32| (from / CELL).floor() as u32..(to / CELL).ceil() as u32;
    let columns = span(band.left(), band.right());
    span(band.top(), band.bottom())
        .flat_map(|row| columns.clone().map(move |column| (column, row)))
        .collect()
}

/// The square of the cell at (`column`, `row`), in points from the grid's top-left corner.
fn cell_rect((column, row): (u32, u32)) -> Rect {
    Rect::from_min_size(
        pos2(column as f32 * CELL, row as f32 * CELL),
        vec2(CELL, CELL),
    )
}

/// The colour shown in the cell at (`column`, `row`) of the grid around `at`: its pixel of
/// `image`, or `empty` where the grid reaches past the image.
fn cell_colour(image: &RgbImage, at: Pixel, (column, row): (u32, u32), empty: [u8; 3]) -> [u8; 3] {
    let coord = |c: u32, offset: u32| (c + offset).checked_sub(CELLS / 2);
    match (coord(at.x, column), coord(at.y, row)) {
        (Some(x), Some(y)) => image.pixel(Pixel { x, y }).unwrap_or(empty),
        _ => empty,
    }
}

/// What a crosshair is worked out for: the pointer pixel, the tint and the colour of the empty
/// grid past the image edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub at: Pixel,
    pub tint: Tint,
    pub empty: [u8; 3],
}

/// The crosshair for one [`Key`], worked out once for as long as it holds.
#[derive(Debug)]
pub struct Crosshair {
    key: Key,
    /// Each run of equal colours along a band, as the part of the band over its cells, in points
    /// from the grid's top-left corner, with its colour.
    pieces: Vec<(Rect, [u8; 3])>,
}

impl Crosshair {
    /// The crosshair `key` asks for over the frozen `image`.
    pub fn new(image: &RgbImage, key: Key) -> Self {
        let mut pieces = Vec::new();
        for band in bands() {
            let cells = cells_under(band);
            let under = cells
                .iter()
                .map(|&cell| cell_colour(image, key.at, cell, key.empty));
            for (start, length, colour) in runs(walk(key.tint, under)) {
                let (first, last) = (start as usize, (start + length - 1) as usize);
                let over = cell_rect(cells[first]).union(cell_rect(cells[last]));
                pieces.push((band.intersect(over), colour));
            }
        }
        Self { key, pieces }
    }

    /// What this crosshair was worked out for.
    pub fn key(&self) -> &Key {
        &self.key
    }

    /// Paints the crosshair as one mesh over the zoomed square `grid`.
    fn paint(&self, painter: &Painter, grid: Rect) {
        let offset = grid.min.to_vec2();
        painter.add(mesh_of(
            self.pieces
                .iter()
                .map(|&(rect, colour)| (rect.translate(offset), colour)),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::super::guides::guide_colour;
    use super::*;
    use crate::test_support::{px, size};

    fn image() -> Size {
        size(100, 50)
    }

    #[test]
    fn the_window_is_centred_on_the_pointer_pixel() {
        let (shown, first) = window(px(50, 25), image(), CELLS);
        assert_eq!(shown, PixelRect::spanning(px(43, 18), px(57, 32)));
        assert_eq!(first, (0, 0));
    }

    #[test]
    fn the_window_is_clipped_at_the_top_left_and_starts_later_in_the_grid() {
        let (shown, first) = window(px(2, 0), image(), CELLS);
        assert_eq!(shown, PixelRect::spanning(px(0, 0), px(9, 7)));
        assert_eq!(first, (5, 7));
    }

    #[test]
    fn the_window_is_clipped_at_the_bottom_right() {
        let (shown, first) = window(px(99, 49), image(), CELLS);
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
        let (target, uv) = zoom_rects(grid(), px(50, 25), image(), GRID);
        assert_eq!(target, grid());
        assert_eq!(uv, Rect::from_min_max(pos2(0.43, 0.36), pos2(0.58, 0.66)));
    }

    #[test]
    fn near_the_image_corner_the_zoom_starts_later_in_the_grid() {
        let (target, uv) = zoom_rects(grid(), px(2, 0), image(), GRID);
        assert_eq!(
            target,
            Rect::from_min_size(pos2(90.0, 132.0), vec2(160.0, 128.0))
        );
        assert_eq!(uv, Rect::from_min_max(pos2(0.0, 0.0), pos2(0.1, 0.16)));
    }

    #[test]
    fn the_crosshair_bands_meet_the_middle_cell_and_frame_it_from_outside() {
        let across = |x0: f32, x1: f32| Rect::from_min_max(pos2(x0, 119.5), pos2(x1, 120.5));
        let down = |y0: f32, y1: f32| Rect::from_min_max(pos2(119.5, y0), pos2(120.5, y1));
        let rect =
            |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
        assert_eq!(
            bands(),
            [
                across(0.0, 112.0),
                across(128.0, 240.0),
                down(0.0, 112.0),
                down(128.0, 240.0),
                rect(111.0, 111.0, 129.0, 112.0),
                rect(111.0, 128.0, 129.0, 129.0),
                rect(111.0, 112.0, 112.0, 128.0),
                rect(128.0, 112.0, 129.0, 128.0),
            ]
        );
    }

    #[test]
    fn a_band_lies_over_the_cells_it_covers_in_order() {
        let [left, _, up, _, top, ..] = bands();
        assert_eq!(
            cells_under(left),
            (0..7).map(|c| (c, 7)).collect::<Vec<_>>()
        );
        assert_eq!(cells_under(up), (0..7).map(|r| (7, r)).collect::<Vec<_>>());
        assert_eq!(cells_under(top), [(6, 6), (7, 6), (8, 6)]);
    }

    const DARK: [u8; 3] = [20, 20, 20];
    const LIGHT: [u8; 3] = [230, 230, 230];
    const EMPTY: [u8; 3] = [40, 40, 40];

    /// A 15 by 15 image, dark in its first `dark` columns and light in the rest.
    fn split(dark: u32) -> anyhow::Result<RgbImage> {
        let rgb = (0..CELLS * CELLS)
            .flat_map(|i| if i % CELLS < dark { DARK } else { LIGHT })
            .collect();
        RgbImage::new(size(CELLS, CELLS), rgb)
    }

    fn pieces_in(crosshair: &Crosshair, band: Rect) -> Vec<(Rect, [u8; 3])> {
        let inside = |rect: &Rect| band.contains_rect(*rect);
        crosshair
            .pieces
            .iter()
            .copied()
            .filter(|(r, _)| inside(r))
            .collect()
    }

    #[test]
    fn each_cell_gets_the_crosshair_colour_that_stands_out_on_it() -> anyhow::Result<()> {
        let image = split(4)?;
        for tint in [Tint::Lightness, Tint::Hue] {
            let key = Key {
                at: px(7, 7),
                tint,
                empty: EMPTY,
            };
            let crosshair = Crosshair::new(&image, key);
            let [left, right, up, ..] = bands();
            let at = |x0: f32, x1: f32| Rect::from_min_max(pos2(x0, 119.5), pos2(x1, 120.5));
            assert_eq!(
                pieces_in(&crosshair, left),
                [
                    (at(0.0, 64.0), guide_colour(tint, DARK)),
                    (at(64.0, 112.0), guide_colour(tint, LIGHT)),
                ]
            );
            assert_eq!(
                pieces_in(&crosshair, right),
                [(at(128.0, 240.0), guide_colour(tint, LIGHT))]
            );
            assert_eq!(pieces_in(&crosshair, up).len(), 1);
            assert_eq!(crosshair.key(), &key);
        }
        Ok(())
    }

    #[test]
    fn cells_past_the_image_edge_are_measured_against_the_empty_grid() -> anyhow::Result<()> {
        let image = split(CELLS)?;
        let key = Key {
            at: px(0, 0),
            tint: Tint::Lightness,
            empty: EMPTY,
        };
        let crosshair = Crosshair::new(&image, key);
        let [left, right, up, ..] = bands();
        let on_empty = guide_colour(Tint::Lightness, EMPTY);
        assert_eq!(pieces_in(&crosshair, left), [(left, on_empty)]);
        assert_eq!(pieces_in(&crosshair, up), [(up, on_empty)]);
        assert_eq!(
            pieces_in(&crosshair, right),
            [(right, guide_colour(Tint::Lightness, DARK))]
        );
        Ok(())
    }
}
