//! The layout tabs as AutoCAD has them: rename in place (double-click or F2), the Move or Copy
//! dialog, and the keyboard (Enter switches, Shift+F10 opens the tab menu).

use cadcraft_engine::Session;
use cadcraft_engine::doc::Space;
use cadcraft_ui_egui::{CadApp, Services};
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, PointerButton, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

fn harness() -> Harness<'static, CadApp> {
    let mut app = CadApp::new(Session::default(), Services::default());
    app.run("new", serde_json::json!({})).unwrap();
    app.ui.start_tab = false;
    let mut h = Harness::builder()
        .with_context_setup(cadcraft_ui_egui::framework::install_headless)
        .with_size(vec2(1600.0, 900.0))
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(
            |ui, app: &mut CadApp| {
                app.logic(&ui.ctx().clone());
                app.ui(ui);
            },
            app,
        );
    h.run_steps(5);
    h
}

/// The layout names in tab order.
fn tabs(h: &Harness<'_, CadApp>) -> Vec<String> {
    let mut ls: Vec<_> = h.state().session.doc().unwrap().layouts.iter().map(|l| (l.tab_order, l.name.clone())).collect();
    ls.sort();
    ls.into_iter().map(|(_, n)| n).collect()
}

fn space(h: &Harness<'_, CadApp>) -> Space {
    h.state().session.state().unwrap().space.clone()
}

fn double_click_tab(h: &mut Harness<'_, CadApp>, name: &str) {
    // Past egui's double-click time first: clicks of an earlier double-click would make these
    // a third and fourth click, not a new double-click.
    h.run_steps(30);
    let pos = h.get_by_role_and_label(Role::Tab, name).rect().center();
    h.event(Event::PointerMoved(pos));
    h.run_steps(2);
    for _ in 0..2 {
        for pressed in [true, false] {
            h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
            h.run_steps(1);
        }
    }
    h.run_steps(3);
}

fn press(h: &mut Harness<'_, CadApp>, key: Key) {
    h.key_press(key);
    h.run_steps(3);
}

fn type_text(h: &mut Harness<'_, CadApp>, text: &str) {
    h.event(Event::Text(text.into()));
    h.run_steps(2);
}

fn field_open(h: &Harness<'_, CadApp>) -> bool {
    h.query_by_label("Layout name").is_some()
}

fn focus_tab(h: &mut Harness<'_, CadApp>, name: &str) {
    h.get_by_role_and_label(Role::Tab, name).focus();
    h.run_steps(3);
}

#[test]
fn double_click_renames_in_place_and_enter_commits() {
    let mut h = harness();
    double_click_tab(&mut h, "Layout1");
    assert!(field_open(&h));
    // The current name is selected, so typing replaces it.
    type_text(&mut h, "Plan");
    press(&mut h, Key::Enter);
    assert_eq!(tabs(&h), ["Plan", "Layout2"]);
    assert!(!field_open(&h));
    assert!(h.state().session.running.is_none(), "Enter must not reach the command line");
}

#[test]
fn escape_leaves_the_name_and_clicking_elsewhere_commits() {
    let mut h = harness();
    double_click_tab(&mut h, "Layout1");
    type_text(&mut h, "Plan");
    press(&mut h, Key::Escape);
    assert_eq!(tabs(&h), ["Layout1", "Layout2"]);
    assert!(!field_open(&h));

    double_click_tab(&mut h, "Layout1");
    type_text(&mut h, "Plan");
    h.get_by_role_and_label(Role::Tab, "Layout2").click();
    h.run_steps(3);
    assert_eq!(tabs(&h), ["Plan", "Layout2"]);
    assert!(!field_open(&h));
}

#[test]
fn a_refused_name_keeps_the_field_open_with_the_reason() {
    let mut h = harness();
    for (bad, reason) in [("a/b", "invalid layout name"), ("Layout2", "already exists"), (" ", "name is empty")] {
        double_click_tab(&mut h, "Layout1");
        type_text(&mut h, bad);
        press(&mut h, Key::Enter);
        assert!(field_open(&h), "{bad:?}");
        // The command line's history repeats it, so there may be more than one.
        assert!(h.query_all_by_label_contains(reason).next().is_some(), "{bad:?} must say {reason:?}");
        assert_eq!(tabs(&h), ["Layout1", "Layout2"]);
        press(&mut h, Key::Escape);
        assert!(!field_open(&h), "{bad:?}");
    }
}

#[test]
fn the_model_tab_cannot_be_renamed() {
    let mut h = harness();
    double_click_tab(&mut h, "Model");
    assert!(!field_open(&h));
    focus_tab(&mut h, "Model");
    press(&mut h, Key::F2);
    assert!(!field_open(&h));
}

#[test]
fn keyboard_switches_renames_and_opens_the_menu() {
    let mut h = harness();
    focus_tab(&mut h, "Layout2");
    press(&mut h, Key::Enter);
    assert_eq!(space(&h), Space::Paper("Layout2".into()));
    assert!(h.state().session.running.is_none());

    let history = h.state().cmd.expanded;
    focus_tab(&mut h, "Layout2");
    press(&mut h, Key::F2);
    assert!(field_open(&h));
    assert_eq!(h.state().cmd.expanded, history, "F2 on a tab is not the history toggle");
    type_text(&mut h, "Sheet");
    press(&mut h, Key::Enter);
    assert_eq!(tabs(&h), ["Layout1", "Sheet"]);

    focus_tab(&mut h, "Sheet");
    h.key_press_modifiers(Modifiers::SHIFT, Key::F10);
    h.run_steps(5);
    assert!(h.query_by_label("Move or Copy...").is_some(), "the tab menu");
    // The focus is in the menu, and Escape gives it back to the tab.
    assert!(!h.get_by_role_and_label(Role::Tab, "Sheet").is_focused());
    press(&mut h, Key::Escape);
    assert!(h.query_by_label("Move or Copy...").is_none());
    assert!(h.get_by_role_and_label(Role::Tab, "Sheet").is_focused());
}

fn open_move_or_copy(h: &mut Harness<'_, CadApp>, name: &str) {
    h.get_by_role_and_label(Role::Tab, name).click_secondary();
    h.run_steps(5);
    h.get_by_label("Move or Copy...").click();
    h.run_steps(5);
}

#[test]
fn move_or_copy_moves_and_copies_before_the_chosen_layout() {
    let mut h = harness();
    open_move_or_copy(&mut h, "Layout2");
    h.get_by_role_and_label(Role::RadioButton, "Layout1").click();
    h.run_steps(3);
    h.get_by_label("OK").click();
    h.run_steps(3);
    assert_eq!(tabs(&h), ["Layout2", "Layout1"]);
    assert!(h.query_by_label("OK").is_none(), "the dialog closed");

    open_move_or_copy(&mut h, "Layout2");
    h.get_by_role_and_label(Role::RadioButton, "(move to end)").click();
    h.run_steps(3);
    h.get_by_label("OK").click();
    h.run_steps(3);
    assert_eq!(tabs(&h), ["Layout1", "Layout2"]);

    open_move_or_copy(&mut h, "Layout2");
    h.get_by_role_and_label(Role::RadioButton, "Copy").click();
    h.run_steps(3);
    h.get_by_role_and_label(Role::RadioButton, "Layout1").click();
    h.run_steps(3);
    h.get_by_label("OK").click();
    h.run_steps(3);
    assert_eq!(tabs(&h), ["Layout2 (2)", "Layout1", "Layout2"]);
}

#[test]
fn move_or_copy_cancel_and_escape_change_nothing() {
    let mut h = harness();
    for escape in [false, true] {
        open_move_or_copy(&mut h, "Layout2");
        h.get_by_role_and_label(Role::RadioButton, "Layout1").click();
        h.run_steps(3);
        if escape {
            press(&mut h, Key::Escape);
        } else {
            h.get_by_label("Cancel").click();
            h.run_steps(3);
        }
        assert!(h.query_by_label("OK").is_none());
        assert_eq!(tabs(&h), ["Layout1", "Layout2"]);
    }
}
