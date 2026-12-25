//! pv_scatto: a screenshot tool for KDE Plasma on Wayland, inspired by FastStone Capture.

pub mod capture;
pub mod clipboard;
pub mod export;
pub mod geometry;
pub mod image;
pub mod install;
pub mod kwin;
pub mod mode;
pub mod notify;
pub mod overlay;
pub mod pixel;
pub mod save;
pub mod shortcuts;
pub mod state;
pub mod tray;

#[cfg(test)]
mod test_support;
