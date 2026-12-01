use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager};

mod setup;
mod updater;

static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Give the process the same AppUserModelID the NSIS shortcut uses, so the
/// taskbar, jump lists, and notifications group under the installed app.
#[cfg(windows)]
fn set_app_user_model_id(identifier: &str) {
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;

    let app_id: Vec<u16> = identifier
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // A failed call leaves the default process identity in place; startup continues.
    let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(app_id.as_ptr()) };
}

/// Close-request state shared with the webview.
///
/// `armed` becomes true once the frontend listener is registered, so a close
/// during startup is not swallowed. `confirmed` is set when the frontend has
/// resolved the unsaved-changes prompt and wants the window to close.
struct CloseGuard {
    confirmed: AtomicBool,
    armed: AtomicBool,
}

/// Write a file through a sibling temp file so an interrupted save cannot
/// truncate the previous contents.
fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "file path must have a parent directory".to_string())?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "file path must name a UTF-8 file".to_string())?;
    let id = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".{name}.{}.{id}.tmp", std::process::id()));

    fs::write(&tmp, data).map_err(|e| format!("failed to write file: {e}"))?;
    if let Err(first_error) = fs::rename(&tmp, path) {
        // Windows does not replace an existing destination atomically.
        if path.exists() {
            let _ = fs::remove_file(path);
            fs::rename(&tmp, path).map_err(|e| {
                let _ = fs::remove_file(&tmp);
                format!("failed to write file: {e}")
            })
        } else {
            let _ = fs::remove_file(&tmp);
            Err(format!("failed to write file: {first_error}"))
        }
    } else {
        Ok(())
    }
}

fn validate_file_path(path: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(path);
    if path.as_os_str().is_empty() {
        return Err("file path cannot be empty".into());
    }
    if !path.is_absolute() {
        return Err("file path must be absolute".into());
    }
    if path.file_name().is_none() {
        return Err("file path must name a file".into());
    }
    if path
        .components()
        .any(|component| component == Component::ParentDir)
    {
        return Err("file path cannot contain parent-directory components".into());
    }
    Ok(path)
}

#[tauri::command]
fn save_file(path: String, content: String) -> Result<(), String> {
    let path = validate_file_path(&path)?;
    write_atomic(&path, content.as_bytes())
}

#[tauri::command]
fn save_file_binary(path: String, data: Vec<u8>) -> Result<(), String> {
    let path = validate_file_path(&path)?;
    write_atomic(&path, &data)
}

#[tauri::command]
fn save_skea(path: String, content: String) -> Result<(), String> {
    save_file(path, content)
}

#[tauri::command]
fn load_skea(path: String) -> Result<String, String> {
    let path = validate_file_path(&path)?;
    fs::read_to_string(path).map_err(|e| format!("failed to read file: {e}"))
}

#[tauri::command]
fn file_exists(path: String) -> bool {
    validate_file_path(&path)
        .map(|p| p.is_file())
        .unwrap_or(false)
}

/// Snippet ids become file names, so they must not contain path separators.
fn validate_snippet_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || !id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return Err("snippet id must contain only letters, digits, dashes, or underscores".into());
    }
    Ok(())
}

fn catalogue_file(app_handle: &tauri::AppHandle, id: &str) -> Result<PathBuf, String> {
    validate_snippet_id(id)?;
    let mut path = setup::catalogue_dir(app_handle)?;
    path.push(format!("{id}.json"));
    Ok(path)
}

/// Read every global snippet file. Broken files are skipped so one bad entry
/// cannot hide the rest of the catalogue.
#[tauri::command]
fn list_catalogue_snippets(app_handle: tauri::AppHandle) -> Result<Vec<String>, String> {
    let dir = setup::catalogue_dir(&app_handle)?;
    let entries = fs::read_dir(&dir).map_err(|e| format!("failed to read catalogue: {e}"))?;
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
        })
        .collect();
    paths.sort();
    Ok(paths
        .into_iter()
        .filter_map(|path| fs::read_to_string(path).ok())
        .collect())
}

#[tauri::command]
fn save_catalogue_snippet(
    app_handle: tauri::AppHandle,
    id: String,
    content: String,
) -> Result<(), String> {
    let path = catalogue_file(&app_handle, &id)?;
    write_atomic(&path, content.as_bytes())
}

#[tauri::command]
fn delete_catalogue_snippet(app_handle: tauri::AppHandle, id: String) -> Result<(), String> {
    let path = catalogue_file(&app_handle, &id)?;
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("failed to delete snippet: {error}")),
    }
}

fn open_folder_in_file_manager(dir: &Path) -> Result<(), String> {
    let program = if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("failed to open {}: {e}", dir.display()))
}

/// Show the global catalogue folder in the system file manager.
#[tauri::command]
fn open_catalogue_dir(app_handle: tauri::AppHandle) -> Result<(), String> {
    let dir = setup::catalogue_dir(&app_handle)?;
    open_folder_in_file_manager(&dir)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanvasFileEntry {
    pub path: String,
    pub name: String,
    pub size_bytes: u64,
    pub modified_ms: u64,
    pub content: String,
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

fn validate_dir_path(dir: &str) -> Result<PathBuf, String> {
    let trimmed = dir.trim();
    if trimmed.is_empty() {
        return Err("directory path cannot be empty".into());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err("directory path must be absolute".into());
    }
    if path
        .components()
        .any(|component| component == Component::ParentDir)
    {
        return Err("directory path cannot contain parent-directory components".into());
    }
    Ok(path)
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

fn read_meta_from_path(path: &Path) -> Result<CanvasMetadataStore, String> {
    if !path.exists() {
        return Ok(CanvasMetadataStore::default());
    }
    let raw = fs::read_to_string(path).map_err(|e| format!("failed to read canvas metadata: {e}"))?;
    if raw.trim().is_empty() {
        return Ok(CanvasMetadataStore::default());
    }
    serde_json::from_str(&raw).map_err(|e| format!("invalid canvas metadata: {e}"))
}

fn write_meta_to_path(path: &Path, store: &CanvasMetadataStore) -> Result<(), String> {
    let serialized =
        serde_json::to_string_pretty(store).map_err(|e| format!("failed to serialize metadata: {e}"))?;
    write_atomic(path, serialized.as_bytes())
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

#[tauri::command]
fn list_canvases(
    app_handle: tauri::AppHandle,
    dir: Option<String>,
) -> Result<Vec<CanvasFileEntry>, String> {
    let folder = resolve_save_dir(&app_handle, dir)?;
    let entries = fs::read_dir(&folder).map_err(|e| format!("failed to read directory: {e}"))?;
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_skea = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("skea"));
        if !is_skea {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        let modified_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("untitled")
            .to_string();
        items.push(CanvasFileEntry {
            path: path.to_string_lossy().to_string(),
            name,
            size_bytes: meta.len(),
            modified_ms,
            content,
        });
    }
    items.sort_by(|a, b| b.modified_ms.cmp(&a.modified_ms).then_with(|| a.name.cmp(&b.name)));
    Ok(items)
}

#[tauri::command]
fn load_canvas_meta(app_handle: tauri::AppHandle) -> Result<CanvasMetadataStore, String> {
    let path = setup::canvas_meta_file(&app_handle)?;
    read_meta_from_path(&path)
}

#[tauri::command]
fn set_canvas_pinned(
    app_handle: tauri::AppHandle,
    path: String,
    pinned: bool,
) -> Result<CanvasMetadataStore, String> {
    let _ = validate_file_path(&path)?;
    let meta_path = setup::canvas_meta_file(&app_handle)?;
    let mut store = read_meta_from_path(&meta_path)?;
    store.pinned.retain(|p| p != &path);
    if pinned {
        store.pinned.push(path);
    }
    write_meta_to_path(&meta_path, &store)?;
    Ok(store)
}

#[tauri::command]
fn record_canvas_opened(
    app_handle: tauri::AppHandle,
    path: String,
) -> Result<CanvasMetadataStore, String> {
    let _ = validate_file_path(&path)?;
    let meta_path = setup::canvas_meta_file(&app_handle)?;
    let mut store = read_meta_from_path(&meta_path)?;
    store.last_opened_ms.insert(path, now_unix_ms());
    write_meta_to_path(&meta_path, &store)?;
    Ok(store)
}

#[tauri::command]
fn set_canvas_custom_preview(
    app_handle: tauri::AppHandle,
    canvas_path: String,
    preview_path: Option<String>,
) -> Result<CanvasMetadataStore, String> {
    let _ = validate_file_path(&canvas_path)?;
    let meta_path = setup::canvas_meta_file(&app_handle)?;
    let mut store = read_meta_from_path(&meta_path)?;
    match preview_path {
        Some(p) => {
            let _ = validate_file_path(&p)?;
            store.custom_previews.insert(canvas_path, p);
        }
        None => {
            store.custom_previews.remove(&canvas_path);
        }
    }
    write_meta_to_path(&meta_path, &store)?;
    Ok(store)
}

#[tauri::command]
fn open_directory(app_handle: tauri::AppHandle, dir: Option<String>) -> Result<(), String> {
    let folder = resolve_save_dir(&app_handle, dir)?;
    open_folder_in_file_manager(&folder)
}

#[tauri::command]
fn delete_canvas(app_handle: tauri::AppHandle, path: String) -> Result<(), String> {
    let validated = validate_file_path(&path)?;
    let is_skea = validated
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("skea"));
    if !is_skea {
        return Err("can only delete .skea canvas files".into());
    }
    match fs::remove_file(&validated) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("failed to delete canvas: {error}")),
    }
    if let Ok(meta_path) = setup::canvas_meta_file(&app_handle) {
        if let Ok(mut store) = read_meta_from_path(&meta_path) {
            if remove_canvas_meta(&mut store, &path) {
                let _ = write_meta_to_path(&meta_path, &store);
            }
        }
    }
    Ok(())
}

#[tauri::command]
fn rename_canvas(
    app_handle: tauri::AppHandle,
    old_path: String,
    new_name: String,
) -> Result<String, String> {
    let src = validate_file_path(&old_path)?;
    let dest = validate_canvas_rename(&old_path, &new_name)?;
    if dest == src {
        return Ok(dest.to_string_lossy().to_string());
    }
    if dest.exists() {
        return Err("a canvas with that name already exists".into());
    }
    fs::rename(&src, &dest).map_err(|e| format!("failed to rename canvas: {e}"))?;
    let new_path = dest.to_string_lossy().to_string();
    if let Ok(meta_path) = setup::canvas_meta_file(&app_handle) {
        if let Ok(mut store) = read_meta_from_path(&meta_path) {
            if migrate_canvas_meta(&mut store, &old_path, &new_path) {
                let _ = write_meta_to_path(&meta_path, &store);
            }
        }
    }
    Ok(new_path)
}

#[tauri::command]
fn restore_canvas_meta(
    app_handle: tauri::AppHandle,
    path: String,
    pinned: bool,
    last_opened_ms: Option<u64>,
    custom_preview_path: Option<String>,
) -> Result<CanvasMetadataStore, String> {
    let _ = validate_file_path(&path)?;
    if let Some(ref preview) = custom_preview_path {
        let _ = validate_file_path(preview)?;
    }
    let meta_path = setup::canvas_meta_file(&app_handle)?;
    let mut store = read_meta_from_path(&meta_path)?;
    restore_canvas_meta_in_store(&mut store, &path, pinned, last_opened_ms, custom_preview_path);
    write_meta_to_path(&meta_path, &store)?;
    Ok(store)
}

/// Image formats the editor can embed, with the MIME type used in their data URL.
const IMAGE_MIME_TYPES: &[(&str, &str)] = &[
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("jfif", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("svg", "image/svg+xml"),
    ("bmp", "image/bmp"),
    ("avif", "image/avif"),
];

/// The MIME type for a supported image path, or `None` for other files.
fn image_mime(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    IMAGE_MIME_TYPES
        .iter()
        .find(|(name, _)| *name == extension)
        .map(|(_, mime)| *mime)
}

/// Read an image file and return it as a data URL the canvas can render.
#[tauri::command]
fn read_image_data(path: String) -> Result<String, String> {
    use base64::Engine;

    let path = validate_file_path(&path)?;
    let mime = image_mime(&path).ok_or_else(|| {
        "unsupported image type (expected PNG, JPEG, GIF, WebP, SVG, or BMP)".to_string()
    })?;
    let bytes = fs::read(path).map_err(|e| format!("failed to read image: {e}"))?;
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!("data:{mime};base64,{data}"))
}

#[cfg(test)]
mod tests {
    use super::{
        file_exists, image_mime, is_skea_arg, migrate_canvas_meta, read_meta_from_path,
        remove_canvas_meta, resolve_arg, restore_canvas_meta_in_store, validate_canvas_rename,
        validate_dir_path, validate_file_path, validate_snippet_id, write_atomic,
        write_meta_to_path, CanvasMetadataStore,
    };
    use std::path::Path;

    #[test]
    fn file_paths_must_be_absolute_files() {
        assert!(validate_file_path("drawing.skea").is_err());
        assert!(validate_file_path("/tmp/../drawing.skea").is_err());
        assert!(validate_file_path("/").is_err());
        assert!(validate_file_path("/tmp/drawing.skea").is_ok());
    }

    #[test]
    fn file_exists_checks_existing_files() {
        assert!(!file_exists("drawing.skea".into()));
        assert!(!file_exists("/nonexistent/file/path/test.skea".into()));
    }

    #[test]
    fn command_line_drawing_arguments_are_recognized() {
        assert!(is_skea_arg("drawing.skea"));
        assert!(is_skea_arg("file:///tmp/drawing.skea"));
        assert!(is_skea_arg("DRAWING.SKEA"));
        assert!(!is_skea_arg("--autosave"));
        assert!(!is_skea_arg("notes.txt"));
    }

    #[test]
    fn relative_drawing_arguments_resolve_against_the_cwd() {
        assert_eq!(
            resolve_arg("drawing.skea", Some(Path::new("/home/user"))).as_deref(),
            Some("/home/user/drawing.skea")
        );
        assert_eq!(
            resolve_arg("file:///tmp/drawing.skea", None).as_deref(),
            Some("/tmp/drawing.skea")
        );
    }

    #[test]
    fn snippet_ids_are_safe_file_names() {
        assert!(validate_snippet_id("my-shape_2").is_ok());
        assert!(validate_snippet_id("").is_err());
        assert!(validate_snippet_id("../escape").is_err());
        assert!(validate_snippet_id("with/slash").is_err());
        assert!(validate_snippet_id("spaces here").is_err());
    }

    #[test]
    fn image_extensions_map_to_mime_types() {
        assert_eq!(image_mime(Path::new("/tmp/photo.PNG")), Some("image/png"));
        assert_eq!(
            image_mime(Path::new("/tmp/logo.svg")),
            Some("image/svg+xml")
        );
        assert_eq!(image_mime(Path::new("/tmp/scan.jpeg")), Some("image/jpeg"));
        assert_eq!(image_mime(Path::new("/tmp/drawing.skea")), None);
    }

    #[test]
    fn atomic_write_replaces_existing_contents() {
        let dir = std::env::temp_dir().join(format!("inskea-atomic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("drawing.skea");

        write_atomic(&path, b"first").unwrap();
        write_atomic(&path, b"second").unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn dir_paths_must_be_absolute_without_parent_traversal() {
        assert!(validate_dir_path("").is_err());
        assert!(validate_dir_path("relative/dir").is_err());
        assert!(validate_dir_path("/tmp/../other").is_err());
        assert!(validate_dir_path("/tmp/inskea").is_ok());
    }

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
        store.last_opened_ms.insert("/tmp/board.skea".into(), 1_700_000_000_000);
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

        assert!(migrate_canvas_meta(&mut store, "/tmp/a.skea", "/tmp/b.skea"));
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
}

#[tauri::command]
fn set_window_title(window: tauri::Window, title: String) {
    let _ = window.set_title(&title);
}

/// Close the window after the frontend has resolved the unsaved-changes
/// prompt. The close request event handler checks this flag so the second
/// close attempt goes through.
#[tauri::command]
fn close_window(window: tauri::Window, state: tauri::State<CloseGuard>) {
    state.confirmed.store(true, Ordering::SeqCst);
    let _ = window.close();
}

/// Let close requests be intercepted. Called by the frontend only after its
/// close listener is registered; until then the window closes normally.
#[tauri::command]
fn arm_close_guard(state: tauri::State<CloseGuard>) {
    state.armed.store(true, Ordering::SeqCst);
}

#[tauri::command]
fn startup_file() -> Option<String> {
    let cwd = std::env::current_dir().ok();
    // `args()` panics on non-UTF-8 arguments; a file path may not be UTF-8.
    std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .find(|arg| is_skea_arg(arg))
        .and_then(|arg| resolve_arg(&arg, cwd.as_deref()))
}

/// Check whether a command-line argument names an Inskea drawing.
fn is_skea_arg(arg: &str) -> bool {
    if arg.starts_with('-') {
        return false;
    }
    arg.strip_prefix("file://")
        .unwrap_or(arg)
        .to_ascii_lowercase()
        .ends_with(".skea")
}

/// Turn an OS argument into an absolute path. File managers usually pass an
/// absolute path, but a relative path or `file://` URI is possible.
fn resolve_arg(arg: &str, cwd: Option<&Path>) -> Option<String> {
    let arg = arg.strip_prefix("file://").unwrap_or(arg);
    let path = Path::new(arg);
    let full = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd?.join(path)
    };
    full.to_str().map(str::to_string)
}

#[tauri::command]
fn get_documents_dir(app_handle: tauri::AppHandle) -> Result<String, String> {
    setup::documents_dir(&app_handle).map(|p| p.to_string_lossy().to_string())
}

#[tauri::command]
fn save_settings(app_handle: tauri::AppHandle, content: String) -> Result<(), String> {
    let path = setup::settings_file(&app_handle)?;
    write_atomic(&path, content.as_bytes())
}

#[tauri::command]
fn load_settings(app_handle: tauri::AppHandle) -> Result<String, String> {
    let path = setup::settings_file(&app_handle)?;
    if path.exists() {
        fs::read_to_string(&path).map_err(|e| format!("failed to read settings: {e}"))
    } else {
        Ok(String::new())
    }
}

#[tauri::command]
fn get_font_paths(app_handle: tauri::AppHandle) -> Result<Vec<String>, String> {
    setup::install_fonts(&app_handle).map(|paths| {
        paths
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect()
    })
}

/// Return the installed font files as base64, so PNG export can embed them in
/// the intermediate SVG. An SVG loaded into an `<img>` cannot use the app's
/// `@font-face` rules, and Cabin is not installed system-wide.
#[tauri::command]
fn get_font_data(app_handle: tauri::AppHandle) -> Result<Vec<String>, String> {
    use base64::Engine;
    let mut fonts = Vec::new();
    for path in setup::installed_font_paths(&app_handle)? {
        // Keep the regular/italic positions meaningful: stop if one is
        // missing rather than returning the italic font as index 0.
        if !path.is_file() {
            break;
        }
        let bytes = fs::read(&path).map_err(|e| format!("failed to read font: {e}"))?;
        fonts.push(base64::engine::general_purpose::STANDARD.encode(bytes));
    }
    Ok(fonts)
}

#[tauri::command]
async fn check_for_update() -> Result<updater::UpdateCheck, String> {
    tauri::async_runtime::spawn_blocking(updater::check_for_update)
        .await
        .map_err(|e| format!("update task failed: {e}"))?
}

#[tauri::command]
async fn install_update(
    release_url: String,
    asset_name: Option<String>,
    asset_url: Option<String>,
) -> Result<updater::UpdateOutcome, String> {
    tauri::async_runtime::spawn_blocking(move || {
        updater::install_or_open(&release_url, asset_name.as_deref(), asset_url.as_deref())
    })
    .await
    .map_err(|e| format!("update task failed: {e}"))?
}

#[tauri::command]
fn relaunch_app(app_handle: tauri::AppHandle, state: tauri::State<CloseGuard>) {
    state.confirmed.store(true, Ordering::SeqCst);
    updater::relaunch(&app_handle);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let context = tauri::generate_context!();

    #[cfg(windows)]
    {
        set_app_user_model_id(context.config().identifier.as_str());
        if std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_none() {
            std::env::set_var(
                "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
                "--enable-gpu-rasterization --enable-zero-copy --ignore-gpu-blocklist",
            );
        }
    }

    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WEBKIT_DISABLE_COMPOSITING_MODE").is_none() {
            std::env::set_var("WEBKIT_DISABLE_COMPOSITING_MODE", "0");
        }
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            if let Some(path) = argv
                .iter()
                .skip(1)
                .find(|arg| is_skea_arg(arg))
                .and_then(|arg| resolve_arg(arg, Some(Path::new(&cwd))))
            {
                let _ = app.emit("inskea-open-file", path);
            }
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_focus();
            }
        }))
        .manage(CloseGuard {
            confirmed: AtomicBool::new(false),
            armed: AtomicBool::new(false),
        })
        .invoke_handler(tauri::generate_handler![
            file_exists,
            save_file,
            save_file_binary,
            save_skea,
            load_skea,
            list_catalogue_snippets,
            save_catalogue_snippet,
            delete_catalogue_snippet,
            open_catalogue_dir,
            read_image_data,
            set_window_title,
            close_window,
            arm_close_guard,
            startup_file,
            get_documents_dir,
            save_settings,
            load_settings,
            get_font_paths,
            get_font_data,
            check_for_update,
            install_update,
            relaunch_app,
            list_canvases,
            load_canvas_meta,
            set_canvas_pinned,
            record_canvas_opened,
            set_canvas_custom_preview,
            open_directory,
            delete_canvas,
            rename_canvas,
            restore_canvas_meta
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let guard = window.app_handle().state::<CloseGuard>();
                if guard.armed.load(Ordering::SeqCst) && !guard.confirmed.load(Ordering::SeqCst) {
                    api.prevent_close();
                    let _ = window.emit("inskea-close-requested", ());
                }
            }
        })
        .setup(|app| {
            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
            }
            app.handle().plugin(tauri_plugin_dialog::init())?;
            setup::run(app.handle())?;
            Ok(())
        })
        .run(context)
        .expect("error while running tauri application");
}
