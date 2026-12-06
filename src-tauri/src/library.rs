use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::fs_ops::{
    has_extension, open_folder_in_file_manager, remove_if_exists, run_blocking, validate_dir_path,
    validate_file_path, write_atomic,
};
use crate::setup;

/// Process-wide lock serializing read-modify-write updates to `canvas_meta.json`.
static CANVAS_META_LOCK: Mutex<()> = Mutex::new(());

/// Maximum entries retained in the `.skea` element-count cache before clearing.
const MAX_ELEMENT_COUNT_CACHE_ENTRIES: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CachedElementCount {
    modified_ms: u64,
    size_bytes: u64,
    element_count: usize,
}

#[derive(Default)]
struct ElementCountCache {
    entries: Mutex<HashMap<PathBuf, CachedElementCount>>,
}

impl ElementCountCache {
    #[cfg(test)]
    fn get_or_count(
        &self,
        path: &Path,
        modified_ms: u64,
        size_bytes: u64,
        counter: impl FnOnce(&Path) -> usize,
    ) -> usize {
        if modified_ms != 0 {
            let guard = self
                .entries
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(entry) = guard.get(path) {
                if entry.modified_ms == modified_ms && entry.size_bytes == size_bytes {
                    return entry.element_count;
                }
            }
        }

        let element_count = counter(path);

        if modified_ms != 0 {
            let mut guard = self
                .entries
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if guard.len() >= MAX_ELEMENT_COUNT_CACHE_ENTRIES && !guard.contains_key(path) {
                guard.clear();
            }
            guard.insert(
                path.to_path_buf(),
                CachedElementCount {
                    modified_ms,
                    size_bytes,
                    element_count,
                },
            );
        }

        element_count
    }

    fn lookup_batch(&self, candidates: &[CanvasCandidate]) -> Vec<Option<usize>> {
        let guard = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        candidates
            .iter()
            .map(|c| {
                (c.modified_ms != 0)
                    .then(|| guard.get(&c.path))
                    .flatten()
                    .filter(|e| e.modified_ms == c.modified_ms && e.size_bytes == c.size_bytes)
                    .map(|e| e.element_count)
            })
            .collect()
    }

    fn insert_batch(&self, items: impl IntoIterator<Item = (PathBuf, CachedElementCount)>) {
        let mut guard = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for (path, entry) in items {
            if entry.modified_ms == 0 {
                continue;
            }
            if guard.len() >= MAX_ELEMENT_COUNT_CACHE_ENTRIES && !guard.contains_key(&path) {
                guard.clear();
            }
            guard.insert(path, entry);
        }
    }

    fn remove(&self, path: &Path) {
        let mut guard = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.remove(path);
    }
}

static ELEMENT_COUNT_CACHE: OnceLock<ElementCountCache> = OnceLock::new();

fn element_count_cache() -> &'static ElementCountCache {
    ELEMENT_COUNT_CACHE.get_or_init(ElementCountCache::default)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanvasFileEntry {
    pub path: String,
    pub name: String,
    pub size_bytes: u64,
    pub modified_ms: u64,
    pub element_count: usize,
}

struct CanvasCandidate {
    path: PathBuf,
    size_bytes: u64,
    modified_ms: u64,
}

/// Zero-allocation streaming JSON scanner that counts top-level entries inside
/// `root.scene.elements` and stops immediately when that array closes.
struct SkeaElementCounter<R> {
    reader: R,
}

impl<R: BufRead> SkeaElementCounter<R> {
    fn new(reader: R) -> Self {
        Self { reader }
    }

    fn count(mut self) -> Option<usize> {
        if self.skip_ws()? != b'{' {
            return None;
        }
        self.reader.consume(1);

        loop {
            match self.skip_ws()? {
                b'}' => return Some(0),
                b'"' => {
                    let is_scene = self.read_key_matches(b"scene")?;
                    if self.skip_ws()? != b':' {
                        return None;
                    }
                    self.reader.consume(1);
                    if is_scene {
                        return self.count_inside_scene();
                    }
                    if !self.skip_value() {
                        return None;
                    }
                    match self.skip_ws()? {
                        b',' => self.reader.consume(1),
                        b'}' => return Some(0),
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
    }

    fn count_inside_scene(&mut self) -> Option<usize> {
        if self.skip_ws()? != b'{' {
            return None;
        }
        self.reader.consume(1);

        loop {
            match self.skip_ws()? {
                b'}' => return Some(0),
                b'"' => {
                    let is_elements = self.read_key_matches(b"elements")?;
                    if self.skip_ws()? != b':' {
                        return None;
                    }
                    self.reader.consume(1);
                    if is_elements {
                        return self.count_array();
                    }
                    if !self.skip_value() {
                        return None;
                    }
                    match self.skip_ws()? {
                        b',' => self.reader.consume(1),
                        b'}' => return Some(0),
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
        self.reader.consume(1);

        if self.skip_ws()? == b']' {
            self.reader.consume(1);
            return Some(0);
        }

        let mut count = 0usize;
        loop {
            if !self.skip_value() {
                return None;
            }
            count += 1;
            match self.skip_ws()? {
                b',' => self.reader.consume(1),
                b']' => {
                    self.reader.consume(1);
                    return Some(count);
                }
                _ => return None,
            }
        }
    }

    fn next_byte(&mut self) -> Option<u8> {
        let buf = self.reader.fill_buf().ok()?;
        let byte = *buf.first()?;
        self.reader.consume(1);
        Some(byte)
    }

    fn skip_ws(&mut self) -> Option<u8> {
        loop {
            let buf = self.reader.fill_buf().ok()?;
            if buf.is_empty() {
                return None;
            }
            if let Some(idx) = buf
                .iter()
                .position(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
            {
                let byte = buf[idx];
                if idx > 0 {
                    self.reader.consume(idx);
                }
                return Some(byte);
            }
            let len = buf.len();
            self.reader.consume(len);
        }
    }

    fn read_key_matches(&mut self, target: &[u8]) -> Option<bool> {
        if self.next_byte()? != b'"' {
            return None;
        }
        let mut matched = true;
        let mut pos = 0usize;
        loop {
            match self.next_byte()? {
                b'"' => return Some(matched && pos == target.len()),
                b'\\' => {
                    let _ = self.next_byte()?;
                    matched = false;
                }
                b => {
                    if matched && pos < target.len() && target[pos] == b {
                        pos += 1;
                    } else {
                        matched = false;
                    }
                }
            }
        }
    }

    /// Skip the remainder of a JSON string after its opening `"` has been consumed.
    fn skip_string(&mut self) -> bool {
        let mut escaped = false;
        loop {
            let (found_end, consume_len) = {
                let buf = match self.reader.fill_buf() {
                    Ok(b) if !b.is_empty() => b,
                    _ => return false,
                };
                let mut i = usize::from(escaped);
                escaped = false;
                let mut found = false;
                while i < buf.len() {
                    if let Some(rel) = buf[i..].iter().position(|&b| b == b'"' || b == b'\\') {
                        let pos = i + rel;
                        if buf[pos] == b'"' {
                            i = pos + 1;
                            found = true;
                            break;
                        }
                        if pos + 1 < buf.len() {
                            i = pos + 2;
                        } else {
                            escaped = true;
                            i = buf.len();
                        }
                    } else {
                        i = buf.len();
                    }
                }
                (found, i)
            };
            self.reader.consume(consume_len);
            if found_end {
                return true;
            }
        }
    }

    fn skip_container(&mut self, close_byte: u8) -> bool {
        let mut stack = [0u8; 64];
        stack[0] = close_byte;
        let mut depth: usize = 1;
        let mut overflow: Vec<u8> = Vec::new();

        while depth > 0 {
            let (hit_string, failed, consume_len) = {
                let buf = match self.reader.fill_buf() {
                    Ok(b) if !b.is_empty() => b,
                    _ => return false,
                };
                let mut i = 0;
                let mut hit_string = false;
                let mut failed = false;
                while i < buf.len() {
                    let Some(rel) = buf[i..]
                        .iter()
                        .position(|&b| matches!(b, b'"' | b'{' | b'[' | b'}' | b']'))
                    else {
                        i = buf.len();
                        break;
                    };
                    let pos = i + rel;
                    match buf[pos] {
                        b'"' => {
                            i = pos + 1;
                            hit_string = true;
                            break;
                        }
                        b'{' => {
                            if depth < stack.len() {
                                stack[depth] = b'}';
                            } else {
                                overflow.push(b'}');
                            }
                            depth += 1;
                            i = pos + 1;
                        }
                        b'[' => {
                            if depth < stack.len() {
                                stack[depth] = b']';
                            } else {
                                overflow.push(b']');
                            }
                            depth += 1;
                            i = pos + 1;
                        }
                        b @ (b'}' | b']') => {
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
                            i = pos + 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => unreachable!(),
                    }
                }
                (hit_string, failed, i)
            };
            self.reader.consume(consume_len);
            if failed {
                return false;
            }
            if hit_string && !self.skip_string() {
                return false;
            }
        }
        true
    }

    fn skip_primitive(&mut self) -> bool {
        loop {
            let buf = match self.reader.fill_buf() {
                Ok(b) if !b.is_empty() => b,
                Ok(_) => return true,
                Err(_) => return false,
            };
            if let Some(pos) = buf.iter().position(|b| {
                matches!(
                    b,
                    b' ' | b'\t' | b'\r' | b'\n' | b',' | b']' | b'}' | b':'
                )
            }) {
                self.reader.consume(pos);
                return true;
            }
            let len = buf.len();
            self.reader.consume(len);
        }
    }

    fn skip_value(&mut self) -> bool {
        let Some(first) = self.skip_ws() else {
            return false;
        };
        match first {
            b'"' => {
                self.reader.consume(1);
                self.skip_string()
            }
            b'{' => {
                self.reader.consume(1);
                self.skip_container(b'}')
            }
            b'[' => {
                self.reader.consume(1);
                self.skip_container(b']')
            }
            b't' | b'f' | b'n' | b'-' | b'0'..=b'9' => self.skip_primitive(),
            _ => false,
        }
    }
}

/// Stream-count elements in a `.skea` file without allocating element payloads
/// (such as embedded base64 images or freehand point arrays).
fn count_skea_elements(path: &Path) -> usize {
    let Ok(file) = fs::File::open(path) else {
        return 0;
    };
    let reader = BufReader::with_capacity(64 * 1024, file);
    SkeaElementCounter::new(reader).count().unwrap_or(0)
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

fn stat_canvas_candidate(path: PathBuf) -> Option<CanvasCandidate> {
    let meta = fs::metadata(&path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let size_bytes = meta.len();
    let modified_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    Some(CanvasCandidate {
        path,
        size_bytes,
        modified_ms,
    })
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

    let candidates: Vec<CanvasCandidate> = if skea_paths.len() >= 8 {
        skea_paths
            .into_par_iter()
            .filter_map(stat_canvas_candidate)
            .collect()
    } else {
        skea_paths
            .into_iter()
            .filter_map(stat_canvas_candidate)
            .collect()
    };

    // Single lock acquisition for all cache lookups.
    let mut counts = cache.lookup_batch(&candidates);
    let misses: Vec<usize> = counts
        .iter()
        .enumerate()
        .filter_map(|(i, cached)| cached.is_none().then_some(i))
        .collect();

    if !misses.is_empty() {
        // Count cache misses in parallel across CPU cores with zero lock contention.
        let computed: Vec<(usize, usize)> = if misses.len() >= 2 {
            misses
                .par_iter()
                .map(|&idx| (idx, count_skea_elements(&candidates[idx].path)))
                .collect()
        } else {
            misses
                .iter()
                .map(|&idx| (idx, count_skea_elements(&candidates[idx].path)))
                .collect()
        };

        // Single lock acquisition to record all newly counted files.
        cache.insert_batch(computed.iter().map(|&(idx, element_count)| {
            let c = &candidates[idx];
            (
                c.path.clone(),
                CachedElementCount {
                    modified_ms: c.modified_ms,
                    size_bytes: c.size_bytes,
                    element_count,
                },
            )
        }));

        for (idx, element_count) in computed {
            counts[idx] = Some(element_count);
        }
    }

    let mut items: Vec<CanvasFileEntry> = candidates
        .into_iter()
        .zip(counts)
        .map(|(c, count)| {
            let name = c
                .path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("untitled")
                .to_string();
            CanvasFileEntry {
                path: c.path.to_string_lossy().to_string(),
                name,
                size_bytes: c.size_bytes,
                modified_ms: c.modified_ms,
                element_count: count.unwrap_or(0),
            }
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

        let entries = list_canvases_in_dir(&list_dir, &ElementCountCache::default()).unwrap();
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

        let cache = ElementCountCache::default();
        let calls = AtomicUsize::new(0);
        let path = Path::new("/tmp/board.skea");

        let count1 = cache.get_or_count(path, 1_000, 256, |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            3
        });
        assert_eq!(count1, 3);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Same (path, modified_ms, size_bytes) returns cached value without re-reading.
        let count2 = cache.get_or_count(path, 1_000, 256, |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            99
        });
        assert_eq!(count2, 3);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Changed modified_ms triggers recount.
        let count3 = cache.get_or_count(path, 2_000, 256, |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            5
        });
        assert_eq!(count3, 5);
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        // Changed size_bytes triggers recount.
        let count4 = cache.get_or_count(path, 2_000, 512, |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            7
        });
        assert_eq!(count4, 7);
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

        let dir_cache = ElementCountCache::default();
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
        let entries = list_canvases_in_dir(&dir, &ElementCountCache::default()).unwrap();
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        assert_eq!(entries.len(), 120);
        assert!(entries.iter().all(|e| e.element_count == 41));
        println!("tauri_list_canvases_cold (120 x 135KB): {:>8.2} ms", ms);

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
