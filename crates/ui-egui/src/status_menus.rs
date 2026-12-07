//! The status bar's drafting toggles: what each one says on hover (its name and shortcut, then
//! one line on what it does), and the running object snap menu of the Object Snap toggle, where
//! each snap (Endpoint, Midpoint, Center…) is turned on and off without opening a dialog. The menu
//! opens from the arrow beside the toggle or by right-clicking it.

use cadcraft_engine::snap::mode;
use serde_json::json;

use crate::CadApp;

/// The command of the Object Snap toggle.
pub const OSNAP: &str = "osnap";
/// Width of the arrow beside the Object Snap toggle that opens its menu.
pub const ARROW_WIDTH: f32 = 11.0;

/// One line on what the toggle running `cmd` does.
pub fn description(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "grid" => crate::tl!("Shows a grid in the drawing area to line objects up by eye."),
        "snap" => crate::tl!("Makes the cursor jump in steps of the snap spacing."),
        "ortho" => crate::tl!("Keeps the cursor to horizontal and vertical directions."),
        "polar" => crate::tl!("Guides the cursor along the set polar angles."),
        "isodraft" => crate::tl!("Draws on the left, top and right isometric planes."),
        "otrack" => crate::tl!("Tracks from object snap points along alignment paths."),
        OSNAP => {
            crate::tl!("Moves the cursor onto exact points of objects. Right-click or use the arrow to choose which: Endpoint, Midpoint, Center…")
        }
        "lwdisplay" => crate::tl!("Draws lines with their lineweights."),
        "transparencydisplay" => crate::tl!("Draws objects with their transparency."),
        "dynmode" => crate::tl!("Shows prompts and input boxes beside the cursor."),
        "qpmode" => crate::tl!("Shows a small properties panel for the selected objects."),
        "annovisible.toggle" => crate::tl!("Shows annotative objects of every scale, or only of the current one."),
        "ui.noop" => crate::tl!("Not available yet."),
        "ui.dialog.dsettings" => crate::tl!("Opens the snap, grid, polar and object snap settings."),
        _ => return None,
    })
}

/// The running object snaps that `osmode` turns on, by name.
fn running(osmode: u32) -> Vec<&'static str> {
    mode::ALL.iter().filter(|(b, _)| osmode & b != 0).map(|(_, n)| *n).collect()
}

/// The hover text of the toggle running `cmd`: its name `tip`, what it does, and for Object
/// Snap the snaps that are on.
pub fn hover(ui: &mut egui::Ui, cmd: &str, tip: &str, osmode: u32) {
    ui.set_max_width(320.0);
    ui.strong(crate::i18n::t(tip));
    if let Some(d) = description(cmd) {
        ui.label(d);
    }
    if cmd == OSNAP {
        let on = running(osmode);
        let list = if on.is_empty() { crate::tl!("none").to_string() } else { on.iter().map(|n| crate::i18n::t(n)).collect::<Vec<_>>().join(", ") };
        ui.label(crate::tf!("On: {list}", list = list));
    }
}

/// What a click in the object snap menu asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// The OSMODE to set.
    Osmode(u32),
    /// Open the object snap settings.
    Settings,
}

/// The OSMODE after turning the snap `bit` on or off in `osmode`. Turning one on also turns
/// running snaps on (F3), so the snap just chosen works at once.
pub fn toggled(osmode: u32, bit: u32) -> u32 {
    let on = osmode & bit == 0;
    if on { (osmode | bit) & !mode::OFF } else { osmode & !bit }
}

/// The object snap menu: a check box per snap, Select All, Clear All and the settings.
pub fn menu_ui(ui: &mut egui::Ui, osmode: u32) -> Option<Choice> {
    let mut choice = None;
    for (bit, name) in mode::ALL {
        let mut on = osmode & bit != 0;
        if ui.checkbox(&mut on, crate::i18n::t(name)).clicked() {
            choice = Some(Choice::Osmode(toggled(osmode, bit)));
        }
    }
    ui.separator();
    let all = mode::ALL.iter().fold(0, |m, (b, _)| m | b);
    if ui.button(crate::tl!("Select All")).clicked() {
        choice = Some(Choice::Osmode(all));
        ui.close();
    }
    if ui.button(crate::tl!("Clear All")).clicked() {
        choice = Some(Choice::Osmode(osmode & mode::OFF));
        ui.close();
    }
    ui.separator();
    if ui.button(crate::tl!("Object Snap Settings...")).clicked() {
        choice = Some(Choice::Settings);
        ui.close();
    }
    choice
}

/// Carry out a menu choice through the registered commands, leaving any running command alone.
pub fn apply(app: &mut CadApp, choice: Choice) {
    match choice {
        Choice::Osmode(osmode) => {
            if let Err(e) = app.run(OSNAP, json!({ "osmode": osmode })) {
                app.session.echo(e);
            }
        }
        Choice::Settings => app.start("ui.dialog.dsettings"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Choosing a snap from the menu while running snaps are off (F3) turns them back on, so
    /// the snap works at once; turning one off leaves the others and the F3 state alone.
    #[test]
    fn turning_a_snap_on_turns_running_snaps_on() {
        let off = mode::END | mode::OFF;
        let on = toggled(off, mode::MID);
        assert!(on & mode::MID != 0 && on & mode::END != 0);
        assert_eq!(on & mode::OFF, 0);
        let fewer = toggled(off, mode::END);
        assert_eq!(fewer & mode::END, 0);
        assert!(fewer & mode::OFF != 0);
    }
}
