//! Synthetic scrolling pages the stitching and session tests share: a window that shows a band of
//! a tall page between a fixed header and footer, with a floating button once it has scrolled.

use anyhow::Result;

use super::session::Window;
use crate::image::RgbImage;
use crate::test_support::size;

/// The width of every synthetic frame: four pixels per column segment.
pub const WIDTH: usize = 64;

/// One row of a frame or a page, as RGB bytes.
type Line = Vec<u8>;

/// A pseudo-random byte for `seed`, so every content row differs from every other.
fn noise(seed: u64) -> u8 {
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) as u8
}

/// A row of one colour.
fn plain(rgb: [u8; 3]) -> Line {
    rgb.repeat(WIDTH)
}

/// A row nothing else looks like, from `seed`.
fn unique(seed: u64) -> Line {
    (0..3 * WIDTH as u64)
        .map(|i| noise(seed * 1000 + i))
        .collect()
}

/// Content rows that all differ, with a white blank row every ten rows.
pub fn text(rows: usize) -> Vec<Line> {
    (0..rows)
        .map(|y| match y % 10 {
            9 => plain([255; 3]),
            _ => unique(y as u64 + 1),
        })
        .collect()
}

/// Content rows like short lines of text: colourful only in the left third, white elsewhere,
/// with a blank row every ten rows.
pub fn short_text(rows: usize) -> Vec<Line> {
    text(rows)
        .into_iter()
        .map(|mut line| {
            line[3 * WIDTH / 3..].fill(255);
            line
        })
        .collect()
}

/// Content made of the same 70-row block over and over: a band shows no row twice, but the page
/// does.
pub fn repeated(rows: usize) -> Vec<Line> {
    (0..rows).map(|y| unique(7_000 + (y % 70) as u64)).collect()
}

/// A floating button: a two-coloured patch over the right quarter of a few band rows.
#[derive(Clone, Copy)]
pub struct Button {
    /// Its first row, counted from the top of the band.
    pub row: usize,
    pub rows: usize,
}

/// A window over a tall page: `header` and `footer` rows stay, the band shows `content` from an
/// offset, and the button, if any, floats over the band once the page has scrolled.
pub struct Page {
    pub header: usize,
    pub band: usize,
    pub footer: usize,
    pub content: Vec<Line>,
    pub button: Option<Button>,
    /// The width of a side panel down the left edge that does not scroll, in pixels.
    pub panel: usize,
}

impl Page {
    /// A page of `content` behind a 6-row header and a 5-row footer, showing 60 rows at once.
    pub fn new(content: Vec<Line>) -> Self {
        Self {
            header: 6,
            band: 60,
            footer: 5,
            content,
            button: None,
            panel: 0,
        }
    }

    /// The deepest offset the band can show.
    pub fn bottom(&self) -> usize {
        self.content.len() - self.band
    }

    /// The rows of the window at `offset`.
    fn lines(&self, offset: usize) -> Vec<Line> {
        let header = (0..self.header).map(|y| unique(90_000 + y as u64));
        let footer = (0..self.footer).map(|y| unique(80_000 + y as u64));
        let mut band: Vec<Line> = self.content[offset..offset + self.band].to_vec();
        if let Some(button) = self.button.filter(|_| offset > 0) {
            for (y, line) in band
                .iter_mut()
                .skip(button.row)
                .take(button.rows)
                .enumerate()
            {
                for x in 3 * WIDTH / 4..WIDTH {
                    let colour = if (x + y) % 2 == 0 {
                        [200, 0, 0]
                    } else {
                        [255; 3]
                    };
                    line[3 * x..3 * x + 3].copy_from_slice(&colour);
                }
            }
        }
        let mut lines: Vec<Line> = header.chain(band).chain(footer).collect();
        for (y, line) in lines.iter_mut().enumerate() {
            line[..3 * self.panel].copy_from_slice(&unique(70_000 + y as u64)[..3 * self.panel]);
        }
        lines
    }

    /// The window at `offset`.
    pub fn frame(&self, offset: usize) -> RgbImage {
        image(&self.lines(offset))
    }

    /// What a perfect stitch from `first` down to `last` gives: the header once, the content
    /// between, then the band and footer of the window at `last`.
    pub fn stitched(&self, first: usize, last: usize) -> RgbImage {
        let lines = self.lines(last);
        let header = lines[..self.header].iter();
        let content = self.content[first..last].iter();
        let rest = lines[self.header..].iter();
        image(
            &header
                .chain(content)
                .chain(rest)
                .cloned()
                .collect::<Vec<_>>(),
        )
    }
}

/// An image of `lines`.
pub fn image(lines: &[Line]) -> RgbImage {
    let rgb = lines.concat();
    RgbImage::new(size(WIDTH as u32, lines.len() as u32), rgb)
        .unwrap_or_else(|error| panic!("bad test frame: {error}"))
}

/// A window scrolled by the wheel over a [`Page`], `per_click` rows a click, which records every
/// turn and says stop after `stop_after` turns.
pub struct FakeWindow {
    pub page: Page,
    pub offset: usize,
    pub per_click: usize,
    pub turns: Vec<i32>,
    pub stop_after: Option<usize>,
    /// Rows a click moves after the first turn, when the app speeds up.
    pub later_per_click: Option<usize>,
    /// How many captures after a turn still show the window before it, until a wait.
    pub lag: usize,
    /// The offset the window showed before the last turn, while it lags.
    shown: usize,
    stale: usize,
}

impl FakeWindow {
    pub fn new(page: Page, offset: usize, per_click: usize) -> Self {
        Self {
            page,
            offset,
            per_click,
            turns: Vec::new(),
            stop_after: None,
            later_per_click: None,
            lag: 0,
            shown: offset,
            stale: 0,
        }
    }
}

impl Window for FakeWindow {
    fn capture(&mut self) -> Result<RgbImage> {
        if self.stale > 0 {
            self.stale -= 1;
            return Ok(self.page.frame(self.shown));
        }
        self.shown = self.offset;
        Ok(self.page.frame(self.offset))
    }

    fn scroll(&mut self, clicks: i32) -> Result<()> {
        let per_click = match self.turns.is_empty() {
            true => self.per_click,
            false => self.later_per_click.unwrap_or(self.per_click),
        };
        self.turns.push(clicks);
        self.stale = self.lag;
        let moved = self.offset as i64 + i64::from(clicks) * per_click as i64;
        self.offset = moved.clamp(0, self.page.bottom() as i64) as usize;
        Ok(())
    }

    fn stopped(&self) -> bool {
        self.stop_after
            .is_some_and(|turns| self.turns.len() >= turns)
    }

    fn wait(&mut self) {
        self.stale = 0;
    }
}
