//! Local history through the commands: QSAVE keeps snapshots, edits are captured unsaved, a
//! checkpoint keeps a note, and restoring keeps the unsaved state first and reloads the drawing.

use cadcraft_engine::Session;
use cadcraft_engine::cmd::file::{IoHooks, set_io};
use serde_json::{Value, json};

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("cadcraft-history-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn snapshots(s: &mut Session) -> Vec<Value> {
    s.execute("history.list", &json!({})).unwrap()["snapshots"].as_array().cloned().unwrap_or_default()
}

fn model_count(s: &Session) -> usize {
    s.doc().map(|d| d.model.len()).unwrap_or(0)
}

#[test]
fn qsave_checkpoint_and_restore() {
    set_io(IoHooks {
        read: |b, n| cadcraft_io::read(b, n).map_err(|e| e.to_string()),
        write: |d, n| cadcraft_io::write(d, n).map_err(|e| e.to_string()),
        plot: None,
    });
    let dir = temp_dir("cmd");
    cadcraft_engine::history::set_root(Some(dir.join("settings")));
    cadcraft_engine::history::set_auto(true);

    let mut s = Session::new();
    s.execute("new", &json!({})).unwrap();
    let path = dir.join("plan.dxf").to_string_lossy().into_owned();
    s.execute("saveas", &json!({ "path": path })).unwrap();
    s.execute("line", &json!({ "points": [[0, 0], [10, 10]] })).unwrap();
    s.execute("qsave", &json!({})).unwrap();
    let after_first = snapshots(&mut s);
    assert!(!after_first.is_empty(), "QSAVE kept a snapshot");
    s.execute("qsave", &json!({})).unwrap();
    assert_eq!(snapshots(&mut s).len(), after_first.len(), "an unchanged QSAVE adds nothing");

    let cp = s.execute("history.checkpoint", &json!({ "note": "before the layout change" })).unwrap();
    assert_eq!(cp["snapshot"]["manual"], json!(true));
    assert_eq!(cp["unsaved"], json!(false));

    let one_line = model_count(&s);
    let saved = after_first.first().cloned().unwrap_or_default();
    s.execute("line", &json!({ "points": [[0, 0], [5, 0]] })).unwrap();
    assert!(model_count(&s) > one_line);
    let r = s.execute("history.restore", &json!({ "timestamp": saved["timestamp"] })).unwrap();
    assert_eq!(r["reloaded"], json!(true));
    assert_eq!(model_count(&s), one_line, "the open drawing shows the restored file");
    assert!(!s.state().unwrap().is_dirty(), "the reloaded drawing matches its file");
    let notes: Vec<String> =
        snapshots(&mut s).iter().filter(|x| x["manual"] == json!(true)).filter_map(|x| x["note"].as_str().map(str::to_string)).collect();
    assert!(notes.iter().any(|n| n.starts_with("unsaved changes")), "the unsaved drawing was kept first: {notes:?}");

    // Edits are captured without saving: the drawing as it is in memory, noted with the command.
    let before = snapshots(&mut s).len();
    s.execute("line", &json!({ "points": [[0, 0], [0, 7]] })).unwrap();
    let r = s.execute("history.capture", &json!({})).unwrap();
    assert!(!r["snapshot"]["note"].as_str().unwrap_or_default().is_empty(), "noted with the last command: {r}");
    assert!(s.state().unwrap().is_dirty(), "capturing doesn't save the drawing");
    assert_eq!(snapshots(&mut s).len(), before + 1);
    assert!(s.execute("history.capture", &json!({})).unwrap()["snapshot"].is_null(), "no change, no snapshot");
    let edited = model_count(&s);
    s.execute("u", &json!({})).unwrap();
    let captured = snapshots(&mut s).first().cloned().unwrap_or_default();
    s.execute("history.restore", &json!({ "timestamp": captured["timestamp"] })).unwrap();
    assert_eq!(model_count(&s), edited, "an unsaved edit can be restored");

    let copy = dir.join("copy.dxf");
    s.execute("history.extract", &json!({ "timestamp": captured["timestamp"], "to": copy.to_string_lossy() })).unwrap();
    assert_eq!(std::fs::read(&copy).unwrap(), std::fs::read(&path).unwrap(), "the copy is the restored snapshot");

    // Automatic snapshots turned off: a changed QSAVE keeps nothing, across a restart too; a
    // checkpoint is still kept. Turned on again, QSAVE keeps snapshots again.
    assert_eq!(s.execute("history.auto", &json!({ "on": false })).unwrap()["on"], json!(false));
    cadcraft_engine::history::set_auto(true);
    assert!(!cadcraft_engine::history::auto(), "the choice outlives a restart");
    let before = snapshots(&mut s).len();
    s.execute("line", &json!({ "points": [[0, 0], [3, 3]] })).unwrap();
    s.execute("qsave", &json!({})).unwrap();
    assert_eq!(snapshots(&mut s).len(), before, "no automatic snapshot while off");
    s.execute("history.checkpoint", &json!({ "note": "kept by hand" })).unwrap();
    assert_eq!(snapshots(&mut s).len(), before + 1, "checkpoints still work");
    assert_eq!(s.execute("history.auto", &json!({ "on": true })).unwrap()["on"], json!(true));
    s.execute("line", &json!({ "points": [[0, 0], [4, 4]] })).unwrap();
    s.execute("qsave", &json!({})).unwrap();
    assert!(snapshots(&mut s).len() > before + 1, "QSAVE keeps snapshots again");

    cadcraft_engine::history::set_auto(false);
    cadcraft_engine::history::set_root(None);
    let _ = std::fs::remove_dir_all(&dir);
}
