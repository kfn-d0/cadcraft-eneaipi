//! The local history commands ([`crate::history`]): list a drawing file's snapshots, make a
//! checkpoint, copy a snapshot out and put one back. They work on the settings folder, so under
//! automation roots they are refused (`file_access::commands::REFUSED`).

#[cfg(target_arch = "wasm32")]
use serde_json::Value;

#[cfg(target_arch = "wasm32")]
use super::super::bad;
use super::super::{CommandSpec, always, has_doc};
#[cfg(target_arch = "wasm32")]
use crate::{Result, Session};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("history.list", "Local History", run_list)
            .params("{path?: drawing file (default: the active drawing's)} → {path, snapshots: [{timestamp, time, sha256, note, manual, extension, bytes}] newest first}")
            .enabled(always)
            .noundo(),
        CommandSpec::new("history.checkpoint", "Create Checkpoint", run_checkpoint)
            .params("{note?, path?} → {snapshot, unsaved: the drawing has changes the file doesn't hold yet}")
            .enabled(has_doc)
            .noundo(),
        CommandSpec::new("history.capture", "Capture Snapshot", run_capture)
            .params("{note?: default the last command's name, baseline?: bool (keep the file on disk first)} → {snapshot: null when nothing changed}: keeps the active drawing as it is now, saved or not")
            .enabled(has_doc)
            .noundo(),
        CommandSpec::new("history.auto", "Automatic History", run_auto)
            .params("{on?: bool (turn automatic snapshots of each edit and save on or off, kept across restarts)} → {on, available: whether this host keeps automatic snapshots at all}")
            .enabled(always)
            .noundo(),
        CommandSpec::new("history.extract", "Save Snapshot Copy", run_extract)
            .params("{timestamp, to: file to write, path?} → {path}")
            .enabled(always)
            .noundo(),
        CommandSpec::new("history.preview", "Snapshot Preview Copy", run_preview)
            .params("{timestamp, path?} → {path: read-only copy in the temp folder}")
            .enabled(always)
            .noundo(),
        CommandSpec::new("history.restore", "Restore Snapshot", run_restore)
            .params("{timestamp, path?} → {path, reloaded}: keeps the current state as a checkpoint, writes the snapshot over the file and reloads it if it is open")
            .enabled(always)
            .noundo(),
    ]
}

#[cfg(target_arch = "wasm32")]
fn web(cmd: &str) -> crate::EngineError {
    bad(cmd, "local history is not available on the web")
}

#[cfg(target_arch = "wasm32")]
fn run_list(_: &mut Session, _: &Value) -> Result<Value> {
    Err(web("history.list"))
}
#[cfg(target_arch = "wasm32")]
fn run_checkpoint(_: &mut Session, _: &Value) -> Result<Value> {
    Err(web("history.checkpoint"))
}
#[cfg(target_arch = "wasm32")]
fn run_capture(_: &mut Session, _: &Value) -> Result<Value> {
    Err(web("history.capture"))
}
#[cfg(target_arch = "wasm32")]
fn run_auto(_: &mut Session, _: &Value) -> Result<Value> {
    Err(web("history.auto"))
}
#[cfg(target_arch = "wasm32")]
fn run_extract(_: &mut Session, _: &Value) -> Result<Value> {
    Err(web("history.extract"))
}
#[cfg(target_arch = "wasm32")]
fn run_preview(_: &mut Session, _: &Value) -> Result<Value> {
    Err(web("history.preview"))
}
#[cfg(target_arch = "wasm32")]
fn run_restore(_: &mut Session, _: &Value) -> Result<Value> {
    Err(web("history.restore"))
}

#[cfg(not(target_arch = "wasm32"))]
use native::{run_auto, run_capture, run_checkpoint, run_extract, run_list, run_preview, run_restore};

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::path::Path;

    use serde_json::{Value, json};

    use super::super::super::{bad, str_param};
    use crate::history::{Snapshot, Store};
    use crate::{Result, Session};

    /// The drawing file a history command is about: `path`, else the active drawing's file.
    fn drawing_path(s: &Session, cmd: &str, p: &Value) -> Result<String> {
        match str_param(p, "path") {
            Some(path) => Ok(path.to_string()),
            None => s.state().ok().and_then(|st| st.path.clone()).ok_or_else(|| bad(cmd, "the drawing has no file yet; save it first")),
        }
    }

    fn store(cmd: &str, path: &str) -> Result<Store> {
        Store::for_drawing(Path::new(path)).ok_or_else(|| bad(cmd, "there is no settings folder to keep the history in"))
    }

    fn snapshot(cmd: &str, store: &Store, p: &Value) -> Result<Snapshot> {
        let t = p.get("timestamp").and_then(Value::as_i64).ok_or_else(|| bad(cmd, "`timestamp` (number) is required"))?;
        store.get(t).map_err(|e| bad(cmd, e.to_string()))
    }

    pub fn run_list(s: &mut Session, p: &Value) -> Result<Value> {
        let path = drawing_path(s, "history.list", p)?;
        let store = store("history.list", &path)?;
        let list = store.list().map_err(|e| bad("history.list", e.to_string()))?;
        Ok(json!({ "path": path, "snapshots": list.iter().map(snapshot_json).collect::<Vec<_>>() }))
    }

    /// Turn automatic snapshots on or off (`on`), or only say whether they are.
    pub fn run_auto(_: &mut Session, p: &Value) -> Result<Value> {
        if let Some(on) = p.get("on") {
            let on = on.as_bool().ok_or_else(|| bad("history.auto", "`on` must be true or false"))?;
            crate::history::set_user_auto(on).map_err(|e| bad("history.auto", e.to_string()))?;
        }
        Ok(json!({ "on": crate::history::auto(), "available": crate::history::auto_available() }))
    }

    pub fn run_checkpoint(s: &mut Session, p: &Value) -> Result<Value> {
        let path = drawing_path(s, "history.checkpoint", p)?;
        let note = str_param(p, "note").unwrap_or("");
        let store = store("history.checkpoint", &path)?;
        let snap = store.record_file(note, true).map_err(|e| bad("history.checkpoint", format!("{path}: {e}")))?;
        let snap = snap.ok_or_else(|| bad("history.checkpoint", "nothing was kept"))?;
        // A checkpoint keeps the file as saved: say when the drawing holds more than that.
        let unsaved = s.state().is_ok_and(|st| st.path.as_deref() == Some(path.as_str()) && st.is_dirty());
        Ok(json!({ "path": path, "snapshot": snapshot_json(&snap), "unsaved": unsaved }))
    }

    /// Keep the active drawing as it is in memory (with its unsaved edits) as an automatic
    /// snapshot, noted with the last command's name. With `baseline`, the file on disk is kept
    /// first, so the state the drawing was opened in can be gone back to.
    pub fn run_capture(s: &mut Session, p: &Value) -> Result<Value> {
        let st = s.state()?;
        let path = st.path.clone().ok_or_else(|| bad("history.capture", "the drawing has no file yet; save it first"))?;
        let note = match str_param(p, "note") {
            Some(n) => n.to_string(),
            None => st.undo.last().map(|u| u.label.clone()).unwrap_or_default(),
        };
        let store = store("history.capture", &path)?;
        let now = crate::history::now_ms();
        if p.get("baseline").and_then(Value::as_bool) == Some(true)
            && let Ok(bytes) = std::fs::read(&path)
        {
            store.record(&bytes, "File as opened", false, now).map_err(|e| bad("history.capture", e.to_string()))?;
        }
        let (bytes, _) = super::super::write_bytes(s, "history.capture", &path, &super::super::SaveAs::default())?;
        let snap = store.record(&bytes, &note, false, now).map_err(|e| bad("history.capture", e.to_string()))?;
        Ok(json!({ "path": path, "snapshot": snap.as_ref().map(snapshot_json) }))
    }

    pub fn run_extract(s: &mut Session, p: &Value) -> Result<Value> {
        let path = drawing_path(s, "history.extract", p)?;
        let to = str_param(p, "to").ok_or_else(|| bad("history.extract", "`to` is required"))?;
        let store = store("history.extract", &path)?;
        let snap = snapshot("history.extract", &store, p)?;
        store.extract(&snap, Path::new(to)).map_err(|e| bad("history.extract", format!("{to}: {e}")))?;
        Ok(json!({ "path": to }))
    }

    pub fn run_preview(s: &mut Session, p: &Value) -> Result<Value> {
        let path = drawing_path(s, "history.preview", p)?;
        let store = store("history.preview", &path)?;
        let snap = snapshot("history.preview", &store, p)?;
        let copy = crate::history::preview_copy(&store, &snap).map_err(|e| bad("history.preview", e.to_string()))?;
        Ok(json!({ "path": copy.to_string_lossy() }))
    }

    pub fn run_restore(s: &mut Session, p: &Value) -> Result<Value> {
        let path = drawing_path(s, "history.restore", p)?;
        let store = store("history.restore", &path)?;
        let snap = snapshot("history.restore", &store, p)?;
        let open = s.docs.iter().position(|st| st.path.as_deref() == Some(path.as_str()));
        // Changes not saved yet are kept too, as the drawing would be saved now.
        if let Some(i) = open
            && s.docs.get(i).is_some_and(crate::doc_state::DocState::is_dirty)
        {
            let active = s.active;
            s.active = i;
            let bytes = super::super::write_bytes(s, "history.restore", &path, &super::super::SaveAs::default());
            s.active = active;
            let (bytes, _) = bytes?;
            let note = format!("unsaved changes before restoring {}", crate::history::local_time(snap.timestamp));
            store.record(&bytes, &note, true, crate::history::now_ms()).map_err(|e| bad("history.restore", e.to_string()))?;
        }
        store.restore(&snap).map_err(|e| bad("history.restore", format!("{path}: {e}")))?;
        let reloaded = match open {
            Some(i) => {
                reload(s, i, &path)?;
                true
            }
            None => false,
        };
        Ok(json!({ "path": path, "reloaded": reloaded }))
    }

    /// A snapshot as the commands report it.
    fn snapshot_json(s: &Snapshot) -> Value {
        json!({
            "timestamp": s.timestamp,
            "time": crate::history::local_time(s.timestamp),
            "sha256": s.sha256,
            "note": s.note,
            "manual": s.is_manual,
            "extension": s.extension,
            "bytes": s.bytes,
        })
    }

    /// Read `path` again into drawing `i`, which keeps its place among the open drawings.
    fn reload(s: &mut Session, i: usize, path: &str) -> Result<()> {
        let bytes = std::fs::read(path).map_err(|e| bad("history.restore", format!("{path}: {e}")))?;
        s.cancel();
        let new = super::super::open_bytes(s, &bytes, path, Some(path.to_string()))?;
        if new != i && i < s.docs.len() && new < s.docs.len() {
            let st = s.docs.remove(new);
            if let Some(slot) = s.docs.get_mut(i) {
                *slot = st;
            }
            s.lisp_forget_closed();
        }
        s.active = i.min(s.docs.len().saturating_sub(1));
        s.bump_doc_epoch();
        Ok(())
    }
}
