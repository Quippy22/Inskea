use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::fs_ops::{
    has_extension, open_folder_in_file_manager, remove_if_exists, validate_dir_path,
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

#[derive(Deserialize)]
struct SkeaSceneCount {
    #[serde(default)]
    elements: Vec<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
struct SkeaCountProbe {
    scene: SkeaSceneCount,
}

/// Stream-count elements in a `.skea` file without allocating element payloads
/// (such as embedded base64 images or freehand point arrays).
fn count_skea_elements(path: &Path) -> usize {
    let Ok(file) = fs::File::open(path) else {
        return 0;
    };
    let reader = std::io::BufReader::new(file);
    serde_json::from_reader::<_, SkeaCountProbe>(reader)
        .map(|probe| probe.scene.elements.len())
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

fn validate_canvas_rename(old_path: &str, new_name: &str) -> Result<PathBuf, String> {
    let src = validate_file_path(old_path)?;
    let trimmed = new_name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.eq_ignore_ascii_case(".skea")
        || trimmed.contains(['/', '\\'])
    {
        return Err("invalid canvas name".into());
    }
    let file_name = if trimmed.to_ascii_lowercase().ends_with(".skea") {
        trimmed.to_string()
    } else {
        format!("{trimmed}.skea")
    };
    let parent = src
        .parent()
        .ok_or_else(|| "canvas path must have a parent directory".to_string())?;
    Ok(parent.join(file_name))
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
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || !has_extension(&path, "skea") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let size_bytes = meta.len();
        let modified_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let element_count = cache.get_or_count(&path, modified_ms, size_bytes, count_skea_elements);
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("untitled")
            .to_string();
        items.push(CanvasFileEntry {
            path: path.to_string_lossy().to_string(),
            name,
            size_bytes,
            modified_ms,
            element_count,
        });
    }
    items.sort_by(|a, b| {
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
    tauri::async_runtime::spawn_blocking(move || {
        let folder = resolve_save_dir(&app_handle, dir)?;
        list_canvases_in_dir(&folder, element_count_cache())
    })
    .await
    .map_err(|e| format!("list canvases task failed: {e}"))?
}

#[tauri::command]
pub async fn load_canvas_meta(app_handle: tauri::AppHandle) -> Result<CanvasMetadataStore, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = CANVAS_META_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let path = setup::canvas_meta_file(&app_handle)?;
        read_meta_from_path(&path)
    })
    .await
    .map_err(|e| format!("canvas meta task failed: {e}"))?
}

#[tauri::command]
pub async fn set_canvas_pinned(
    app_handle: tauri::AppHandle,
    path: String,
    pinned: bool,
) -> Result<CanvasMetadataStore, String> {
    tauri::async_runtime::spawn_blocking(move || {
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
    .map_err(|e| format!("canvas meta task failed: {e}"))?
}

#[tauri::command]
pub async fn record_canvas_opened(
    app_handle: tauri::AppHandle,
    path: String,
) -> Result<CanvasMetadataStore, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _ = validate_file_path(&path)?;
        update_canvas_meta(&app_handle, |store| {
            store.last_opened_ms.insert(path, now_unix_ms());
            Ok(true)
        })
    })
    .await
    .map_err(|e| format!("canvas meta task failed: {e}"))?
}

#[tauri::command]
pub async fn set_canvas_custom_preview(
    app_handle: tauri::AppHandle,
    canvas_path: String,
    preview_path: Option<String>,
) -> Result<CanvasMetadataStore, String> {
    tauri::async_runtime::spawn_blocking(move || {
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
    .map_err(|e| format!("canvas meta task failed: {e}"))?
}

#[tauri::command]
pub fn open_directory(app_handle: tauri::AppHandle, dir: Option<String>) -> Result<(), String> {
    let folder = resolve_save_dir(&app_handle, dir)?;
    open_folder_in_file_manager(&folder)
}

#[tauri::command]
pub async fn delete_canvas(app_handle: tauri::AppHandle, path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let validated = validate_file_path(&path)?;
        if !has_extension(&validated, "skea") {
            return Err("can only delete .skea canvas files".into());
        }
        remove_if_exists(&validated, "canvas")?;
        element_count_cache().remove(&validated);
        let _ = update_canvas_meta(&app_handle, |store| Ok(remove_canvas_meta(store, &path)));
        Ok(())
    })
    .await
    .map_err(|e| format!("delete canvas task failed: {e}"))?
}

#[tauri::command]
pub async fn rename_canvas(
    app_handle: tauri::AppHandle,
    old_path: String,
    new_name: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let src = validate_file_path(&old_path)?;
        let dest = validate_canvas_rename(&old_path, &new_name)?;
        if dest == src {
            return Ok(dest.to_string_lossy().to_string());
        }
        if dest.exists() {
            return Err("a canvas with that name already exists".into());
        }
        fs::rename(&src, &dest).map_err(|e| format!("failed to rename canvas: {e}"))?;
        element_count_cache().remove(&src);
        let new_path = dest.to_string_lossy().to_string();
        let _ = update_canvas_meta(&app_handle, |store| {
            Ok(migrate_canvas_meta(store, &old_path, &new_path))
        });
        Ok(new_path)
    })
    .await
    .map_err(|e| format!("rename canvas task failed: {e}"))?
}

#[tauri::command]
pub async fn restore_canvas_meta(
    app_handle: tauri::AppHandle,
    path: String,
    pinned: bool,
    last_opened_ms: Option<u64>,
    custom_preview_path: Option<String>,
) -> Result<CanvasMetadataStore, String> {
    tauri::async_runtime::spawn_blocking(move || {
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
    .map_err(|e| format!("canvas meta task failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_rename_validates_name_and_appends_extension() {
        assert!(validate_canvas_rename("/tmp/a.skea", "").is_err());
        assert!(validate_canvas_rename("/tmp/a.skea", ".skea").is_err());
        assert!(validate_canvas_rename("/tmp/a.skea", "../evil").is_err());
        assert!(validate_canvas_rename("/tmp/a.skea", "sub/name").is_err());
        assert_eq!(
            validate_canvas_rename("/tmp/a.skea", "renamed").unwrap(),
            Path::new("/tmp/renamed.skea")
        );
        assert_eq!(
            validate_canvas_rename("/tmp/a.skea", "renamed.SKEA").unwrap(),
            Path::new("/tmp/renamed.SKEA")
        );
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
}
