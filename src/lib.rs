//! pv_scatto: a screenshot tool for KDE Plasma on Wayland, inspired by FastStone Capture.

pub mod capture;
pub mod clipboard;
pub mod colour;
pub mod detached;
pub mod editor;
pub mod editor_window;
pub mod export;
pub mod fake_input;
pub mod geometry;
pub mod handoff;
pub mod icon;
pub mod image;
pub mod install;
pub mod kwin;
pub mod launcher;
pub mod mode;
pub mod notify;
pub mod output;
pub mod overlay;
pub mod pixel;
pub mod portal;
pub mod record;
pub mod save;
pub mod scroll;
pub mod settings;
pub mod shortcuts;
pub mod state;
pub mod tools;
pub mod trash;
pub mod tray;
pub mod upgrade;
pub mod window;

#[cfg(test)]
mod test_support;
