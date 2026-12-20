use std::cell::Cell;
use std::collections::HashMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], catch)]
    async fn invoke(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"])]
    fn convert_file_src(path: &str) -> String;

    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "dialog"], catch)]
    async fn save(options: JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "dialog"], catch)]
    async fn open(options: JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "event"], catch)]
    async fn listen(event: &str, handler: &JsValue) -> Result<JsValue, JsValue>;
}

thread_local! {
    static IS_TAURI: Cell<Option<bool>> = const { Cell::new(None) };
}

fn invoke_error(e: JsValue) -> String {
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}

fn to_js_args<A: Serialize>(args: &A) -> Result<JsValue, String> {
    args.serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(|e| format!("serialization error: {e}"))
}

fn empty_js_args() -> JsValue {
    JsValue::from(js_sys::Object::new())
}

async fn invoke_raw<A: Serialize>(cmd: &str, args: &A) -> Result<JsValue, String> {
    invoke(cmd, to_js_args(args)?).await.map_err(invoke_error)
}

async fn invoke_cmd<A: Serialize, R: DeserializeOwned>(cmd: &str, args: &A) -> Result<R, String> {
    let result = invoke_raw(cmd, args).await?;
    serde_wasm_bindgen::from_value(result).map_err(|e| format!("parse error: {e}"))
}

async fn invoke_no_args<R: DeserializeOwned>(cmd: &str) -> Result<R, String> {
    let result = invoke(cmd, empty_js_args()).await.map_err(invoke_error)?;
    serde_wasm_bindgen::from_value(result).map_err(|e| format!("parse error: {e}"))
}

async fn invoke_unit<A: Serialize>(cmd: &str, args: &A) -> Result<(), String> {
    invoke_raw(cmd, args).await?;
    Ok(())
}

async fn invoke_unit_no_args(cmd: &str) -> Result<(), String> {
    invoke(cmd, empty_js_args()).await.map_err(invoke_error)?;
    Ok(())
}

fn invoke_detached_no_args(cmd: &'static str) {
    wasm_bindgen_futures::spawn_local(async move {
        let _ = invoke(cmd, empty_js_args()).await;
    });
}

fn listen_payload<P: DeserializeOwned + 'static>(
    event: &'static str,
    callback: impl Fn(P) + 'static,
) {
    wasm_bindgen_futures::spawn_local(async move {
        let handler = wasm_bindgen::closure::Closure::wrap(Box::new(move |ev: JsValue| {
            let Ok(payload) = js_sys::Reflect::get(&ev, &JsValue::from_str("payload")) else {
                return;
            };
            if let Ok(parsed) = serde_wasm_bindgen::from_value::<P>(payload) {
                callback(parsed);
            }
        }) as Box<dyn FnMut(JsValue)>);
        if listen(event, handler.as_ref()).await.is_ok() {
            handler.forget();
        }
    });
}

/// Check whether the app is running inside a Tauri webview.
/// Cached after the first check since `window.__TAURI__` is static for the page lifetime.
pub fn is_tauri() -> bool {
    IS_TAURI.with(|cached| {
        if let Some(val) = cached.get() {
            return val;
        }
        let detected = web_sys::window()
            .and_then(|w| js_sys::Reflect::get(&w, &JsValue::from_str("__TAURI__")).ok())
            .is_some_and(|v| !v.is_undefined() && !v.is_null());
        cached.set(Some(detected));
        detected
    })
}

// ── File Dialogs ────────────────────────────────────────────────────────────

#[derive(Serialize)]
struct DialogFilter<'a> {
    name: &'a str,
    extensions: &'a [&'a str],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SaveDialogOptions<'a> {
    default_path: String,
    filters: [DialogFilter<'a>; 1],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OpenDialogOptions<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    default_path: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    filters: Option<[DialogFilter<'a>; 1]>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    directory: bool,
    multiple: bool,
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn percent_decode_uri_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_value(bytes[i + 1]), hex_value(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

fn is_windows_drive_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\')
}

/// Decode a `file://` URI returned by native dialogs into a filesystem path.
/// Non-`file://` paths are returned unchanged.
pub(crate) fn decode_file_uri(raw: &str) -> String {
    if raw.len() < 7 || !raw[..7].eq_ignore_ascii_case("file://") {
        return raw.to_string();
    }
    let mut rest = &raw[7..];
    if rest.len() >= 10 && rest[..10].eq_ignore_ascii_case("localhost/") {
        rest = &rest[9..];
    }
    let decoded = percent_decode_uri_path(rest);
    if decoded.starts_with('/') && is_windows_drive_path(&decoded[1..]) {
        return decoded[1..].to_string();
    }
    if !decoded.starts_with('/') && !is_windows_drive_path(&decoded) {
        return format!("//{decoded}");
    }
    decoded
}

/// Join a default directory and filename without doubling slashes or mixing separators.
pub(crate) fn join_default_path(default_dir: Option<&str>, default_name: &str) -> String {
    let Some(dir) = default_dir.filter(|d| !d.is_empty()) else {
        return default_name.to_string();
    };
    let sep = if dir.ends_with('\\') || (dir.contains('\\') && !dir.contains('/')) {
        '\\'
    } else {
        '/'
    };
    let trimmed = dir.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return format!("{sep}{default_name}");
    }
    format!("{trimmed}{sep}{default_name}")
}

fn extract_dialog_path(result: JsValue) -> Option<String> {
    let raw = result.as_string().or_else(|| {
        js_sys::Reflect::get(&result, &JsValue::from_str("path"))
            .ok()
            .and_then(|v| v.as_string())
    })?;
    Some(decode_file_uri(&raw))
}

async fn pick_save_path_with_filter(
    default_name: &str,
    default_dir: Option<&str>,
    filter_name: &str,
    ext: &str,
) -> Option<String> {
    let default_path = join_default_path(default_dir, default_name);
    let opts = SaveDialogOptions {
        default_path,
        filters: [DialogFilter {
            name: filter_name,
            extensions: &[ext],
        }],
    };
    let args = to_js_args(&opts).ok()?;
    let result = save(args).await.ok()?;
    extract_dialog_path(result)
}

async fn pick_open_path_with_filter(
    filter_name: &str,
    extensions: &[&str],
    default_dir: Option<&str>,
) -> Option<String> {
    let opts = OpenDialogOptions {
        default_path: default_dir,
        filters: Some([DialogFilter {
            name: filter_name,
            extensions,
        }]),
        directory: false,
        multiple: false,
    };
    let args = to_js_args(&opts).ok()?;
    let result = open(args).await.ok()?;
    extract_dialog_path(result)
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

/// Open a native save-file dialog for CSV export.
pub async fn pick_save_path_csv(default_name: &str, default_dir: Option<&str>) -> Option<String> {
    pick_save_path_with_filter(default_name, default_dir, "CSV File", "csv").await
}

/// Open a native open-file dialog and return the chosen path, or `None` if cancelled.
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

/// Open a native directory picker and return the chosen folder path, or `None` if cancelled.
pub async fn pick_directory(default_dir: Option<&str>) -> Option<String> {
    let opts = OpenDialogOptions {
        default_path: default_dir,
        filters: None,
        directory: true,
        multiple: false,
    };
    let args = to_js_args(&opts).ok()?;
    let result = open(args).await.ok()?;
    extract_dialog_path(result)
}

// ── Typed IPC Argument Payloads ─────────────────────────────────────────────

#[derive(Serialize)]
struct PathArg<'a> {
    path: &'a str,
}

#[derive(Serialize)]
struct DirArg<'a> {
    dir: Option<&'a str>,
}

#[derive(Serialize)]
struct ContentArg<'a> {
    content: &'a str,
}

#[derive(Serialize)]
struct IdArg<'a> {
    id: &'a str,
}

// ── File, Settings, Catalogue & Font Commands ───────────────────────────────

/// Read an image file as a `data:` URL, including its MIME type.
pub async fn read_image_data(path: &str) -> Result<String, String> {
    invoke_cmd("read_image_data", &PathArg { path }).await
}

/// Get the default folder for drawings, `<Documents>/Inskea` (creates it if missing).
pub async fn get_documents_dir() -> Result<String, String> {
    invoke_no_args("get_documents_dir").await
}

/// Save content to a file at the given path (no extension enforcement).
pub async fn save_file(path: &str, content: &str) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args<'a> {
        path: &'a str,
        content: &'a str,
    }
    invoke_unit("save_file", &Args { path, content }).await
}

/// Save binary data to a file at the given path (base64-encoded to avoid
/// per-byte JSON number array expansion over IPC).
pub async fn save_file_binary(path: &str, data: &[u8]) -> Result<(), String> {
    use base64::Engine;

    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Args<'a> {
        path: &'a str,
        data_base64: String,
    }
    let data_base64 = base64::engine::general_purpose::STANDARD.encode(data);
    invoke_unit("save_file_binary", &Args { path, data_base64 }).await
}

/// Append the `.skea` extension unless the path already has it.
pub fn with_skea_extension(path: &str) -> String {
    if path.to_ascii_lowercase().ends_with(".skea") {
        path.to_string()
    } else {
        format!("{path}.skea")
    }
}

/// Save scene content to a file at the given path. Auto-appends `.skea` if missing.
pub async fn save_skea(path: &str, content: &str) -> Result<(), String> {
    save_file(&with_skea_extension(path), content).await
}

/// Set the native window title.
pub fn set_window_title(title: &str) {
    #[derive(Serialize)]
    struct Args<'a> {
        title: &'a str,
    }
    let Ok(args) = to_js_args(&Args { title }) else {
        return;
    };
    wasm_bindgen_futures::spawn_local(async move {
        let _ = invoke("set_window_title", args).await;
    });
}

/// Save settings (TOML string) to the app data directory.
pub async fn save_settings(content: &str) -> Result<(), String> {
    invoke_unit("save_settings", &ContentArg { content }).await
}

/// Load settings (TOML string) from the app data directory.
pub async fn load_settings() -> Result<String, String> {
    invoke_no_args("load_settings").await
}

/// Load scene content from a file at the given path.
pub async fn load_skea(path: &str) -> Result<String, String> {
    invoke_cmd("load_skea", &PathArg { path }).await
}

/// Check whether a file exists at the given absolute path.
pub async fn file_exists(path: &str) -> bool {
    if !is_tauri() {
        return false;
    }
    invoke_cmd::<_, bool>("file_exists", &PathArg { path })
        .await
        .unwrap_or(false)
}

/// Read every global catalogue snippet file.
pub async fn list_catalogue_snippets() -> Result<Vec<String>, String> {
    invoke_no_args("list_catalogue_snippets").await
}

/// Write one global catalogue snippet file.
pub async fn save_catalogue_snippet(id: &str, content: &str) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args<'a> {
        id: &'a str,
        content: &'a str,
    }
    invoke_unit("save_catalogue_snippet", &Args { id, content }).await
}

/// Delete one global catalogue snippet file.
pub async fn delete_catalogue_snippet(id: &str) -> Result<(), String> {
    invoke_unit("delete_catalogue_snippet", &IdArg { id }).await
}

/// Show the global catalogue folder in the system file manager.
pub async fn open_catalogue_dir() -> Result<(), String> {
    invoke_unit_no_args("open_catalogue_dir").await
}

/// Get the paths of the installed font files (regular + italic).
pub async fn get_font_paths() -> Result<Vec<String>, String> {
    invoke_no_args("get_font_paths").await
}

/// Get the installed font files as base64 strings (regular, italic).
pub async fn get_font_data() -> Result<Vec<String>, String> {
    invoke_no_args("get_font_data").await
}

/// Turn an absolute file path into an `asset://` URL the webview can load.
pub fn asset_url(path: &str) -> String {
    convert_file_src(path)
}

// ── Window Lifecycle & OS Events ────────────────────────────────────────────

/// Close the native window, bypassing the unsaved-changes intercept.
pub fn close_window() {
    invoke_detached_no_args("close_window");
}

/// Register a listener for the native window close request.
pub fn on_close_requested(callback: impl Fn() + 'static) {
    wasm_bindgen_futures::spawn_local(async move {
        let handler = wasm_bindgen::closure::Closure::wrap(Box::new(move |_event: JsValue| {
            callback();
        }) as Box<dyn FnMut(JsValue)>);
        if listen("inskea-close-requested", handler.as_ref())
            .await
            .is_ok()
        {
            let _ = invoke("arm_close_guard", empty_js_args()).await;
            handler.forget();
        }
    });
}

/// The drawing path passed on the command line at launch, if any.
pub async fn startup_file() -> Option<String> {
    invoke_no_args::<Option<String>>("startup_file")
        .await
        .ok()
        .flatten()
}

/// Listen for a drawing path forwarded when a second instance is launched.
pub fn on_open_file(callback: impl Fn(String) + 'static) {
    listen_payload("inskea-open-file", callback);
}

#[derive(Deserialize)]
struct DropPosition {
    x: f64,
    y: f64,
}

#[derive(Deserialize)]
struct DragDropPayload {
    #[serde(default)]
    paths: Vec<String>,
    position: Option<DropPosition>,
}

/// Listen for OS file drag-and-drop. The callback receives the dropped paths
/// and the drop position in physical pixels, when the platform reports one.
pub fn on_file_drop(callback: impl Fn(Vec<String>, Option<(f64, f64)>) + 'static) {
    listen_payload("tauri://drag-drop", move |payload: DragDropPayload| {
        if payload.paths.is_empty() {
            return;
        }
        let pos = payload.position.map(|p| (p.x, p.y));
        callback(payload.paths, pos);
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
    ReadyToInstall,
    OpenedPage,
}

/// Check the GitHub repository for a newer desktop release.
pub async fn check_for_update() -> Result<UpdateCheck, String> {
    invoke_no_args("check_for_update").await
}

/// Install the discovered update in place when supported, or open the release page.
pub async fn install_update(check: &UpdateCheck) -> Result<UpdateOutcome, String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Args<'a> {
        release_url: &'a str,
        asset_name: Option<&'a str>,
        asset_url: Option<&'a str>,
    }
    invoke_cmd(
        "install_update",
        &Args {
            release_url: &check.release_url,
            asset_name: check.asset_name.as_deref(),
            asset_url: check.asset_url.as_deref(),
        },
    )
    .await
}

/// Restart the desktop app into the newly installed binary.
pub fn relaunch_app() {
    wasm_bindgen_futures::spawn_local(async move {
        if let Err(err) = invoke_unit_no_args("relaunch_app").await {
            web_sys::console::error_1(&JsValue::from_str(&format!(
                "Inskea relaunch failed: {err}"
            )));
        }
    });
}

// ── Main Menu / Canvas Library (desktop only) ───────────────────────────────

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CanvasFileEntry {
    pub path: String,
    pub name: String,
    pub size_bytes: u64,
    pub modified_ms: u64,
    pub element_count: usize,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct CanvasMetadataStore {
    #[serde(default)]
    pub pinned: Vec<String>,
    #[serde(default)]
    pub last_opened_ms: HashMap<String, u64>,
    #[serde(default)]
    pub custom_previews: HashMap<String, String>,
}

/// List all `.skea` canvases in `dir` (or the default `<Documents>/Inskea` folder).
pub async fn list_canvases(dir: Option<&str>) -> Result<Vec<CanvasFileEntry>, String> {
    invoke_cmd("list_canvases", &DirArg { dir }).await
}

/// Load persisted pin, last-opened, and custom-preview metadata for canvases.
pub async fn load_canvas_meta() -> Result<CanvasMetadataStore, String> {
    invoke_no_args("load_canvas_meta").await
}

/// Toggle or set pin state for a canvas path.
pub async fn set_canvas_pinned(path: &str, pinned: bool) -> Result<CanvasMetadataStore, String> {
    #[derive(Serialize)]
    struct Args<'a> {
        path: &'a str,
        pinned: bool,
    }
    invoke_cmd("set_canvas_pinned", &Args { path, pinned }).await
}

/// Record the current timestamp as `last_opened_ms` for a canvas path.
pub async fn record_canvas_opened(path: &str) -> Result<(), String> {
    invoke_unit("record_canvas_opened", &PathArg { path }).await
}

/// Set or clear a custom preview image path for a canvas.
pub async fn set_canvas_custom_preview(
    canvas_path: &str,
    preview_path: Option<&str>,
) -> Result<CanvasMetadataStore, String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Args<'a> {
        canvas_path: &'a str,
        preview_path: Option<&'a str>,
    }
    invoke_cmd(
        "set_canvas_custom_preview",
        &Args {
            canvas_path,
            preview_path,
        },
    )
    .await
}

/// Open the active save folder in the OS file manager.
pub async fn open_directory(dir: Option<&str>) -> Result<(), String> {
    invoke_unit("open_directory", &DirArg { dir }).await
}

/// Delete a `.skea` canvas file on disk.
pub async fn delete_canvas(path: &str) -> Result<(), String> {
    invoke_unit("delete_canvas", &PathArg { path }).await
}

/// Rename a `.skea` canvas file on disk and return the updated path.
pub async fn rename_canvas(old_path: &str, new_name: &str) -> Result<String, String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Args<'a> {
        old_path: &'a str,
        new_name: &'a str,
    }
    invoke_cmd("rename_canvas", &Args { old_path, new_name }).await
}

/// Restore persisted pin, last-opened, and custom-preview metadata for a canvas path.
pub async fn restore_canvas_meta(
    path: &str,
    pinned: bool,
    last_opened_ms: Option<u64>,
    custom_preview_path: Option<&str>,
) -> Result<CanvasMetadataStore, String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Args<'a> {
        path: &'a str,
        pinned: bool,
        last_opened_ms: Option<u64>,
        custom_preview_path: Option<&'a str>,
    }
    invoke_cmd(
        "restore_canvas_meta",
        &Args {
            path,
            pinned,
            last_opened_ms,
            custom_preview_path,
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::{decode_file_uri, join_default_path, with_skea_extension};

    #[test]
    fn appends_skea_extension_only_when_missing() {
        assert_eq!(with_skea_extension("drawing"), "drawing.skea");
        assert_eq!(with_skea_extension("drawing.skea"), "drawing.skea");
        assert_eq!(with_skea_extension("drawing.SKEA"), "drawing.SKEA");
    }

    #[test]
    fn decodes_file_uris_for_posix_and_windows() {
        assert_eq!(
            decode_file_uri("/home/user/100%20done.skea"),
            "/home/user/100%20done.skea"
        );
        assert_eq!(
            decode_file_uri("file:///home/user/my%20drawing.skea"),
            "/home/user/my drawing.skea"
        );
        assert_eq!(
            decode_file_uri("file:///home/user/caf%C3%A9.skea"),
            "/home/user/café.skea"
        );
        assert_eq!(
            decode_file_uri("file://localhost/tmp/plan%201.skea"),
            "/tmp/plan 1.skea"
        );
        assert_eq!(
            decode_file_uri("file:///C:/Users/Alice%20Smith/plan.skea"),
            "C:/Users/Alice Smith/plan.skea"
        );
        assert_eq!(
            decode_file_uri("FILE:///D%3A/Work/board.skea"),
            "D:/Work/board.skea"
        );
        assert_eq!(
            decode_file_uri("file://fileserver/share/my%20doc.skea"),
            "//fileserver/share/my doc.skea"
        );
    }

    #[test]
    fn joins_default_save_paths_without_doubling_or_mixing_separators() {
        assert_eq!(join_default_path(None, "untitled.skea"), "untitled.skea");
        assert_eq!(
            join_default_path(Some(""), "untitled.skea"),
            "untitled.skea"
        );
        assert_eq!(
            join_default_path(Some("/home/user/Drawings"), "plan.skea"),
            "/home/user/Drawings/plan.skea"
        );
        assert_eq!(
            join_default_path(Some("/home/user/Drawings/"), "plan.skea"),
            "/home/user/Drawings/plan.skea"
        );
        assert_eq!(join_default_path(Some("/"), "plan.skea"), "/plan.skea");
        assert_eq!(
            join_default_path(Some("C:\\Users\\Alice\\Drawings"), "plan.skea"),
            "C:\\Users\\Alice\\Drawings\\plan.skea"
        );
        assert_eq!(
            join_default_path(Some("C:\\Users\\Alice\\Drawings\\"), "plan.skea"),
            "C:\\Users\\Alice\\Drawings\\plan.skea"
        );
        assert_eq!(
            join_default_path(Some("C:\\"), "plan.skea"),
            "C:\\plan.skea"
        );
        assert_eq!(
            join_default_path(Some("C:/Users/Alice/Drawings/"), "plan.skea"),
            "C:/Users/Alice/Drawings/plan.skea"
        );
    }
}
