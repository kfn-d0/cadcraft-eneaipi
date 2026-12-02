//! The History menu (after Help) for local snapshot history ([`cadcraft_engine::history`]):
//! Create Checkpoint… and the active drawing file's snapshots, newest first. Edits are captured
//! automatically a moment after each one, saved or not ([`capture_edits`]). Choosing a snapshot
//! asks what to do with it: open it read-only in a new window (the default), put it back over
//! the file (keeping the current state first) or save a copy elsewhere. Everything goes through
//! the engine's `history.*` commands, so automation can do the same. The web build has no
//! history and no History menu (this module is desktop only).

use serde_json::{Value, json};

use crate::CadApp;
use crate::menus::Entry;

/// The History menu's title (also an i18n key).
pub const MENU: &str = "History";
/// Create Checkpoint…: asks for a note, then keeps the drawing file as a checkpoint.
pub const CHECKPOINT: &str = "ui.history.checkpoint";
/// Turn automatic snapshots (each edit and save) on or off: `{on?}`, default the other way.
pub const AUTO: &str = "ui.history.auto";
/// A snapshot in the menu: `ui.history.item.<timestamp>` asks what to do with it.
const ITEM: &str = "ui.history.item.";
/// Open a snapshot read-only in a new window: `{timestamp}`.
pub const PREVIEW: &str = "ui.history.preview";
/// Put a snapshot back over the drawing file and reload it: `{timestamp}`.
pub const REPLACE: &str = "ui.history.replace";
/// Save a copy of a snapshot through the save dialog: `{timestamp}`.
pub const SAVE_COPY: &str = "ui.history.savecopy";
/// The most snapshots the menu lists.
const MENU_ITEMS: usize = 60;
/// How long a drawing stays unchanged, with no command running, before its edits are captured.
const IDLE: std::time::Duration = std::time::Duration::from_secs(2);

/// One snapshot as the menu shows it.
#[derive(Clone, Debug)]
struct Item {
    timestamp: i64,
    time: String,
    note: String,
    manual: bool,
}

/// The snapshots last read for the menu, and when.
#[derive(Debug, Default)]
struct Cache {
    path: Option<String>,
    items: Vec<Item>,
    read_at: Option<web_time::Instant>,
}

/// The History menu's state.
#[derive(Debug, Default)]
pub struct HistoryUi {
    /// Create Checkpoint is asking for its note.
    note: Option<String>,
    /// The snapshot whose actions are being offered.
    chosen: Option<Chosen>,
    cache: std::cell::RefCell<Cache>,
    /// The revision of each drawing (by uid) last captured, or seen when it was opened.
    captured: std::collections::HashMap<u64, u64>,
    /// Drawings whose file on disk was kept before their first captured edit.
    baselined: std::collections::HashSet<u64>,
    /// An edit waiting for the drawing to settle: (uid, revision, since).
    pending: Option<(u64, u64, web_time::Instant)>,
}

/// A snapshot chosen from the menu, for the drawing file it belongs to.
#[derive(Clone, Debug)]
struct Chosen {
    path: String,
    timestamp: i64,
    label: String,
}

/// The active drawing's file, if it has one.
fn active_path(app: &CadApp) -> Option<String> {
    app.session.state().ok().and_then(|s| s.path.clone())
}

impl HistoryUi {
    /// Read the active drawing's snapshots again when the drawing changed or the list is a
    /// couple of seconds old (QSAVE adds snapshots without telling the menu).
    fn refresh(&self, path: Option<&str>) {
        let mut cache = self.cache.borrow_mut();
        let fresh = cache.read_at.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(2));
        if fresh && cache.path.as_deref() == path {
            return;
        }
        cache.path = path.map(str::to_string);
        cache.read_at = Some(web_time::Instant::now());
        cache.items = path.map(read_items).unwrap_or_default();
    }

    /// Forget the list, so the menu reads it again.
    fn invalidate(&self) {
        self.cache.borrow_mut().read_at = None;
    }

    fn item(&self, timestamp: i64) -> Option<Item> {
        self.cache.borrow().items.iter().find(|i| i.timestamp == timestamp).cloned()
    }
}

fn read_items(path: &str) -> Vec<Item> {
    let Some(store) = cadcraft_engine::history::Store::for_drawing(std::path::Path::new(path)) else { return Vec::new() };
    store
        .list()
        .unwrap_or_default()
        .into_iter()
        .take(MENU_ITEMS)
        .map(|s| Item { timestamp: s.timestamp, time: cadcraft_engine::history::local_time(s.timestamp), note: s.note, manual: s.is_manual })
        .collect()
}

/// How a snapshot reads in the menu: its time, then "Checkpoint" and the note for a checkpoint.
fn label(item: &Item) -> String {
    let mut s = item.time.clone();
    if item.manual {
        s.push_str(" · ");
        s.push_str(crate::i18n::t("Checkpoint"));
    }
    if !item.note.is_empty() {
        s.push_str(": ");
        s.push_str(crate::i18n::t(&item.note));
    }
    s
}

/// The History menu's items for the active drawing.
pub fn entries(app: &CadApp) -> Vec<Entry> {
    let path = active_path(app);
    app.history.refresh(path.as_deref());
    let mut v = vec![Entry::Item { label: "Create Checkpoint...".into(), id: CHECKPOINT.into(), shortcut: None, enabled: path.is_some() }];
    if cadcraft_engine::history::auto_available() {
        let label = if cadcraft_engine::history::auto() { "Turn Off Automatic History" } else { "Turn On Automatic History" };
        v.push(Entry::Item { label: label.into(), id: AUTO.into(), shortcut: None, enabled: true });
    }
    let cache = app.history.cache.borrow();
    if cache.items.is_empty() {
        let none = if path.is_some() { "No snapshots yet" } else { "Save the drawing to keep its history" };
        v.push(Entry::Item { label: none.into(), id: "ui.noop".into(), shortcut: None, enabled: false });
    }
    v.extend(cache.items.iter().map(|i| Entry::Item { label: label(i), id: format!("{ITEM}{}", i.timestamp), shortcut: None, enabled: true }));
    v
}

/// The menu bar with the History menu after Help (desktop only).
pub fn with_menu(app: &CadApp, mut tree: Vec<(String, Vec<Entry>)>) -> Vec<(String, Vec<Entry>)> {
    if !app.services.no_file_system {
        tree.push((MENU.to_string(), entries(app)));
    }
    tree
}

fn timestamp(params: &Value) -> Result<i64, String> {
    params.get("timestamp").and_then(Value::as_i64).ok_or_else(|| "`timestamp` (number) is required".to_string())
}

/// Run a History command. `None` if `id` isn't one.
pub fn route(app: &mut CadApp, id: &str, params: &Value) -> Option<Result<Value, String>> {
    if id == CHECKPOINT {
        return Some(checkpoint(app, params));
    }
    if id == AUTO {
        return Some(toggle_auto(app, params));
    }
    if let Some(t) = id.strip_prefix(ITEM).and_then(|t| t.parse::<i64>().ok()) {
        return Some(choose(app, t));
    }
    let r = match id {
        PREVIEW => timestamp(params).and_then(|t| preview(app, params, t)),
        REPLACE => timestamp(params).and_then(|t| replace(app, params, t)),
        SAVE_COPY => timestamp(params).and_then(|t| save_copy(app, params, t)),
        _ => return None,
    };
    Some(r)
}

/// The drawing file a command is about: `path`, else the active drawing's.
fn path_param(app: &CadApp, params: &Value) -> Result<String, String> {
    params
        .get("path")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| active_path(app))
        .ok_or_else(|| crate::i18n::t("Save the drawing to keep its history").to_string())
}

/// Turn automatic snapshots on or off (`on`, default the other way). Manual checkpoints and the
/// snapshots already kept stay.
fn toggle_auto(app: &mut CadApp, params: &Value) -> Result<Value, String> {
    let on = params.get("on").and_then(Value::as_bool).unwrap_or(!cadcraft_engine::history::auto());
    let r = app.run("history.auto", json!({ "on": on }))?;
    // Edits made while it was off are not captured later on.
    app.history.pending = None;
    app.history.captured.clear();
    app.history.invalidate();
    app.set_status(crate::i18n::t(if on { "Automatic history on: each edit is kept" } else { "Automatic history off: only checkpoints are kept" }));
    Ok(r)
}

/// From the menu (no `note`): ask for the note. With `note`: keep the checkpoint.
fn checkpoint(app: &mut CadApp, params: &Value) -> Result<Value, String> {
    let Some(note) = params.get("note").and_then(Value::as_str) else {
        if active_path(app).is_none() {
            return Err(crate::i18n::t("Save the drawing to keep its history").to_string());
        }
        app.history.note = Some(String::new());
        return Ok(Value::Null);
    };
    let path = path_param(app, params)?;
    let r = app.run("history.checkpoint", json!({ "path": path, "note": note }))?;
    app.history.invalidate();
    if r["unsaved"] == json!(true) {
        app.set_status(crate::i18n::t("Checkpoint created from the saved file; changes not saved yet are not in it"));
    } else {
        app.set_status(crate::i18n::t("Checkpoint created"));
    }
    Ok(r)
}

/// A snapshot chosen from the menu: offer what to do with it.
fn choose(app: &mut CadApp, timestamp: i64) -> Result<Value, String> {
    let path = active_path(app).ok_or_else(|| crate::i18n::t("Save the drawing to keep its history").to_string())?;
    let label = app.history.item(timestamp).map_or_else(|| timestamp.to_string(), |i| label(&i));
    app.history.chosen = Some(Chosen { path, timestamp, label });
    Ok(Value::Null)
}

fn preview(app: &mut CadApp, params: &Value, timestamp: i64) -> Result<Value, String> {
    let path = path_param(app, params)?;
    let r = app.run("history.preview", json!({ "path": path, "timestamp": timestamp }))?;
    let copy = r["path"].as_str().unwrap_or_default().to_string();
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::process::Command::new(exe)
        .arg("--new-window")
        .arg(&copy)
        .spawn()
        .map_err(|e| format!("{}: {e}", crate::i18n::t("Could not open a new window")))?;
    app.set_status(crate::i18n::t("Snapshot opened read-only in a new window"));
    Ok(r)
}

fn replace(app: &mut CadApp, params: &Value, timestamp: i64) -> Result<Value, String> {
    let path = path_param(app, params)?;
    let r = app.run("history.restore", json!({ "path": path, "timestamp": timestamp }))?;
    app.history.invalidate();
    app.set_status(crate::i18n::t("Snapshot restored; the previous state was kept as a checkpoint"));
    Ok(r)
}

fn save_copy(app: &mut CadApp, params: &Value, timestamp: i64) -> Result<Value, String> {
    let path = path_param(app, params)?;
    // With `to`, write there; otherwise ask where.
    if let Some(to) = params.get("to").and_then(Value::as_str) {
        return app.run("history.extract", json!({ "path": path, "timestamp": timestamp, "to": to }));
    }
    let p = std::path::Path::new(&path);
    let stem = p.file_stem().map_or_else(|| "Drawing".to_string(), |s| s.to_string_lossy().into_owned());
    let ext = p.extension().map_or_else(|| "dxf".to_string(), |e| e.to_string_lossy().into_owned());
    let when = cadcraft_engine::history::file_time(timestamp);
    let name = format!("{stem}_{when}.{ext}");
    let picked = app.pick_then_open(crate::Pick::Save(name), move |app, to| {
        let r = app.run("history.extract", json!({ "path": path, "timestamp": timestamp, "to": to }))?;
        app.set_status(crate::i18n::t("Snapshot copy saved"));
        Ok(r)
    });
    picked.unwrap_or_else(|| Err(crate::i18n::t("There is no save dialog here; pass `to`").to_string()))
}

/// Capture the active drawing's edits: once its revision changed and it has stayed unchanged
/// for [`IDLE`] with no command running, its state in memory (saved or not) becomes an automatic
/// snapshot noted with the last command's name. The first capture of a drawing keeps its file
/// on disk first, so the state it was opened in can always be gone back to.
fn capture_edits(app: &mut CadApp, ctx: &egui::Context) {
    if !cadcraft_engine::history::auto() {
        return;
    }
    let Ok(st) = app.session.state() else { return };
    let (uid, revision) = (st.uid, st.revision);
    if st.path.is_none() {
        return;
    }
    let h = &mut app.history;
    match h.captured.get(&uid) {
        // First seen (just opened or saved for the first time): that state is the file's.
        None => {
            h.captured.insert(uid, revision);
            return;
        }
        Some(&seen) if seen == revision => {
            h.pending = None;
            return;
        }
        Some(_) => {}
    }
    let now = web_time::Instant::now();
    if h.pending.is_none_or(|(u, r, _)| u != uid || r != revision) {
        h.pending = Some((uid, revision, now));
    }
    let settled = h.pending.is_some_and(|(_, _, since)| since.elapsed() >= IDLE);
    if !settled || app.session.prompting() {
        ctx.request_repaint_after(IDLE);
        return;
    }
    let baseline = h.baselined.insert(uid);
    h.pending = None;
    h.captured.insert(uid, revision);
    match app.session.execute("history.capture", &json!({ "baseline": baseline })) {
        Ok(_) => app.history.invalidate(),
        Err(e) => log::warn!("history: {e}"),
    }
}

/// The Create Checkpoint and snapshot action windows, while one is asked for; and the capture
/// of edits.
pub fn show(app: &mut CadApp, ctx: &egui::Context) {
    capture_edits(app, ctx);
    checkpoint_window(app, ctx);
    chosen_window(app, ctx);
}

fn checkpoint_window(app: &mut CadApp, ctx: &egui::Context) {
    let Some(mut note) = app.history.note.take() else { return };
    let t = crate::theme::Tokens::get();
    let (mut ok, mut cancel) = (false, false);
    crate::modal::instant(ctx, egui::Id::unique("cc_history_checkpoint")).show(ctx, |ui| {
        ui.set_width(380.0);
        ui.label(egui::RichText::new(crate::i18n::t("Create Checkpoint")).strong());
        ui.add_space(4.0);
        ui.label(egui::RichText::new(crate::i18n::t("Keeps the saved drawing file in its history, never removed automatically.")).color(t.text_dim));
        ui.add_space(6.0);
        let label = ui.label(crate::i18n::t("Note"));
        let field = ui
            .add(egui::TextEdit::singleline(&mut note).hint_text(crate::i18n::t("e.g. before changing the layout")).desired_width(f32::INFINITY))
            .labelled_by(label.id);
        if !field.has_focus() && !field.lost_focus() {
            field.request_focus();
        }
        if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            ok = true;
        }
        ui.add_space(8.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(crate::i18n::t("Create")).clicked() {
                ok = true;
            }
            if ui.button(crate::i18n::t("Cancel")).clicked() {
                cancel = true;
            }
        });
        if crate::framework::escape_pressed(ui.ctx()) {
            cancel = true;
        }
    });
    if ok {
        if let Err(e) = checkpoint(app, &json!({ "note": note.trim() })) {
            app.set_status(e);
        }
    } else if !cancel {
        app.history.note = Some(note);
    }
}

/// What the user chose to do with a snapshot.
enum Action {
    Preview,
    Replace,
    SaveCopy,
}

fn chosen_window(app: &mut CadApp, ctx: &egui::Context) {
    let Some(chosen) = app.history.chosen.clone() else { return };
    let t = crate::theme::Tokens::get();
    let mut action = None;
    let mut close = false;
    crate::modal::instant(ctx, egui::Id::unique("cc_history_snapshot")).show(ctx, |ui| {
        ui.set_width(420.0);
        ui.label(egui::RichText::new(crate::i18n::t("Restore Snapshot")).strong());
        ui.add_space(4.0);
        ui.label(&chosen.label);
        ui.label(egui::RichText::new(crate::menus::file_name(&chosen.path)).color(t.text_dim));
        ui.add_space(8.0);
        let open = ui.add_sized([ui.available_width(), 24.0], egui::Button::new(crate::i18n::t("Open in New Window")));
        if !ui.memory(|m| m.focused().is_some()) {
            open.request_focus();
        }
        if open.clicked() {
            action = Some(Action::Preview);
        }
        ui.label(egui::RichText::new(crate::i18n::t("A read-only copy opens in another CADCraft window.")).color(t.text_dim));
        ui.add_space(4.0);
        if ui.add_sized([ui.available_width(), 24.0], egui::Button::new(crate::i18n::t("Replace Current File"))).clicked() {
            action = Some(Action::Replace);
        }
        ui.label(
            egui::RichText::new(crate::i18n::t("The current state is kept as a checkpoint first, then the drawing is reloaded.")).color(t.text_dim),
        );
        ui.add_space(4.0);
        if ui.add_sized([ui.available_width(), 24.0], egui::Button::new(crate::i18n::t("Save Copy As..."))).clicked() {
            action = Some(Action::SaveCopy);
        }
        ui.add_space(8.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(crate::i18n::t("Cancel")).clicked() {
                close = true;
            }
        });
        if crate::framework::escape_pressed(ui.ctx()) {
            close = true;
        }
    });
    if let Some(action) = action {
        app.history.chosen = None;
        let params = json!({ "path": chosen.path, "timestamp": chosen.timestamp });
        let r = match action {
            Action::Preview => preview(app, &params, chosen.timestamp),
            Action::Replace => replace(app, &params, chosen.timestamp),
            Action::SaveCopy => save_copy(app, &params, chosen.timestamp),
        };
        if let Err(e) = r {
            app.set_status(e);
        }
        ctx.request_repaint();
    } else if close {
        app.history.chosen = None;
        ctx.request_repaint();
    }
}
