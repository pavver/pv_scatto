//! Effects on the pixels already drawn under a rectangle: blur and pixelate.

use emath::Rect;
use tiny_skia::Pixmap;

use crate::geometry::{Pixel, PixelRect, Size};

/// Bytes per pixel of a pixmap.
const RGBA: usize = 4;
/// How many box blurs stand in for one gaussian blur.
const BOX_PASSES: usize = 3;

/// The whole pixels `rect` touches, clipped to a `width` x `height` image, as
/// `(left, top, right, bottom)` with the right and bottom ends excluded; `None` when nothing is
/// left.
pub fn pixels_of(rect: Rect, width: u32, height: u32) -> Option<(usize, usize, usize, usize)> {
    let clip = |v: f32, max: u32| v.clamp(0.0, max as f32) as usize;
    let (left, top) = (
        clip(rect.min.x.floor(), width),
        clip(rect.min.y.floor(), height),
    );
    let (right, bottom) = (
        clip(rect.max.x.ceil(), width),
        clip(rect.max.y.ceil(), height),
    );
    (left < right && top < bottom).then_some((left, top, right, bottom))
}

/// The whole pixels of an image of `size` that `rect` covers at least partly; none when it
/// covers none.
pub fn pixel_rect_of(rect: Rect, size: Size) -> Option<PixelRect> {
    let (left, top, right, bottom) = pixels_of(rect, size.width(), size.height())?;
    let corner = |x: usize, y: usize| Pixel {
        x: x as u32,
        y: y as u32,
    };
    Some(PixelRect::spanning(
        corner(left, top),
        corner(right - 1, bottom - 1),
    ))
}

/// Turns the pixels under `rect` into squares `block` pixels wide of their average colour. The
/// squares are laid from the rectangle's top-left corner, also where it hangs off the image, so
/// they do not shift while the rectangle is dragged over the edge.
pub fn pixelate(pixmap: &mut Pixmap, rect: Rect, block: f32) {
    let Some((left, top, right, bottom)) = pixels_of(rect, pixmap.width(), pixmap.height()) else {
        return;
    };
    let block = f64::from(block.round().max(1.0));
    let columns = spans(f64::from(rect.min.x.floor()), block, left, right);
    let rows = spans(f64::from(rect.min.y.floor()), block, top, bottom);
    let stride = pixmap.width() as usize * RGBA;
    let data = pixmap.data_mut();
    for &(y0, y1) in &rows {
        for &(x0, x1) in &columns {
            let mut sum = [0u64; RGBA];
            for y in y0..y1 {
                for x in x0..x1 {
                    let at = y * stride + x * RGBA;
                    for (total, &byte) in sum.iter_mut().zip(&data[at..at + RGBA]) {
                        *total += u64::from(byte);
                    }
                }
            }
            let count = ((x1 - x0) * (y1 - y0)) as u64;
            let average = sum.map(|total| ((total + count / 2) / count) as u8);
            for y in y0..y1 {
                let at = y * stride;
                for pixel in data[at + x0 * RGBA..at + x1 * RGBA]
                    .as_chunks_mut::<RGBA>()
                    .0
                {
                    *pixel = average;
                }
            }
        }
    }
}

/// The pieces of `low..high` cut by a grid of steps `block` wide starting at `origin`.
fn spans(origin: f64, block: f64, low: usize, high: usize) -> Vec<(usize, usize)> {
    let first = ((low as f64 - origin) / block).floor();
    let mut start = low;
    let mut cuts = Vec::new();
    let mut step = first + 1.0;
    while start < high {
        let end = (origin + step * block).clamp(start as f64 + 1.0, high as f64) as usize;
        cuts.push((start, end));
        start = end;
        step += 1.0;
    }
    cuts
}

/// Blurs the pixels under `rect` about `radius` pixels far, using only pixels inside it, so
/// nothing around the rectangle bleeds in or changes.
pub fn blur(pixmap: &mut Pixmap, rect: Rect, radius: f32) {
    let Some((left, top, right, bottom)) = pixels_of(rect, pixmap.width(), pixmap.height()) else {
        return;
    };
    let (width, height) = (right - left, bottom - top);
    // A blur farther than the region is wide evens it out no more than one that wide does.
    let radius = (radius.round().min(width.max(height) as f32) as usize).max(1);
    let stride = pixmap.width() as usize * RGBA;
    let data = pixmap.data_mut();
    let mut region: Vec<u8> = (top..bottom)
        .flat_map(|y| data[y * stride + left * RGBA..y * stride + right * RGBA].to_vec())
        .collect();
    for _ in 0..BOX_PASSES {
        box_blur(&mut region, width, height, radius, true);
        box_blur(&mut region, width, height, radius, false);
    }
    for (row, y) in (top..bottom).enumerate() {
        let line = &region[row * width * RGBA..(row + 1) * width * RGBA];
        data[y * stride + left * RGBA..y * stride + right * RGBA].copy_from_slice(line);
    }
}

/// One box blur of `radius` along rows (`across`) or columns of a `width` x `height` RGBA
/// buffer; the ends repeat the edge pixel.
fn box_blur(region: &mut [u8], width: usize, height: usize, radius: usize, across: bool) {
    let (lines, length) = if across {
        (height, width)
    } else {
        (width, height)
    };
    let index = |line: usize, i: usize| {
        let (x, y) = if across { (i, line) } else { (line, i) };
        (y * width + x) * RGBA
    };
    let window = (2 * radius + 1) as u32;
    let mut source = vec![0u8; length * RGBA];
    for line in 0..lines {
        for i in 0..length {
            let at = index(line, i);
            source[i * RGBA..(i + 1) * RGBA].copy_from_slice(&region[at..at + RGBA]);
        }
        let sample = |i: isize, channel: usize| {
            let i = i.clamp(0, length as isize - 1) as usize;
            u32::from(source[i * RGBA + channel])
        };
        for channel in 0..RGBA {
            let r = radius as isize;
            let mut sum: u32 = (-r..=r).map(|i| sample(i, channel)).sum();
            for i in 0..length {
                region[index(line, i) + channel] = ((sum + window / 2) / window) as u8;
                let i = i as isize;
                sum = sum + sample(i + r + 1, channel) - sample(i - r, channel);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use emath::pos2;

    use super::*;

    /// A `width` x `height` opaque pixmap whose pixel (x, y) has red `x * 10` and green `y * 10`.
    fn ramp(width: u32, height: u32) -> Pixmap {
        let mut pixmap = Pixmap::new(width, height).unwrap_or_else(|| panic!("empty pixmap"));
        for (i, pixel) in pixmap.data_mut().chunks_mut(RGBA).enumerate() {
            let (x, y) = (i as u32 % width, i as u32 / width);
            pixel.copy_from_slice(&[(x * 10) as u8, (y * 10) as u8, 0, 255]);
        }
        pixmap
    }

    fn at(pixmap: &Pixmap, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * pixmap.width() + x) as usize) * RGBA;
        let d = pixmap.data();
        [d[i], d[i + 1], d[i + 2], d[i + 3]]
    }

    fn rect(a: (f32, f32), b: (f32, f32)) -> Rect {
        Rect::from_min_max(pos2(a.0, a.1), pos2(b.0, b.1))
    }

    #[test]
    fn a_rectangle_covers_every_pixel_it_touches_inside_the_image() {
        assert_eq!(
            pixels_of(rect((0.5, 1.2), (2.1, 3.0)), 10, 10),
            Some((0, 1, 3, 3))
        );
        assert_eq!(
            pixels_of(rect((-5.0, -5.0), (20.0, 20.0)), 10, 8),
            Some((0, 0, 10, 8))
        );
        assert_eq!(pixels_of(rect((12.0, 0.0), (20.0, 5.0)), 10, 10), None);
        assert_eq!(pixels_of(rect((3.0, 3.0), (3.0, 6.0)), 10, 10), None);
        assert_eq!(pixels_of(rect((3.0, 3.0), (6.0, 3.0)), 10, 10), None);
    }

    #[test]
    fn pixelate_averages_each_block_and_leaves_the_rest() {
        let mut pixmap = ramp(6, 4);
        pixelate(&mut pixmap, rect((0.0, 0.0), (4.0, 2.0)), 2.0);
        assert_eq!(at(&pixmap, 0, 0), [5, 5, 0, 255]);
        assert_eq!(at(&pixmap, 1, 1), [5, 5, 0, 255]);
        assert_eq!(at(&pixmap, 2, 0), [25, 5, 0, 255]);
        assert_eq!(at(&pixmap, 3, 1), [25, 5, 0, 255]);
        assert_eq!(at(&pixmap, 4, 0), [40, 0, 0, 255]);
        assert_eq!(at(&pixmap, 0, 2), [0, 20, 0, 255]);
    }

    #[test]
    fn pixelate_cuts_the_last_blocks_at_the_rectangle() {
        let mut pixmap = ramp(6, 4);
        pixelate(&mut pixmap, rect((0.0, 0.0), (3.0, 1.0)), 2.0);
        assert_eq!(at(&pixmap, 2, 0), [20, 0, 0, 255]);
        assert_eq!(at(&pixmap, 0, 0), [5, 0, 0, 255]);
        assert_eq!(at(&pixmap, 0, 1), [0, 10, 0, 255]);
    }

    #[test]
    fn blur_evens_out_the_inside_and_leaves_the_outside() {
        let mut pixmap = Pixmap::new(9, 3).unwrap_or_else(|| panic!("empty pixmap"));
        for (i, pixel) in pixmap.data_mut().chunks_mut(RGBA).enumerate() {
            let white = i % 9 == 4;
            pixel.copy_from_slice(&if white {
                [255, 255, 255, 255]
            } else {
                [0, 0, 0, 255]
            });
        }
        blur(&mut pixmap, rect((1.0, 0.0), (8.0, 3.0)), 1.0);
        let middle = at(&pixmap, 4, 1);
        assert!(middle[0] > 0 && middle[0] < 255, "{middle:?}");
        let near = at(&pixmap, 3, 1);
        assert!(near[0] > 0 && near[0] < middle[0], "{near:?}");
        assert_eq!(at(&pixmap, 4, 1)[3], 255);
        assert_eq!(at(&pixmap, 0, 1), [0, 0, 0, 255]);
        assert_eq!(at(&pixmap, 8, 1), [0, 0, 0, 255]);
        let sum: u32 = (1..8).map(|x| u32::from(at(&pixmap, x, 1)[0])).sum();
        assert!(
            (250..=260).contains(&sum),
            "the blur keeps the light: {sum}"
        );
    }

    #[test]
    fn the_pixelate_grid_starts_at_the_rectangle_even_off_the_image() {
        let mut pixmap = ramp(6, 4);
        pixelate(&mut pixmap, rect((-1.0, 0.0), (3.0, 2.0)), 2.0);
        assert_eq!(at(&pixmap, 0, 0), [0, 5, 0, 255]);
        assert_eq!(at(&pixmap, 1, 0), [15, 5, 0, 255]);
        assert_eq!(at(&pixmap, 2, 1), [15, 5, 0, 255]);
        assert_eq!(at(&pixmap, 3, 0), [30, 0, 0, 255]);
    }

    #[test]
    fn huge_blocks_and_radii_cover_the_region_without_failing() {
        let mut pixmap = ramp(6, 4);
        pixelate(&mut pixmap, rect((0.0, 0.0), (4.0, 2.0)), 1e30);
        assert_eq!(at(&pixmap, 0, 0), [15, 5, 0, 255]);
        assert_eq!(at(&pixmap, 3, 1), [15, 5, 0, 255]);
        assert_eq!(at(&pixmap, 4, 0), [40, 0, 0, 255]);
        let mut pixmap = ramp(6, 4);
        blur(&mut pixmap, rect((0.0, 0.0), (4.0, 2.0)), 1e30);
        let (first, last) = (at(&pixmap, 0, 0), at(&pixmap, 3, 1));
        assert!(first[0] > 0 && last[0] < 30, "{first:?} {last:?}");
        assert_eq!(at(&pixmap, 4, 0), [40, 0, 0, 255]);
        let mut pixmap = ramp(6, 4);
        pixelate(&mut pixmap, rect((-1e30, -1e30), (1e30, 1e30)), 3.0);
        assert_eq!(at(&pixmap, 5, 3)[3], 255);
    }

    #[test]
    fn blur_and_pixelate_outside_the_image_change_nothing() {
        let mut pixmap = ramp(4, 4);
        let before = pixmap.clone();
        blur(&mut pixmap, rect((10.0, 10.0), (20.0, 20.0)), 3.0);
        pixelate(&mut pixmap, rect((10.0, 10.0), (20.0, 20.0)), 3.0);
        assert_eq!(pixmap, before);
    }
}
