//! What the layout tabs do beyond switching: rename in place (double-click or F2), the tab menu
//! from the keyboard (Shift+F10) and the Move or Copy dialog. Changes go through the `layout`
//! commands.

use egui::{Key, Modifiers, RichText, vec2};
use serde_json::json;

use crate::CadApp;
use crate::theme::Tokens;

/// The narrowest the rename field gets.
pub(crate) const FIELD_WIDTH: f32 = 120.0;

#[derive(Default)]
pub(crate) struct State {
    rename: Option<Rename>,
    move_copy: Option<MoveCopy>,
    /// The tab menu opened from the keyboard: its tab, and for how many frames its first item
    /// still asks for the focus.
    key_menu: Option<(egui::Id, u8)>,
    /// The tab that gets the keyboard focus back after a rename started with F2.
    refocus: Option<String>,
    /// The last change reported on the status bar, which announces it.
    pub(crate) announced: Option<String>,
}

struct Rename {
    doc: Option<u64>,
    from: String,
    text: String,
    /// Why the last name was refused.
    error: Option<String>,
    /// The field still has to take the focus and select its text.
    fresh: bool,
    by_key: bool,
}

struct MoveCopy {
    doc: Option<u64>,
    from: String,
    copy: bool,
    /// The layout it goes in front of; `None` is the end.
    before: Option<String>,
    error: Option<String>,
    fresh: bool,
}

fn active_doc(app: &CadApp) -> Option<u64> {
    app.session.docs.get(app.session.active).map(|d| d.uid)
}

fn announce(app: &mut CadApp, message: String) {
    app.layout_tabs.announced = Some(message.clone());
    app.set_status(message);
}

/// Whether layout `name`'s tab is being renamed. A rename left over from another drawing ends.
pub(crate) fn renaming(app: &mut CadApp, name: &str) -> bool {
    let doc = active_doc(app);
    if app.layout_tabs.rename.as_ref().is_some_and(|r| r.doc != doc) {
        app.layout_tabs.rename = None;
    }
    app.layout_tabs.rename.as_ref().is_some_and(|r| r.from == name)
}

/// A layout tab's own input, beyond the click that switches to it: rename and the tab menu.
/// `model` is the Model tab, which cannot be renamed.
pub(crate) fn tab(app: &mut CadApp, resp: &egui::Response, name: &str, model: bool) {
    if app.layout_tabs.refocus.as_deref() == Some(name) {
        app.layout_tabs.refocus = None;
        resp.request_focus();
    }
    let by_key = resp.has_focus() && resp.ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F2));
    if !model && (by_key || resp.double_clicked()) {
        app.layout_tabs.rename =
            Some(Rename { doc: active_doc(app), from: name.to_string(), text: name.to_string(), error: None, fresh: true, by_key });
        resp.ctx.request_repaint();
    }
    menu(app, resp, name);
}

/// The tab menu: on right-click, or on Shift+F10 while the tab has the keyboard focus.
fn menu(app: &mut CadApp, resp: &egui::Response, name: &str) {
    let asked = resp.has_focus() && resp.ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::F10));
    if asked {
        app.layout_tabs.key_menu = Some((resp.id, 2));
    }
    let mine = app.layout_tabs.key_menu.filter(|(id, _)| *id == resp.id);
    // A right-click takes over from a menu opened by keyboard.
    let Some((_, focus_frames)) = mine.filter(|_| !resp.secondary_clicked()) else {
        if mine.is_some() {
            app.layout_tabs.key_menu = None;
        }
        crate::shortcut_menus::attach(app, resp, |app| crate::shortcut_menus::layout_tab_entries(app, name));
        return;
    };
    let groups = crate::shortcut_menus::layout_tab_entries(app, name);
    let mut clicked = None;
    // Under the tab, not at the pointer, which may be anywhere.
    egui::Popup::menu(resp).open_memory(asked.then_some(egui::SetOpenCommand::Bool(true))).show(|ui| {
        let first = crate::context_menu::groups_ui(ui, &groups, &mut clicked);
        if focus_frames > 0
            && let Some(first) = first
        {
            ui.memory_mut(|m| m.request_focus(first));
            ui.ctx().request_repaint();
        }
    });
    let open = egui::Popup::is_id_open(&resp.ctx, egui::Popup::default_response_id(resp));
    if open && clicked.is_none() {
        app.layout_tabs.key_menu = Some((resp.id, focus_frames.saturating_sub(1)));
    } else {
        app.layout_tabs.key_menu = None;
        // Closed without a choice (Escape): the tab has the keyboard again.
        if clicked.is_none() && resp.ctx.memory(|m| m.focused().is_none()) {
            resp.request_focus();
        }
    }
    if let Some(id) = clicked {
        crate::shortcut_menus::choose(app, &resp.ctx, &id);
    }
}

/// The text field in place of the tab being renamed. Enter and clicking elsewhere commit, Escape
/// cancels. A name refused on Enter keeps the field open with the reason.
pub(crate) fn rename_field(app: &mut CadApp, ui: &mut egui::Ui, rect: egui::Rect) {
    let Some(mut r) = app.layout_tabs.rename.take() else { return };
    let t = Tokens::get();
    let id = egui::Id::unique("cc_layout_rename");
    // A new field starts with no undo history from the one before.
    if r.fresh {
        let mut s = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        s.clear_undoer();
        s.store(ui.ctx(), id);
    }
    let out = ui
        .scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            egui::TextEdit::singleline(&mut r.text).id(id).desired_width(rect.width() - 8.0).show(ui)
        })
        .inner;
    let response = out.response.response.clone();
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(crate::tl!("Layout name")));
    if let Some(error) = &r.error {
        egui::Area::new(id.with("error"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(rect.left_top() - vec2(0.0, 4.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    let shown = ui.label(RichText::new(error.as_str()).color(t.warn));
                    ui.ctx().accesskit_node_builder(shown.id, |node| node.set_live(egui::accesskit::Live::Assertive));
                });
            });
    }
    if crate::framework::escape_pressed(ui.ctx()) {
        // The command line must not read it too.
        ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        response.surrender_focus();
        app.layout_tabs.refocus = r.by_key.then_some(r.from);
        return;
    }
    if r.fresh {
        response.request_focus();
        let mut s = out.state;
        let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(r.text.chars().count()));
        s.cursor.set_char_range(Some(all));
        s.store(ui.ctx(), id);
        r.fresh = false;
        ui.ctx().request_repaint();
        app.layout_tabs.rename = Some(r);
        return;
    }
    if !response.lost_focus() {
        app.layout_tabs.rename = Some(r);
        return;
    }
    let enter = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    if r.text.trim() != r.from {
        match app.run("layout.rename", json!({ "from": r.from, "to": r.text })) {
            Ok(v) => {
                let to = v.get("to").and_then(serde_json::Value::as_str).unwrap_or(&r.text).to_string();
                announce(app, crate::tf!("Layout renamed to {name}", name = to));
                app.layout_tabs.refocus = (enter && r.by_key).then_some(to);
            }
            Err(e) if enter => {
                r.error = Some(e);
                r.fresh = true;
                ui.ctx().request_repaint();
                app.layout_tabs.rename = Some(r);
            }
            // Clicked elsewhere: the name stays, and the reason is on the status bar.
            Err(e) => announce(app, e),
        }
    } else if enter && r.by_key {
        app.layout_tabs.refocus = Some(r.from);
    }
}

/// Open the Move or Copy dialog for layout `name`.
pub(crate) fn open_move_copy(app: &mut CadApp, name: &str) {
    app.layout_tabs.move_copy = Some(MoveCopy {
        doc: active_doc(app),
        from: name.to_string(),
        copy: false,
        // Where it already is, so OK without a choice moves nothing.
        before: Some(name.to_string()),
        error: None,
        fresh: true,
    });
}

/// The Move or Copy dialog, while open.
pub(crate) fn dialog(app: &mut CadApp, ctx: &egui::Context) {
    let Some(mut d) = app.layout_tabs.move_copy.take() else { return };
    if d.doc != active_doc(app) {
        return;
    }
    let Ok(drawing) = app.session.doc() else { return };
    if drawing.layout(&d.from).is_none() {
        return;
    }
    let mut layouts: Vec<(u32, String)> = drawing.layouts.iter().map(|l| (l.tab_order, l.name.clone())).collect();
    layouts.sort_by_key(|(order, _)| *order);
    let t = Tokens::get();
    let (mut ok, mut cancel) = (false, false);
    crate::modal::instant(ctx, egui::Id::unique("cc_layout_move_copy")).show(ctx, |ui| {
        ui.set_width(300.0);
        ui.label(RichText::new(crate::tl!("Move or Copy")).strong());
        ui.label(d.from.as_str());
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let first = ui.radio_value(&mut d.copy, false, crate::tl!("Move"));
            if d.fresh {
                first.request_focus();
                d.fresh = false;
            }
            ui.radio_value(&mut d.copy, true, crate::tl!("Copy"));
        });
        ui.add_space(6.0);
        ui.label(crate::tl!("Before layout"));
        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
            for (_, name) in &layouts {
                ui.radio_value(&mut d.before, Some(name.clone()), name.as_str());
            }
            ui.radio_value(&mut d.before, None, crate::tl!("(move to end)"));
        });
        if let Some(error) = &d.error {
            let shown = ui.label(RichText::new(error.as_str()).color(t.warn));
            ui.ctx().accesskit_node_builder(shown.id, |node| node.set_live(egui::accesskit::Live::Assertive));
        }
        ui.add_space(8.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(crate::tl!("Cancel")).clicked() {
                cancel = true;
            }
            if ui.button(crate::tl!("OK")).clicked() {
                ok = true;
            }
        });
        if crate::framework::escape_pressed(ui.ctx()) {
            ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
            cancel = true;
        }
    });
    if cancel {
        return;
    }
    if !ok {
        app.layout_tabs.move_copy = Some(d);
        return;
    }
    let result = if d.copy {
        app.run("layout.copy", json!({ "from": d.from, "before": d.before }))
    } else {
        app.run("layout", json!({ "option": "move", "name": d.from, "before": d.before }))
    };
    match result {
        Ok(v) => {
            let name = v.get("name").and_then(serde_json::Value::as_str).unwrap_or(&d.from).to_string();
            let message =
                if d.copy { crate::tf!("Layout copied as {name}", name = name) } else { crate::tf!("Layout {name} moved", name = name) };
            announce(app, message);
        }
        Err(e) => {
            d.error = Some(e);
            app.layout_tabs.move_copy = Some(d);
        }
    }
}
