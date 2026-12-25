//! pv_scatto: a screenshot tool for KDE Plasma on Wayland, inspired by FastStone Capture.

pub mod clipboard;
pub mod export;
pub mod geometry;
pub mod image;
pub mod kwin;
pub mod overlay;
pub mod pixel;
pub mod save;

#[cfg(test)]
mod test_support;
