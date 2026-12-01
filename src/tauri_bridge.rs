use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], catch)]
    pub async fn invoke(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"])]
    pub fn convert_file_src(path: &str) -> String;

    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "dialog"], catch)]
    pub async fn save(options: JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "dialog"], catch)]
    pub async fn open(options: JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "event"], catch)]
    async fn listen(event: &str, handler: &JsValue) -> Result<JsValue, JsValue>;
}

fn invoke_error(e: JsValue) -> String {
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}

/// Check whether the app is running inside a Tauri webview.
pub fn is_tauri() -> bool {
    let window = match web_sys::window() {
        Some(w) => w,
        None => return false,
    };
    js_sys::Reflect::get(&window, &JsValue::from_str("__TAURI__"))
        .map(|v| !v.is_undefined() && !v.is_null())
        .unwrap_or(false)
}

async fn pick_save_path_with_filter(
    default_name: &str,
    default_dir: Option<&str>,
    filter_name: &str,
    ext: &str,
) -> Option<String> {
    let mut opts = serde_json::json!({
        "defaultPath": default_name,
        "filters": [{ "name": filter_name, "extensions": [ext] }],
    });
    if let Some(dir) = default_dir {
        opts["defaultPath"] = serde_json::json!(format!("{dir}/{default_name}"));
    }
    let args = serde_wasm_bindgen::to_value(&opts).ok()?;
    let result = save(args).await.ok()?;
    result.as_string()
}

/// Open a native save-file dialog for an Inskea drawing (.skea).
pub async fn pick_save_path(default_name: &str, default_dir: Option<&str>) -> Option<String> {
    pick_save_path_with_filter(default_name, default_dir, "Inskea Drawing", "skea").await
}

/// Open a native save-file dialog for SVG export.
pub async fn pick_save_path_svg(default_name: &str, default_dir: Option<&str>) -> Option<String> {
    pick_save_path_with_filter(default_name, default_dir, "SVG Image", "svg").await
}

/// Open a native save-file dialog for PNG export.
pub async fn pick_save_path_png(default_name: &str, default_dir: Option<&str>) -> Option<String> {
    pick_save_path_with_filter(default_name, default_dir, "PNG Image", "png").await
}

/// Open a native save-file dialog for PDF export.
pub async fn pick_save_path_pdf(default_name: &str, default_dir: Option<&str>) -> Option<String> {
    pick_save_path_with_filter(default_name, default_dir, "PDF Document", "pdf").await
}

/// Open a native open-file dialog and return the chosen path, or `None` if cancelled.
/// If `default_dir` is provided, the dialog starts in that directory.
pub async fn pick_open_path(default_dir: Option<&str>) -> Option<String> {
    pick_open_path_with_filter("Inskea Drawing", &["skea"], default_dir).await
}

/// Open a native open-file dialog for an image, or `None` if cancelled.
pub async fn pick_image_path(default_dir: Option<&str>) -> Option<String> {
    pick_open_path_with_filter(
        "Image",
        &[
            "png", "jpg", "jpeg", "jfif", "gif", "webp", "svg", "bmp", "avif",
        ],
        default_dir,
    )
    .await
}

/// Open a native open-file dialog for tabular chart data (CSV/TSV/TXT), or `None` if cancelled.
pub async fn pick_csv_path(default_dir: Option<&str>) -> Option<String> {
    pick_open_path_with_filter(
        "Tabular Data (CSV / TSV)",
        &["csv", "tsv", "txt"],
        default_dir,
    )
    .await
}

fn extract_dialog_path(result: JsValue) -> Option<String> {
    let raw = result.as_string().or_else(|| {
        js_sys::Reflect::get(&result, &JsValue::from_str("path"))
            .ok()
            .and_then(|v| v.as_string())
    })?;
    Some(raw.strip_prefix("file://").unwrap_or(&raw).to_string())
}

async fn pick_open_path_with_filter(
    filter_name: &str,
    extensions: &[&str],
    default_dir: Option<&str>,
) -> Option<String> {
    let mut opts = serde_json::json!({
        "filters": [{ "name": filter_name, "extensions": extensions }],
        "multiple": false,
    });
    if let Some(dir) = default_dir {
        opts["defaultPath"] = serde_json::json!(dir);
    }
    let args = serde_wasm_bindgen::to_value(&opts).ok()?;
    let result = open(args).await.ok()?;
    extract_dialog_path(result)
}

/// Open a native directory picker and return the chosen folder path, or `None` if cancelled.
pub async fn pick_directory(default_dir: Option<&str>) -> Option<String> {
    let mut opts = serde_json::json!({
        "directory": true,
        "multiple": false,
    });
    if let Some(dir) = default_dir {
        opts["defaultPath"] = serde_json::json!(dir);
    }
    let args = serde_wasm_bindgen::to_value(&opts).ok()?;
    let result = open(args).await.ok()?;
    extract_dialog_path(result)
}

/// Read an image file as a `data:` URL, including its MIME type.
pub async fn read_image_data(path: &str) -> Result<String, String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({ "path": path }))
        .map_err(|e| format!("serialization error: {e}"))?;
    let result = invoke("read_image_data", args)
        .await
        .map_err(invoke_error)?;
    result
        .as_string()
        .ok_or_else(|| "failed to read image".into())
}

/// Get the default folder for drawings, `<Documents>/Inskea` (creates it if
/// missing).
pub async fn get_documents_dir() -> Result<String, String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({}))
        .map_err(|e| format!("serialization error: {e}"))?;
    let result = invoke("get_documents_dir", args)
        .await
        .map_err(invoke_error)?;
    result
        .as_string()
        .ok_or_else(|| "failed to get documents dir".into())
}

/// Save content to a file at the given path (no extension enforcement).
pub async fn save_file(path: &str, content: &str) -> Result<(), String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({
        "path": path,
        "content": content,
    }))
    .map_err(|e| format!("serialization error: {e}"))?;
    invoke("save_file", args).await.map_err(invoke_error)?;
    Ok(())
}

/// Save binary data to a file at the given path.
pub async fn save_file_binary(path: &str, data: &[u8]) -> Result<(), String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({
        "path": path,
        "data": data,
    }))
    .map_err(|e| format!("serialization error: {e}"))?;
    invoke("save_file_binary", args)
        .await
        .map_err(invoke_error)?;
    Ok(())
}

/// Append the `.skea` extension unless the path already has it.
pub fn with_skea_extension(path: &str) -> String {
    if path.to_ascii_lowercase().ends_with(".skea") {
        path.to_string()
    } else {
        format!("{path}.skea")
    }
}

/// Save scene content to a file at the given path.
/// Auto-appends `.skea` extension if missing.
pub async fn save_skea(path: &str, content: &str) -> Result<(), String> {
    save_file(&with_skea_extension(path), content).await
}

/// Set the native window title. Tauri windows do not follow `document.title`,
/// so the app calls this whenever the document or dirty state changes.
pub fn set_window_title(title: &str) {
    let args = match serde_wasm_bindgen::to_value(&serde_json::json!({ "title": title })) {
        Ok(args) => args,
        Err(_) => return,
    };
    wasm_bindgen_futures::spawn_local(async move {
        let _ = invoke("set_window_title", args).await;
    });
}

/// Save settings (TOML string) to the app data directory.
pub async fn save_settings(content: &str) -> Result<(), String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({
        "content": content,
    }))
    .map_err(|e| format!("serialization error: {e}"))?;
    invoke("save_settings", args).await.map_err(invoke_error)?;
    Ok(())
}

/// Load settings (TOML string) from the app data directory.
pub async fn load_settings() -> Result<String, String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({}))
        .map_err(|e| format!("serialization error: {e}"))?;
    let result = invoke("load_settings", args).await.map_err(invoke_error)?;
    result
        .as_string()
        .ok_or_else(|| "failed to load settings".into())
}

/// Load scene content from a file at the given path.
pub async fn load_skea(path: &str) -> Result<String, String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({
        "path": path,
    }))
    .map_err(|e| format!("serialization error: {e}"))?;
    let result = invoke("load_skea", args).await.map_err(invoke_error)?;
    result
        .as_string()
        .ok_or_else(|| "failed to load file".into())
}

/// Check whether a file exists at the given absolute path.
pub async fn file_exists(path: &str) -> bool {
    if !is_tauri() {
        return false;
    }
    let Ok(args) = serde_wasm_bindgen::to_value(&serde_json::json!({
        "path": path,
    })) else {
        return false;
    };
    invoke("file_exists", args)
        .await
        .map(|v| v.as_bool().unwrap_or(false))
        .unwrap_or(false)
}

/// Read every global catalogue snippet file.
pub async fn list_catalogue_snippets() -> Result<Vec<String>, String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({}))
        .map_err(|e| format!("serialization error: {e}"))?;
    let result = invoke("list_catalogue_snippets", args)
        .await
        .map_err(invoke_error)?;
    serde_wasm_bindgen::from_value(result).map_err(|e| format!("parse error: {e}"))
}

/// Write one global catalogue snippet file.
pub async fn save_catalogue_snippet(id: &str, content: &str) -> Result<(), String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({
        "id": id,
        "content": content,
    }))
    .map_err(|e| format!("serialization error: {e}"))?;
    invoke("save_catalogue_snippet", args)
        .await
        .map_err(invoke_error)?;
    Ok(())
}

/// Delete one global catalogue snippet file.
pub async fn delete_catalogue_snippet(id: &str) -> Result<(), String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({ "id": id }))
        .map_err(|e| format!("serialization error: {e}"))?;
    invoke("delete_catalogue_snippet", args)
        .await
        .map_err(invoke_error)?;
    Ok(())
}

/// Show the global catalogue folder in the system file manager.
pub async fn open_catalogue_dir() -> Result<(), String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({}))
        .map_err(|e| format!("serialization error: {e}"))?;
    invoke("open_catalogue_dir", args)
        .await
        .map_err(invoke_error)?;
    Ok(())
}

/// Get the paths of the installed font files (regular + italic).
/// The fonts are downloaded into the app-data dir on first launch.
pub async fn get_font_paths() -> Result<Vec<String>, String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({}))
        .map_err(|e| format!("serialization error: {e}"))?;
    let result = invoke("get_font_paths", args).await.map_err(invoke_error)?;
    let v: Vec<String> =
        serde_wasm_bindgen::from_value(result).map_err(|e| format!("parse error: {e}"))?;
    Ok(v)
}

/// Get the installed font files as base64 strings (regular, italic).
pub async fn get_font_data() -> Result<Vec<String>, String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({}))
        .map_err(|e| format!("serialization error: {e}"))?;
    let result = invoke("get_font_data", args).await.map_err(invoke_error)?;
    serde_wasm_bindgen::from_value(result).map_err(|e| format!("parse error: {e}"))
}

/// Turn an absolute file path into an `asset://` URL the webview can load.
pub fn asset_url(path: &str) -> String {
    convert_file_src(path)
}

/// Close the native window, bypassing the unsaved-changes intercept.
pub fn close_window() {
    wasm_bindgen_futures::spawn_local(async move {
        let args = JsValue::from(js_sys::Object::new());
        let _ = invoke("close_window", args).await;
    });
}

/// Register a listener for the native window close request. The Rust side
/// intercepts the OS close button and asks the frontend whether it may close.
pub fn on_close_requested(callback: impl Fn() + 'static) {
    wasm_bindgen_futures::spawn_local(async move {
        let handler = wasm_bindgen::closure::Closure::wrap(Box::new(move |_event: JsValue| {
            callback();
        }) as Box<dyn FnMut(JsValue)>);
        if listen("inskea-close-requested", handler.as_ref())
            .await
            .is_ok()
        {
            let args = JsValue::from(js_sys::Object::new());
            let _ = invoke("arm_close_guard", args).await;
            handler.forget();
        }
    });
}

/// The drawing path passed on the command line at launch, if any.
pub async fn startup_file() -> Option<String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({})).ok()?;
    let result = invoke("startup_file", args).await.ok()?;
    result.as_string()
}

/// Listen for a drawing path forwarded when a second instance is launched.
pub fn on_open_file(callback: impl Fn(String) + 'static) {
    wasm_bindgen_futures::spawn_local(async move {
        let handler = wasm_bindgen::closure::Closure::wrap(Box::new(move |event: JsValue| {
            if let Ok(payload) = js_sys::Reflect::get(&event, &JsValue::from_str("payload")) {
                if let Some(path) = payload.as_string() {
                    callback(path);
                }
            }
        }) as Box<dyn FnMut(JsValue)>);
        let _ = listen("inskea-open-file", handler.as_ref()).await;
        handler.forget();
    });
}

/// Read a numeric field from a JS object, accepting integers and floats.
fn number_field(object: &JsValue, key: &str) -> Option<f64> {
    js_sys::Reflect::get(object, &JsValue::from_str(key))
        .ok()
        .and_then(|value| value.as_f64())
}

/// Listen for OS file drag-and-drop. The callback receives the dropped paths
/// and the drop position in physical pixels, when the platform reports one.
pub fn on_file_drop(callback: impl Fn(Vec<String>, Option<(f64, f64)>) + 'static) {
    wasm_bindgen_futures::spawn_local(async move {
        let handler = wasm_bindgen::closure::Closure::wrap(Box::new(move |event: JsValue| {
            let Ok(payload) = js_sys::Reflect::get(&event, &JsValue::from_str("payload")) else {
                return;
            };
            let paths = js_sys::Reflect::get(&payload, &JsValue::from_str("paths"))
                .ok()
                .map(|paths| {
                    js_sys::Array::from(&paths)
                        .iter()
                        .filter_map(|value| value.as_string())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if paths.is_empty() {
                return;
            }
            let position = js_sys::Reflect::get(&payload, &JsValue::from_str("position"))
                .ok()
                .and_then(|position| {
                    Some((number_field(&position, "x")?, number_field(&position, "y")?))
                });
            callback(paths, position);
        }) as Box<dyn FnMut(JsValue)>);
        let _ = listen("tauri://drag-drop", handler.as_ref()).await;
        handler.forget();
    });
}

// ── Updates (desktop only) ──────────────────────────────────────────────────

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct UpdateCheck {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: String,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
    pub can_install: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateOutcome {
    ReadyToRelaunch,
    OpenedPage,
}

/// Check the GitHub repository for a newer desktop release.
pub async fn check_for_update() -> Result<UpdateCheck, String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({}))
        .map_err(|e| format!("serialization error: {e}"))?;
    let result = invoke("check_for_update", args)
        .await
        .map_err(invoke_error)?;
    serde_wasm_bindgen::from_value(result).map_err(|e| format!("parse error: {e}"))
}

/// Install the discovered update in place when supported, or open the release
/// page in the system browser.
pub async fn install_update(check: &UpdateCheck) -> Result<UpdateOutcome, String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({
        "releaseUrl": check.release_url,
        "assetName": check.asset_name,
        "assetUrl": check.asset_url,
    }))
    .map_err(|e| format!("serialization error: {e}"))?;
    let result = invoke("install_update", args).await.map_err(invoke_error)?;
    serde_wasm_bindgen::from_value(result).map_err(|e| format!("parse error: {e}"))
}

/// Restart the desktop app into the newly installed binary, bypassing the
/// unsaved-changes intercept after the frontend has resolved it.
pub fn relaunch_app() {
    wasm_bindgen_futures::spawn_local(async move {
        let args = JsValue::from(js_sys::Object::new());
        let _ = invoke("relaunch_app", args).await;
    });
}

// ── Main Menu / Canvas Library (desktop only) ───────────────────────────────

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CanvasFileEntry {
    pub path: String,
    pub name: String,
    pub size_bytes: u64,
    pub modified_ms: u64,
    pub content: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct CanvasMetadataStore {
    #[serde(default)]
    pub pinned: Vec<String>,
    #[serde(default)]
    pub last_opened_ms: std::collections::HashMap<String, u64>,
    #[serde(default)]
    pub custom_previews: std::collections::HashMap<String, String>,
}

/// List all `.skea` canvases in `dir` (or the default `<Documents>/Inskea` folder).
pub async fn list_canvases(dir: Option<&str>) -> Result<Vec<CanvasFileEntry>, String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({ "dir": dir }))
        .map_err(|e| format!("serialization error: {e}"))?;
    let result = invoke("list_canvases", args).await.map_err(invoke_error)?;
    serde_wasm_bindgen::from_value(result).map_err(|e| format!("parse error: {e}"))
}

/// Load persisted pin, last-opened, and custom-preview metadata for canvases.
pub async fn load_canvas_meta() -> Result<CanvasMetadataStore, String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({}))
        .map_err(|e| format!("serialization error: {e}"))?;
    let result = invoke("load_canvas_meta", args)
        .await
        .map_err(invoke_error)?;
    serde_wasm_bindgen::from_value(result).map_err(|e| format!("parse error: {e}"))
}

/// Toggle or set pin state for a canvas path.
pub async fn set_canvas_pinned(path: &str, pinned: bool) -> Result<CanvasMetadataStore, String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({
        "path": path,
        "pinned": pinned,
    }))
    .map_err(|e| format!("serialization error: {e}"))?;
    let result = invoke("set_canvas_pinned", args)
        .await
        .map_err(invoke_error)?;
    serde_wasm_bindgen::from_value(result).map_err(|e| format!("parse error: {e}"))
}

/// Record the current timestamp as `last_opened_ms` for a canvas path.
pub async fn record_canvas_opened(path: &str) -> Result<CanvasMetadataStore, String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({
        "path": path,
    }))
    .map_err(|e| format!("serialization error: {e}"))?;
    let result = invoke("record_canvas_opened", args)
        .await
        .map_err(invoke_error)?;
    serde_wasm_bindgen::from_value(result).map_err(|e| format!("parse error: {e}"))
}

/// Set or clear a custom preview image path for a canvas.
pub async fn set_canvas_custom_preview(
    canvas_path: &str,
    preview_path: Option<&str>,
) -> Result<CanvasMetadataStore, String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({
        "canvasPath": canvas_path,
        "previewPath": preview_path,
    }))
    .map_err(|e| format!("serialization error: {e}"))?;
    let result = invoke("set_canvas_custom_preview", args)
        .await
        .map_err(invoke_error)?;
    serde_wasm_bindgen::from_value(result).map_err(|e| format!("parse error: {e}"))
}

/// Open the active save folder in the OS file manager.
pub async fn open_directory(dir: Option<&str>) -> Result<(), String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({ "dir": dir }))
        .map_err(|e| format!("serialization error: {e}"))?;
    invoke("open_directory", args).await.map_err(invoke_error)?;
    Ok(())
}

/// Delete a `.skea` canvas file on disk.
pub async fn delete_canvas(path: &str) -> Result<(), String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({ "path": path }))
        .map_err(|e| format!("serialization error: {e}"))?;
    invoke("delete_canvas", args).await.map_err(invoke_error)?;
    Ok(())
}

/// Rename a `.skea` canvas file on disk and return the updated path.
pub async fn rename_canvas(old_path: &str, new_name: &str) -> Result<String, String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({
        "oldPath": old_path,
        "newName": new_name,
    }))
    .map_err(|e| format!("serialization error: {e}"))?;
    let result = invoke("rename_canvas", args).await.map_err(invoke_error)?;
    result
        .as_string()
        .ok_or_else(|| "failed to rename canvas".into())
}

/// Restore persisted pin, last-opened, and custom-preview metadata for a canvas path.
pub async fn restore_canvas_meta(
    path: &str,
    pinned: bool,
    last_opened_ms: Option<u64>,
    custom_preview_path: Option<&str>,
) -> Result<CanvasMetadataStore, String> {
    let args = serde_wasm_bindgen::to_value(&serde_json::json!({
        "path": path,
        "pinned": pinned,
        "lastOpenedMs": last_opened_ms,
        "customPreviewPath": custom_preview_path,
    }))
    .map_err(|e| format!("serialization error: {e}"))?;
    let result = invoke("restore_canvas_meta", args)
        .await
        .map_err(invoke_error)?;
    serde_wasm_bindgen::from_value(result).map_err(|e| format!("parse error: {e}"))
}

#[cfg(test)]
mod tests {
    use super::with_skea_extension;

    #[test]
    fn appends_skea_extension_only_when_missing() {
        assert_eq!(with_skea_extension("drawing"), "drawing.skea");
        assert_eq!(with_skea_extension("drawing.skea"), "drawing.skea");
        assert_eq!(with_skea_extension("drawing.SKEA"), "drawing.SKEA");
    }
}
