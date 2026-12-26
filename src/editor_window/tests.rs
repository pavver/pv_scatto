//! Behaviour tests of the editor window: real egui frames driven through `egui_kittest`.

use anyhow::{Context as _, Result};
use eframe::egui::{
    Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, Role, TouchPhase,
    ViewportEvent, ViewportId, pos2, vec2,
};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::App;
use super::editor::Editor;
use super::file_question::{FileAsk, FileQuestion};
use super::icons::Icons;
use super::session::{Opened, Outputs, Session};
use super::tool::Tool;
use crate::editor::annotation::Kind;
use crate::editor::document::Document;
use crate::editor::fixtures::plain;
use crate::editor::fonts::Fonts;
use crate::editor::style::Color;
use crate::test_support::{Stub, scratch, stub_server};

/// A window on a 200x100 grey capture, saving into the scratch folder `dir`.
fn window(dir: &str) -> Result<Harness<'static, App>> {
    let outputs = Outputs {
        folder: scratch(dir)?,
        server: stub_server(Stub::Ready)?,
        encoding: crate::output::format::Encoding::default(),
    };
    let opened = Opened::capture(Document::new(plain(200, 100, [128, 128, 128])));
    let editor = Editor::new(Session::new(opened, outputs), Fonts::system());
    let app = App::new(editor, Icons::load()?);
    let mut harness = Harness::builder()
        .with_size(vec2(1000.0, 700.0))
        .with_step_dt(1.0 / 60.0)
        .with_context_setup(operator_ui_egui::install_fonts)
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    harness.run_steps(3);
    Ok(harness)
}

/// Where the image point `at` is on screen.
fn screen(harness: &Harness<'_, App>, at: Pos2) -> Result<Pos2> {
    let frame = harness.state().editor.frame.context("no frame yet")?;
    Ok(frame.to_screen(at))
}

fn button(harness: &Harness<'_, App>, at: Pos2, pressed: bool) {
    harness.event(Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    });
}

/// Drags on the canvas between two image points.
fn drag(harness: &mut Harness<'_, App>, from: Pos2, to: Pos2) -> Result<()> {
    let (from, to) = (screen(harness, from)?, screen(harness, to)?);
    harness.hover_at(from);
    harness.step();
    button(harness, from, true);
    harness.step();
    harness.hover_at(pos2((from.x + to.x) / 2.0, (from.y + to.y) / 2.0));
    harness.step();
    harness.hover_at(to);
    harness.step();
    button(harness, to, false);
    harness.run_steps(2);
    Ok(())
}

fn key(harness: &mut Harness<'_, App>, modifiers: Modifiers, key: Key) {
    harness.key_press_modifiers(modifiers, key);
    harness.run_steps(2);
}

/// Picks the Text tool, clicks at the image point `at` and types `text` into the new text.
fn type_new_text(harness: &mut Harness<'_, App>, at: Pos2, text: &str) -> Result<()> {
    key(harness, Modifiers::NONE, Key::F1);
    let at = screen(harness, at)?;
    harness.hover_at(at);
    harness.step();
    button(harness, at, true);
    button(harness, at, false);
    harness.run_steps(4);
    harness.event(Event::Text(text.to_owned()));
    harness.run_steps(2);
    Ok(())
}

fn objects(harness: &Harness<'_, App>) -> usize {
    harness.state().editor.document().objects().len()
}

#[test]
fn a_function_key_picks_a_tool_a_drag_draws_and_ctrl_z_undoes() -> Result<()> {
    let mut harness = window("window-draw")?;
    key(&mut harness, Modifiers::NONE, Key::F4);
    assert_eq!(harness.state().editor.tool, Tool::Rectangle);
    drag(&mut harness, pos2(20.0, 20.0), pos2(120.0, 80.0))?;
    assert_eq!(objects(&harness), 1);
    let kind = &harness.state().editor.document().objects()[0]
        .annotation
        .kind;
    assert!(matches!(kind, Kind::Rectangle(_)), "{kind:?}");
    key(&mut harness, Modifiers::COMMAND, Key::Z);
    assert_eq!(objects(&harness), 0);
    key(&mut harness, Modifiers::COMMAND, Key::Y);
    assert_eq!(objects(&harness), 1);
    Ok(())
}

#[test]
fn a_toolbar_button_picks_its_tool_and_the_panel_follows() -> Result<()> {
    let mut harness = window("window-toolbar")?;
    harness.get_by_label("Arrow (F3)").click();
    harness.run_steps(2);
    assert_eq!(harness.state().editor.tool, Tool::Arrow);
    assert!(
        harness.query_all_by_label("End").next().is_some(),
        "the arrow's head choices show"
    );
    drag(&mut harness, pos2(10.0, 50.0), pos2(150.0, 50.0))?;
    assert!(harness.query_by_label("Selected arrow").is_some());
    Ok(())
}

#[test]
fn a_click_with_the_text_tool_types_a_text_into_the_image() -> Result<()> {
    let mut harness = window("window-text")?;
    type_new_text(&mut harness, pos2(30.0, 30.0), "Hi there")?;
    assert_eq!(
        objects(&harness),
        0,
        "the text is not in the document while typed"
    );
    key(&mut harness, Modifiers::NONE, Key::Escape);
    assert_eq!(objects(&harness), 1);
    let Kind::Text(text) = &harness.state().editor.document().objects()[0]
        .annotation
        .kind
    else {
        anyhow::bail!("not a text");
    };
    assert_eq!(text.content, "Hi there");
    Ok(())
}

#[test]
fn closing_with_something_unsaved_asks_first() -> Result<()> {
    let mut harness = window("window-close")?;
    harness
        .input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
    harness.run_steps(4);
    assert!(
        harness.state().asking,
        "a fresh capture is not kept anywhere yet"
    );
    key(&mut harness, Modifiers::NONE, Key::F4);
    assert_eq!(
        harness.state().editor.tool,
        Tool::Select,
        "keys wait while the dialog asks"
    );
    harness.get_by_label("Close without saving").click();
    harness.run_steps(2);
    assert!(harness.state().closing);
    Ok(())
}

#[test]
fn ctrl_c_copies_the_image_and_says_so() -> Result<()> {
    let mut harness = window("window-copy")?;
    harness.event(Event::Copy);
    harness.run_steps(4);
    assert!(!harness.state().editor.session.would_lose());
    assert!(
        harness
            .query_by_label_contains("Copied to the clipboard")
            .is_some()
    );
    Ok(())
}

#[test]
fn the_text_colour_and_font_come_from_the_panel_pickers() -> Result<()> {
    let mut harness = window("window-pickers")?;
    harness.state_mut().editor.families = vec!["Alpha Sans".to_owned(), "Beta Serif".to_owned()];
    key(&mut harness, Modifiers::NONE, Key::F1);
    harness
        .get_by_role_and_label(Role::Button, "Colour")
        .click();
    harness.run_steps(3);
    harness.get_by_label("#0078ff").click();
    harness.run_steps(2);
    let look = harness.state().editor.looks.get(Tool::Text);
    assert_eq!(look.color, Color::rgb(0, 120, 255));
    harness
        .get_by_role_and_label(Role::Button, "Colour")
        .click();
    harness.run_steps(3);
    let family = look.font.family.clone();
    harness.get_by_role_and_label(Role::Button, &family).click();
    harness.run_steps(3);
    harness.event(Event::Text("serif".to_owned()));
    harness.run_steps(2);
    assert!(
        harness.query_by_label("Alpha Sans").is_none(),
        "the filter hides it"
    );
    harness.get_by_label("Beta Serif").click();
    harness.run_steps(2);
    let look = harness.state().editor.looks.get(Tool::Text);
    assert_eq!(look.font.family, "Beta Serif");
    Ok(())
}

#[test]
fn save_as_writes_where_the_file_chooser_answers_as_a_png() -> Result<()> {
    let mut harness = window("window-save-as")?;
    let dir = scratch("window-save-as-chosen")?;
    std::fs::create_dir_all(&dir)?;
    let chosen = dir.join("picked");
    let ctx = harness.ctx.clone();
    let answer = chosen.clone();
    harness.state_mut().file = Some((
        FileAsk::SaveAs,
        FileQuestion::ask(&ctx, move || Ok(Some(answer))),
    ));
    for _ in 0..100 {
        harness.step();
        if harness.state().file.is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let saved = chosen.with_extension("png");
    assert!(saved.is_file(), "{} is saved", saved.display());
    assert!(!harness.state().editor.session.would_lose());
    harness.state_mut().file = Some((
        FileAsk::SaveAs,
        FileQuestion::ask(&ctx, || Err(anyhow::anyhow!("no portal"))),
    ));
    harness.run_steps(1);
    std::thread::sleep(std::time::Duration::from_millis(50));
    harness.run_steps(4);
    assert!(
        harness
            .query_by_label_contains("Cannot save: no portal")
            .is_some()
    );
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn a_middle_drag_pans_and_ctrl_wheel_zooms_about_the_pointer() -> Result<()> {
    let mut harness = window("window-view")?;
    let spot = pos2(100.0, 50.0);
    let at = screen(&harness, spot)?;
    harness.hover_at(at);
    harness.step();
    let to = at + vec2(40.0, 10.0);
    harness.event(Event::PointerButton {
        pos: at,
        button: PointerButton::Middle,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    harness.step();
    harness.hover_at(to);
    harness.step();
    harness.event(Event::PointerButton {
        pos: to,
        button: PointerButton::Middle,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    harness.run_steps(2);
    let moved = screen(&harness, spot)?;
    assert!(
        moved.distance(to) < 0.5,
        "{moved:?} follows the drag to {to:?}"
    );
    let before = harness.state().editor.frame.context("no frame")?.scale();
    harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, 3.0),
        modifiers: Modifiers::COMMAND,
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
    });
    harness.run_steps(20);
    let after = harness.state().editor.frame.context("no frame")?.scale();
    assert!(after > before, "{after} > {before}");
    let stays = screen(&harness, spot)?;
    assert!(
        stays.distance(to) < 0.5,
        "{stays:?} stays under the pointer at {to:?}"
    );
    Ok(())
}

#[test]
fn a_double_click_on_a_text_with_select_edits_it() -> Result<()> {
    let mut harness = window("window-edit-text")?;
    type_new_text(&mut harness, pos2(30.0, 30.0), "Hi")?;
    key(&mut harness, Modifiers::NONE, Key::Escape);
    key(&mut harness, Modifiers::NONE, Key::Escape);
    key(&mut harness, Modifiers::NONE, Key::Escape);
    assert_eq!(harness.state().editor.tool, Tool::Select);
    let inside = screen(&harness, pos2(34.0, 40.0))?;
    harness.hover_at(inside);
    harness.step();
    for _ in 0..2 {
        button(&harness, inside, true);
        harness.step();
        button(&harness, inside, false);
        harness.step();
    }
    harness.run_steps(3);
    assert!(
        harness.state().editor.draft.is_some(),
        "typing into the text again"
    );
    Ok(())
}

#[test]
fn a_typed_hex_colour_is_taken_once_entered() -> Result<()> {
    let mut harness = window("window-hex")?;
    key(&mut harness, Modifiers::NONE, Key::F1);
    let before = harness.state().editor.looks.get(Tool::Text).color;
    harness
        .get_by_role_and_label(Role::Button, "Colour")
        .click();
    harness.run_steps(3);
    harness
        .get_by_role_and_label(Role::TextInput, "Hex")
        .focus();
    harness.run_steps(2);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.event(Event::Text("#00ff00".to_owned()));
    harness.run_steps(2);
    let typing = harness.state().editor.looks.get(Tool::Text).color;
    assert_eq!(typing, before, "nothing changes while typing");
    harness.key_press(Key::Enter);
    harness.run_steps(2);
    let entered = harness.state().editor.looks.get(Tool::Text).color;
    assert_eq!(entered, Color::rgb(0, 255, 0));
    Ok(())
}

#[test]
fn the_image_menu_rotates_and_a_dialog_applies_its_numbers() -> Result<()> {
    let mut harness = window("window-image-menu")?;
    harness.get_by_label("Image").click();
    harness.run_steps(4);
    harness.get_by_label("Rotate right").click();
    harness.run_steps(30);
    let size = harness.state().editor.document().base().size();
    assert_eq!((size.width(), size.height()), (100, 200));
    harness.get_by_label("Image").click();
    harness.run_steps(4);
    harness.get_by_label("Canvas size...").click();
    harness.run_steps(30);
    assert!(
        harness.state().editor.form.is_some(),
        "the dialog asks for the margins"
    );
    key(&mut harness, Modifiers::NONE, Key::F4);
    assert_eq!(
        harness.state().editor.tool,
        Tool::Select,
        "keys wait for the dialog"
    );
    harness.get_by_label("Apply").click();
    harness.run_steps(4);
    let size = harness.state().editor.document().base().size();
    assert_eq!((size.width(), size.height()), (140, 240));
    assert!(harness.state().editor.form.is_none());
    Ok(())
}

#[test]
fn a_finished_job_says_how_it_ended() -> Result<()> {
    let mut harness = window("window-jobs")?;
    let editor = &mut harness.state_mut().editor;
    editor.jobs.push(super::file_question::Job {
        failure: "Cannot print",
        work: Box::new(|| Err(anyhow::anyhow!("no printer"))),
    });
    editor.jobs.push(super::file_question::Job {
        failure: "Cannot email",
        work: Box::new(|| Ok("Sent".to_owned())),
    });
    for _ in 0..100 {
        harness.step();
        if harness.state().running.is_empty() && harness.state().editor.jobs.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    harness.run_steps(2);
    assert!(
        harness
            .query_by_label_contains("Cannot print: no printer")
            .is_some()
    );
    assert!(harness.query_by_label_contains("Sent").is_some());
    Ok(())
}
