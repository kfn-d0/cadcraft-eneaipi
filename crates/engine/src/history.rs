//! Local snapshot history: a copy of a drawing file kept at every QSAVE and at every checkpoint
//! the user makes, so an earlier state of the file can be looked at, restored or copied out.
//!
//! One folder per drawing file, `<settings>/history/<hash of the file's path>/`, holds
//! `index.json` (the snapshots' metadata, newest last) and one GZip blob per distinct content,
//! named by its SHA-256: two snapshots with the same bytes share a blob. A QSAVE whose bytes are
//! the latest snapshot's adds nothing. After each new snapshot the retention policy runs
//! ([`retained`]): everything from the last 24 hours stays, older automatic snapshots thin out
//! to the newest one of each hour, and checkpoints the user made are never removed.
//!
//! The settings folder is the host's choice ([`crate::settings_dir`]), so a portable install
//! keeps its history next to the executable. The web build has no file system and no history.

#![cfg(not(target_arch = "wasm32"))]

use std::collections::HashSet;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The history folder's name inside the settings folder.
pub const DIR: &str = "history";
/// The metadata file of one drawing's history.
const INDEX: &str = "index.json";
/// Automatic snapshots younger than this are all kept.
const KEEP_ALL_MS: i64 = 24 * 60 * 60 * 1000;
/// Older automatic snapshots keep the newest one of each period this long.
const BUCKET_MS: i64 = 60 * 60 * 1000;
/// The longest note kept with a checkpoint, in characters.
pub const MAX_NOTE: usize = 200;

/// One snapshot of a drawing file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// When it was taken: milliseconds since the Unix epoch, unique within one history.
    pub timestamp: i64,
    /// The SHA-256 of the file's bytes, lower-case hex; also names the blob.
    pub sha256: String,
    /// The user's note (checkpoints; empty for automatic snapshots).
    #[serde(rename = "nota", default)]
    pub note: String,
    /// A checkpoint the user made: never removed by retention.
    #[serde(default)]
    pub is_manual: bool,
    /// The drawing file's extension, lower case, without the dot ("dwg", "dxf").
    #[serde(rename = "extensao", default)]
    pub extension: String,
    /// The file's size, uncompressed.
    #[serde(default)]
    pub bytes: u64,
}

/// `index.json`: the drawing it is the history of and its snapshots, oldest first.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Index {
    #[serde(default)]
    path: String,
    #[serde(default)]
    snapshots: Vec<Snapshot>,
}

/// The history of one drawing file.
#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
    drawing: PathBuf,
}

/// The time now, in milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// `timestamp` in the computer's time zone, as "YYYY-MM-DD HH:MM:SS".
pub fn local_time(timestamp: i64) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_millis_opt(timestamp) {
        chrono::LocalResult::Single(t) | chrono::LocalResult::Ambiguous(t, _) => t.format("%Y-%m-%d %H:%M:%S").to_string(),
        chrono::LocalResult::None => String::new(),
    }
}

/// `timestamp` in the computer's time zone, as "YYYYMMDD-HHMMSS" (for file names).
pub fn file_time(timestamp: i64) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_millis_opt(timestamp) {
        chrono::LocalResult::Single(t) | chrono::LocalResult::Ambiguous(t, _) => t.format("%Y%m%d-%H%M%S").to_string(),
        chrono::LocalResult::None => timestamp.to_string(),
    }
}

/// The SHA-256 of `bytes`, lower-case hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(bytes).iter().fold(String::with_capacity(64), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn is_sha(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// The key a drawing file's history is filed under: its absolute path with links followed (as
/// far as it exists), compared without case on Windows and macOS, whose file systems mostly
/// ignore it.
fn path_key(drawing: &Path) -> String {
    let absolute = if drawing.is_absolute() { drawing.to_path_buf() } else { std::env::current_dir().unwrap_or_default().join(drawing) };
    let resolved = std::fs::canonicalize(&absolute).unwrap_or(absolute);
    let text = resolved.to_string_lossy().into_owned();
    if cfg!(any(windows, target_os = "macos")) { text.to_lowercase() } else { text }
}

/// The extension of `path`, lower case, without the dot.
fn extension_of(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// Which snapshots the retention policy keeps at `now`: every checkpoint, every snapshot from the
/// last 24 hours, and of the older automatic ones the newest of each hour. The latest snapshot
/// always stays, so a QSAVE is always compared against what was saved last.
pub fn retained(snapshots: &[Snapshot], now: i64) -> HashSet<i64> {
    let mut keep = HashSet::new();
    let mut hours = HashSet::new();
    let mut newest_first: Vec<&Snapshot> = snapshots.iter().collect();
    newest_first.sort_by_key(|s| std::cmp::Reverse(s.timestamp));
    for (i, s) in newest_first.iter().enumerate() {
        let recent = now.saturating_sub(s.timestamp) < KEEP_ALL_MS;
        if s.is_manual || recent || i == 0 || hours.insert(s.timestamp.div_euclid(BUCKET_MS)) {
            keep.insert(s.timestamp);
        }
        if !s.is_manual && !recent {
            hours.insert(s.timestamp.div_euclid(BUCKET_MS));
        }
    }
    keep
}

impl Store {
    /// The history of `drawing`, kept under the settings folder `settings`.
    pub fn new(settings: &Path, drawing: &Path) -> Self {
        let key = path_key(drawing);
        let hash = sha256_hex(key.as_bytes());
        Self { dir: settings.join(DIR).join(&hash[..32]), drawing: drawing.to_path_buf() }
    }

    /// The history of `drawing` under [`root`]; `None` without one.
    pub fn for_drawing(drawing: &Path) -> Option<Self> {
        root().map(|settings| Self::new(&settings, drawing))
    }

    /// The folder this history is kept in.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn read_index(&self) -> io::Result<Index> {
        match std::fs::read(self.dir.join(INDEX)) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("history index: {e}"))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Index::default()),
            Err(e) => Err(e),
        }
    }

    fn write_index(&self, index: &Index) -> io::Result<()> {
        let json = serde_json::to_vec_pretty(index).map_err(io::Error::other)?;
        crate::atomic_write::write_atomic_making_folders(&self.dir.join(INDEX), &json)
    }

    fn blob(&self, sha: &str) -> io::Result<PathBuf> {
        if is_sha(sha) {
            Ok(self.dir.join(format!("{sha}.gz")))
        } else {
            Err(io::Error::new(io::ErrorKind::InvalidData, "history index: bad sha256"))
        }
    }

    /// The snapshots, newest first.
    pub fn list(&self) -> io::Result<Vec<Snapshot>> {
        let mut v = self.read_index()?.snapshots;
        v.sort_by_key(|s| std::cmp::Reverse(s.timestamp));
        Ok(v)
    }

    /// The snapshot taken at `timestamp`.
    pub fn get(&self, timestamp: i64) -> io::Result<Snapshot> {
        self.read_index()?
            .snapshots
            .into_iter()
            .find(|s| s.timestamp == timestamp)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no snapshot {timestamp}")))
    }

    /// Keep `bytes` as a new snapshot taken at `now`. An automatic snapshot whose bytes are the
    /// latest snapshot's is skipped (`None`); a checkpoint is always added and shares the blob.
    /// Retention runs afterwards.
    pub fn record(&self, bytes: &[u8], note: &str, manual: bool, now: i64) -> io::Result<Option<Snapshot>> {
        let mut index = self.read_index()?;
        let sha = sha256_hex(bytes);
        let latest = index.snapshots.iter().max_by_key(|s| s.timestamp);
        if !manual && latest.is_some_and(|s| s.sha256 == sha) {
            return Ok(None);
        }
        let blob = self.blob(&sha)?;
        if !blob.is_file() {
            let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            gz.write_all(bytes)?;
            crate::atomic_write::write_atomic_making_folders(&blob, &gz.finish()?)?;
        }
        // Timestamps identify snapshots: two in the same millisecond move the later one on.
        let timestamp = index.snapshots.iter().map(|s| s.timestamp + 1).fold(now, i64::max);
        let snapshot = Snapshot {
            timestamp,
            sha256: sha,
            note: note.trim().chars().take(MAX_NOTE).collect(),
            is_manual: manual,
            extension: extension_of(&self.drawing),
            bytes: bytes.len() as u64,
        };
        index.path = self.drawing.to_string_lossy().into_owned();
        index.snapshots.push(snapshot.clone());
        self.prune_index(&mut index, now)?;
        Ok(Some(snapshot))
    }

    /// Keep the drawing file as it is on disk now; see [`Store::record`].
    pub fn record_file(&self, note: &str, manual: bool) -> io::Result<Option<Snapshot>> {
        let bytes = std::fs::read(&self.drawing)?;
        self.record(&bytes, note, manual, now_ms())
    }

    /// Apply the retention policy at `now`.
    pub fn prune(&self, now: i64) -> io::Result<()> {
        let mut index = self.read_index()?;
        self.prune_index(&mut index, now)
    }

    /// Drop what [`retained`] doesn't keep from `index`, write it, then delete the blobs no
    /// snapshot uses any more (after the index, so a failure never leaves a snapshot without data).
    fn prune_index(&self, index: &mut Index, now: i64) -> io::Result<()> {
        let keep = retained(&index.snapshots, now);
        index.snapshots.retain(|s| keep.contains(&s.timestamp));
        index.snapshots.sort_by_key(|s| s.timestamp);
        self.write_index(index)?;
        let used: HashSet<&str> = index.snapshots.iter().map(|s| s.sha256.as_str()).collect();
        for entry in std::fs::read_dir(&self.dir)?.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(sha) = name.strip_suffix(".gz")
                && is_sha(sha)
                && !used.contains(sha)
            {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        Ok(())
    }

    /// The bytes of `snapshot`, checked against its SHA-256.
    pub fn read(&self, snapshot: &Snapshot) -> io::Result<Vec<u8>> {
        let file = std::fs::File::open(self.blob(&snapshot.sha256)?)?;
        let mut bytes = Vec::new();
        flate2::read::GzDecoder::new(file).read_to_end(&mut bytes)?;
        if sha256_hex(&bytes) != snapshot.sha256 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "the snapshot is damaged (its SHA-256 doesn't match)"));
        }
        Ok(bytes)
    }

    /// Write `snapshot` to `path` (replacing it atomically).
    pub fn extract(&self, snapshot: &Snapshot, path: &Path) -> io::Result<()> {
        let bytes = self.read(snapshot)?;
        crate::atomic_write::write_atomic(path, &bytes)
    }

    /// Put `snapshot` back as the drawing file. What the file holds now is kept first as a
    /// checkpoint (unless a snapshot already holds those bytes), so restoring can be undone.
    pub fn restore(&self, snapshot: &Snapshot) -> io::Result<()> {
        let bytes = self.read(snapshot)?;
        if self.drawing.is_file() {
            let current = std::fs::read(&self.drawing)?;
            let sha = sha256_hex(&current);
            // Bytes some snapshot already holds are safe as they are.
            if !self.read_index()?.snapshots.iter().any(|s| s.sha256 == sha) {
                self.record(&current, &format!("before restoring {}", local_time(snapshot.timestamp)), true, now_ms())?;
            }
        }
        crate::atomic_write::write_atomic(&self.drawing, &bytes)
    }
}

/// Whether QSAVE keeps automatic snapshots. The desktop app turns it on; tests, the CLI and the
/// MCP server leave it off so they never write into a settings folder unasked.
static AUTO: AtomicBool = AtomicBool::new(false);
/// The folder histories are kept under when not the settings folder (tests).
static ROOT: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The user turned automatic snapshots off ([`set_user_auto`]); kept across restarts as
/// [`USER_OFF_FILE`] in the history folder.
static USER_OFF: AtomicBool = AtomicBool::new(false);
/// The marker file, in the folder histories are kept under, that keeps automatic snapshots off.
const USER_OFF_FILE: &str = "automatic-off";

/// Allow automatic snapshots (the host has a settings folder for them) or not. Reads whether the
/// user turned them off.
pub fn set_auto(on: bool) {
    AUTO.store(on, Ordering::Relaxed);
    USER_OFF.store(on && user_off_marker().is_some_and(|m| m.exists()), Ordering::Relaxed);
}

/// Whether automatic snapshots are taken: the host allows them ([`set_auto`]) and the user didn't
/// turn them off ([`set_user_auto`]).
pub fn auto() -> bool {
    AUTO.load(Ordering::Relaxed) && !USER_OFF.load(Ordering::Relaxed)
}

/// Whether the host allows automatic snapshots at all ([`set_auto`]).
pub fn auto_available() -> bool {
    AUTO.load(Ordering::Relaxed)
}

/// Turn automatic snapshots (each edit and each save) on or off for this user, across restarts.
/// Manual checkpoints and the snapshots already kept are not touched.
pub fn set_user_auto(on: bool) -> io::Result<()> {
    let marker = user_off_marker().ok_or_else(|| io::Error::other("there is no settings folder to keep the history in"))?;
    if on {
        match std::fs::remove_file(&marker) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    } else {
        if let Some(dir) = marker.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(
            &marker,
            b"Automatic local history snapshots are off. Delete this file to turn them on.
",
        )?;
    }
    USER_OFF.store(!on, Ordering::Relaxed);
    Ok(())
}

fn user_off_marker() -> Option<PathBuf> {
    root().map(|r| r.join(DIR).join(USER_OFF_FILE))
}

/// Keep histories under `dir` instead of the settings folder (`None`: the settings folder).
pub fn set_root(dir: Option<PathBuf>) {
    if let Ok(mut root) = ROOT.lock() {
        *root = dir;
    }
}

/// The folder histories are kept under: [`set_root`]'s, else the settings folder.
pub fn root() -> Option<PathBuf> {
    ROOT.lock().ok().and_then(|r| r.clone()).or_else(crate::settings_dir::current)
}

/// Keep the file just saved at `path` as an automatic snapshot, when [`set_auto`] turned them
/// on. Errors are logged, never reported to the save: history must not get in the way of saving.
pub fn after_save(path: &str) {
    if !auto() {
        return;
    }
    let path = Path::new(path);
    let Some(store) = Store::for_drawing(path) else { return };
    if let Err(e) = store.record_file("Saved", false) {
        log::warn!("history: {}: {e}", path.display());
    }
}

/// A read-only copy of `snapshot` in the system temp folder, named
/// `<name>_<time>_PREVIEW.<ext>`, for opening in another window. Previews older than a day are
/// removed first.
pub fn preview_copy(store: &Store, snapshot: &Snapshot) -> io::Result<PathBuf> {
    let dir = std::env::temp_dir().join("cadcraft-history-preview");
    std::fs::create_dir_all(&dir)?;
    clean_previews(&dir, KEEP_ALL_MS);
    let stem = store.drawing.file_stem().map_or_else(|| "drawing".to_string(), |s| s.to_string_lossy().into_owned());
    let ext = if snapshot.extension.is_empty() { extension_of(&store.drawing) } else { snapshot.extension.clone() };
    let path = dir.join(format!("{stem}_{}_PREVIEW.{ext}", file_time(snapshot.timestamp)));
    if path.exists() {
        // A read-only file can be removed (on Windows too, since Rust 1.86).
        std::fs::remove_file(&path)?;
    }
    let bytes = store.read(snapshot)?;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
    file.write_all(&bytes)?;
    drop(file);
    let mut perms = std::fs::metadata(&path)?.permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&path, perms)?;
    Ok(path)
}

/// Remove the preview copies in `dir` older than `max_age_ms`.
fn clean_previews(dir: &Path, max_age_ms: i64) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let max_age = std::time::Duration::from_millis(u64::try_from(max_age_ms).unwrap_or(0));
    for entry in entries.flatten() {
        let path = entry.path();
        let old = entry.metadata().ok().and_then(|m| m.modified().ok()).and_then(|m| m.elapsed().ok()).is_some_and(|age| age > max_age);
        if old && path.file_stem().is_some_and(|s| s.to_string_lossy().ends_with("_PREVIEW")) {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BUCKET_MS, KEEP_ALL_MS, Snapshot, Store, retained, sha256_hex};
    use crate::temp_dir::TempDir;

    const HOUR: i64 = BUCKET_MS;

    fn snap(timestamp: i64, manual: bool) -> Snapshot {
        Snapshot { timestamp, sha256: String::new(), note: String::new(), is_manual: manual, extension: "dxf".into(), bytes: 0 }
    }

    fn store(t: &TempDir) -> Store {
        Store::new(&t.join("settings"), &t.join("plan.dxf"))
    }

    #[test]
    fn retention_keeps_the_last_day_one_per_older_hour_and_every_checkpoint() {
        let now = 1_000 * KEEP_ALL_MS;
        let recent: Vec<Snapshot> = (0..5).map(|i| snap(now - i * 60_000, false)).collect();
        // Three automatic snapshots inside one hour two days ago, and a checkpoint in it.
        let old_hour = (now - 2 * KEEP_ALL_MS).div_euclid(HOUR) * HOUR;
        let old: Vec<Snapshot> = (1..4).map(|i| snap(old_hour + i * 60_000, false)).collect();
        let manual = snap(old_hour + 30, true);
        let all: Vec<Snapshot> = recent.iter().chain(&old).chain([&manual]).cloned().collect();
        let keep = retained(&all, now);
        assert!(recent.iter().all(|s| keep.contains(&s.timestamp)), "the last 24 hours stay");
        assert!(keep.contains(&manual.timestamp), "checkpoints stay");
        let kept_old: Vec<i64> = old.iter().map(|s| s.timestamp).filter(|t| keep.contains(t)).collect();
        assert_eq!(kept_old, vec![old_hour + 3 * 60_000], "only the newest of the old hour stays");
    }

    #[test]
    fn retention_never_drops_the_latest_snapshot() {
        let now = 10 * KEEP_ALL_MS;
        let keep = retained(&[snap(KEEP_ALL_MS, false)], now);
        assert!(keep.contains(&KEEP_ALL_MS));
    }

    #[test]
    fn identical_saves_are_kept_once_and_round_trip_compressed() {
        let t = TempDir::new("history-dedup");
        let s = store(&t);
        let bytes = b"0\nSECTION\n".repeat(500);
        let first = s.record(&bytes, "", false, 1_000).unwrap().expect("first snapshot kept");
        assert!(s.record(&bytes, "", false, 2_000).unwrap().is_none(), "the same bytes again add nothing");
        assert_eq!(s.list().unwrap().len(), 1);
        assert_eq!(first.sha256, sha256_hex(&bytes));
        let blob = std::fs::metadata(s.dir().join(format!("{}.gz", first.sha256))).unwrap().len();
        assert!(blob < bytes.len() as u64, "stored compressed");
        assert_eq!(s.read(&first).unwrap(), bytes);
        let changed = s.record(b"other", "", false, 3_000).unwrap().expect("new content kept");
        assert_eq!(s.list().unwrap().first().map(|x| x.timestamp), Some(changed.timestamp), "newest first");
    }

    #[test]
    fn a_checkpoint_of_unchanged_bytes_is_kept_with_its_note() {
        let t = TempDir::new("history-checkpoint");
        let s = store(&t);
        s.record(b"abc", "", false, 1_000).unwrap();
        let cp = s.record(b"abc", "  before the layout change ", true, 1_000).unwrap().expect("checkpoint kept");
        assert!(cp.is_manual);
        assert_eq!(cp.note, "before the layout change");
        assert!(cp.timestamp > 1_000, "same millisecond moves on");
        assert_eq!(s.list().unwrap().len(), 2);
        let index = std::fs::read_to_string(s.dir().join("index.json")).unwrap();
        for key in ["timestamp", "sha256", "nota", "is_manual", "extensao"] {
            assert!(index.contains(&format!("\"{key}\"")), "index.json names {key}");
        }
    }

    #[test]
    fn pruning_removes_unused_blobs_but_not_checkpoints() {
        let t = TempDir::new("history-prune");
        let s = store(&t);
        s.record(b"kept", "mine", true, HOUR).unwrap();
        let gone = s.record(b"dropped-1", "", false, HOUR + 1).unwrap().unwrap();
        s.record(b"dropped-2", "", false, HOUR + 2).unwrap();
        s.record(b"latest", "", false, 3 * HOUR).unwrap();
        s.prune(10 * KEEP_ALL_MS).unwrap();
        let left = s.list().unwrap();
        assert!(left.iter().any(|x| x.is_manual), "the checkpoint stays");
        assert!(!left.iter().any(|x| x.timestamp == gone.timestamp), "an older snapshot of the same hour goes");
        assert!(!s.dir().join(format!("{}.gz", gone.sha256)).exists(), "its blob goes with it");
    }

    #[test]
    fn restore_keeps_the_current_file_first() {
        let t = TempDir::new("history-restore");
        let drawing = t.join("plan.dxf");
        let s = Store::new(&t.join("settings"), &drawing);
        std::fs::write(&drawing, b"v1").unwrap();
        let v1 = s.record_file("", false).unwrap().unwrap();
        std::fs::write(&drawing, b"v2 unsaved in history").unwrap();
        s.restore(&v1).unwrap();
        assert_eq!(std::fs::read(&drawing).unwrap(), b"v1");
        let safety = s.list().unwrap().into_iter().find(|x| x.is_manual).expect("a safety checkpoint");
        assert_eq!(s.read(&safety).unwrap(), b"v2 unsaved in history");
    }

    #[test]
    fn a_damaged_blob_is_refused() {
        let t = TempDir::new("history-damage");
        let s = store(&t);
        let snap = s.record(b"good", "", false, 1).unwrap().unwrap();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        std::io::Write::write_all(&mut gz, b"evil").unwrap();
        std::fs::write(s.dir().join(format!("{}.gz", snap.sha256)), gz.finish().unwrap()).unwrap();
        assert!(s.read(&snap).is_err());
    }

    #[test]
    fn a_preview_is_read_only_and_can_be_made_again() {
        let t = TempDir::new("history-preview");
        let s = Store::new(&t.join("settings"), &t.join("preview-test.dxf"));
        let snap = s.record(b"preview", "", false, super::now_ms()).unwrap().unwrap();
        let first = super::preview_copy(&s, &snap).unwrap();
        assert!(std::fs::metadata(&first).unwrap().permissions().readonly());
        let again = super::preview_copy(&s, &snap).unwrap();
        assert_eq!(std::fs::read(&again).unwrap(), b"preview");
        std::fs::remove_file(again).unwrap();
    }

    #[test]
    fn each_drawing_has_its_own_history() {
        let t = TempDir::new("history-paths");
        let a = Store::new(&t, &t.join("a.dxf"));
        let b = Store::new(&t, &t.join("b.dxf"));
        assert_ne!(a.dir(), b.dir());
        assert_eq!(a.dir(), Store::new(&t, &t.join("a.dxf")).dir());
    }
}
