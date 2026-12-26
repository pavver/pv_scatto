//! Running a pv_scatto window: eframe with the design system's fonts and theme, and the toast
//! that says what an action in it did.

use anyhow::{Result, anyhow};
use eframe::egui;
use operator_ui_egui::components::toast::{Toasts, Tone};
use operator_ui_egui::{Theme, apply, install_fonts};

use crate::install::APP_ID;

/// Which theme a window takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shade {
    /// Always dark: the fullscreen screens over a frozen capture.
    Dark,
    /// Dark unless the desktop is light.
    System,
}

/// Runs `app` in a window made as `options` say, in the theme `shade` picks, until it closes;
/// `what` names the window in the error when it cannot open.
pub fn run(
    options: eframe::NativeOptions,
    app: impl eframe::App + 'static,
    what: &str,
    shade: Shade,
) -> Result<()> {
    eframe::run_native(
        APP_ID,
        options,
        Box::new(move |cc| {
            install_fonts(&cc.egui_ctx);
            let dark = is_dark(shade, cc.egui_ctx.system_theme());
            apply(&cc.egui_ctx, &Theme::operator(dark));
            Ok(Box::new(app))
        }),
    )
    .map_err(|error| anyhow!("cannot open {what} window: {error}"))
}

/// Whether a window in `shade` is dark on a desktop whose theme is `system`, if it says.
fn is_dark(shade: Shade, system: Option<egui::Theme>) -> bool {
    shade == Shade::Dark || system != Some(egui::Theme::Light)
}

/// Says in a toast what an action did, or why it failed.
pub fn tell(toasts: &mut Toasts, done: Result<String>) {
    match done {
        Ok(text) => toasts.message(Tone::Success, text),
        Err(error) => toasts.message(Tone::Error, format!("{error:#}")),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_light_desktop_lights_a_window_that_follows_it() {
        let light = Some(egui::Theme::Light);
        assert!(is_dark(Shade::Dark, light));
        assert!(!is_dark(Shade::System, light));
        assert!(is_dark(Shade::System, Some(egui::Theme::Dark)));
        assert!(is_dark(Shade::System, None));
    }

    #[test]
    fn a_result_shows_as_one_toast_either_way() {
        let mut toasts = Toasts::default();
        tell(&mut toasts, Ok("done".to_owned()));
        tell(&mut toasts, Err(anyhow!("boom")));
        assert_eq!(toasts.open().len(), 2);
    }
}
