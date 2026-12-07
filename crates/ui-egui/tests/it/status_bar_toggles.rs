//! The drafting toggles on the status bar are transparent, as F7-F12 are: clicking Grid or Snap
//! while drawing a line changes the setting and leaves LINE running (#1108).

use cadcraft_engine::doc::{Drawing, EntityKind, Space};
use cadcraft_engine::geom::Vec2;
use cadcraft_engine::{Input, Session};
use cadcraft_ui_egui::{CadApp, Services};
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

fn harness() -> Harness<'static, CadApp> {
    let mut session = Session::empty();
    session.open_drawing(Drawing::new_imperial(), "Status bar toggles", None);
    let app = CadApp::new(session, Services::default());
    let mut h = Harness::builder().with_context_setup(cadcraft_ui_egui::framework::install_headless).with_size(vec2(1600.0, 1000.0)).build_ui_state(
        |ui, app: &mut CadApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        app,
    );
    h.run_steps(3);
    h
}

fn running(h: &Harness<'_, CadApp>) -> Option<String> {
    h.state().session.running.as_ref().map(|r| r.id.clone())
}

#[test]
fn clicking_grid_and_snap_on_the_status_bar_keeps_line_running() {
    let mut h = harness();
    let (grid, snap) = (h.state().session.settings.gridmode, h.state().session.settings.snapmode);
    {
        let s = &mut h.state_mut().session;
        s.start("line").unwrap();
        s.input(Input::Point(Vec2::new(0.0, 0.0))).unwrap();
    }
    h.run_steps(2);
    h.get_by_label("Grid (F7)").click();
    h.run_steps(2);
    h.get_by_label("Snap Mode (F9)").click();
    h.run_steps(2);
    assert_eq!(h.state().session.settings.gridmode, !grid);
    assert_eq!(h.state().session.settings.snapmode, !snap);
    assert_eq!(running(&h).as_deref(), Some("line"));
    h.state_mut().session.input(Input::Point(Vec2::new(10.0, 0.0))).unwrap();
    let lines: Vec<_> = h
        .state()
        .session
        .state()
        .unwrap()
        .doc
        .space(&Space::Model)
        .unwrap()
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Line(l) => Some((l.a.xy(), l.b.xy())),
            _ => None,
        })
        .collect();
    assert_eq!(lines, vec![(Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0))]);
}

/// Resting the pointer on a drafting toggle shows its name and what it does, so a toggle can be
/// told apart by more than its icon.
#[test]
fn resting_on_a_toggle_shows_what_it_does() {
    let mut h = harness();
    h.get_by_label("Object Snap (F3)").hover();
    h.run_steps(8);
    assert!(h.query_by_label_contains("exact points of objects").is_some(), "the Object Snap toggle's hover text says what it does");
    h.get_by_label("Ortho Mode (F8)").hover();
    h.run_steps(8);
    assert!(h.query_by_label_contains("horizontal and vertical").is_some(), "the Ortho toggle's hover text says what it does");
}

/// The arrow beside Object Snap lists the running snaps; checking Midpoint turns it on, and
/// turns running snaps on when they were off (F3), without cancelling the running command.
#[test]
fn the_object_snap_menu_turns_midpoint_on() {
    use cadcraft_engine::snap::mode;
    let mut h = harness();
    {
        let s = &mut h.state_mut().session;
        s.settings.osmode = mode::END | mode::OFF;
        s.start("line").unwrap();
    }
    h.run_steps(2);
    h.get_by_label("Object Snap Modes").click();
    h.run_steps(2);
    h.get_by_label("Midpoint").click();
    h.run_steps(2);
    let osmode = h.state().session.settings.osmode;
    assert!(osmode & mode::MID != 0, "Midpoint is on");
    assert!(osmode & mode::END != 0, "the snaps already on stay on");
    assert_eq!(osmode & mode::OFF, 0, "running snaps are on again");
    assert_eq!(running(&h).as_deref(), Some("line"));
}
