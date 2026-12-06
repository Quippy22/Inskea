use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::fs_ops::{
    file_stat, has_extension, open_folder_in_file_manager, remove_if_exists, run_blocking,
    validate_dir_path, validate_file_path, write_atomic, FileStat, FileStatCache,
};
use crate::setup;

/// Process-wide lock serializing read-modify-write updates to `canvas_meta.json`.
static CANVAS_META_LOCK: Mutex<()> = Mutex::new(());

/// Maximum entries retained in the `.skea` element-count cache before clearing.
const MAX_ELEMENT_COUNT_CACHE_ENTRIES: usize = 2048;

type ElementCountCache = FileStatCache<usize>;

static ELEMENT_COUNT_CACHE: OnceLock<ElementCountCache> = OnceLock::new();

fn element_count_cache() -> &'static ElementCountCache {
    ELEMENT_COUNT_CACHE.get_or_init(|| FileStatCache::new(MAX_ELEMENT_COUNT_CACHE_ENTRIES))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanvasFileEntry {
    pub path: String,
    pub name: String,
    pub size_bytes: u64,
    pub modified_ms: u64,
    pub element_count: usize,
}

/// Zero-allocation streaming JSON scanner that counts top-level entries inside
/// `root.scene.elements` and stops immediately when that array closes.
struct SkeaElementCounter<R>(R);

impl<R: BufRead> SkeaElementCounter<R> {
    fn new(reader: R) -> Self {
        Self(reader)
    }

    fn count(mut self) -> Option<usize> {
        self.find_object_key(b"scene")?;
        self.find_object_key(b"elements")?;
        self.count_array()
    }

    fn find_object_key(&mut self, target: &[u8]) -> Option<()> {
        if self.skip_ws()? != b'{' {
            return None;
        }
        self.0.consume(1);
        loop {
            match self.skip_ws()? {
                b'}' => return None,
                b'"' => {
                    let matched = self.key_matches(target)?;
                    if self.skip_ws()? != b':' {
                        return None;
                    }
                    self.0.consume(1);
                    if matched {
                        return Some(());
                    }
                    if !self.skip_value() {
                        return None;
                    }
                    match self.skip_ws()? {
                        b',' => self.0.consume(1),
                        b'}' => return None,
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
    }

    fn count_array(&mut self) -> Option<usize> {
        if self.skip_ws()? != b'[' {
            return None;
        }
        self.0.consume(1);
        if self.skip_ws()? == b']' {
            self.0.consume(1);
            return Some(0);
        }
        let mut count = 0usize;
        loop {
            if !self.skip_value() {
                return None;
            }
            count += 1;
            match self.skip_ws()? {
                b',' => self.0.consume(1),
                b']' => {
                    self.0.consume(1);
                    return Some(count);
                }
                _ => return None,
            }
        }
    }

    fn next_byte(&mut self) -> Option<u8> {
        let byte = *self.0.fill_buf().ok()?.first()?;
        self.0.consume(1);
        Some(byte)
    }

    fn skip_ws(&mut self) -> Option<u8> {
        loop {
            let buf = self.0.fill_buf().ok()?;
            if buf.is_empty() {
                return None;
            }
            if let Some(i) = buf
                .iter()
                .position(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
            {
                let b = buf[i];
                self.0.consume(i);
                return Some(b);
            }
            let len = buf.len();
            self.0.consume(len);
        }
    }

    fn key_matches(&mut self, target: &[u8]) -> Option<bool> {
        if self.next_byte()? != b'"' {
            return None;
        }
        let (mut ok, mut pos) = (true, 0usize);
        loop {
            match self.next_byte()? {
                b'"' => return Some(ok && pos == target.len()),
                b'\\' => {
                    self.next_byte()?;
                    ok = false;
                }
                b => {
                    ok = ok && target.get(pos) == Some(&b);
                    pos += 1;
                }
            }
        }
    }

    fn skip_string(&mut self) -> bool {
        let mut escaped = false;
        loop {
            let (done, n) = {
                let Ok(buf) = self.0.fill_buf() else {
                    return false;
                };
                if buf.is_empty() {
                    return false;
                }
                let mut i = usize::from(escaped);
                escaped = false;
                let mut done = false;
                while let Some(rel) = buf[i..].iter().position(|&b| b == b'"' || b == b'\\') {
                    let pos = i + rel;
                    if buf[pos] == b'"' {
                        i = pos + 1;
                        done = true;
                        break;
                    }
                    if pos + 1 < buf.len() {
                        i = pos + 2;
                    } else {
                        escaped = true;
                        i = buf.len();
                        break;
                    }
                }
                if !done && !escaped {
                    i = buf.len();
                }
                (done, i)
            };
            self.0.consume(n);
            if done {
                return true;
            }
        }
    }

    fn skip_container(&mut self, close: u8) -> bool {
        let mut stack = [0u8; 64];
        stack[0] = close;
        let mut depth = 1usize;
        let mut overflow = Vec::new();
        while depth > 0 {
            let (hit_str, failed, n) = {
                let Ok(buf) = self.0.fill_buf() else {
                    return false;
                };
                if buf.is_empty() {
                    return false;
                }
                let (mut i, mut hit_str, mut failed) = (0, false, false);
                while let Some(rel) = buf[i..]
                    .iter()
                    .position(|&b| matches!(b, b'"' | b'{' | b'[' | b'}' | b']'))
                {
                    let pos = i + rel;
                    i = pos + 1;
                    match buf[pos] {
                        b'"' => {
                            hit_str = true;
                            break;
                        }
                        b @ (b'{' | b'[') => {
                            let c = if b == b'{' { b'}' } else { b']' };
                            if depth < stack.len() {
                                stack[depth] = c;
                            } else {
                                overflow.push(c);
                            }
                            depth += 1;
                        }
                        b => {
                            let expected = if depth <= stack.len() {
                                stack[depth - 1]
                            } else {
                                overflow.pop().unwrap_or(0)
                            };
                            if expected != b {
                                failed = true;
                                break;
                            }
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                    }
                }
                if !hit_str && !failed && depth > 0 {
                    i = buf.len();
                }
                (hit_str, failed, i)
            };
            self.0.consume(n);
            if failed || (hit_str && !self.skip_string()) {
                return false;
            }
        }
        true
    }

    fn skip_value(&mut self) -> bool {
        match self.skip_ws() {
            Some(b'"') => {
                self.0.consume(1);
                self.skip_string()
            }
            Some(b @ (b'{' | b'[')) => {
                self.0.consume(1);
                self.skip_container(if b == b'{' { b'}' } else { b']' })
            }
            Some(b't' | b'f' | b'n' | b'-' | b'0'..=b'9') => loop {
                let Ok(buf) = self.0.fill_buf() else {
                    return false;
                };
                if buf.is_empty() {
                    return true;
                }
                if let Some(pos) = buf.iter().position(|b| {
                    matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b',' | b']' | b'}' | b':')
                }) {
                    self.0.consume(pos);
                    return true;
                }
                let len = buf.len();
                self.0.consume(len);
            },
            _ => false,
        }
    }
}

/// Stream-count elements in a `.skea` file without allocating element payloads.
fn count_skea_elements(path: &Path) -> usize {
    fs::File::open(path)
        .ok()
        .and_then(|f| SkeaElementCounter::new(BufReader::with_capacity(64 * 1024, f)).count())
        .unwrap_or(0)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanvasMetadataStore {
    #[serde(default)]
    pub pinned: Vec<String>,
    #[serde(default)]
    pub last_opened_ms: HashMap<String, u64>,
    #[serde(default)]
    pub custom_previews: HashMap<String, String>,
}

fn resolve_save_dir(
    app_handle: &tauri::AppHandle,
    custom_dir: Option<String>,
) -> Result<PathBuf, String> {
    if let Some(dir) = custom_dir.filter(|d| !d.trim().is_empty()) {
        let path = validate_dir_path(&dir)?;
        fs::create_dir_all(&path).map_err(|e| format!("failed to create directory: {e}"))?;
        Ok(path)
    } else {
        setup::documents_dir(app_handle)
    }
}

fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn corrupt_meta_backup_path(path: &Path) -> PathBuf {
    let mut backup = path.as_os_str().to_os_string();
    backup.push(".corrupt");
    PathBuf::from(backup)
}

/// Move a corrupted metadata file aside to `<file>.corrupt` so future reads
/// and writes recover cleanly without silently discarding the broken bytes.
fn quarantine_corrupt_meta(path: &Path) {
    let backup = corrupt_meta_backup_path(path);
    let _ = fs::remove_file(&backup);
    if fs::rename(path, &backup).is_err() {
        let _ = fs::copy(path, &backup);
        if fs::remove_file(path).is_err() {
            let _ = write_meta_to_path(path, &CanvasMetadataStore::default());
        }
    }
}

fn read_meta_from_path(path: &Path) -> Result<CanvasMetadataStore, String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(CanvasMetadataStore::default());
        }
        Err(e) => return Err(format!("failed to read canvas metadata: {e}")),
    };
    if bytes.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(CanvasMetadataStore::default());
    }
    match serde_json::from_slice(&bytes) {
        Ok(store) => Ok(store),
        Err(e) => {
            log::warn!(
                "corrupted canvas metadata at {}: {e}; backing up and resetting to defaults",
                path.display()
            );
            quarantine_corrupt_meta(path);
            Ok(CanvasMetadataStore::default())
        }
    }
}

fn write_meta_to_path(path: &Path, store: &CanvasMetadataStore) -> Result<(), String> {
    let serialized = serde_json::to_string_pretty(store)
        .map_err(|e| format!("failed to serialize metadata: {e}"))?;
    write_atomic(path, serialized.as_bytes())
}

fn update_meta_at_path(
    meta_path: &Path,
    mutate: impl FnOnce(&mut CanvasMetadataStore) -> Result<bool, String>,
) -> Result<CanvasMetadataStore, String> {
    let mut store = read_meta_from_path(meta_path)?;
    if mutate(&mut store)? {
        write_meta_to_path(meta_path, &store)?;
    }
    Ok(store)
}

/// Synchronously lock, read, mutate, and persist `canvas_meta.json`.
/// Only writes to disk when `mutate` returns `true`.
fn update_canvas_meta(
    app_handle: &tauri::AppHandle,
    mutate: impl FnOnce(&mut CanvasMetadataStore) -> Result<bool, String>,
) -> Result<CanvasMetadataStore, String> {
    let _guard = CANVAS_META_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let meta_path = setup::canvas_meta_file(app_handle)?;
    update_meta_at_path(&meta_path, mutate)
}

fn is_reserved_windows_name(stem: &str) -> bool {
    let base = stem.split('.').next().unwrap_or(stem);
    matches!(
        base.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn validate_canvas_rename(old_path: &str, new_name: &str) -> Result<(PathBuf, PathBuf), String> {
    let src = validate_file_path(old_path)?;
    if !has_extension(&src, "skea") {
        return Err("can only rename .skea canvas files".into());
    }
    if new_name.is_empty()
        || new_name.trim().is_empty()
        || new_name.ends_with(['.', ' '])
        || new_name.chars().any(|ch| {
            ch == '\0'
                || ch.is_control()
                || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
    {
        return Err("invalid canvas name".into());
    }
    let (stem, file_name) = if new_name.len() >= 5
        && new_name.as_bytes()[new_name.len() - 5..].eq_ignore_ascii_case(b".skea")
    {
        (&new_name[..new_name.len() - 5], new_name.to_string())
    } else {
        (new_name, format!("{new_name}.skea"))
    };
    if stem.is_empty()
        || stem.trim().is_empty()
        || stem == "."
        || stem == ".."
        || stem.ends_with(['.', ' '])
        || is_reserved_windows_name(stem)
    {
        return Err("invalid canvas name".into());
    }
    let dest = src
        .parent()
        .ok_or_else(|| "canvas path must have a parent directory".to_string())?
        .join(file_name);
    Ok((src, dest))
}

fn is_case_only_rename(src: &Path, dest: &Path) -> bool {
    if src.parent() != dest.parent() {
        return false;
    }
    let (Some(src_name), Some(dest_name)) = (
        src.file_name().and_then(|n| n.to_str()),
        dest.file_name().and_then(|n| n.to_str()),
    ) else {
        return false;
    };
    src_name != dest_name && src_name.to_lowercase() == dest_name.to_lowercase()
}

fn same_existing_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (fs::metadata(a), fs::metadata(b)) {
            (Ok(ma), Ok(mb)) => ma.dev() == mb.dev() && ma.ino() == mb.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        match (fs::canonicalize(a), fs::canonicalize(b)) {
            (Ok(ca), Ok(cb)) => ca == cb,
            _ => false,
        }
    }
}

fn rename_canvas_file(old_path: &str, new_name: &str) -> Result<(PathBuf, PathBuf), String> {
    let (src, dest) = validate_canvas_rename(old_path, new_name)?;
    if dest == src {
        return Ok((src, dest));
    }
    if dest.exists() && !(is_case_only_rename(&src, &dest) && same_existing_file(&src, &dest)) {
        return Err("a canvas with that name already exists".into());
    }
    fs::rename(&src, &dest).map_err(|e| format!("failed to rename canvas: {e}"))?;
    Ok((src, dest))
}

/// Remove a deleted canvas path from persisted pin, timestamp, and cover metadata.
fn remove_canvas_meta(store: &mut CanvasMetadataStore, path: &str) -> bool {
    let len_before = store.pinned.len();
    store.pinned.retain(|p| p != path);
    let mut changed = store.pinned.len() != len_before;
    changed |= store.last_opened_ms.remove(path).is_some();
    changed |= store.custom_previews.remove(path).is_some();
    changed
}

/// Re-key persisted pin, timestamp, and cover metadata after a canvas rename.
fn migrate_canvas_meta(store: &mut CanvasMetadataStore, old_path: &str, new_path: &str) -> bool {
    if old_path == new_path {
        return false;
    }
    let mut changed = false;
    for entry in &mut store.pinned {
        if entry == old_path {
            *entry = new_path.to_string();
            changed = true;
        }
    }
    if let Some(ts) = store.last_opened_ms.remove(old_path) {
        store.last_opened_ms.insert(new_path.to_string(), ts);
        changed = true;
    }
    if let Some(preview) = store.custom_previews.remove(old_path) {
        store.custom_previews.insert(new_path.to_string(), preview);
        changed = true;
    }
    changed
}

/// Re-apply pin, last-opened, and custom-preview metadata when restoring a deleted canvas.
fn restore_canvas_meta_in_store(
    store: &mut CanvasMetadataStore,
    path: &str,
    pinned: bool,
    last_opened_ms: Option<u64>,
    custom_preview_path: Option<String>,
) {
    store.pinned.retain(|p| p != path);
    if pinned {
        store.pinned.push(path.to_string());
    }
    if let Some(ts) = last_opened_ms {
        store.last_opened_ms.insert(path.to_string(), ts);
    }
    if let Some(preview) = custom_preview_path {
        store.custom_previews.insert(path.to_string(), preview);
    }
}

fn list_canvases_in_dir(
    folder: &Path,
    cache: &ElementCountCache,
) -> Result<Vec<CanvasFileEntry>, String> {
    let entries = fs::read_dir(folder).map_err(|e| format!("failed to read directory: {e}"))?;
    let skea_paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| has_extension(path, "skea"))
        .collect();

    let stat_pair = |path: PathBuf| file_stat(&path).ok().map(|stat| (path, stat));
    let candidates: Vec<(PathBuf, FileStat)> = if skea_paths.len() >= 8 {
        skea_paths.into_par_iter().filter_map(stat_pair).collect()
    } else {
        skea_paths.into_iter().filter_map(stat_pair).collect()
    };

    let Ok(counts) = cache
        .get_or_compute_batch(&candidates, |p| Ok::<_, std::convert::Infallible>(count_skea_elements(p)));

    let mut items: Vec<CanvasFileEntry> = candidates
        .into_iter()
        .zip(counts)
        .map(|((path, stat), element_count)| CanvasFileEntry {
            name: path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("untitled")
                .to_string(),
            path: path.to_string_lossy().to_string(),
            size_bytes: stat.size_bytes,
            modified_ms: stat.modified_ms,
            element_count,
        })
        .collect();

    items.par_sort_unstable_by(|a, b| {
        b.modified_ms
            .cmp(&a.modified_ms)
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(items)
}

#[tauri::command]
pub async fn list_canvases(
    app_handle: tauri::AppHandle,
    dir: Option<String>,
) -> Result<Vec<CanvasFileEntry>, String> {
    run_blocking("list canvases", move || {
        let folder = resolve_save_dir(&app_handle, dir)?;
        list_canvases_in_dir(&folder, element_count_cache())
    })
    .await
}

#[tauri::command]
pub async fn load_canvas_meta(app_handle: tauri::AppHandle) -> Result<CanvasMetadataStore, String> {
    run_blocking("canvas meta", move || {
        let _guard = CANVAS_META_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let path = setup::canvas_meta_file(&app_handle)?;
        read_meta_from_path(&path)
    })
    .await
}

#[tauri::command]
pub async fn set_canvas_pinned(
    app_handle: tauri::AppHandle,
    path: String,
    pinned: bool,
) -> Result<CanvasMetadataStore, String> {
    run_blocking("canvas meta", move || {
        let _ = validate_file_path(&path)?;
        update_canvas_meta(&app_handle, |store| {
            store.pinned.retain(|p| p != &path);
            if pinned {
                store.pinned.push(path);
            }
            Ok(true)
        })
    })
    .await
}

#[tauri::command]
pub async fn record_canvas_opened(
    app_handle: tauri::AppHandle,
    path: String,
) -> Result<(), String> {
    run_blocking("canvas meta", move || {
        let _ = validate_file_path(&path)?;
        update_canvas_meta(&app_handle, |store| {
            store.last_opened_ms.insert(path, now_unix_ms());
            Ok(true)
        })
        .map(|_| ())
    })
    .await
}

#[tauri::command]
pub async fn set_canvas_custom_preview(
    app_handle: tauri::AppHandle,
    canvas_path: String,
    preview_path: Option<String>,
) -> Result<CanvasMetadataStore, String> {
    run_blocking("canvas meta", move || {
        let _ = validate_file_path(&canvas_path)?;
        if let Some(ref p) = preview_path {
            let _ = validate_file_path(p)?;
        }
        update_canvas_meta(&app_handle, |store| {
            match preview_path {
                Some(p) => {
                    store.custom_previews.insert(canvas_path, p);
                }
                None => {
                    store.custom_previews.remove(&canvas_path);
                }
            }
            Ok(true)
        })
    })
    .await
}

#[tauri::command]
pub async fn open_directory(
    app_handle: tauri::AppHandle,
    dir: Option<String>,
) -> Result<(), String> {
    run_blocking("open directory", move || {
        let folder = resolve_save_dir(&app_handle, dir)?;
        open_folder_in_file_manager(&folder)
    })
    .await
}

#[tauri::command]
pub async fn delete_canvas(app_handle: tauri::AppHandle, path: String) -> Result<(), String> {
    run_blocking("delete canvas", move || {
        let validated = validate_file_path(&path)?;
        if !has_extension(&validated, "skea") {
            return Err("can only delete .skea canvas files".into());
        }
        remove_if_exists(&validated, "canvas")?;
        element_count_cache().remove(&validated);
        if let Err(err) =
            update_canvas_meta(&app_handle, |store| Ok(remove_canvas_meta(store, &path)))
        {
            log::warn!("deleted canvas {path}, but failed to update canvas metadata: {err}");
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn rename_canvas(
    app_handle: tauri::AppHandle,
    old_path: String,
    new_name: String,
) -> Result<String, String> {
    run_blocking("rename canvas", move || {
        let (src, dest) = rename_canvas_file(&old_path, &new_name)?;
        if dest == src {
            return Ok(dest.to_string_lossy().to_string());
        }
        element_count_cache().remove(&src);
        let new_path = dest.to_string_lossy().to_string();
        if let Err(err) = update_canvas_meta(&app_handle, |store| {
            Ok(migrate_canvas_meta(store, &old_path, &new_path))
        }) {
            log::warn!(
                "renamed canvas {old_path} to {new_path}, but failed to update canvas metadata: {err}"
            );
        }
        Ok(new_path)
    })
    .await
}

#[tauri::command]
pub async fn restore_canvas_meta(
    app_handle: tauri::AppHandle,
    path: String,
    pinned: bool,
    last_opened_ms: Option<u64>,
    custom_preview_path: Option<String>,
) -> Result<CanvasMetadataStore, String> {
    run_blocking("canvas meta", move || {
        let _ = validate_file_path(&path)?;
        if let Some(ref preview) = custom_preview_path {
            let _ = validate_file_path(preview)?;
        }
        update_canvas_meta(&app_handle, |store| {
            restore_canvas_meta_in_store(store, &path, pinned, last_opened_ms, custom_preview_path);
            Ok(true)
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_rename_validates_name_and_appends_extension() {
        assert!(validate_canvas_rename("/tmp/a.skea", "").is_err());
        assert!(validate_canvas_rename("/tmp/a.skea", "   ").is_err());
        assert!(validate_canvas_rename("/tmp/a.skea", ".skea").is_err());
        assert!(validate_canvas_rename("/tmp/a.skea", ".").is_err());
        assert!(validate_canvas_rename("/tmp/a.skea", "..").is_err());
        assert!(validate_canvas_rename("/tmp/a.skea", "../evil").is_err());
        assert!(validate_canvas_rename("/tmp/a.skea", "sub/name").is_err());
        assert!(validate_canvas_rename("/tmp/a.skea", "sub\\name").is_err());

        // Must enforce `.skea` extension on old_path.
        assert!(validate_canvas_rename("/tmp/notes.txt", "renamed").is_err());
        assert!(validate_canvas_rename("/tmp/secret", "renamed").is_err());

        // Windows-illegal characters, NUL bytes, and control characters.
        for bad in [
            "a:b", "a*b", "a?b", "a\"b", "a<b", "a>b", "a|b", "a\0b", "a\nb", "a\tb",
        ] {
            assert!(
                validate_canvas_rename("/tmp/a.skea", bad).is_err(),
                "expected {bad:?} to be rejected"
            );
        }

        // Trailing dots and spaces (raw and before `.skea`).
        for bad in ["name.", "name ", "name..", "name .skea", "name..skea"] {
            assert!(
                validate_canvas_rename("/tmp/a.skea", bad).is_err(),
                "expected {bad:?} to be rejected"
            );
        }

        // Reserved Windows device names (case-insensitive, with or without extension).
        for bad in [
            "CON",
            "con",
            "CON.skea",
            "PRN",
            "AUX",
            "NUL",
            "nul.backup",
            "COM1",
            "com9",
            "LPT1",
            "lpt9.skea",
        ] {
            assert!(
                validate_canvas_rename("/tmp/a.skea", bad).is_err(),
                "expected reserved name {bad:?} to be rejected"
            );
        }

        // Non-reserved names and valid unicode/spaces are allowed.
        assert_eq!(
            validate_canvas_rename("/tmp/a.skea", "renamed").unwrap().1,
            Path::new("/tmp/renamed.skea")
        );
        assert_eq!(
            validate_canvas_rename("/tmp/a.skea", "renamed.SKEA")
                .unwrap()
                .1,
            Path::new("/tmp/renamed.SKEA")
        );
        assert_eq!(
            validate_canvas_rename("/tmp/a.skea", "COM10").unwrap().1,
            Path::new("/tmp/COM10.skea")
        );
        assert_eq!(
            validate_canvas_rename("/tmp/a.skea", "My Canvas 2")
                .unwrap()
                .1,
            Path::new("/tmp/My Canvas 2.skea")
        );
    }

    #[test]
    fn rename_canvas_file_enforces_extension_and_supports_case_only_rename() {
        let dir = std::env::temp_dir().join(format!("inskea-rename-canvas-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let txt = dir.join("notes.txt");
        std::fs::write(&txt, b"hello").unwrap();
        assert!(rename_canvas_file(txt.to_str().unwrap(), "other").is_err());

        let foo = dir.join("foo.skea");
        std::fs::write(&foo, b"canvas-data").unwrap();
        let (_, renamed) = rename_canvas_file(foo.to_str().unwrap(), "Foo").unwrap();
        assert_eq!(renamed, dir.join("Foo.skea"));
        assert_eq!(std::fs::read(&renamed).unwrap(), b"canvas-data");

        // Renaming to an existing distinct file must fail.
        let other = dir.join("bar.skea");
        std::fs::write(&other, b"other-data").unwrap();
        assert!(rename_canvas_file(renamed.to_str().unwrap(), "bar").is_err());
        assert_eq!(std::fs::read(&other).unwrap(), b"other-data");

        // On case-sensitive filesystems, renaming over a distinct case-variant file must fail.
        let lower = dir.join("foo.skea");
        if !lower.exists() {
            std::fs::write(&lower, b"distinct-lower").unwrap();
            assert!(rename_canvas_file(renamed.to_str().unwrap(), "foo").is_err());
            assert_eq!(std::fs::read(&lower).unwrap(), b"distinct-lower");
        }

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn list_canvases_follows_symlinks_for_metadata() {
        let base = std::env::temp_dir().join(format!("inskea-symlink-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let target_dir = base.join("targets");
        let list_dir = base.join("library");
        std::fs::create_dir_all(&target_dir).unwrap();
        std::fs::create_dir_all(&list_dir).unwrap();

        let payload = format!(
            r#"{{"format_version":13,"scene":{{"elements":[{{"type":"Rectangle","pad":"{}"}}]}}}}"#,
            "x".repeat(512)
        );
        let target = target_dir.join("real.skea");
        std::fs::write(&target, payload.as_bytes()).unwrap();
        let link = list_dir.join("linked.skea");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        let entries = list_canvases_in_dir(&list_dir, &ElementCountCache::new(64)).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "linked");
        assert_eq!(entries[0].size_bytes, payload.len() as u64);
        assert_eq!(entries[0].element_count, 1);

        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn canvas_metadata_store_round_trips() {
        let dir = std::env::temp_dir().join(format!("inskea-meta-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let meta_path = dir.join("canvas_meta.json");

        let mut store = CanvasMetadataStore::default();
        store.pinned.push("/tmp/board.skea".into());
        store
            .last_opened_ms
            .insert("/tmp/board.skea".into(), 1_700_000_000_000);
        store
            .custom_previews
            .insert("/tmp/board.skea".into(), "/tmp/cover.png".into());

        write_meta_to_path(&meta_path, &store).unwrap();
        let loaded = read_meta_from_path(&meta_path).unwrap();
        assert_eq!(loaded, store);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn canvas_metadata_migrates_removes_and_restores() {
        let mut store = CanvasMetadataStore::default();
        store.pinned.push("/tmp/a.skea".into());
        store.last_opened_ms.insert("/tmp/a.skea".into(), 42);
        store
            .custom_previews
            .insert("/tmp/a.skea".into(), "/tmp/cover.png".into());

        assert!(migrate_canvas_meta(
            &mut store,
            "/tmp/a.skea",
            "/tmp/b.skea"
        ));
        assert_eq!(store.pinned, vec!["/tmp/b.skea"]);
        assert_eq!(store.last_opened_ms.get("/tmp/b.skea"), Some(&42));
        assert_eq!(
            store.custom_previews.get("/tmp/b.skea").map(String::as_str),
            Some("/tmp/cover.png")
        );

        assert!(remove_canvas_meta(&mut store, "/tmp/b.skea"));
        assert!(store.pinned.is_empty());
        assert!(store.last_opened_ms.is_empty());
        assert!(store.custom_previews.is_empty());

        restore_canvas_meta_in_store(
            &mut store,
            "/tmp/b.skea",
            true,
            Some(42),
            Some("/tmp/cover.png".into()),
        );
        assert_eq!(store.pinned, vec!["/tmp/b.skea"]);
        assert_eq!(store.last_opened_ms.get("/tmp/b.skea"), Some(&42));
        assert_eq!(
            store.custom_previews.get("/tmp/b.skea").map(String::as_str),
            Some("/tmp/cover.png")
        );
    }

    #[test]
    fn counts_elements_from_skea_without_full_decode() {
        let dir = std::env::temp_dir().join(format!("inskea-count-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sample.skea");
        std::fs::write(
            &path,
            r#"{"format_version":12,"scene":{"elements":[{"type":"Rectangle"},{"type":"Text"}]}}"#,
        )
        .unwrap();

        assert_eq!(count_skea_elements(&path), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn streaming_element_counter_handles_escapes_nesting_key_order_and_tiny_buffers() {
        let cases: &[(&str, usize)] = &[
            (r#"{"format_version":13,"scene":{"elements":[]}}"#, 0),
            (r#"{"format_version":13,"scene":{"next_id":1}}"#, 0),
            (
                r#"{"scene":{"catalogue":[{"elements":[1,2,3,4,5]}],"next_id":9,"elements":[{"text":"hello \"],[\"{} \\\\"},{"nested":[1,{"k":"v"},true,null,-42.5e-2]},{"a":{"b":{"c":"\\"}}}]},"format_version":13}"#,
                3,
            ),
            (
                "{\n  \"other\": { \"elements\": [1, 2, 3] },\n  \"scene\": {\n    \"groups\": [[1, 2]],\n    \"elements\": [\n      {\"type\": \"Image\", \"src\": \"data:image/png;base64,AAA\\\"BBB\\\\\"},\n      {\"type\": \"Rect\"}\n    ]\n  }\n}",
                2,
            ),
            (r#"{"scene":{"elements":[{"broken": [1, 2}}"#, 0),
            (r#"{"scene":{"elements":[{},]}}"#, 0),
            (r#"{"scene":null}"#, 0),
            (r#"not json"#, 0),
        ];

        for &(json, expected) in cases {
            // Test both a normal buffer and a tiny 5-byte buffer to stress boundary splits
            // across `\"`, `\\`, keys, whitespace, and nested containers.
            for cap in [5usize, 7, 64 * 1024] {
                let reader = BufReader::with_capacity(cap, json.as_bytes());
                let actual = SkeaElementCounter::new(reader).count().unwrap_or(0);
                assert_eq!(actual, expected, "cap={cap} json={json}");
            }
        }
    }

    #[test]
    fn corrupted_canvas_metadata_backs_up_and_recovers_for_future_writes() {
        let dir = std::env::temp_dir().join(format!("inskea-corrupt-meta-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let meta_path = dir.join("canvas_meta.json");
        let backup_path = corrupt_meta_backup_path(&meta_path);

        // Corrupt JSON payload should be moved aside to `.corrupt` and allow writes to proceed.
        std::fs::write(&meta_path, b"{ truncated json").unwrap();
        let updated = update_meta_at_path(&meta_path, |store| {
            store.pinned.push("/tmp/recovered.skea".into());
            Ok(true)
        })
        .expect("corrupted metadata should recover cleanly");
        assert_eq!(updated.pinned, vec!["/tmp/recovered.skea"]);
        assert_eq!(
            std::fs::read(&backup_path).unwrap(),
            b"{ truncated json".to_vec()
        );
        assert_eq!(read_meta_from_path(&meta_path).unwrap(), updated);

        // Invalid UTF-8 bytes should also recover without permanently blocking reads or writes.
        std::fs::write(&meta_path, [0xff, 0xfe, 0x00, 0x01]).unwrap();
        let loaded = read_meta_from_path(&meta_path).expect("invalid UTF-8 should recover");
        assert_eq!(loaded, CanvasMetadataStore::default());
        assert_eq!(
            std::fs::read(&backup_path).unwrap(),
            vec![0xff, 0xfe, 0x00, 0x01]
        );
        assert!(!meta_path.exists());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn element_count_cache_reuses_unchanged_entries_and_invalidates_on_change() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let cache = ElementCountCache::new(MAX_ELEMENT_COUNT_CACHE_ENTRIES);
        let calls = AtomicUsize::new(0);
        let path = PathBuf::from("/tmp/board.skea");
        let get = |modified_ms, size_bytes, val| {
            let Ok(v) = cache.get_or_compute_batch(
                &[(
                    path.clone(),
                    FileStat {
                        modified_ms,
                        size_bytes,
                    },
                )],
                |_| {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Ok::<_, std::convert::Infallible>(val)
                },
            );
            v[0]
        };

        assert_eq!(get(1_000, 256, 3), 3);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Same (path, modified_ms, size_bytes) returns cached value without re-reading.
        assert_eq!(get(1_000, 256, 99), 3);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Changed modified_ms triggers recount.
        assert_eq!(get(2_000, 256, 5), 5);
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        // Changed size_bytes triggers recount.
        assert_eq!(get(2_000, 512, 7), 7);
        assert_eq!(calls.load(Ordering::SeqCst), 3);

        // End-to-end directory scan populates and updates via file size change.
        let dir = std::env::temp_dir().join(format!("inskea-list-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("diagram.skea");
        std::fs::write(
            &file,
            r#"{"format_version":13,"scene":{"elements":[{"type":"Rectangle"}]}}"#,
        )
        .unwrap();

        let dir_cache = ElementCountCache::new(MAX_ELEMENT_COUNT_CACHE_ENTRIES);
        let first = list_canvases_in_dir(&dir, &dir_cache).unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].element_count, 1);

        std::fs::write(
            &file,
            r#"{"format_version":13,"scene":{"elements":[{"type":"Rectangle"},{"type":"Ellipse"}]}}"#,
        )
        .unwrap();
        let second = list_canvases_in_dir(&dir, &dir_cache).unwrap();
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].element_count, 2);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    #[ignore]
    fn bench_list_canvases_cold() {
        let dir = std::env::temp_dir().join(format!("inskea-bench-lib-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let blob = "A".repeat(120_000);
        let elem = r##"{"type":"Rectangle","data":{"id":1,"world_point":{"x":10,"y":20},"width":100,"height":50,"rotation":0,"style":{"stroke_color":"#ffffff","fill_color":null,"stroke_width":2,"font_size":18,"stroke_style":"Solid","edge_style":"Sharp","roundness":6,"opacity":1},"embedded_text":null}}"##;
        let mut elements = String::new();
        for i in 0..40 {
            if i > 0 {
                elements.push(',');
            }
            elements.push_str(elem);
        }
        let img_elem = format!(
            r##",{{"type":"Image","data":{{"id":99,"world_point":{{"x":0,"y":0}},"width":100,"height":100,"rotation":0,"style":{{"stroke_color":"#ffffff","fill_color":null,"stroke_width":2,"font_size":18,"stroke_style":"Solid","edge_style":"Sharp","roundness":6,"opacity":1}},"embedded_text":null}},"src":"data:image/png;base64,{blob}"}}"##
        );
        let payload = format!(
            r#"{{"format_version":13,"scene":{{"elements":[{elements}{img_elem}],"next_id":100,"groups":[],"next_group_id":1}}}}"#
        );

        for i in 0..120 {
            let p = dir.join(format!("board_{i:03}.skea"));
            std::fs::write(&p, payload.as_bytes()).unwrap();
        }

        let t0 = std::time::Instant::now();
        let entries = list_canvases_in_dir(&dir, &ElementCountCache::new(MAX_ELEMENT_COUNT_CACHE_ENTRIES)).unwrap();
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        assert_eq!(entries.len(), 120);
        assert!(entries.iter().all(|e| e.element_count == 41));
        println!("tauri_list_canvases_cold (120 x 135KB): {:>8.2} ms", ms);

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
