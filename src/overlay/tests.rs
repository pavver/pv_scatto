//! Behaviour tests of the overlay screen: real egui frames driven through `egui_kittest`.

use anyhow::{Result, anyhow};
use eframe::egui::epaint::Vertex;
use eframe::egui::{
    Color32, CursorIcon, Event, Key, Modifiers, PointerButton, Pos2, Shape, Vec2, pos2, vec2,
};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::guides::{Tint, guide_colour};
use super::selection::{OnRelease, Start, Step};
use super::view::Overlay;
use crate::image::RgbImage;
use crate::test_support::{rect, size};

/// The overlay under test and every step other than `Continue` it returned.
struct Probe {
    overlay: Overlay,
    steps: Vec<Step>,
}

/// A grey image of `width` x `height` pixels.
fn image(width: u32, height: u32) -> Result<RgbImage> {
    RgbImage::new(
        size(width, height),
        vec![128; 3 * size(width, height).area()],
    )
}

/// A harness showing the overlay of `image`, starting as `start`, in a window of `points` at
/// `scale` pixels per point.
fn harness(image: RgbImage, start: Start, points: Vec2, scale: f32) -> Harness<'static, Probe> {
    let probe = Probe {
        overlay: Overlay::new(image, start, Tint::default()),
        steps: Vec::new(),
    };
    Harness::builder()
        .with_size(points)
        .with_pixels_per_point(scale)
        .with_step_dt(1.0 / 60.0)
        .with_context_setup(operator_ui_egui::install_fonts)
        .build_ui_state(
            |ui, probe: &mut Probe| {
                let step = probe.overlay.show(ui);
                if step != Step::Continue {
                    probe.steps.push(step);
                }
            },
            probe,
        )
}

/// The usual screen: 200x100 points, one pixel each.
fn screen() -> Result<Harness<'static, Probe>> {
    Ok(harness(
        image(200, 100)?,
        Start::Draw(OnRelease::Adjust),
        vec2(200.0, 100.0),
        1.0,
    ))
}

fn drag(harness: &mut Harness<'_, Probe>, from: Pos2, to: Pos2) {
    harness.hover_at(from);
    harness.drag_at(from);
    harness.step();
    harness.hover_at(pos2((from.x + to.x) / 2.0, (from.y + to.y) / 2.0));
    harness.step();
    harness.hover_at(to);
    harness.step();
    release(harness, to);
    harness.step();
}

/// Lets go of the primary button at `at`.
fn release(harness: &Harness<'_, Probe>, at: Pos2) {
    harness.event(Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
}

fn click(harness: &Harness<'_, Probe>, at: Pos2, button: PointerButton) {
    for pressed in [true, false] {
        harness.event(Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
}

/// Reports `message` as an error and runs the frames until its toast shows.
fn show_error(harness: &mut Harness<'_, Probe>, message: &str) {
    let ctx = harness.ctx.clone();
    harness
        .state_mut()
        .overlay
        .report_error(&ctx, &anyhow!("{message}"));
    // A new toast needs a sizing frame and a first frame at zero opacity before it is seen.
    harness.run_steps(4);
}

fn press(harness: &mut Harness<'_, Probe>, modifiers: Modifiers, key: Key) {
    harness.key_press_modifiers(modifiers, key);
    harness.step();
}

#[test]
fn with_capture_on_release_letting_go_of_the_drag_takes_the_selection() -> Result<()> {
    let start = Start::Draw(OnRelease::Capture);
    let mut harness = harness(image(200, 100)?, start, vec2(200.0, 100.0), 1.0);
    drag(&mut harness, pos2(10.0, 10.0), pos2(50.0, 30.0));
    let want = rect((10, 10), (50, 30));
    assert_eq!(harness.state().steps, vec![Step::Confirm(want)]);
    Ok(())
}

#[test]
fn g_switches_how_the_guide_lines_get_their_colours() -> Result<()> {
    let mut harness = screen()?;
    harness.hover_at(pos2(50.0, 50.0));
    harness.step();
    assert_eq!(harness.state().overlay.tint(), Tint::Lightness);
    press(&mut harness, Modifiers::NONE, Key::G);
    assert_eq!(harness.state().overlay.tint(), Tint::Hue);
    press(&mut harness, Modifiers::NONE, Key::G);
    assert_eq!(harness.state().overlay.tint(), Tint::Lightness);
    assert!(harness.state().steps.is_empty());
    Ok(())
}

#[test]
fn dragging_draws_a_selection_and_enter_confirms_it() -> Result<()> {
    let mut harness = screen()?;
    drag(&mut harness, pos2(10.0, 10.0), pos2(50.0, 30.0));
    let want = rect((10, 10), (50, 30));
    assert_eq!(harness.state().overlay.selection(), Some(want));
    assert!(harness.state().steps.is_empty());
    press(&mut harness, Modifiers::NONE, Key::Enter);
    assert_eq!(harness.state().steps, vec![Step::Confirm(want)]);
    Ok(())
}

#[test]
fn arrows_move_shift_arrows_resize_and_tab_turns_the_corner() -> Result<()> {
    let mut harness = screen()?;
    drag(&mut harness, pos2(10.0, 10.0), pos2(50.0, 30.0));
    press(&mut harness, Modifiers::NONE, Key::ArrowRight);
    press(&mut harness, Modifiers::NONE, Key::ArrowDown);
    assert_eq!(
        harness.state().overlay.selection(),
        Some(rect((11, 11), (51, 31)))
    );
    press(&mut harness, Modifiers::SHIFT, Key::ArrowRight);
    assert_eq!(
        harness.state().overlay.selection(),
        Some(rect((11, 11), (52, 31)))
    );
    press(&mut harness, Modifiers::NONE, Key::Tab);
    press(&mut harness, Modifiers::SHIFT, Key::ArrowLeft);
    assert_eq!(
        harness.state().overlay.selection(),
        Some(rect((10, 11), (52, 31))),
        "Tab made the bottom-left corner the active one"
    );
    Ok(())
}

#[test]
fn escape_cancels_the_capture() -> Result<()> {
    let mut harness = screen()?;
    drag(&mut harness, pos2(10.0, 10.0), pos2(50.0, 30.0));
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert_eq!(harness.state().steps, vec![Step::Cancel]);
    Ok(())
}

#[test]
fn ctrl_z_and_right_click_discard_then_right_click_cancels() -> Result<()> {
    let mut harness = screen()?;
    drag(&mut harness, pos2(10.0, 10.0), pos2(50.0, 30.0));
    press(&mut harness, Modifiers::COMMAND, Key::Z);
    assert_eq!(harness.state().overlay.selection(), None);
    drag(&mut harness, pos2(10.0, 10.0), pos2(50.0, 30.0));
    click(&harness, pos2(100.0, 80.0), PointerButton::Secondary);
    harness.step();
    assert_eq!(harness.state().overlay.selection(), None);
    assert!(harness.state().steps.is_empty());
    click(&harness, pos2(100.0, 80.0), PointerButton::Secondary);
    harness.step();
    assert_eq!(harness.state().steps, vec![Step::Cancel]);
    Ok(())
}

#[test]
fn a_double_click_inside_the_selection_confirms_it() -> Result<()> {
    let mut harness = screen()?;
    drag(&mut harness, pos2(10.0, 10.0), pos2(50.0, 30.0));
    harness.hover_at(pos2(30.0, 20.0));
    click(&harness, pos2(30.0, 20.0), PointerButton::Primary);
    harness.step();
    click(&harness, pos2(30.0, 20.0), PointerButton::Primary);
    harness.step();
    assert_eq!(
        harness.state().steps,
        vec![Step::Confirm(rect((10, 10), (50, 30)))]
    );
    Ok(())
}

#[test]
fn dragging_the_inside_moves_the_selection() -> Result<()> {
    let mut harness = screen()?;
    drag(&mut harness, pos2(10.0, 10.0), pos2(50.0, 30.0));
    drag(&mut harness, pos2(30.0, 20.0), pos2(40.0, 25.0));
    assert_eq!(
        harness.state().overlay.selection(),
        Some(rect((20, 15), (60, 35)))
    );
    Ok(())
}

#[test]
fn on_a_scale_two_screen_the_selection_counts_device_pixels() -> Result<()> {
    let mut harness = harness(
        image(400, 200)?,
        Start::Draw(OnRelease::Adjust),
        vec2(200.0, 100.0),
        2.0,
    );
    drag(&mut harness, pos2(10.0, 10.0), pos2(50.0, 30.0));
    assert_eq!(
        harness.state().overlay.selection(),
        Some(rect((20, 20), (100, 60)))
    );
    Ok(())
}

#[test]
fn an_error_shows_a_toast_and_keeps_the_overlay() -> Result<()> {
    let mut harness = screen()?;
    show_error(&mut harness, "disk full");
    harness.get_by_label_contains("disk full");
    assert!(harness.state().steps.is_empty());
    Ok(())
}

#[test]
fn a_drag_that_starts_on_the_toast_draws_nothing() -> Result<()> {
    let mut harness = screen()?;
    show_error(&mut harness, "disk full");
    let toast = harness.get_by_label_contains("disk full").rect();
    drag(
        &mut harness,
        toast.center(),
        toast.center() + vec2(-40.0, 30.0),
    );
    assert_eq!(harness.state().overlay.selection(), None);
    Ok(())
}

#[test]
fn a_fixed_frame_follows_a_click_and_enter_takes_it() -> Result<()> {
    let start = Start::Fixed(size(50, 20));
    let mut harness = harness(image(200, 100)?, start, vec2(200.0, 100.0), 1.0);
    assert_eq!(
        harness.state().overlay.selection(),
        Some(rect((75, 40), (124, 59)))
    );
    harness.hover_at(pos2(30.5, 20.5));
    click(&harness, pos2(30.5, 20.5), PointerButton::Primary);
    harness.step();
    press(&mut harness, Modifiers::NONE, Key::Enter);
    assert_eq!(
        harness.state().steps,
        vec![Step::Confirm(rect((5, 10), (54, 29)))]
    );
    Ok(())
}

/// The pointer shape the last frame asked for.
fn cursor(harness: &Harness<'_, Probe>) -> CursorIcon {
    harness.output().platform_output.cursor_icon
}

#[test]
fn only_our_crosshair_shows_except_over_what_a_press_would_grab() -> Result<()> {
    let mut harness = screen()?;
    harness.hover_at(pos2(100.0, 50.0));
    harness.step();
    assert_eq!(cursor(&harness), CursorIcon::None);
    harness.hover_at(pos2(10.0, 10.0));
    harness.drag_at(pos2(10.0, 10.0));
    harness.step();
    harness.hover_at(pos2(50.0, 30.0));
    harness.step();
    assert_eq!(cursor(&harness), CursorIcon::None, "while drawing");
    release(&harness, pos2(50.0, 30.0));
    harness.step();
    harness.step();
    assert_eq!(cursor(&harness), CursorIcon::ResizeNwSe);
    harness.drag_at(pos2(50.0, 30.0));
    harness.step();
    harness.hover_at(pos2(60.0, 40.0));
    harness.step();
    assert_eq!(
        cursor(&harness),
        CursorIcon::None,
        "while dragging a corner"
    );
    release(&harness, pos2(60.0, 40.0));
    harness.step();
    harness.hover_at(pos2(30.0, 20.0));
    harness.step();
    assert_eq!(cursor(&harness), CursorIcon::Move);
    harness.hover_at(pos2(150.0, 80.0));
    harness.step();
    assert_eq!(cursor(&harness), CursorIcon::None);
    Ok(())
}

#[test]
fn over_a_toast_the_pointer_is_not_hidden() -> Result<()> {
    let mut harness = screen()?;
    show_error(&mut harness, "disk full");
    let toast = harness.get_by_label_contains("disk full").rect();
    harness.hover_at(toast.center());
    harness.run_steps(2);
    assert_ne!(cursor(&harness), CursorIcon::None);
    Ok(())
}

/// Every mesh vertex of the last frame.
fn vertices(harness: &Harness<'_, Probe>) -> Vec<Vertex> {
    let shapes = &harness.output().shapes;
    let meshes = shapes.iter().filter_map(|clipped| match &clipped.shape {
        Shape::Mesh(mesh) => Some(mesh.vertices.clone()),
        _ => None,
    });
    meshes.flatten().collect()
}

/// The usual screen with the selection (10, 10)-(50, 30) drawn and the pointer far from it.
fn selected_away() -> Result<Harness<'static, Probe>> {
    let mut harness = screen()?;
    drag(&mut harness, pos2(10.0, 10.0), pos2(50.0, 30.0));
    harness.hover_at(pos2(150.0, 80.0));
    harness.step();
    Ok(harness)
}

#[test]
fn the_frame_lies_just_outside_the_selection_in_a_contrasting_colour() -> Result<()> {
    let harness = selected_away()?;
    let [r, g, b] = guide_colour(Tint::Lightness, [128; 3]);
    let colour = Color32::from_rgb(r, g, b);
    let painted = vertices(&harness);
    for corner in [pos2(9.0, 9.0), pos2(52.0, 9.0), pos2(9.0, 32.0)] {
        let found = painted.iter().any(|v| v.pos == corner && v.color == colour);
        assert!(found, "no frame vertex at {corner:?}");
    }
    Ok(())
}

/// Whether `shape` is a translucent rectangle across the whole 200 x 100 screen, one way or
/// the other, as the bands of a dimming scrim are.
fn is_veil(shape: &Shape) -> bool {
    let Shape::Rect(rect) = shape else {
        return false;
    };
    let across = rect.rect.width() >= 200.0 || rect.rect.height() >= 100.0;
    across && !matches!(rect.fill.a(), 0 | 255)
}

#[test]
fn nothing_dims_the_frozen_screen() -> Result<()> {
    let harness = selected_away()?;
    let shapes = &harness.output().shapes;
    let veils = shapes.iter().filter(|clipped| is_veil(&clipped.shape));
    assert_eq!(veils.count(), 0);
    Ok(())
}
